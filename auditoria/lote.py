"""Snapshots fijados y ejecucion de los controladores de la auditoria remota.

Cada controlador se ejecuta en un subproceso con el ``PYTHONPATH`` de su snapshot, de modo que
lo que se audita es el codigo del SHA fijado y no lo que haya en el arbol de trabajo. El
snapshot se extrae con ``git archive`` en un directorio temporal: no se crean ramas, no se
tocan worktrees y el repositorio no se modifica.
"""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile
from dataclasses import dataclass
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[1]


@dataclass(frozen=True, slots=True)
class Snapshot:
    """Un SHA auditado y las rutas que hay que poner delante al importar."""

    nombre: str
    sha: str
    rutas: tuple[str, ...]


SNAPSHOTS: dict[str, Snapshot] = {
    "escrituras": Snapshot("escrituras", "076547cd6bd808e7ba217291946db4e8b29535ff", ("core/src",)),
    "multiusuario": Snapshot(
        "multiusuario", "c752cbbf72058b5ff770f68bef95d377d7094313", ("remote/src",)
    ),
    "conector": Snapshot(
        "conector", "81d3ef4adb729d67d0a8e5117e0f53ca9aee2dcb", ("mcp/src", "core/src")
    ),
    "infra": Snapshot("infra", "866c03e1023b860d15e93923e362fb985721c1d7", ("core/src",)),
}

#: Controladores: nombre del modulo y el snapshot que necesitan delante (en orden).
CONTROLADORES: dict[str, tuple[str, ...]] = {
    "escrituras_aprobacion": ("escrituras",),
    "escrituras_carreras": ("escrituras",),
    "escrituras_idempotencia": ("escrituras",),
    "escrituras_limites": ("escrituras",),
    "contrato_multiusuario": ("escrituras", "multiusuario"),
    "conector_claude": ("conector",),
    "entorno_infra": ("infra",),
}


class SnapshotNoDisponible(RuntimeError):
    """El SHA no esta en el repositorio: no se puede auditar lo que no se tiene."""


def _cache_dir() -> Path:
    base = os.getenv("AUDITORIA_CACHE") or str(Path(tempfile.gettempdir()) / "auditoria-lotes")
    return Path(base)


def extraer(nombre: str) -> Path:
    """Extrae el snapshot de ``nombre`` y devuelve su raiz, reutilizando la copia previa."""

    snapshot = SNAPSHOTS[nombre]
    destino = _cache_dir() / snapshot.sha[:12]
    marca = destino / ".sha"
    if marca.is_file() and marca.read_text(encoding="utf-8").strip() == snapshot.sha:
        return destino
    try:
        archivo = subprocess.run(
            ["git", "-C", str(RAIZ), "archive", "--format=tar", snapshot.sha],
            check=True,
            capture_output=True,
            timeout=120,
        ).stdout
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired, OSError) as exc:
        raise SnapshotNoDisponible(
            f"No se pudo extraer {snapshot.sha} con git archive: {exc}. "
            "Sin red o sin el objeto local no hay nada que auditar; declara lo no verificado."
        ) from exc
    destino.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(archivo)) as tar:
        tar.extractall(destino, filter="data")
    marca.write_text(snapshot.sha, encoding="utf-8")
    return destino


def rutas_de(nombres: tuple[str, ...]) -> list[str]:
    rutas: list[str] = []
    for nombre in nombres:
        raiz = extraer(nombre)
        rutas.extend(str(raiz / ruta) for ruta in SNAPSHOTS[nombre].rutas)
    return rutas


def ejecutar(controlador: str, *, timeout: int = 300) -> dict:
    """Ejecuta un controlador y devuelve su informe, sin interpretar el codigo de salida."""

    nombres = CONTROLADORES[controlador]
    entorno = dict(os.environ)
    rutas = rutas_de(nombres)
    entorno["PYTHONPATH"] = os.pathsep.join([*rutas, str(RAIZ)])
    entorno["AUDITORIA_SNAPSHOTS"] = os.pathsep.join(rutas)
    entorno["PYTHONDONTWRITEBYTECODE"] = "1"
    proceso = subprocess.run(
        [sys.executable, "-m", f"auditoria.pruebas.{controlador}", *nombres],
        check=False,
        capture_output=True,
        text=True,
        timeout=timeout,
        env=entorno,
        cwd=str(RAIZ),
    )
    if proceso.returncode not in (0, 1):
        raise RuntimeError(
            f"{controlador} no pudo ejecutarse ({proceso.returncode}): "
            f"{proceso.stderr.strip()[-1500:]}"
        )
    marca = "AUDITORIA_JSON "
    for linea in reversed(proceso.stdout.splitlines()):
        if linea.startswith(marca):
            return json.loads(linea[len(marca) :])
    raise RuntimeError(
        f"{controlador} no devolvio su informe: {proceso.stdout[-800:]} {proceso.stderr[-800:]}"
    )


def ejecutar_todos() -> dict[str, dict]:
    return {nombre: ejecutar(nombre) for nombre in CONTROLADORES}
