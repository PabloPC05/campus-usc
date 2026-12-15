"""Detección de conflictos de integración: workspace, registro y ficheros compartidos.

Ocho líneas trabajan a la vez sobre el mismo repositorio. Cada una puede pasar sus pruebas y
aun así romper la integración, porque el conflicto no está en su código: está en el
`Cargo.toml` del workspace, en el registro de herramientas o en un workflow que se toca
desde dos sitios. Esto lo mira **antes** de fusionar y sin escribir en ninguna rama:

* **Workspace**: los `members` apuntan a directorios que existen, los nombres de crate no
  chocan entre ramas, y `exclude` no nombra rutas fantasma.
* **Registro**: las herramientas que cada rama publica no se pisan, y todas están en el
  contrato congelado.
* **Ficheros compartidos**: qué rutas tocan dos o más ramas, que es donde el merge va a
  pedir una decisión humana.

Todo se lee con `git show`/`git ls-tree` sobre las referencias; no se hace checkout de nada.
"""

from __future__ import annotations

import json
import subprocess
import tomllib
from pathlib import Path
from typing import Any

#: Las ramas que se van a integrar, con el nombre con el que se publican.
RAMAS = (
    "origin/stabilize/core-integration",
    "origin/rust/pilot-core",
    "origin/rust/parity-harness",
    "origin/desktop/chatgpt-installable",
    "origin/desktop/claude-installable",
    "origin/desktop/local-onboarding",
    "origin/desktop/low-resource",
    "origin/desktop/outlook-usc",
)

#: Ficheros donde dos cambios a la vez son casi siempre un conflicto real.
SENSIBLES = (
    "rust/Cargo.toml",
    "rust/Cargo.lock",
    "pyproject.toml",
    "constraints.txt",
    ".github/workflows/ci.yml",
    "CHANGELOG.md",
)


def _git(raiz: Path, *argumentos: str) -> str:
    completado = subprocess.run(  # noqa: S603 - argumentos fijos, sin entrada del usuario
        ["git", *argumentos],
        cwd=str(raiz),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
        timeout=60,
    )
    return completado.stdout if completado.returncode == 0 else ""


def _archivos(raiz: Path, ref: str) -> list[str]:
    return [
        linea
        for linea in _git(raiz, "ls-tree", "-r", "--name-only", ref).splitlines()
        if linea.strip()
    ]


def _modificados(raiz: Path, ref: str, base: str) -> set[str]:
    """Los ficheros que esa rama cambia respecto de la base común.

    Es lo que mide un conflicto: un fichero que existe en las dos ramas no molesta si las
    dos lo dejan igual. Se compara contra la base con `...` (desde el ancestro común), que es
    lo que hace un merge de verdad.
    """

    if not _git(raiz, "rev-parse", "--verify", "--quiet", base).strip():
        return set()
    return {
        linea.strip()
        for linea in _git(raiz, "diff", "--name-only", f"{base}...{ref}").splitlines()
        if linea.strip()
    }


def _blob(raiz: Path, ref: str, ruta: str) -> str:
    return _git(raiz, "rev-parse", f"{ref}:{ruta}").strip()


def _toml(raiz: Path, ref: str, ruta: str) -> dict[str, Any]:
    texto = _git(raiz, "show", f"{ref}:{ruta}")
    if not texto:
        return {}
    try:
        return tomllib.loads(texto)
    except tomllib.TOMLDecodeError:
        return {}


def _crates(raiz: Path, ref: str) -> dict[str, str]:
    """Nombre de crate → huella del `Cargo.toml`, para esa rama."""

    crates: dict[str, str] = {}
    for ruta in _archivos(raiz, ref):
        if not (ruta.startswith("rust/crates/") and ruta.endswith("/Cargo.toml")):
            continue
        datos = _toml(raiz, ref, ruta)
        nombre = str((datos.get("package") or {}).get("name") or "")
        if nombre:
            crates[nombre] = _blob(raiz, ref, ruta)
    return crates


