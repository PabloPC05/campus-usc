"""The manifest of a published version, and where the files it describes are kept.

The four pieces — ``campus-usc``, ``campus-usc-core``, ``mcp-usc`` and ``campus-usc-horarios`` —
are published together, at one version, and they name each other with exact pins
(``campus-usc-core==0.11.0``). A release is therefore a folder of files plus a manifest that says
which bytes are whose:

    campus_usc-0.11.0-py3-none-any.whl          ← the CLI
    campus_usc_core-0.11.0-py3-none-any.whl     ← the engine
    campus_usc_horarios-0.11.0-py3-none-any.whl ← the module
    mcp_usc-0.11.0-py3-none-any.whl             ← the MCP server
    constraints.txt                             ← the outside world, at the tested versions
    artefactos.json                             ← this: name → sha256, version, tag, commit
    SHA256SUMS                                  ← the same hashes, for `sha256sum -c`

``hashlib`` and ``json`` only: this module runs inside the installed program, so it cannot grow
dependencies. It is what ``campus upgrade`` and ``campus modulos`` use to say *which* files to
install and to refuse anything whose bytes are not the ones the manifest promised.

The verified files are kept under :func:`carpeta` (``artefactos/<versión>``), which is also what
makes going back to a previous version honest: it installs those bytes again, offline, instead of
asking a moving branch what it says today.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import sys
from pathlib import Path

NOMBRE = "artefactos.json"
CHECKSUMS = "SHA256SUMS"
CONSTRAINTS = "constraints.txt"
ESQUEMA = 1
APP = "campus-usc"
# For tests and for a machine where the data folder is somewhere else.
VARIABLE = "CAMPUS_ARTEFACTOS"
_SHA256 = re.compile(r"[0-9a-f]{64}\Z")
_VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+([A-Za-z0-9.+-]*)\Z")


def _home() -> Path:
    """Your home directory, or a temporary one when the system cannot say which it is.

    ``pathlib`` raises ``RuntimeError`` on Windows when ``USERPROFILE`` is not in the
    environment, and this function runs while ``campus_usc.auth`` is being imported (the
    «instala el navegador» line names the version). An interpreter started with a bare
    environment must still be able to ask «what would be installed».
    """

    try:
        return Path.home()
    except (RuntimeError, OSError):  # a bare environment is not a reason to fail to import
        try:
            import tempfile

            return Path(tempfile.gettempdir())
        except (RuntimeError, OSError):  # not even a temporary folder: the current one will do
            return Path.cwd()


def base() -> Path:
    """The data folder of campus-usc, by the same rule on every system.

    ``CAMPUS_ARTEFACTOS`` wins (tests, or a machine with its data elsewhere). Otherwise:
    macOS ``~/Library/Application Support/campus-usc``, Linux ``$XDG_DATA_HOME/campus-usc`` or
    ``~/.local/share/campus-usc``, Windows ``%LOCALAPPDATA%\\campus-usc``. `instalar.py` repeats
    these six lines because it runs *before* anything is installed and cannot import this module.
    """

    if root := os.environ.get(VARIABLE):
        return Path(root)
    if os.name == "nt":
        local = os.environ.get("LOCALAPPDATA") or str(_home() / "AppData" / "Local")
        return Path(local) / APP
    if sys.platform == "darwin":
        return _home() / "Library" / "Application Support" / APP
    return Path(os.environ.get("XDG_DATA_HOME") or (_home() / ".local" / "share")) / APP


def carpeta(version: str) -> Path:
    """Where the verified files of ``version`` live (whether or not they are there yet)."""

    return base() / "artefactos" / version


def leer(datos: bytes | str) -> dict:
    """The manifest, validated: the whole release depends on it being sane.

    Raises ``ValueError`` with the reason, so a caller can say what is wrong instead of
    installing something surprising.
    """

    texto = datos.decode("utf-8") if isinstance(datos, bytes) else datos
    try:
        manifiesto = json.loads(texto)
    except ValueError as error:
        raise ValueError(f"{NOMBRE} no es JSON válido: {error}") from error
    if not isinstance(manifiesto, dict):
        raise ValueError(f"{NOMBRE} no es un objeto")
    if manifiesto.get("esquema") != ESQUEMA:
        raise ValueError(f"{NOMBRE}: esquema {manifiesto.get('esquema')!r}, se esperaba {ESQUEMA}")
    version = manifiesto.get("version")
    if not isinstance(version, str) or not _VERSION.match(version):
        raise ValueError(f"{NOMBRE}: «{version}» no es una versión")
    ficheros = manifiesto.get("ficheros")
    if not isinstance(ficheros, dict) or not ficheros:
        raise ValueError(f"{NOMBRE}: no dice los ficheros ni sus sha256")
    for name, value in ficheros.items():
        if not isinstance(name, str) or not isinstance(value, str) or not _SHA256.match(value):
            raise ValueError(f"{NOMBRE}: «{name}» no tiene un sha256 válido")
    paquetes = manifiesto.get("paquetes")
    if not isinstance(paquetes, dict) or not paquetes:
        raise ValueError(f"{NOMBRE}: no dice qué wheel es de qué pieza")
    return manifiesto


def version(manifiesto: dict) -> str:
    """The version this manifest describes."""

    return str(manifiesto["version"])


def wheel(manifiesto: dict, paquete: str) -> str:
    """The wheel of one piece, as named in the manifest."""

    found = (manifiesto["paquetes"].get(paquete) or {}).get("wheel")
    if not isinstance(found, str) or not found:
        raise ValueError(f"la versión {version(manifiesto)} no publica el wheel de {paquete}")
    return found


def sha256(manifiesto: dict, nombre: str) -> str:
    """The hash promised for one file."""

    value = manifiesto["ficheros"].get(nombre)
    if not isinstance(value, str):
        raise ValueError(f"{nombre} no está en el manifiesto de {version(manifiesto)}")
    return value


def requisito(version_: str, extras: list[str] | tuple[str, ...] = ()) -> str:
    """``campus-usc[horarios]==0.11.0``: the version, with exactly these extras."""

    names = sorted({extra for extra in extras if extra})
    base = f"campus-usc[{','.join(names)}]" if names else "campus-usc"
    return f"{base}=={version_}"


def comprobar(datos: bytes, esperado: str) -> None:
    """Refuse bytes that are not the ones the manifest promised."""

    real = hashlib.sha256(datos).hexdigest()
    if real != esperado:
        raise ValueError(f"sha256: se esperaba {esperado[:16]} y los bytes dan {real[:16]}")


def argv(
    uv: str,
    version_: str,
    extras: list[str] | tuple[str, ...] = (),
    *,
    carpeta_: Path | None = None,
) -> list[str]:
    """The ``uv`` command that installs that version from its verified files.

    ``--constraint`` fixes the outside world and ``--find-links`` is where the four pieces are:
    no index for them, and the extras asked for travel in the requirement, so they are kept.
    """

    folder = carpeta_ or carpeta(version_)
    return [
        uv,
        "tool",
        "install",
        "--reinstall",
        "--no-config",
        "--quiet",
        "--constraint",
        str(folder / CONSTRAINTS),
        "--find-links",
        str(folder),
        requisito(version_, extras),
    ]


def linea(argumentos: list[str]) -> str:
    """An argv as one line to copy, quoting only what needs it."""

    return " ".join(f'"{item}"' if " " in item else item for item in argumentos)


__all__ = [
    "CHECKSUMS",
    "CONSTRAINTS",
    "ESQUEMA",
    "NOMBRE",
    "argv",
    "base",
    "carpeta",
    "comprobar",
    "leer",
    "linea",
    "requisito",
    "sha256",
    "version",
    "wheel",
]
