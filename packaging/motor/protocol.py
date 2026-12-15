"""Habla MCP por stdio con el servidor de un bundle, como lo haría Claude Desktop.

Esto no es una prueba contra la aplicación real —no la hay en CI, y las reglas de este trabajo
prohíben tocar la cuenta real y la instalación de nadie—. Es la prueba de que el bundle, una vez
descomprimido y sustituidas las variables del manifiesto, arranca y habla el protocolo:

* ``initialize`` negocia versión y devuelve ``serverInfo``;
* ``notifications/initialized`` no recibe respuesta (es una notificación);
* ``tools/list``, ``resources/list`` y ``prompts/list`` responden con lo que el motor declara.

Además, y esto es lo que un cliente hecho a mano suele romper: **todo** lo que sale por stdout
tiene que ser JSON-RPC. Un ``print`` de depuración en cualquier punto del arranque rompe el
protocolo, y el cliente solo dice «conexión cerrada». Aquí se mira línea a línea.

El proceso se arranca sin SDK de MCP a propósito: así el probe depende solo de la biblioteca
estándar y puede hablar con un bundle de otra versión de Python sin instalar nada.
"""

from __future__ import annotations

import contextlib
import json
import os
import queue
import shlex
import subprocess
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

PROTOCOL_VERSION = "2025-06-18"
CLIENT_INFO = {"name": "campus-usc-mcpb-probe", "version": "1"}
DEFAULT_TIMEOUT = 120.0

# Las variables que el anfitrión sustituye. Si aparece otra, el manifiesto está mal y este
# módulo no la inventa: avisa.
SUBSTITUTIONS = ("${__dirname}", "${pathSeparator}", "${/}")


class ProbeError(RuntimeError):
    """El servidor no habló el protocolo, o no arrancó."""


@dataclass(slots=True)
class Probe:
    """Lo que contestó el servidor, lo que se dijo de más por stdout y cuánto tardó cada paso.

    Los tiempos se guardan porque el arranque de un servidor MCP se paga cada vez que Claude
    Desktop abre una conversación: no hay daemon que reutilizar. Medirlos es la única forma de
    saber si el bundle es aceptable o si alguien ha metido una importación pesada en el camino
    caliente.
    """

    protocol_version: str
    server_info: dict[str, Any]
    tools: list[str]
    resources: list[str]
    prompts: list[str]
    stderr: str
    non_protocol_lines: list[str] = field(default_factory=list)
    duration_seconds: float = 0.0
    timings: dict[str, float] = field(default_factory=dict)
    metrics: dict[str, float | int | None] = field(default_factory=dict)

    @property
    def clean(self) -> bool:
        return not self.non_protocol_lines


def substitute(value: str, bundle: Path) -> str:
    """Sustituye las variables del manifiesto por sus valores para este bundle."""

    text = value
    for token in SUBSTITUTIONS:
        if token == "${/}" or token == "${pathSeparator}":
            text = text.replace(token, os.sep)
        else:
            text = text.replace(token, str(bundle))
    if "${" in text:
        raise ProbeError(f"variable no sustituible en el manifiesto: {text!r}")
    return text


def command_for(
    manifest: dict[str, Any],
    bundle: Path,
    extra_env: dict[str, str] | None = None,
) -> tuple[list[str], dict[str, str]]:
    """El comando, sus argumentos y el entorno, ya resueltos para esta carpeta.

    El entorno se hereda entero, como lo hace un cliente real, y encima se aplica lo que dice
    el manifiesto. No se limpia `PYTHON*`: si el manifiesto no se defiende de un `PYTHONHOME`
    heredado, la prueba tiene que verlo, no taparlo.
    """

    server = manifest.get("server") or {}
    config = server.get("mcp_config") or {}
    platform = _this_platform()
    overrides = (config.get("platform_overrides") or {}).get(platform) or {}

    command = overrides.get("command") or config.get("command")
    if not command:
        raise ProbeError("el manifiesto no tiene mcp_config.command")
    args = overrides.get("args") or config.get("args") or []

    env = {name: str(value) for name, value in os.environ.items()}
    env.update(extra_env or {})
    for name, value in (config.get("env") or {}).items():
        env[name] = substitute(str(value), bundle)
    for name, value in (overrides.get("env") or {}).items():
        env[name] = substitute(str(value), bundle)

    resolved = [substitute(str(command), bundle)] + [
        substitute(str(argument), bundle) for argument in args
    ]
    return resolved, env


