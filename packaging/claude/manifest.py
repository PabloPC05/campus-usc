"""El ``manifest.json`` del bundle, y las reglas que el validador oficial no comprueba.

El manifiesto no sabe qué hay dentro: recibe un `Runtime` y lo describe. Eso es a propósito.
Un paquete que solo entiende de Python obligaría a reescribir el manifiesto, el `.mcpb` y las
pruebas el día que haya un binario nativo; con esta separación, cambiar de motor es pasar otro
`Runtime` y volver a validar contra el esquema real.

Dos hechos medidos que condicionan lo que hay aquí:

* ``mcpb init`` de la versión publicada (2.1.2) escribe ``manifest_version: "0.2"``, que no
  conoce lo que este bundle necesita.
* El validador de 2.1.2 **acepta** ``${HOME}`` en ``mcp_config``. La especificación lo prohíbe y
  el ``main`` del repositorio de MCPB ya lo rechaza, pero la versión instalable desde npm no lo
  mira. Por eso `variables_invalidas` repite esa comprobación: un build verde con
  ``mcpb validate`` no basta.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field
from typing import Any

import targets as t

MANIFEST_VERSION = "0.4"
SCHEMA_URL = (
    "https://raw.githubusercontent.com/modelcontextprotocol/mcpb/main/"
    "schemas/mcpb-manifest-v0.4.schema.json"
)
SERVER_TYPES = ("python", "node", "binary", "uv")
REQUIRED = ("name", "version", "description", "author", "server")
PLATFORMS = ("darwin", "win32", "linux")

# Lo único que el anfitrión sustituye dentro de `mcp_config`. `${HOME}` y compañía funcionan en
# tiempo de ejecución pero no son válidos en el manifiesto, así que no se usan nunca.
ALLOWED_VARIABLES = frozenset({"__dirname", "pathSeparator", "/"})
_VARIABLE = re.compile(r"\$\{([^}]*)\}")
_USER_CONFIG = re.compile(r"user_config\.[A-Za-z0-9_]+")

DESCRIPTION = (
    "El Campus Virtual de la USC dentro de tu cliente MCP: cursos, tareas, notas, avisos y "
    "horarios, leídos en tu ordenador."
)
LONG_DESCRIPTION = """\
Servidor MCP local para el Campus Virtual de la Universidad de Santiago de Compostela.

Lee cursos, tareas pendientes, notas, avisos, mensajes y entregas con la sesión que ya tengas
abierta en el Campus. Las escrituras (mensajes, entregas, cuestionarios, calendario) piden una
previsualización y una confirmación nueva antes de ejecutarse.

Todo ocurre en tu ordenador y no hay servidor intermedio del proyecto: el proceso habla MCP por
stdio con tu cliente y se apaga cuando el cliente lo cierra. No hay servicio en segundo plano,
ni puerto abierto, ni sondeo en reposo.

