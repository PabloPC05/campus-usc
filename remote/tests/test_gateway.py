"""The MCP surface: catalogue, scopes, unknown tools, and the two credential doors.

Every call here goes through the official SDK client, so what is asserted is the protocol a
connector will actually speak: ``initialize``, ``tools/list`` and ``tools/call``.

The tests a security review would ask for are the last ones: a request that brings a Campus
credential header is refused before any parser runs, an argument that smells like a credential
is refused before a provider sees it, and the bearer and the browser session never stand in for
each other.
"""

from __future__ import annotations

import httpx
import pytest
import pytest_asyncio

from campus_usc_remote.app import create_app
from campus_usc_remote.config import READ_SCOPE, WRITE_SCOPE, RemoteConfig

from .conftest import (
    ALFA,
    ISSUER,
    RESOURCE,
    bearer,
    call_tool,
    execute,
    list_tools,
    mcp_session,
    preview,
    register,
    tokens_for,
    write_token,
)

WRITE_TOKEN_SCOPE = f"{READ_SCOPE} {WRITE_SCOPE}"


@pytest.fixture
def writable_config() -> RemoteConfig:
    return RemoteConfig(
        issuer_url=ISSUER,
        resource_url=RESOURCE,
        scopes=(READ_SCOPE, WRITE_SCOPE),
        allow_simulated_identities=True,
        writes_enabled=True,
        ticket_secret="x" * 40,
        human_passwords={"simulado/prc_alfa": "frase-de-paso-sintetica-de-prueba"},
    ).validated()


@pytest_asyncio.fixture
async def writable_client(clock, store, state, writable_config) -> httpx.AsyncClient:
    app = create_app(
        config=writable_config,
        store=store,
        state=state,
        clock=clock,
        register_log_filter=False,
        check_environment=False,
    )
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(
        transport=transport, base_url=ISSUER, follow_redirects=False
    ) as http:
        http.app = app  # type: ignore[attr-defined]
        yield http


async def test_the_catalogue_is_the_declared_one(client) -> None:
    tokens = await tokens_for(client)
    names = await list_tools(client, tokens["access_token"])
    # A read-only token does not even see the write tools: the catalogue is filtered by scope.
    assert names == ["whoami", "cursos", "contenido", "novedades"]


async def test_a_write_scope_adds_the_write_tools_and_no_approval_tool(writable_client) -> None:
    tokens = await tokens_for(writable_client, scope=WRITE_TOKEN_SCOPE)
    names = await list_tools(writable_client, tokens["access_token"])
    assert "preview_escritura" in names
    assert "escribir" in names
    assert "cancelar_escritura" in names
    # Approving is not a tool: it exists only on the human surface, behind a cookie.
    assert not [name for name in names if "aprobar" in name or "approve" in name]


async def test_unknown_tool_is_not_found(client) -> None:
    tokens = await tokens_for(client)
    reply = await call_tool(client, tokens["access_token"], "borrar_expediente")
    assert reply.status_code == 404


async def test_without_a_token_the_surface_answers_401_with_metadata(client) -> None:
    response = await client.post(
        "/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
        headers={"accept": "application/json, text/event-stream"},
    )
    assert response.status_code == 401
    assert "resource_metadata" in response.headers["www-authenticate"]


async def test_a_read_only_token_cannot_reach_a_write_tool(writable_client) -> None:
    tokens = await tokens_for(writable_client, scope=READ_SCOPE)
    reply = await call_tool(
        writable_client,
        tokens["access_token"],
        "escribir",
        {
            "action": "foro.responder",
            "payload": {},
            "confirmation_token": "x",
            "idempotency_key": "k" * 8,
        },
    )
    assert reply.status_code == 403
    assert (reply.body or {})["code"] == "insufficient_scope"


async def test_the_protocol_version_is_negotiated(client) -> None:
    tokens = await tokens_for(client)
    async with mcp_session(client.app, tokens["access_token"]) as session:
        result = await session.call_tool("whoami", {})
    assert result.structuredContent["principal"] == "prc_alfa"
    assert result.structuredContent["provider"] == "simulado"


@pytest.mark.parametrize("path", ["/token", "/authorize", "/healthz", "/consent"])
async def test_a_campus_credential_header_is_refused_everywhere(client, path) -> None:
    response = await client.post(
        path, headers={"x-usc-moodle-session": "MoodleSession=valor_inventado"}
    )
    assert response.status_code == 400
    body = response.json()
    assert body["error"] == "credential_header_not_accepted"
    assert "valor_inventado" not in response.text