def _this_platform() -> str:
    if os.name == "nt":
        return "win32"
    import sys

    return "darwin" if sys.platform == "darwin" else "linux"


def _reader(stream: Any, sink: queue.Queue) -> None:
    """Lee líneas de stdout en un hilo: el probe nunca se queda colgado esperando."""

    try:
        for line in iter(stream.readline, b""):
            sink.put(line)
    finally:
        sink.put(None)


def run_probe(
    bundle: Path,
    manifest: dict[str, Any],
    *,
    timeout: float = DEFAULT_TIMEOUT,
    expected_tools: set[str] | None = None,
    expected_resources: int | None = None,
    expected_prompts: int | None = None,
    idle_seconds: float = 0.0,
    extra_env: dict[str, str] | None = None,
) -> Probe:
    """Arranca el servidor del bundle y le habla MCP por stdio.

    Con ``idle_seconds`` > 0, después de hablarle se le deja en silencio ese rato y se mira
    cuánta CPU gasta: es lo que demuestra que no hay sondeo ni temporizadores en reposo.
    """

    resolved, env = command_for(manifest, bundle, extra_env)
    started = time.monotonic()
    try:
        process = subprocess.Popen(  # noqa: S603 - el comando lo pone el manifiesto del build
            resolved,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            cwd=str(bundle),
        )
    except FileNotFoundError as exc:
        raise ProbeError(f"no se pudo ejecutar {resolved[0]!r}: {exc}") from exc

    assert process.stdout is not None
    assert process.stdin is not None
    lines: queue.Queue = queue.Queue()
    threading.Thread(target=_reader, args=(process.stdout, lines), daemon=True).start()

    noise: list[str] = []
    responses: dict[int, dict[str, Any]] = {}

    def send(payload: dict[str, Any]) -> None:
        body = (json.dumps(payload) + "\n").encode()
        assert process.stdin is not None
        process.stdin.write(body)
        process.stdin.flush()

    def next_message(deadline: float) -> dict[str, Any] | None:
        """Siguiente respuesta JSON-RPC. Lo que no sea protocolo se apunta como ruido.

        Devuelve en cuanto guarda una respuesta: quedarse leyendo «por si viene otra» haría que
        cada petición esperase su plazo entero, y el probe tardaría minutos sin motivo.
        """

        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return None
            try:
                raw = lines.get(timeout=remaining)
            except queue.Empty:
                return None
            if raw is None:
                return None
            text = raw.decode("utf-8", "replace").strip()
            if not text:
                continue
            try:
                message = json.loads(text)
            except json.JSONDecodeError:
                noise.append(text)
                continue
            if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
                noise.append(text)
                continue
            identifier = message.get("id")
            if identifier is None:
                continue  # una notificación del servidor: no espera respuesta
            responses[int(identifier)] = message
            return message

    def request(identifier: int, method: str, params: dict[str, Any]) -> dict[str, Any]:
        deadline = time.monotonic() + timeout
        send({"jsonrpc": "2.0", "id": identifier, "method": method, "params": params})
        while identifier not in responses:
            if next_message(deadline) is None and identifier not in responses:
                # Leer stderr antes de matar el proceso bloquearía: se mata primero, y así el
                # mensaje puede llevar lo que el servidor escribió al fallar.
                raise ProbeError(
                    f"sin respuesta a {method} en {timeout:.0f}s; "
                    f"ruido en stdout: {noise[:3]!r}; "
                    f"stderr (final, que es donde va la excepción): "
                    f"{_kill_and_stderr(process)[-3000:]}"
                )
        message = responses[identifier]
        if "error" in message:
            raise ProbeError(f"{method} devolvió un error: {message['error']}")
        return message.get("result") or {}

    timings: dict[str, float] = {}
    metrics_holder: dict[str, float | int | None] = {}

    def mark(name: str, since: float) -> float:
        now = time.monotonic()
        timings[name] = round(now - since, 3)
        return now

    try:
        stage = time.monotonic()
        init = request(
            1,
            "initialize",
            {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": CLIENT_INFO,
            },
        )
        stage = mark("initialize", started)

        send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        tools = request(2, "tools/list", {}).get("tools") or []
        stage = mark("tools_list", stage)

        resources = request(3, "resources/list", {}).get("resources") or []
        stage = mark("resources_list", stage)

        prompts = request(4, "prompts/list", {}).get("prompts") or []
        stage = mark("prompts_list", stage)

        if idle_seconds > 0:
            import measure

            rss = measure.process_rss_kb(process.pid)
            metrics_holder["rss_kb"] = rss
            metrics_holder["idle_cpu_seconds"] = measure.idle_cpu_seconds(process.pid, idle_seconds)
            metrics_holder["idle_window_seconds"] = idle_seconds
            mark("idle", stage)
    finally:
        stage = time.monotonic()
        _shutdown(process)
        mark("shutdown", stage)

    result = Probe(
        protocol_version=str(init.get("protocolVersion") or ""),
        server_info=dict(init.get("serverInfo") or {}),
        tools=[tool["name"] for tool in tools],
        resources=[item.get("uri") or item.get("name", "") for item in resources],
        prompts=[item["name"] for item in prompts],
        stderr=_stderr(process),
        non_protocol_lines=noise,
        duration_seconds=round(time.monotonic() - started, 3),
        timings=timings,
        metrics=metrics_holder,
    )

    if not result.protocol_version:
        raise ProbeError("initialize no devolvió protocolVersion")
    if not result.server_info.get("name"):
        raise ProbeError("initialize no devolvió serverInfo.name")
    if expected_tools is not None and set(result.tools) != expected_tools:
        missing = sorted(expected_tools - set(result.tools))
        extra = sorted(set(result.tools) - expected_tools)
        raise ProbeError(
            "tools/list no coincide con el inventario del motor: "
            f"faltan {missing[:5]} ({len(missing)}), sobran {extra[:5]} ({len(extra)})"
        )
    if expected_resources is not None and len(result.resources) != expected_resources:
        raise ProbeError(
            f"resources/list dio {len(result.resources)}, se esperaban {expected_resources}"
        )
    if expected_prompts is not None and len(result.prompts) != expected_prompts:
        raise ProbeError(f"prompts/list dio {len(result.prompts)}, se esperaban {expected_prompts}")
    return result


