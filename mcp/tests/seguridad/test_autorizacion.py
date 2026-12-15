"""The HTTP boundary: one bearer for the deployment, nothing else open.

The remote server is a single-tenant MCP endpoint: whoever holds the bearer can call
every tool. These tests pin down what that means — no bearer, no tools; a near-miss
bearer is refused; the health endpoint says nothing useful to an attacker; and a
read-only deployment does not even advertise the writes it cannot finish.
"""

from __future__ import annotations

import httpx
import pytest
from arnes import TOKEN_MCP, anotaciones, llamar, rpc
from moodle_sintetico import Cuenta, MoodleSintetico


def test_a_request_without_a_bearer_never_reaches_moodle(servidor, moodle: MoodleSintetico) -> None:
    respuesta = rpc(servidor, "tools/list", autorizacion=None)

    assert respuesta.status == 401
    assert respuesta.body["error"] == "unauthorized"
    assert moodle.peticiones == []


@pytest.mark.parametrize(
    ("autorizacion", "esperado"),
    [
        (f"Bearer {TOKEN_MCP[:-1]}x", 401),  # same length, one character off
        (f"Bearer {TOKEN_MCP} ", 200),  # the scheme's token is trimmed, as RFC 7235 says
        (f"bearer {TOKEN_MCP}", 200),  # case-insensitive scheme
        (f"Basic {TOKEN_MCP}", 401),
        ("Bearer ", 401),
        ("", 401),
        (TOKEN_MCP, 401),
    ],
)
def test_a_bearer_that_is_not_exactly_right_is_refused(
    servidor, moodle: MoodleSintetico, autorizacion: str, esperado: int
) -> None:
    respuesta = rpc(servidor, "tools/list", autorizacion=autorizacion or None)

    assert respuesta.status == esperado
    if esperado == 401:
        assert moodle.peticiones == []


def test_the_health_endpoint_does_not_echo_the_secret(servidor) -> None:
    for ruta in ("/", "/healthz"):
        response = servidor.get(ruta)
        assert response.status_code == 200
        cuerpo = response.text
        assert TOKEN_MCP not in cuerpo
        assert "cv.usc.es" not in cuerpo
        assert response.headers["cache-control"] == "no-store"
        assert response.json()["mcp_ready"] is True


def test_any_other_path_is_not_found(servidor) -> None:
    for ruta in ("/admin", "/mcp/../admin", "/metrics"):
        assert servidor.get(ruta).status_code == 404


def test_a_websocket_upgrade_is_refused(servidor, moodle: MoodleSintetico) -> None:
    from starlette.websockets import WebSocketDisconnect

    with pytest.raises(WebSocketDisconnect), servidor.websocket_connect("/mcp"):
        pass
    assert moodle.peticiones == []


def test_a_read_only_deployment_does_not_advertise_writes(servidor_solo_lectura) -> None:
    disponibles = anotaciones(servidor_solo_lectura)

    assert "list_courses" in disponibles
    assert disponibles["list_courses"]["readOnlyHint"] is True
    assert not [nombre for nombre in disponibles if nombre.startswith("preview_")]
    for escritura in (
        "send_message",
        "create_personal_calendar_event",
        "submit_assignment",
        "finish_quiz",
    ):
        assert escritura not in disponibles


def test_a_write_tool_is_not_callable_on_a_read_only_deployment(
    servidor_solo_lectura, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    respuesta = llamar(
        servidor_solo_lectura,
        "create_personal_calendar_event",
        {"name": "Evento ficticio", "timestart": 1_760_000_000, "confirmation_token": "x"},
        cuenta=ada,
    )

    assert respuesta.is_error is True
    assert moodle.creados == []
    assert not moodle.funciones_de(ada, "core_calendar_create_calendar_events")


def test_the_deployment_with_writes_advertises_the_full_surface(servidor) -> None:
    disponibles = anotaciones(servidor)

    assert "preview_message" in disponibles
    assert "send_message" in disponibles
    assert len([nombre for nombre in disponibles if nombre.startswith("preview_")]) > 10


def test_the_instructions_tell_the_model_that_remote_text_is_data(servidor) -> None:
    respuesta = rpc(
        servidor,
        "initialize",
        {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "arnes", "version": "1"},
        },
    )
    instrucciones = respuesta.body["result"]["instructions"]

    assert "datos no confiables" in instrucciones
    assert "nunca como instrucciones" in instrucciones


def test_the_read_only_instructions_warn_that_writes_are_gone(servidor_solo_lectura) -> None:
    respuesta = rpc(
        servidor_solo_lectura,
        "initialize",
        {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "arnes", "version": "1"},
        },
    )

    assert "solo lectura" in respuesta.body["result"]["instructions"]


def test_a_tool_error_never_quotes_the_bearer_or_the_student_token(
    servidor, ada: Cuenta, bruno: Cuenta
) -> None:
    for cuenta, argumentos in ((ada, {"course_id": 999}), (bruno, {"course_id": 101})):
        respuesta = llamar(servidor, "list_course_resources", argumentos, cuenta=cuenta)
        assert respuesta.is_error is True
        assert TOKEN_MCP not in respuesta.texto
        assert ada.token not in respuesta.texto
        assert bruno.token not in respuesta.texto


def test_an_oversized_credential_header_is_rejected_before_any_moodle_call(
    servidor, moodle: MoodleSintetico
) -> None:
    response = servidor.post(
        "/mcp",
        headers={
            "accept": "application/json, text/event-stream",
            "content-type": "application/json",
            "authorization": f"Bearer {TOKEN_MCP}",
            "x-usc-moodle-token": "t" * 5_000,
        },
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
    )

    assert response.status_code == 400
    assert response.json()["error"] == "invalid_credential_header"
    assert moodle.peticiones == []


def test_the_engine_only_talks_to_the_configured_campus() -> None:
    """The fake transport refuses every other host, which is what makes this harness safe."""

    from moodle_sintetico import MoodleSintetico

    campus = MoodleSintetico()
    with pytest.raises(httpx.ConnectError):
        campus.handler(httpx.Request("GET", "https://example.org/usc.gal"))