async def test_a_campus_credential_header_never_reaches_the_mcp_surface(client) -> None:
    tokens = await tokens_for(client)
    response = await client.post(
        "/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        headers={
            **bearer(tokens["access_token"]),
            "accept": "application/json, text/event-stream",
            "x-usc-moodle-token": "token_inventado",
        },
    )
    assert response.status_code == 400
    assert response.json()["error"] == "credential_header_not_accepted"
    assert "token_inventado" not in response.text


async def test_the_credential_header_is_matched_case_insensitively(client) -> None:
    response = await client.get("/healthz", headers={"X-USC-Moodle-Token": "token_inventado"})
    assert response.status_code == 400
    assert "token_inventado" not in response.text


async def test_health_check_carries_no_data(client) -> None:
    response = await client.get("/healthz")
    assert response.status_code == 200
    assert response.json()["status"] == "ok"
    assert response.json()["writes"] == "off"
    assert response.headers["cache-control"] == "no-store"


async def test_health_check_says_nothing_about_principals_or_tokens(client) -> None:
    tokens = await tokens_for(client)
    body = (await client.get("/healthz")).text
    assert tokens["access_token"] not in body
    assert tokens["client"]["client_id"] not in body
    assert "prc_alfa" not in body


async def test_a_write_cannot_carry_a_credential_as_an_argument(writable_client) -> None:
    tokens = await tokens_for(writable_client, scope=WRITE_TOKEN_SCOPE)
    smuggled = await call_tool(
        writable_client,
        tokens["access_token"],
        "preview_escritura",
        {"action": "foro.responder", "payload": {"cookie": "MoodleSession=abc"}},
    )
    assert smuggled.status_code == 400
    assert (smuggled.body or {})["code"] == "credential_not_accepted"

    in_the_value = await call_tool(
        writable_client,
        tokens["access_token"],
        "preview_escritura",
        {"action": "foro.responder", "payload": {"text": "usa MoodleSession=abc"}},
    )
    assert in_the_value.status_code == 400
    assert (in_the_value.body or {})["code"] == "credential_not_accepted"


async def test_a_browser_session_cannot_call_tools(client) -> None:
    response = await client.post(
        "/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        headers={
            "accept": "application/json, text/event-stream",
            "cookie": "campus_sesion_humana=inventada",
        },
    )
    # The cookie is not a bearer token, and the surface says so instead of resolving a principal.
    assert response.status_code == 401
    assert "invalid_token" in response.text


async def test_a_bearer_token_is_not_a_human_session(writable_client, state) -> None:
    token = await write_token(writable_client, ALFA)
    body = await preview(
        writable_client, token, "foro.responder", {"course_id": 9101, "forum_id": 5001, "text": "x"}
    )

    # 1. The listing redirects to the form: without a cookie there is no session.
    listing = await writable_client.get("/humano/aprobar", headers=bearer(token))
    assert listing.status_code == 400  # the human routes refuse a bearer outright
    assert listing.json()["error"] == "bearer_not_accepted_here"

    # 2. The token cannot open a session, with or without a passphrase it could invent.
    for passphrase in ("", "lo-que-sea"):
        response = await writable_client.post(
            "/humano/entrar",
            data={"principal": "simulado/prc_alfa", "passphrase": passphrase},
            headers=bearer(token),
        )
        assert response.status_code == 400
        assert response.json()["error"] == "bearer_not_accepted_here"

    # 3. Nothing was approved, and the write is still refused for lack of consent.
    with state.transaction() as transaction:
        assert transaction.count("writes.approvals") == 0
    reply = await execute(
        writable_client,
        token,
        action="foro.responder",
        payload={"course_id": 9101, "forum_id": 5001, "text": "x"},
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-gateway-0001",
    )
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "approval_required"


async def test_missing_arguments_for_content_are_a_bad_request(client) -> None:
    tokens = await tokens_for(client)
    reply = await call_tool(client, tokens["access_token"], "contenido")
    assert reply.status_code == 400


async def test_an_infinite_number_is_a_bad_request_not_a_crash(client) -> None:
    tokens = await tokens_for(client)
    reply = await call_tool(client, tokens["access_token"], "novedades", {"limit": float("inf")})
    assert reply.status_code == 400


async def test_a_huge_revocation_body_is_refused_not_buffered(client) -> None:
    registered = await register(client)
    response = await client.post(
        "/revoke",
        content=b"token=ars_x&client_id="
        + registered["client_id"].encode()
        + b"&pad="
        + b"x" * 70_000,
        headers={"content-type": "application/x-www-form-urlencoded"},
    )
    assert response.status_code == 413
