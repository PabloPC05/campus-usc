"""Lanzar procesos con un entorno limpio: ni llaveros, ni perfiles, ni sesión de verdad.

El arnés arranca dos servidores que, sin cuidados, escribirían en el perfil real de la
persona que lo ejecuta: `~/.mcp-usc` (caché, estado de sesión, perfil de navegador),
el llavero del sistema y la carpeta de descargas. Todo eso se redirige a un directorio
temporal antes de que el proceso exista.

Dos reglas que no se relajan:

* **Ninguna credencial real.** `USC_MOODLE_TOKEN`, `USC_MOODLE_SESSION` y compañía se
  borran del entorno heredado; si un caso necesita una, la pone el propio arnés con un
  valor inventado y evidente (`fixture-...`).
* **Ningún llavero.** `PYTHON_KEYRING_BACKEND` apunta a un backend nulo, así que la
  lectura de credenciales cae al fichero privado del directorio temporal. Si algún día
  el oráculo abriese el llavero, se vería aquí y no en el portátil de nadie.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any

# Prefijos que se descartan del entorno heredado: son del producto, de un cliente MCP o
# de la sesión real de una persona. Lo que el arnés necesite, lo pone después.
_PREFIJOS_PROHIBIDOS = (
    "USC_",
    "MCP_",
    "CAMPUS_",
    "PYTHON_KEYRING",
    "PLAYWRIGHT",
    "SAFARI",
)
_NOMBRES_PROHIBIDOS = frozenset(
    {
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "SSH_AUTH_SOCK",
        "DBUS_SESSION_BUS_ADDRESS",
        "GNOME_KEYRING_CONTROL",
        "KDE_FULL_SESSION",
    }
)
_BACKEND_LLAVERO_NULO = "keyring.backends.null.Keyring"


def _permitida(nombre: str) -> bool:
    if nombre in _NOMBRES_PROHIBIDOS:
        return False
    return not any(nombre.startswith(prefijo) for prefijo in _PREFIJOS_PROHIBIDOS)


@dataclass(frozen=True, slots=True)
class Caja:
    """Un directorio temporal donde el servidor deja todo lo que escribiría en casa."""

    raiz: Path

    @property
    def inicio(self) -> Path:
        return self.raiz / "inicio"

    @property
    def cache(self) -> Path:
        return self.raiz / "cache"

    @property
    def perfil(self) -> Path:
        return self.raiz / "perfil"

    @property
    def descargas(self) -> Path:
        return self.raiz / "descargas"

    @property
    def subidas(self) -> Path:
        return self.raiz / "subidas"

    @property
    def credenciales(self) -> Path:
        return self.raiz / "credenciales.json"

    @property
    def sesion(self) -> Path:
        return self.raiz / "sesion.json"

    @property
    def datos(self) -> Path:
        return self.raiz / "datos"

    def preparar(self) -> Caja:
        for carpeta in (
            self.inicio,
            self.cache,
            self.perfil,
            self.descargas,
            self.subidas,
            self.datos,
        ):
            carpeta.mkdir(parents=True, exist_ok=True)
        # Un fichero de credenciales vacío: el oráculo no encuentra nada y no pregunta.
        self.credenciales.write_text("{}", encoding="utf-8")
        return self

    def limpiar(self) -> None:
        shutil.rmtree(self.raiz, ignore_errors=True)


def caja_temporal(prefijo: str = "paridad-rust-") -> Caja:
    return Caja(Path(tempfile.mkdtemp(prefix=prefijo))).preparar()


def entorno_limpio(caja: Caja, extra: dict[str, str] | None = None) -> dict[str, str]:
    """El entorno con el que corren oráculo y piloto: heredado menos todo lo personal."""

    entorno = {nombre: valor for nombre, valor in os.environ.items() if _permitida(nombre)}
    entorno.update(
        {
            "HOME": str(caja.inicio),
            "USC_BROWSER_PROFILE": str(caja.perfil),
            "USC_CACHE_DIR": str(caja.cache),
            "USC_SESSION_STATE_FILE": str(caja.sesion),
            "USC_CREDENTIALS_FILE": str(caja.credenciales),
            "USC_DOWNLOAD_ROOT": str(caja.descargas),
            "USC_UPLOAD_ROOT": str(caja.subidas),
            "USC_HTTP_TIMEOUT": "10",
            "PYTHON_KEYRING_BACKEND": _BACKEND_LLAVERO_NULO,
            "PYTHONUNBUFFERED": "1",
            "PYTHONDONTWRITEBYTECODE": "1",
            "NO_COLOR": "1",
            "TZ": "UTC",
        }
    )
    if extra:
        entorno.update(extra)
    return entorno


def redactar(entorno: dict[str, str]) -> dict[str, str]:
    """El entorno listo para un informe: nombres y, si acaso, valores evidentes de mentira."""

    return {
        nombre: valor
        for nombre, valor in sorted(entorno.items())
        if nombre.startswith(("USC_", "PYTHON_KEYRING", "TZ", "HOME"))
    }


def lanzar(
    comando: list[str],
    *,
    entorno: dict[str, str],
    cwd: Path | None = None,
) -> subprocess.Popen[str]:
    """Un proceso con tuberías de texto, sin shell y sin heredar nada raro."""

    return subprocess.Popen(  # noqa: S603 - el comando lo construye el arnés, no una cadena
        comando,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1,
        env=entorno,
        cwd=str(cwd) if cwd else None,
    )


def descripcion(comando: list[str], entorno: dict[str, str]) -> dict[str, Any]:
    """Qué se ejecutó, sin secretos: va en la cabecera de cada informe."""

    return {
        "comando": comando,
        "entorno": redactar(entorno),
    }
