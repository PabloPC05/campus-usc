"""The remote prototype, tested for what makes it dangerous: leaks and shared identity.

Every test here is synthetic: tokens are minted in memory, credentials are invented strings
and no request leaves the process. The point is not that a hosted MCP works — it is that
the boundary this project would need can be written, and that its failure modes are
asserted instead of assumed.
"""

from __future__ import annotations

import json
import threading
from collections.abc import Iterator

import pytest
from campus_usc_core.request_credentials import current_moodle_session
from starlette.responses import JSONResponse
from starlette.testclient import TestClient

from mcp_usc.remote_prototype import (
    METADATA_PATH,
    AccountRegistry,
    RateLimits,
    RemoteGateway,
    build_prototype_server,
)
from mcp_usc.server import READ_ONLY
from mcp_usc.server import mcp as local_mcp

RESOURCE = "https://prototipo.invalid"
_JSON_RPC_HEADERS = {
    "accept": "application/json, text/event-stream",
    "content-type": "application/json",
}


def _gateway(*, registry: AccountRegistry | None = None, limits: RateLimits | None = None):
    return RemoteGateway(
        registry or AccountRegistry(),
        limits or RateLimits(),
        public_resource=RESOURCE,
    )


def _fake_app(handle):
    """A minimal ASGI app: answers the protocol's lifespan and delegates the rest."""

    async def app(scope, receive, send) -> None:
        if scope["type"] == "lifespan":
            while True:
                message = await receive()
                if message["type"] == "lifespan.startup":
                    await send({"type": "lifespan.startup.complete"})
                elif message["type"] == "lifespan.shutdown":
                    await send({"type": "lifespan.shutdown.complete"})
                    return
        elif scope["type"] == "http":
            await handle(scope, receive, send)

    return app


