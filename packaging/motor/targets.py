"""Los destinos del motor MCP local: sistema, arquitectura e intérprete.

Aquí está **el motor**, no el cliente. `campus-usc-mcp` habla MCP por stdio (JSON-RPC por
líneas), que es el transporte estándar: sirve para cualquier cliente que sepa arrancar un
proceso. Lo que cambia de un cliente a otro es el *formato del paquete* y el *instalador
gráfico*, y eso vive en `packaging/claude/` y en los demás paquetes de cliente.

El formato `.mcpb` **no sabe decir arquitectura**: `compatibility.platforms` y
`mcp_config.platform_overrides` solo entienden `darwin`, `win32` y `linux` (los valores de
`process.platform` de Node). No hay `arch` en el esquema ni una variante del manifiesto por
arquitectura. De ahí que el motor se construya **por destino** y que un paquete de cliente se
monte encima de un único destino: es la única forma de que lo que se promete se pueda probar
entero.

Tres estados, y no se mezclan:

* ``distributed=True``: el motor se publica para ese destino y se prueba en CI.
* ``study=True``: el motor se puede construir y medir, pero **no se promete nada**. Existe para
  tener el número y la decisión documentada en vez de una suposición.
* ``distributed=False, study=False``: no hay intérprete o no hay razón para construirlo.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path

# Rutas dentro del paquete. Se usan siempre con separador POSIX: el ZIP del `.mcpb` y el
# tar/zip del motor los escriben así, y el manifiesto los pasa por `${__dirname}` y `${/}`.
BUNDLE_MANIFEST = "manifest.json"
BUNDLE_ICON = "icon.png"
BUNDLE_ENTRY = "server/entry.py"
BUNDLE_RUNTIME = "server/python"
BUNDLE_SITE = "server/site"

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RUNTIME_LOCK = HERE / "runtime.lock.json"
LOCKS_DIR = HERE / "locks"
REQUIREMENTS_IN = HERE / "requirements.in"


@dataclass(frozen=True, slots=True)
class Target:
    """Un destino del motor: un intérprete concreto en un sistema concreto."""

    id: str
    platform: str  # darwin | win32 | linux
    machine: str  # arm64 | x86_64
    triple: str  # el triplete de python-build-standalone
    uv_platform: str  # lo que se le pasa a `uv pip install --python-platform`
    label: str  # cómo se llama en un informe, en castellano
    distributed: bool = True
    study: bool = False
    blocked: bool = False
    note: str = ""

    @property
    def is_windows(self) -> bool:
        return self.platform == "win32"

    @property
    def archive_suffix(self) -> str:
        """Cómo se llama el artefacto portable del motor."""

        return "zip" if self.is_windows else "tar.gz"

    def interpreter(self, python: str) -> str:
        """La ruta del intérprete, **relativa a la raíz del paquete**.

        No se adivina el nombre: sale de la versión fijada. En Windows el intérprete está en la
        raíz de ``server/python`` (``python.exe``); en macOS y Linux, en ``server/python/bin``
        con solo ``mayor.menor`` en el nombre, no la versión de parche.

        Devolver la ruta relativa a la raíz (y no a ``server/``) es a propósito: la misma cadena
        sirve para el manifiesto del cliente, para buscar el fichero al empaquetar y para
        comprobar los permisos, sin componerla tres veces de tres maneras.
        """

        if self.is_windows:
            return f"{BUNDLE_RUNTIME}/python.exe"
        parts = python.split(".")
        if len(parts) < 2:
            raise ValueError(f"versión de Python sin mayor.menor: {python!r}")
        return f"{BUNDLE_RUNTIME}/bin/python{parts[0]}.{parts[1]}"


TARGETS: tuple[Target, ...] = (
    Target(
        id="darwin-arm64",
        platform="darwin",
        machine="arm64",
        triple="aarch64-apple-darwin",
        uv_platform="aarch64-apple-darwin",
        label="macOS, Apple Silicon (arm64)",
    ),
    # Bloqueado por una dependencia, no por el motor: `cryptography` (que entra por `pyjwt`)
    # publica **solo** ruedas macOS arm64. La 51.0.1, que es la última, no trae ninguna para
    # x86_64 ni universal2, así que en un Mac Intel habría que compilarla con Rust y OpenSSL.
    # Comprobado contra la API de PyPI el 2026-12-15. El motor sí soporta Intel: el intérprete
    # existe y el código es Python puro, pero el camino de Python empaquetado no puede
    # resolverse con ruedas. La vía que sí lo cubre es el binario nativo (`--runtime native`),
    # donde no hay ruedas de nada. Ver packaging/motor/README.md.
    Target(
        id="darwin-x64",
        platform="darwin",
        machine="x86_64",
        triple="x86_64-apple-darwin",
        uv_platform="x86_64-apple-darwin",
        label="macOS, Intel (x86_64)",
        distributed=False,
        blocked=True,
        note="`cryptography` no publica rueda para macOS x86_64 (ni la última versión), así que "
        "habría que compilarla con Rust. Bloqueado para el paquete de Python; el binario "
        "nativo lo cubre.",
    ),
    Target(
        id="win32-x64",
        platform="win32",
        machine="x86_64",
        triple="x86_64-pc-windows-msvc",
        uv_platform="x86_64-pc-windows-msvc",
        label="Windows, x64",
    ),
    Target(
        id="linux-x64",
        platform="linux",
        machine="x86_64",
        triple="x86_64-unknown-linux-gnu",
        uv_platform="x86_64-unknown-linux-gnu",
        label="Linux, x86_64",
    ),
    Target(
        id="linux-arm64",
        platform="linux",
        machine="arm64",
        triple="aarch64-unknown-linux-gnu",
        uv_platform="aarch64-unknown-linux-gnu",
        label="Linux, ARM64",
    ),
    # Estudio, no promesa: el intérprete existe y se puede construir, pero que Claude Desktop
    # tenga build nativo para Windows on ARM está sin confirmar, y que un `.mcpb` x64 corra
    # bajo emulación x64 tampoco está documentado. Se construye para tener el dato.
    Target(
        id="win32-arm64",
        platform="win32",
        machine="arm64",
        triple="aarch64-pc-windows-msvc",
        uv_platform="aarch64-pc-windows-msvc",
        label="Windows, ARM64 (en estudio)",
        distributed=False,
        study=True,
        note="Claude Desktop sí publica instalador ARM64 nativo para Windows 11 (confirmado en "
        "su documentación), pero que cargue .mcpb y que un paquete arm64 se instale no está "
        "documentado. Se mide, no se promete.",
    ),
)


def target(target_id: str) -> Target:
    for item in TARGETS:
        if item.id == target_id:
            return item
    raise KeyError(
        f"destino desconocido: {target_id!r} (hay: {', '.join(item.id for item in TARGETS)})"
    )


def distributed() -> tuple[Target, ...]:
    """Los que se publican: ni en estudio ni bloqueados."""

    return tuple(item for item in TARGETS if item.distributed and not item.blocked)


def blocked() -> tuple[Target, ...]:
    return tuple(item for item in TARGETS if item.blocked)


def read_runtime_lock() -> dict:
    return json.loads(RUNTIME_LOCK.read_text(encoding="utf-8"))


def runtime_pin(lock: dict, one: Target) -> dict:
    """El pin del intérprete para un destino. Sin pin no se construye: no se inventa nada."""

    runtimes = lock.get("runtimes", {})
    if one.triple not in runtimes:
        raise KeyError(
            f"runtime.lock.json no tiene pin para {one.triple} (destino {one.id}). "
            "Añádelo a mano con su sha256 antes de construir."
        )
    return runtimes[one.triple]


def lock_path(one: Target) -> Path:
    return LOCKS_DIR / f"{one.id}.txt"


def python_version(lock: dict) -> str:
    value = lock.get("python")
    if not value:
        raise KeyError("runtime.lock.json no dice la versión de Python")
    return str(value)