Límites que conviene saber: no hace la matrícula, no acepta políticas ni consentimientos legales
y no pide tu contraseña. El acceso se hace con el flujo oficial del Campus, con MFA, en la
ventana del navegador que ya usas.
"""


@dataclass(frozen=True, slots=True)
class Runtime:
    """Qué ejecuta el cliente. El manifiesto describe esto; no lo interpreta ni lo elige.

    ``kind`` es el ``server.type`` del esquema MCPB. Las dos formas que se construyen hoy son
    ``python`` (intérprete incluido) y ``binary`` (ejecutable nativo). El formato no admite más
    matices que estos, y no hay campo de arquitectura, así que un paquete = un destino.
    """

    kind: str
    entry_point: str
    command: str
    args: tuple[str, ...] = ()
    env: dict[str, str] = field(default_factory=dict)
    windows_command: str = ""
    windows_args: tuple[str, ...] = ()
    label: str = ""
    meta: dict[str, Any] = field(default_factory=dict)

    def __post_init__(self) -> None:
        if self.kind not in SERVER_TYPES:
            raise ValueError(f"server.type {self.kind!r} no está entre {', '.join(SERVER_TYPES)}")


def python_runtime(one: t.Target, python: str) -> Runtime:
    """Intérprete incluido en el paquete: el cliente no necesita Python instalado."""

    interpreter = "${__dirname}/" + one.interpreter(python)
    return Runtime(
        kind="python",
        entry_point=t.BUNDLE_ENTRY,
        command=interpreter,
        args=("${__dirname}/" + t.BUNDLE_ENTRY,),
        env={
            # PYTHONHOME se fija al intérprete del paquete a propósito. Si el cliente lo hereda
            # de su propio entorno (un anfitrión Electron/AppImage lo hace), el intérprete
            # incluido intenta cargar la biblioteca estándar del anfitrión y muere con
            # "ModuleNotFoundError: No module named 'encodings'". Está documentado en otro
            # anfitrión y es exactamente esta arquitectura, así que no se deja al azar.
            "PYTHONHOME": "${__dirname}/" + t.BUNDLE_RUNTIME,
            "PYTHONPATH": "${__dirname}${/}" + t.BUNDLE_SITE,
            "PYTHONNOUSERSITE": "1",
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONUNBUFFERED": "1",
        },
        label=f"Python {python} incluido",
        meta={"python": python, "runtime": "bundled-python"},
    )


def native_runtime(one: t.Target, executable: str, version: str) -> Runtime:
    """Ejecutable nativo: sin intérprete, sin `PYTHONPATH` y sin nada que interpretar.

    Se escribe la base sin extensión y la variante de Windows en ``platform_overrides``. La
    especificación dice que, para ``binary``, la aplicación «añade .exe en Windows»; declarar
    las dos formas explícitamente deja el resultado en manos del manifiesto y no de esa regla,
    cuyo comportamiento exacto no se puede comprobar sin la aplicación real.
    """

    command = "${__dirname}/" + executable
    windows = "${__dirname}/" + executable + ("" if executable.endswith(".exe") else ".exe")
    return Runtime(
        kind="binary",
        entry_point=executable,
        command=command,
        windows_command=windows,
        label=f"binario nativo {version}",
        meta={"runtime": "native", "binary_version": version},
    )


def build_manifest(*, target: t.Target, version: str, runtime: Runtime) -> dict[str, Any]:
    """El manifiesto de un destino. Determinista: los mismos datos dan el mismo JSON."""

    config: dict[str, Any] = {
        "command": runtime.command,
        "args": list(runtime.args),
        "env": dict(runtime.env),
    }
    overrides: dict[str, Any] = {}
    if runtime.windows_command:
        windows: dict[str, Any] = {"command": runtime.windows_command}
        if runtime.windows_args:
            windows["args"] = list(runtime.windows_args)
        overrides["win32"] = windows
    if overrides:
        config["platform_overrides"] = overrides

    manifest: dict[str, Any] = {
        "$schema": SCHEMA_URL,
        "manifest_version": MANIFEST_VERSION,
        "name": extension_name(target),
        "display_name": display_name(target),
        "version": version,
        "description": DESCRIPTION,
        "long_description": LONG_DESCRIPTION,
        "author": {"name": "PabloPC05", "url": "https://github.com/PabloPC05/campus-usc"},
        "repository": {"type": "git", "url": "https://github.com/PabloPC05/campus-usc.git"},
        "homepage": "https://github.com/PabloPC05/campus-usc",
        "license": "MIT",
        "keywords": ["usc", "moodle", "campus-virtual", "universidad"],
        "icon": t.BUNDLE_ICON,
        "server": {
            "type": runtime.kind,
            "entry_point": runtime.entry_point,
            "mcp_config": config,
        },
        "compatibility": {"platforms": [target.platform]},
        "_meta": {
            "com.pablocp05.campus-usc": {
                **runtime.meta,
                "target": target.id,
                "built_with": "packaging/claude/build.py",
            }
        },
    }
    return manifest


def extension_name(one: t.Target) -> str:
    """El ``name`` del manifiesto: la identidad de la extensión, distinta por destino.

    Distinta a propósito: instalar el paquete de otra arquitectura no debe reemplazar el que
    funcionaba. Con nombres iguales, un Mac Intel que instalase el de Apple Silicon perdería el
    bueno sin darse cuenta.
    """

    return f"campus-usc-mcp-{one.id}"


def display_name(one: t.Target) -> str:
    return f"Campus USC ({one.label})"


def _strings_in(value: Any) -> list[str]:
    if isinstance(value, str):
        return [value]
    if isinstance(value, list):
        return [item for entry in value for item in _strings_in(entry)]
    if isinstance(value, dict):
        return [item for entry in value.values() for item in _strings_in(entry)]
    return []


def variables_invalidas(manifest: dict[str, Any]) -> list[str]:
    """Variables de ``mcp_config`` que el anfitrión no sustituye.

    Es la comprobación que la especificación exige y que ``mcpb validate`` 2.1.2 no hace.
    """

    config = (manifest.get("server") or {}).get("mcp_config") or {}
    invalid: list[str] = []
    for text in _strings_in(config):
        for found in _VARIABLE.finditer(text):
            name = found.group(1)
            if name in ALLOWED_VARIABLES or _USER_CONFIG.fullmatch(name):
                continue
            invalid.append(found.group(0))
    return invalid


def absolute_paths_in(manifest: dict[str, Any]) -> list[str]:
    """Rutas absolutas que romperían el paquete al instalarse en otra carpeta."""

    config = (manifest.get("server") or {}).get("mcp_config") or {}
    return [
        text
        for text in _strings_in(config)
        if text.startswith("/") or re.match(r"^[A-Za-z]:[\\/]", text)
    ]


def validate(manifest: dict[str, Any], *, files: set[str] | None = None) -> list[str]:
    """Lo que este paquete exige antes de empaquetar. ``files`` son las rutas del ZIP."""

    problems: list[str] = []

    for key in REQUIRED:
        if not manifest.get(key):
            problems.append(f"falta el campo obligatorio {key!r}")

    if manifest.get("manifest_version") != MANIFEST_VERSION:
        problems.append(
            f"manifest_version tiene que ser {MANIFEST_VERSION!r}, "
            f"es {manifest.get('manifest_version')!r}"
        )

    author = manifest.get("author") or {}
    if not isinstance(author, dict) or not author.get("name"):
        problems.append("author tiene que ser un objeto con 'name'")

    server = manifest.get("server") or {}
    server_type = server.get("type")
    if server_type not in SERVER_TYPES:
        problems.append(f"server.type {server_type!r} no está entre {', '.join(SERVER_TYPES)}")

    entry = server.get("entry_point") or ""
    if not entry:
        problems.append("falta server.entry_point")
    elif entry.startswith("/") or entry.startswith("\\") or ".." in entry.split("/"):
        problems.append(f"server.entry_point no puede ser absoluta ni salirse: {entry!r}")

    config = server.get("mcp_config") or {}
    if not config.get("command"):
        problems.append("falta server.mcp_config.command")

    icon = manifest.get("icon")
    if icon is not None:
        if "${" in icon:
            problems.append("icon no admite variables: usa una ruta relativa como 'icon.png'")
        elif icon.startswith("/") or ".." in icon.split("/"):
            problems.append(f"icon tiene que ser relativa al paquete: {icon!r}")

    problems.extend(
        f"variable no permitida en mcp_config: {text}" for text in variables_invalidas(manifest)
    )
    problems.extend(f"ruta absoluta en mcp_config: {text}" for text in absolute_paths_in(manifest))

    for name in (manifest.get("compatibility") or {}).get("platforms") or []:
        if name not in PLATFORMS:
            problems.append(f"platform desconocida en compatibility: {name!r}")

    if files is not None:
        if entry and entry not in files:
            problems.append(f"entry_point no está en el paquete: {entry!r}")
        if icon and icon not in files:
            problems.append(f"icon no está en el paquete: {icon!r}")

    return problems


def manifest_json(manifest: dict[str, Any]) -> bytes:
    """El manifiesto como bytes, sin fecha y con claves ordenadas: dos builds coinciden."""

    return (json.dumps(manifest, ensure_ascii=False, indent=2, sort_keys=True) + "\n").encode()