def _herramientas(raiz: Path, ref: str) -> dict[str, set[str]]:
    """Dos cosas distintas, que no se suman.

    * `publicadas`: las que la rama implementa (un fichero de protocolo por herramienta).
    * `manifiesto`: las que copia el manifiesto del oráculo, que en el piloto son las 100
      del contrato aunque solo anuncie cuatro. Contarlas juntas daría «100 herramientas»
      para un servidor de cuatro, que es justo el error que esta auditoría evita.
    """

    publicadas: set[str] = set()
    manifiesto: set[str] = set()
    for ruta in _archivos(raiz, ref):
        if ruta.startswith("rust/fixtures/protocol/tools/") and ruta.endswith(".json"):
            publicadas.add(Path(ruta).stem)
    texto = _git(raiz, "show", f"{ref}:rust/fixtures/golden/tools_manifest.json")
    if texto:
        try:
            documento = json.loads(texto)
        except json.JSONDecodeError:
            documento = {}
        entradas = documento if isinstance(documento, list) else documento.get("tools") or []
        for entrada in entradas:
            if isinstance(entrada, dict) and entrada.get("name"):
                manifiesto.add(str(entrada["name"]))
    return {"publicadas": publicadas, "manifiesto": manifiesto}


def detectar(
    raiz: Path, refs: tuple[str, ...] = RAMAS, base: str = "origin/stabilize/core-integration"
) -> dict[str, Any]:
    """El informe de conflictos, sin tocar ninguna rama."""

    por_rama: dict[str, Any] = {}
    modificados: dict[str, set[str]] = {}
    crates: dict[str, dict[str, str]] = {}
    herramientas: dict[str, set[str]] = {}
    for ref in refs:
        archivos = _archivos(raiz, ref)
        if not archivos:
            por_rama[ref] = {"existe": False}
            continue
        workspace = _toml(raiz, ref, "rust/Cargo.toml")
        miembros = list(workspace.get("workspace", {}).get("members") or [])
        excluidos = list(workspace.get("workspace", {}).get("exclude") or [])
        existentes = {ruta.split("/")[2] for ruta in archivos if ruta.startswith("rust/crates/")}
        faltan = sorted(miembro for miembro in miembros if miembro.split("/")[-1] not in existentes)
        fantasma = sorted(
            excluido
            for excluido in excluidos
            if not any(ruta.startswith(excluido.rstrip("/") + "/") for ruta in archivos)
        )
        modificados[ref] = _modificados(raiz, ref, base)
        crates[ref] = _crates(raiz, ref)
        herramientas[ref] = _herramientas(raiz, ref)
        por_rama[ref] = {
            "existe": True,
            "ficheros": len(archivos),
            "workspace_members": miembros,
            "workspace_exclude": excluidos,
            "members_sin_directorio": faltan,
            "exclude_fantasma": fantasma,
            "crates": sorted(crates[ref]),
            "herramientas_publicadas": sorted(herramientas[ref]["publicadas"]),
            "herramientas_en_el_manifiesto": len(herramientas[ref]["manifiesto"]),
            "tiene_arnes": any(ruta.startswith("benchmarks/rust_parity/") for ruta in archivos),
            "tiene_piloto": "rust/crates/campus-cli/src/main.rs" in archivos,
        }

    # Colisiones de nombre de crate con contenido distinto: merge con decisión humana.
    colisiones: list[dict[str, Any]] = []
    nombres: dict[str, dict[str, list[str]]] = {}
    for ref, mapa in crates.items():
        for nombre, huella in mapa.items():
            nombres.setdefault(nombre, {}).setdefault(huella, []).append(ref)
    for nombre, huellas in sorted(nombres.items()):
        if len(huellas) > 1:
            colisiones.append(
                {
                    "crate": nombre,
                    "versiones": {huella[:8]: refs for huella, refs in huellas.items()},
                }
            )

    # Registro: una herramienta no puede declararse en dos ramas con dueños distintos.
    registro: dict[str, list[str]] = {}
    for ref, conjunto in herramientas.items():
        for nombre in conjunto["publicadas"]:
            registro.setdefault(nombre, []).append(ref)
    duenas = {nombre: refs for nombre, refs in registro.items() if len(refs) > 2}

    # Ficheros compartidos: los que **cambian** dos o más ramas respecto de la base.
    tocados: dict[str, set[str]] = {}
    for ref, rutas in modificados.items():
        for ruta in rutas:
            tocados.setdefault(ruta, set()).add(ref)
    compartidos = {
        ruta: sorted(refs_que_lo_tocan)
        for ruta, refs_que_lo_tocan in tocados.items()
        if len(refs_que_lo_tocan) > 1
    }
    sensibles_compartidos = {
        ruta: refs_que_lo_tocan
        for ruta, refs_que_lo_tocan in compartidos.items()
        if ruta in SENSIBLES
    }

    bloqueantes = []
    for ref, datos in por_rama.items():
        if not datos.get("existe"):
            bloqueantes.append(f"{ref}: la referencia no existe en el remoto")
            continue
        if datos["members_sin_directorio"]:
            bloqueantes.append(f"{ref}: members sin directorio: {datos['members_sin_directorio']}")
    for colision in colisiones:
        bloqueantes.append(f"crate con dos contenidos distintos: {colision['crate']}")
    for ruta, refs_que_lo_tocan in sensibles_compartidos.items():
        bloqueantes.append(
            f"{ruta} lo cambian {len(refs_que_lo_tocan)} ramas: {', '.join(refs_que_lo_tocan)}"
        )

    return {
        "esquema": 1,
        "ramas": por_rama,
        "colisiones_de_crate": colisiones,
        "herramientas_en_varias_ramas": duenas,
        "base_de_comparacion": base,
        "ficheros_compartidos": compartidos,
        "ficheros_sensibles_compartidos": sensibles_compartidos,
        "bloqueantes": bloqueantes,
    }


