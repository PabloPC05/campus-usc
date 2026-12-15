"""The security harness: the real HTTP server, two invented students, no network.

The harness reuses the engine and the MCP server exactly as they ship (no copy of the
scraping logic lives here) and only replaces the transport underneath: every HTTP call
the engine makes goes to :mod:`moodle_sintetico`. What the tests exercise is therefore
the production code path of ``mcp-usc serve --transport http``: bearer validation, the
per-request ``x-usc-moodle-*`` credential headers, the tool surface and the JSON-RPC
envelope.

The fixtures that define the world (``moodle``, ``ada``, ``bruno``, ``servidor``)
live in ``conftest.py``; this module only holds what the tests call.

``llamar`` is the only way a test talks to a tool: it always names the account whose
credential travels in the request, so a test that forgets the account is a test that
cannot pass by accident.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from typing import Any

from moodle_sintetico import Cuenta, MoodleSintetico
from starlette.testclient import TestClient

TOKEN_MCP = "mcp-" + "s" * 40
_JSON_RPC_HEADERS = {
    "accept": "application/json, text/event-stream",
    "content-type": "application/json",
}
_HTTP_ENV = (
    "MCP_AUTH_TOKEN",
    "MCP_AUTH_TOKEN_FILE",
    "MCP_AUTH_TOKEN_SHA256",
    "MCP_USC_ALLOW_WRITES",
    "MCP_USC_SERVERLESS",
    "VERCEL",
    "MCP_USC_STATE_SECRET",
)


# -- talking to a tool as a student ------------------------------------------------


@dataclass(frozen=True)
class Respuesta:
    """What one JSON-RPC call returned, kept raw so a test can inspect any of it."""

    status: int
    body: dict[str, Any]

    @property
    def _resultado(self) -> dict[str, Any]:
        result = self.body.get("result")
        return result if isinstance(result, dict) else {}

    @property
    def is_error(self) -> bool:
        return bool(self._resultado.get("isError")) or "error" in self.body

    @property
    def payload(self) -> Any:
        """The tool's JSON result, or the raw text/error when it did not return one."""

        result = self._resultado
        estructurado = result.get("structuredContent")
        if isinstance(estructurado, dict) and "result" in estructurado:
            return estructurado["result"]
        bloques = result.get("content")
        if isinstance(bloques, list):
            textos = [
                str(block.get("text") or "")
                for block in bloques
                if isinstance(block, dict) and block.get("type") == "text"
            ]
            if len(textos) == 1:
                try:
                    return json.loads(textos[0])
                except json.JSONDecodeError:
                    return textos[0]
            if textos:
                return "\n".join(textos)
        return self.body.get("error", self.body)

    @property
    def texto(self) -> str:
        """Every string in the answer, flattened: for 'the secret must not appear' checks."""

        return json.dumps(self.body, ensure_ascii=False, sort_keys=True)


def rpc(
    cliente: TestClient,
    metodo: str,
    parametros: dict[str, Any] | None = None,
    *,
    autorizacion: str | None = f"Bearer {TOKEN_MCP}",
    cabeceras: dict[str, str] | None = None,
) -> Respuesta:
    headers = {**_JSON_RPC_HEADERS, **(cabeceras or {})}
    if autorizacion is not None:
        headers["authorization"] = autorizacion
    response = cliente.post(
        "/mcp",
        headers=headers,
        json={"jsonrpc": "2.0", "id": 1, "method": metodo, "params": parametros or {}},
    )
    try:
        body = response.json()
    except ValueError:
        body = {"raw": response.text}
    return Respuesta(response.status_code, body)


def credenciales(cuenta: Cuenta | None, *, sesion: str | None = None) -> dict[str, str]:
    """The per-request credential headers a remote client would send."""

    headers: dict[str, str] = {}
    if cuenta is not None:
        headers["x-usc-moodle-token"] = cuenta.token
    if sesion is not None:
        headers["x-usc-moodle-session"] = sesion
    return headers


def llamar(
    cliente: TestClient,
    herramienta: str,
    argumentos: dict[str, Any] | None = None,
    *,
    cuenta: Cuenta | None,
    sesion: str | None = None,
    autorizacion: str | None = f"Bearer {TOKEN_MCP}",
) -> Respuesta:
    """Call one tool as ``cuenta``; ``cuenta=None`` means 'send no USC credential at all'."""

    return rpc(
        cliente,
        "tools/call",
        {"name": herramienta, "arguments": argumentos or {}},
        autorizacion=autorizacion,
        cabeceras=credenciales(cuenta, sesion=sesion),
    )


def herramientas(cliente: TestClient) -> set[str]:
    respuesta = rpc(cliente, "tools/list")
    assert respuesta.status == 200, respuesta.body
    return {tool["name"] for tool in respuesta.body["result"]["tools"]}


def anotaciones(cliente: TestClient) -> dict[str, dict[str, Any]]:
    """Tool name -> annotations, straight from what the server advertises."""

    respuesta = rpc(cliente, "tools/list")
    assert respuesta.status == 200, respuesta.body
    return {
        tool["name"]: dict(tool.get("annotations") or {})
        for tool in respuesta.body["result"]["tools"]
    }


def contenido(cliente: TestClient, herramienta: str, *, cuenta: Cuenta, **argumentos: Any) -> Any:
    """Call a read tool that must succeed, returning its payload."""

    respuesta = llamar(cliente, herramienta, argumentos, cuenta=cuenta)
    assert not respuesta.is_error, respuesta.texto
    return respuesta.payload


def invocaciones(moodle: MoodleSintetico, cuenta: Cuenta, funcion: str) -> int:
    return len(moodle.funciones_de(cuenta, funcion))


# -- data-protection helpers -------------------------------------------------------


def textos(valor: Any) -> list[str]:
    """Every string inside a nested payload, for 'this must never appear' assertions."""

    if isinstance(valor, str):
        return [valor]
    if isinstance(valor, dict):
        return [texto for hijo in valor.values() for texto in textos(hijo)]
    if isinstance(valor, list):
        return [texto for hijo in valor for texto in textos(hijo)]
    return []


def todo_el_texto(valor: Any) -> str:
    return "\n".join(textos(valor))
