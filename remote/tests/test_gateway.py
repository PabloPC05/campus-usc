"""The HTTP surface: unknown tools, closed writes, and the Campus-credential door.

Two of these tests are the ones a security review would ask for. The first: a request that
brings ``x-usc-moodle-session`` is refused before any parser runs, with a stable reason and
without echoing the value — the engine's own message suggests pasting the session, and in a
multiuser service that suggestion is the attack. The second: the write path is refused *and*
the refusal is a policy decision, not an accident, so it is tested with a provider that records
what it was asked to do (and proves it was never asked).
"""

from __future__ import annotations

import httpx
import pytest
import pytest_asyncio

from campus_usc_remote.app import create_app
from campus_usc_remote.config import READ_SCOPE, WRITE_SCOPE, RemoteConfig
from campus_usc_remote.contract import Principal, WriteIntent

from .conftest import ISSUER, RESOURCE, bearer, call_tool, register, tokens_for


class RecordingWrites:
    """Stands in for the writes piece: records intents and refuses nothing."""

    name = "grabadora"

    def __init__(self) -> None:
        self.calls: list[tuple[str, str, str]] = []

    def apply(self, principal: Principal, intent: WriteIntent, *, confirmation_id: str) -> dict:
        self.calls.append((principal.principal_id, intent.action, confirmation_id))
        return {"applied": True, "action": intent.action}


@pytest.fixture
def writable_config() -> RemoteConfig:
    return RemoteConfig(
        issuer_url=ISSUER,
        resource_url=RESOURCE,
        scopes=(READ_SCOPE, WRITE_SCOPE),
        allow_simulated_identities=True,
    ).validated()


@pytest_asyncio.fixture
async def writable_client(clock, store, writable_config) -> httpx.AsyncClient:
    app = create_app(config=writable_config, store=store, clock=clock)
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(
        transport=transport, base_url=ISSUER, follow_redirects=False
    ) as http:
        yield http


async def test_unknown_tool_is_not_found(client) -> None:
    tokens = await tokens_for(client)
    response = await call_tool(client, tokens["access_token"], "borrar_expediente")
    assert response.status_code == 404


async def test_without_a_token_the_gateway_answers_401_with_metadata(client) -> None:
    response = await client.post("/v1/tools/cursos", json={})
    assert response.status_code == 401
    assert "resource_metadata" in response.headers["www-authenticate"]


async def test_a_read_only_token_cannot_reach_the_write_tool(writable_client) -> None:
    tokens = await tokens_for(writable_client, scope=READ_SCOPE)
    response = await call_tool(
        writable_client, tokens["access_token"], "entregar", {"course_id": 9102}
    )
    assert response.status_code == 403
    assert response.json()["error"] == "insufficient_scope"
    assert "insufficient_scope" in response.headers["www-authenticate"]


async def test_writes_are_refused_even_with_the_scope_and_a_confirmation(writable_client) -> None:
    tokens = await tokens_for(writable_client, scope=f"{READ_SCOPE} {WRITE_SCOPE}")
    without = await call_tool(
        writable_client, tokens["access_token"], "entregar", {"course_id": 9102}
    )
    assert without.status_code == 403
    assert without.json()["error"] == "writes_not_available"

    with_confirmation = await call_tool(
        writable_client,
        tokens["access_token"],
        "entregar",
        {"course_id": 9102, "confirmation_id": "conf_1"},
    )
    assert with_confirmation.status_code == 403
    assert with_confirmation.json()["error"] == "writes_not_available"


async def test_the_policy_decides_whether_the_write_provider_is_called(
    clock, store, writable_config
) -> None:
    recorder = RecordingWrites()
    app = create_app(config=writable_config, store=store, clock=clock, writes=recorder)
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(transport=transport, base_url=ISSUER) as http:
        tokens = await tokens_for(http, scope=f"{READ_SCOPE} {WRITE_SCOPE}")
        await call_tool(http, tokens["access_token"], "entregar", {"course_id": 9102})
        assert recorder.calls == []

        accepted = await call_tool(
            http,
            tokens["access_token"],
            "entregar",
            {"course_id": 9102, "confirmation_id": "conf_2"},
        )
        assert accepted.status_code == 200, accepted.text
        assert recorder.calls == [("prc_alfa", "entregar", "conf_2")]