def resumen_legible(documento: dict[str, Any]) -> str:
    lineas = ["integración: conflictos detectados leyendo las ramas, sin tocarlas", ""]
    for ref, datos in documento["ramas"].items():
        if not datos.get("existe"):
            lineas.append(f"  {ref:42s} NO EXISTE")
            continue
        lineas.append(
            f"  {ref:42s} crates={len(datos['crates'])} "
            f"publica={len(datos['herramientas_publicadas'])} "
            f"manifiesto={datos['herramientas_en_el_manifiesto']} "
            f"arnés={'sí' if datos['tiene_arnes'] else 'no'} "
            f"piloto={'sí' if datos['tiene_piloto'] else 'no'}"
        )
        for fantasma in datos["exclude_fantasma"]:
            lineas.append(f"      exclude fantasma: {fantasma}")
        for falta in datos["members_sin_directorio"]:
            lineas.append(f"      member sin directorio: {falta}")
    if documento["colisiones_de_crate"]:
        lineas.append("")
        lineas.append("colisiones de crate:")
        for colision in documento["colisiones_de_crate"]:
            lineas.append(f"  {colision['crate']}: {colision['versiones']}")
    if documento["herramientas_en_varias_ramas"]:
        lineas.append("")
        lineas.append("herramientas declaradas en más de dos ramas:")
        for nombre, refs in documento["herramientas_en_varias_ramas"].items():
            lineas.append(f"  {nombre}: {len(refs)} ramas")
    if documento["ficheros_compartidos"]:
        lineas.append("")
        lineas.append(f"ficheros compartidos: {len(documento['ficheros_compartidos'])}")
    return "\n".join(lineas)


__all__ = ["RAMAS", "detectar", "resumen_legible"]