def _shutdown(process: subprocess.Popen, *, grace: float = 8.0) -> None:
    """Cierra el servidor sin esperar a que se le ocurra terminar solo.

    Cerrar stdin es la señal limpia: el servidor lee EOF, cierra el bucle y sale. Si en el
    plazo de gracia no ha salido, se mata. Esperar indefinidamente aquí convertiría una prueba
    en un cuelgue, que es justo lo que se está intentando medir.
    """

    try:
        if process.stdin is not None:
            process.stdin.close()
    except OSError:
        pass
    try:
        process.wait(timeout=grace)
        return
    except subprocess.TimeoutExpired:
        pass
    with contextlib.suppress(OSError):
        process.kill()
    with contextlib.suppress(subprocess.TimeoutExpired):
        process.wait(timeout=5)


def _stderr(process: subprocess.Popen) -> str:
    try:
        if process.stderr is None:
            return ""
        return process.stderr.read().decode("utf-8", "replace")
    except (OSError, ValueError):
        return ""


def _kill_and_stderr(process: subprocess.Popen) -> str:
    """Termina el servidor y devuelve su stderr, sin quedarse esperando a que cierre solo."""

    with contextlib.suppress(OSError):
        process.kill()
    with contextlib.suppress(subprocess.TimeoutExpired):
        process.wait(timeout=10)
    return _stderr(process)


def shell_quote(command: list[str]) -> str:
    """El comando en una línea, para enseñarlo en un informe o copiarlo a mano."""

    return " ".join(shlex.quote(part) for part in command)