def _rpc(client: TestClient, token: str, method: str, params: dict | None = None, **headers: str):
    return client.post(
        "/mcp",
        headers={**_JSON_RPC_HEADERS, "authorization": f"Bearer {token}", **headers},
        json={"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}},
    )


def _whoami(client: TestClient, token: str, **headers: str):
    response = _rpc(client, token, "tools/call", {"name": "whoami", "arguments": {}}, **headers)
    assert response.status_code == 200, response.text
    result = response.json()["result"]
    return json.loads(result["content"][0]["text"])


def _tool_names(client: TestClient, token: str) -> set[str]:
    response = _rpc(client, token, "tools/list")
    assert response.status_code == 200
    return {tool["name"] for tool in response.json()["result"]["tools"]}


def test_health_and_metadata_never_reveal_a_token_or_a_credential() -> None:
    registry = AccountRegistry()
    token = registry.create("ana", credential="synthetic-session-ana")
    account = registry.account_for_token(token)
    assert account is not None

    with TestClient(_gateway(registry=registry)) as client:
        health = client.get("/healthz")
        metadata = client.get(METADATA_PATH)

    for response in (health, metadata):
        body = response.text
        assert token not in body
        assert "synthetic-session-ana" not in body
        assert account.token_digest not in body


def test_metadata_is_the_minimum_rfc9728_document() -> None:
    with TestClient(_gateway()) as client:
        body = client.get(METADATA_PATH).json()

    assert body["resource"] == f"{RESOURCE}/mcp"
    assert body["bearer_methods_supported"] == ["header"]
    assert body["scopes_supported"]
    # No authorization server is advertised because the prototype runs none: an OAuth of
    # the connector would grant nothing in Moodle, so it is not pretended.
    assert "authorization_servers" not in body


@pytest.mark.parametrize("authorization", ["", "Bearer", "Bearer rms_inexistente", "Basic rms_x"])
def test_a_request_without_a_valid_token_is_refused_and_pointed_at_the_metadata(
    authorization: str,
) -> None:
    registry = AccountRegistry()
    registry.create("ana")
    with TestClient(_gateway(registry=registry)) as client:
        response = client.post(
            "/mcp", headers={**_JSON_RPC_HEADERS, "authorization": authorization}, json={}
        )

    assert response.status_code == 401
    assert METADATA_PATH in response.headers["www-authenticate"]
    assert "ana" not in response.text


def test_revocation_takes_effect_on_the_very_next_request() -> None:
    registry = AccountRegistry()
    token = registry.create("ana")
    gateway = _gateway(registry=registry)

    with TestClient(gateway) as client:
        assert _whoami(client, token)["account"] == "ana"
        assert registry.revoke("ana") is True
        refused = _rpc(client, token, "tools/list")

    assert refused.status_code == 401
    assert refused.json()["error"] == "invalid_token"


def test_the_request_quota_is_per_account_and_answers_429() -> None:
    registry = AccountRegistry()
    ana = registry.create("ana", requests_per_minute=1)
    luis = registry.create("luis", requests_per_minute=5)
    gateway = _gateway(registry=registry)

    with TestClient(gateway) as client:
        assert _rpc(client, ana, "tools/list").status_code == 200
        blocked = _rpc(client, ana, "tools/list")
        other = _rpc(client, luis, "tools/list")

    assert blocked.status_code == 429
    assert blocked.headers["retry-after"] == "60"
    assert other.status_code == 200, "la cuota de una cuenta no puede gastar la de otra"


def test_the_tool_call_quota_fails_with_a_structured_error() -> None:
    registry = AccountRegistry()
    token = registry.create("ana", calls_per_minute=1)
    with TestClient(_gateway(registry=registry)) as client:
        first = _whoami(client, token)
        second = _whoami(client, token)

    assert first["account"] == "ana"
    assert "error" not in first
    assert second == {"authenticated": True, "error": "call_quota_exhausted"}


def test_the_surface_is_read_only_plus_whoami() -> None:
    registry = AccountRegistry()
    token = registry.create("ana")
    with TestClient(_gateway(registry=registry)) as client:
        names = _tool_names(client, token)

    local_writes = {
        tool.name
        for tool in local_mcp._tool_manager.list_tools()  # noqa: SLF001
        if tool.annotations != READ_ONLY
    }
    assert "whoami" in names
    assert "list_pending_work" in names
    assert names.isdisjoint(local_writes)
    assert not any(name.startswith("preview_") for name in names)


@pytest.mark.parametrize(
    "header", ["x-usc-moodle-session", "x-usc-moodle-token", "X-USC-Moodle-Session"]
)
def test_a_pasted_campus_credential_is_refused_instead_of_silently_ignored(header: str) -> None:
    """On somebody else's server, «paste your session» is the door this project closes.

    The engine's own advice for a missing login is to paste the cookie; that is right on the
    student's computer and wrong here, and a tired user will pick whatever seems to work. So
    the request is refused with a stable reason and the value is never echoed.
    """

    registry = AccountRegistry()
    token = registry.create("ana", credential="synthetic-session-ana")
    with TestClient(_gateway(registry=registry)) as client:
        response = _rpc(client, token, "tools/list", **{header: "cookie-pegada-por-error"})

    assert response.status_code == 400
    assert response.json()["error"] == "credential_header_not_accepted"
    assert "cookie-pegada-por-error" not in response.text
    assert "tu propio equipo" in response.json()["message"]


def test_without_that_header_the_bound_account_is_still_the_tokens() -> None:
    registry = AccountRegistry()
    ana = registry.create("ana", credential="synthetic-session-ana")
    luis = registry.create("luis", credential="synthetic-session-luis")

    with TestClient(_gateway(registry=registry)) as client:
        first = _whoami(client, ana)
        second = _whoami(client, luis)

    assert first["account"] == "ana"
    assert second["account"] == "luis"
    assert first["credential_fingerprint"] != second["credential_fingerprint"]


def test_two_accounts_interleaved_keep_their_own_credential() -> None:
    """The isolation that matters is the concurrent one: two requests in flight at once."""

    registry = AccountRegistry()
    ana = registry.create("ana", credential="synthetic-session-ana")
    luis = registry.create("luis", credential="synthetic-session-luis")
    seen: dict[str, str | None] = {}
    barrier = threading.Barrier(2)
    errors: list[BaseException] = []

    async def inner(scope, receive, send) -> None:
        if scope["type"] == "lifespan":
            return
        account = current_moodle_session()
        barrier.wait(timeout=5)  # both requests are inside the app at the same time
        seen[account or ""] = current_moodle_session()
        await JSONResponse({"bound": account})(scope, receive, send)

    gateway = RemoteGateway(
        registry, RateLimits(), public_resource=RESOURCE, mcp_app=_fake_app(inner)
    )

    def post(token: str) -> None:
        try:
            with TestClient(gateway) as client:
                client.post(
                    "/mcp", headers={**_JSON_RPC_HEADERS, "authorization": f"Bearer {token}"}
                )
        except BaseException as exc:  # surfaced below, not swallowed
            errors.append(exc)

    threads = [threading.Thread(target=post, args=(token,)) for token in (ana, luis)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(timeout=10)

    assert not errors
    assert set(seen) == {"synthetic-session-ana", "synthetic-session-luis"}
    assert seen["synthetic-session-ana"] == "synthetic-session-ana"
    assert seen["synthetic-session-luis"] == "synthetic-session-luis"


def test_an_unknown_path_is_not_found_and_says_nothing_else() -> None:
    with TestClient(_gateway()) as client:
        response = client.get("/admin")

    assert response.status_code == 404
    assert response.json() == {"error": "not_found"}


def test_the_gateway_refuses_a_resource_that_is_not_https() -> None:
    with pytest.raises(ValueError):
        RemoteGateway(AccountRegistry(), RateLimits(), public_resource="http://prototipo.invalid")


def test_the_registry_stores_digests_and_hands_each_token_out_once() -> None:
    registry = AccountRegistry()
    token = registry.create("ana")
    account = registry.account_for_token(token)
    assert account is not None

    assert token.startswith("rms_")
    assert account.token_digest != token
    assert len(account.token_digest) == 64
    assert token not in repr(account)
    assert token not in str(registry.ids())

    with pytest.raises(ValueError):
        registry.create("ana")


def test_the_credential_is_unbound_again_when_the_request_ends() -> None:
    registry = AccountRegistry()
    token = registry.create("ana")

    async def inner(scope, receive, send) -> None:
        assert current_moodle_session() is not None
        await JSONResponse({"ok": True})(scope, receive, send)

    gateway = RemoteGateway(
        registry, RateLimits(), public_resource=RESOURCE, mcp_app=_fake_app(inner)
    )
    with TestClient(gateway) as client:
        assert (
            client.post(
                "/mcp", headers={**_JSON_RPC_HEADERS, "authorization": f"Bearer {token}"}
            ).status_code
            == 200
        )

    assert current_moodle_session() is None, "una credencial no puede sobrevivir a su petición"


@pytest.fixture(autouse=True)
def _no_bound_credential_leaks_between_tests() -> Iterator[None]:
    yield
    assert current_moodle_session() is None


def test_the_prototype_server_is_not_the_local_one() -> None:
    registry = AccountRegistry()
    limits = RateLimits()
    prototype = build_prototype_server(registry, limits)

    prototype_names = {tool.name for tool in prototype._tool_manager.list_tools()}  # noqa: SLF001
    local_names = {tool.name for tool in local_mcp._tool_manager.list_tools()}  # noqa: SLF001

    assert "whoami" in prototype_names
    assert "whoami" not in local_names


# The names a Campus credential could arrive under as a *tool argument* instead of a header.
# ``resource_token`` and ``confirmation_token`` are deliberately absent: they are references
# the server issues itself, not secrets the caller brings.
_CREDENTIAL_ARGUMENT_NAMES = frozenset(
    {
        "session",
        "moodle_session",
        "cookie",
        "cookies",
        "sesskey",
        "password",
        "moodle_token",
        "ws_token",
    }
)


def test_no_tool_in_the_prototype_surface_accepts_a_campus_credential_as_argument() -> None:
    """The design property, stated where it can be checked.

    Rejecting the header closes the route the engine itself suggests when there is no browser.
    This is the other half: no tool of the remote surface declares a parameter that would let a
    caller pass a session, a cookie or a password either. It is deliberately not a filter that
    guesses whether some value «looks like» a cookie — a service is safe here because there is
    no path that reads a credential from a request, not because it recognises one.
    """

    server = build_prototype_server(AccountRegistry(), RateLimits())
    offenders = [
        (tool.name, name)
        for tool in server._tool_manager.list_tools()  # noqa: SLF001
        for name in set((tool.parameters or {}).get("properties") or {})
        if name in _CREDENTIAL_ARGUMENT_NAMES
    ]

    assert offenders == []


def test_a_request_never_writes_the_token_or_the_credential_to_a_log(caplog) -> None:
    """Invariant I7 of ``ACCESO-DELEGADO.md`` §7.4, on our side of the boundary.

    The provider contract asks that neither academic content nor secrets reach a log. This
    gateway never logs a credential, and the test says so out loud instead of trusting it:
    a request goes through with a token and a synthetic session, and neither may appear in
    what the logger captured.
    """

    import logging

    registry = AccountRegistry()
    token = registry.create("ana", credential="synthetic-session-ana")
    caplog.set_level(logging.DEBUG)

    with TestClient(_gateway(registry=registry)) as client:
        _whoami(client, token)

    captured = caplog.text
    assert token not in captured
    assert "synthetic-session-ana" not in captured
    assert "rms_" not in captured