@pytest.mark.parametrize("path", ["/v1/tools/cursos", "/token", "/authorize", "/healthz"])
async def test_a_campus_credential_header_is_refused_everywhere(client, path) -> None:
    response = await client.post(
        path, headers={"x-usc-moodle-session": "MoodleSession=valor_inventado"}
    )
    assert response.status_code == 400
    body = response.json()
    assert body["error"] == "credential_header_not_accepted"
    assert "valor_inventado" not in response.text


async def test_the_credential_header_is_matched_case_insensitively(client) -> None:
    response = await client.get("/healthz", headers={"X-USC-Moodle-Token": "token_inventado"})
    assert response.status_code == 400
    assert "token_inventado" not in response.text


async def test_health_check_carries_no_data(client) -> None:
    response = await client.get("/healthz")
    assert response.status_code == 200
    assert response.json() == {"status": "ok", "surface": "solo-lectura"}
    assert response.headers["cache-control"] == "no-store"


async def test_invalid_json_is_a_bad_request_not_a_traceback(client) -> None:
    tokens = await tokens_for(client)
    response = await client.post(
        "/v1/tools/cursos",
        content=b"{no es json",
        headers={**bearer(tokens["access_token"]), "content-type": "application/json"},
    )
    assert response.status_code == 400
    assert response.json()["error"] == "json_invalido"


async def test_an_oversized_body_is_refused(client) -> None:
    tokens = await tokens_for(client)
    response = await client.post(
        "/v1/tools/cursos",
        content=b'{"arguments": {"a": "' + b"x" * 5_000 + b'"}}',
        headers={**bearer(tokens["access_token"]), "content-type": "application/json"},
    )
    assert response.status_code == 413


async def test_arguments_that_are_not_an_object_are_refused(client) -> None:
    tokens = await tokens_for(client)
    response = await client.post(
        "/v1/tools/cursos",
        json={"arguments": "todo"},
        headers=bearer(tokens["access_token"]),
    )
    assert response.status_code == 400
    assert response.json()["error"] == "argumentos_invalidos"


async def test_missing_arguments_for_content_are_a_bad_request(client) -> None:
    tokens = await tokens_for(client)
    response = await call_tool(client, tokens["access_token"], "contenido")
    assert response.status_code == 400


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


async def test_a_write_cannot_carry_a_campus_credential_as_an_argument(
    clock, store, writable_config
) -> None:
    recorder = RecordingWrites()
    app = create_app(config=writable_config, store=store, clock=clock, writes=recorder)
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(transport=transport, base_url=ISSUER) as http:
        tokens = await tokens_for(http, scope=f"{READ_SCOPE} {WRITE_SCOPE}")
        smuggled = await call_tool(
            http,
            tokens["access_token"],
            "entregar",
            {"course_id": 9102, "confirmation_id": "c", "cookie": "MoodleSession=abc"},
        )
        assert smuggled.status_code == 400
        assert smuggled.json()["error"] == "argumentos_invalidos"

        in_the_text = await call_tool(
            http,
            tokens["access_token"],
            "entregar",
            {"course_id": 9102, "confirmation_id": "c", "text": "usa MoodleSession=abc"},
        )
        assert in_the_text.status_code == 400
        assert recorder.calls == []


async def test_an_infinite_number_is_a_bad_request_not_a_crash(client) -> None:
    tokens = await tokens_for(client)
    response = await client.post(
        "/v1/tools/novedades",
        content=b'{"arguments": {"limit": 1e400}}',
        headers={**bearer(tokens["access_token"]), "content-type": "application/json"},
    )
    assert response.status_code == 400
    assert response.json()["error"] == "argumentos_invalidos"
