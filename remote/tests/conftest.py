"""Shared fixtures: a real app, a fake clock, the OAuth helpers and the MCP client helpers.

Every MCP call in these tests goes through the official SDK client over an in-process ASGI
transport: no socket, no server, but the real protocol — ``initialize``, ``tools/list`` and
``tools/call`` — instead of a hand-written JSON call that could pass against code the
specification would reject.

No test here talks to the network, and none needs a Campus account: the whole point of the
prototype is that the flow can be exercised end to end without one.
"""

from __future__ import annotations

import base64
import hashlib
import json
import secrets
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from dataclasses import dataclass, field
from typing import Any
from urllib.parse import parse_qs, urlsplit

import httpx
import pytest
import pytest_asyncio
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client

from campus_usc_remote.app import create_app
from campus_usc_remote.config import READ_SCOPE, RemoteConfig
from campus_usc_remote.state import InMemoryStateStore
from campus_usc_remote.store import AuthStore
from campus_usc_remote.writes import WriteService  # noqa: F401 - re-exported for tests

ISSUER = "http://127.0.0.1:9080"
RESOURCE = f"{ISSUER}/mcp"
REDIRECT = f"{ISSUER}/callback"
WRITE_SCOPE_LOCAL = "campus.escritura"
ALFA = "prc_alfa"
BETA = "prc_beta"

FORBIDDEN_PARAMETERS = frozenset(
    {
        "cookie",
        "cookies",
        "moodle_session",
        "password",
        "sesskey",
        "session",
        "session_id",
        "token",
        "wstoken",
    }
)


class FakeClock:
    """A clock the test moves; every expiry assertion is deterministic because of it."""

    def __init__(self, start: float = 1_800_000_000.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds


@pytest.fixture
def clock() -> FakeClock:
    return FakeClock()


@pytest.fixture
def config() -> RemoteConfig:
    return RemoteConfig(
        issuer_url=ISSUER,
        resource_url=RESOURCE,
        allow_simulated_identities=True,
    ).validated()


@pytest.fixture
def store(clock: FakeClock) -> AuthStore:
    return AuthStore(clock=clock)


@pytest.fixture
def state(clock: FakeClock) -> InMemoryStateStore:
    return InMemoryStateStore(clock=clock)


@pytest.fixture
def app(config: RemoteConfig, store: AuthStore, clock: FakeClock, state: InMemoryStateStore):
    return create_app(
        config=config,
        store=store,
        state=state,
        clock=clock,
        register_log_filter=True,
        check_environment=False,
    )


@pytest_asyncio.fixture
async def client(app) -> AsyncIterator[httpx.AsyncClient]:
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(
        transport=transport, base_url=ISSUER, follow_redirects=False
    ) as http:
        # So `call_tool(client, …)` can open the SDK client on the same app without every call
        # site having to pass it twice. The MCP lifespan is started per exchange (below), in the
        # task that consumes it: an async fixture's teardown runs in another task, and entering
        # a session manager there would leak a cancel scope across tasks.
        http.app = app  # type: ignore[attr-defined]
        yield http


def pkce() -> tuple[str, str]:
    verifier = secrets.token_urlsafe(48)
    challenge = (
        base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    )
    return verifier, challenge


def bearer(token: str) -> dict[str, str]:
    return {"Authorization": f"Bearer {token}"}


def query_of(location: str) -> dict[str, str]:
    return {key: values[0] for key, values in parse_qs(urlsplit(location).query).items()}


async def register(
    client: httpx.AsyncClient,
    *,
    redirect_uris: tuple[str, ...] = (REDIRECT,),
    scope: str | None = READ_SCOPE,
    auth_method: str = "none",
) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "redirect_uris": list(redirect_uris),
        "token_endpoint_auth_method": auth_method,
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "client_name": "Cliente de prueba",
    }
    if scope is not None:
        payload["scope"] = scope
    response = await client.post("/register", json=payload)
    assert response.status_code == 201, response.text
    return response.json()


async def start_authorization(
    client: httpx.AsyncClient,
    client_id: str,
    *,
    challenge: str,
    scope: str = READ_SCOPE,
    resource: str | None = RESOURCE,
    redirect_uri: str = REDIRECT,
    state: str = "estado-1",
) -> str:
    """Call ``/authorize`` and return the consent ``request_id`` it redirects to."""

    params = {
        "client_id": client_id,
        "redirect_uri": redirect_uri,
        "response_type": "code",
        "code_challenge": challenge,
        "code_challenge_method": "S256",
        "state": state,
        "scope": scope,
    }
    if resource is not None:
        params["resource"] = resource
    response = await client.get("/authorize", params=params)
    assert response.status_code == 302, response.text
    location = response.headers["location"]
    assert location.startswith(f"{ISSUER}/consent"), location
    request_id = query_of(location).get("request_id")
    assert request_id, location
    return request_id


def subject_of(principal_id: str, provider: str = "simulado") -> str:
    """`provider/principal` for a fixture id, or a pair passed through unchanged.

    Identity is a pair everywhere in the code; the tests keep naming a fixture principal by its
    id, so the pair is composed here once instead of in every assertion.
    """

    return principal_id if "/" in principal_id else f"{provider}/{principal_id}"


async def consent(
    client: httpx.AsyncClient,
    request_id: str,
    subject: str = ALFA,
    *,
    deny: bool = False,
) -> str:
    data = {"request_id": request_id}
    if deny:
        data["deny"] = "1"
    else:
        data["subject"] = subject_of(subject)
    response = await client.post("/consent", data=data)
    assert response.status_code == 303, response.text
    return response.headers["location"]


async def exchange(
    client: httpx.AsyncClient,
    client_id: str,
    code: str,
    verifier: str,
    *,
    client_secret: str | None = None,
    redirect_uri: str = REDIRECT,
) -> httpx.Response:
    data = {
        "grant_type": "authorization_code",
        "client_id": client_id,
        "code": code,
        "code_verifier": verifier,
        "redirect_uri": redirect_uri,
    }
    if client_secret:
        data["client_secret"] = client_secret
    return await client.post("/token", data=data)


async def refresh(
    client: httpx.AsyncClient,
    client_id: str,
    refresh_token: str,
    *,
    client_secret: str | None = None,
) -> httpx.Response:
    data = {
        "grant_type": "refresh_token",
        "client_id": client_id,
        "refresh_token": refresh_token,
    }
    if client_secret:
        data["client_secret"] = client_secret
    return await client.post("/token", data=data)


async def tokens_for(
    client: httpx.AsyncClient,
    *,
    subject: str = ALFA,
    scope: str = READ_SCOPE,
    resource: str | None = RESOURCE,
    auth_method: str = "none",
) -> dict[str, Any]:
    """The whole flow, from registration to a usable access token."""

    registered = await register(client, scope=scope, auth_method=auth_method)
    verifier, challenge = pkce()
    request_id = await start_authorization(
        client,
        registered["client_id"],
        challenge=challenge,
        scope=scope,
        resource=resource,
    )
    location = await consent(client, request_id, subject)
    code = query_of(location)["code"]
    response = await exchange(
        client,
        registered["client_id"],
        code,
        verifier,
        client_secret=registered.get("client_secret"),
    )
    assert response.status_code == 200, response.text
    body = response.json()
    body["client"] = registered
    body["verifier"] = verifier
    return body


@dataclass
class ToolReply:
    """What an MCP tool call produced, shaped like the response the old REST tests expected.

    The mapping from a refusal ``code`` to a status is the same one the write layer documents
    (``WriteError.http_status``): a test that asserts 403 for ``insufficient_scope`` is asserting
    the documented contract, not an implementation detail of a transport.
    """

    status_code: int
    body: dict[str, Any] | None = None
    error: str | None = None
    extra: dict[str, Any] = field(default_factory=dict)

    def json(self) -> dict[str, Any]:
        if self.body is None:
            return {"error": self.error} | self.extra
        # The envelope the previous REST surface used: the payload of a tool call is `result`,
        # so an assertion about a tool's answer reads the same in both transports.
        return {"result": self.body}

    @property
    def text(self) -> str:
        return json.dumps(self.json(), ensure_ascii=False)


_CODE_STATUS = {
    "invalid_token": 401,
    "insufficient_scope": 403,
    "permission_denied": 403,
    "credential_not_accepted": 400,
    "argumentos_invalidos": 400,
    "payload_invalid": 422,
    "no_encontrado": 404,
    "desconocida": 404,
    "unknown_action": 404,
    "action_not_available_remotely": 403,
    "approval_required": 409,
    "confirmation_invalid": 409,
    "confirmation_revoked": 410,
    "resource_conflict": 409,
    "idempotency_key_reused": 409,
    "writes_not_available": 503,
    "internal_error": 500,
    "real_writes_disabled": 503,
}


def _factory(app: Any):  # noqa: ANN202 - the SDK's own protocol
    def build(
        headers: dict[str, str] | None = None,
        timeout: httpx.Timeout | None = None,
        auth: httpx.Auth | None = None,
    ) -> httpx.AsyncClient:
        return httpx.AsyncClient(
            transport=httpx.ASGITransport(app=app),
            base_url=ISSUER,
            headers=headers,
            auth=auth,
            timeout=timeout or httpx.Timeout(10.0),
        )

    return build


@asynccontextmanager
async def mcp_session(
    app: Any, token: str, *, protocol_version: str | None = None
) -> AsyncIterator[ClientSession]:
    """A real SDK session against the app, in process, with one bearer token."""

    headers = {"Authorization": f"Bearer {token}"}
    async with (
        app.router.lifespan_context(app),
        streamable_http_client(f"{ISSUER}/mcp", http_client=_factory(app)(headers=headers)) as (
            read,
            write,
            _,
        ),
    ):
        session = (
            ClientSession(read, write, protocol_version=protocol_version)
            if protocol_version
            else ClientSession(read, write)
        )
        async with session:
            await session.initialize()
            yield session


def _status_from_exception(exc: BaseException) -> int:
    """The HTTP status behind a refusal, digging through anyio's exception groups.

    The SDK transports raise inside a task group, so the interesting ``HTTPStatusError`` is
    wrapped; unwrapping it here keeps every test asserting a status instead of a message.
    """

    pending: list[BaseException] = [exc]
    while pending:
        current = pending.pop(0)
        response = getattr(current, "response", None)
        status = getattr(response, "status_code", None)
        if isinstance(status, int):
            return status
        nested = getattr(current, "exceptions", None)
        if isinstance(nested, tuple):
            pending.extend(nested)
    text = str(exc)
    for code, status_code in _CODE_STATUS.items():
        if code in text:
            return status_code
    return 502


async def call_tool(
    client: httpx.AsyncClient, token: str, tool: str, arguments: dict[str, Any] | None = None
) -> ToolReply:
    """One tool call through the SDK, as a reply the older assertions can read."""

    app = getattr(client, "app", None)
    try:
        async with mcp_session(app, token) as session:
            result = await session.call_tool(tool, arguments or {})
    except Exception as exc:  # an HTTP-level refusal, before any protocol message
        return ToolReply(status_code=_status_from_exception(exc), error=str(exc)[:200])
    if result.isError:
        payload = result.structuredContent or {}
        code = str(payload.get("code", ""))
        return ToolReply(
            status_code=_CODE_STATUS.get(code, 400),
            body=payload or None,
            error=code,
        )
    return ToolReply(status_code=200, body=dict(result.structuredContent or {}))


def default_principal_map() -> dict[str, Any]:
    """The fictional principals of the fixtures, for tests that build the service directly."""

    from campus_usc_remote.app import default_principals

    return default_principals()


WRITE_SCOPES = f"{READ_SCOPE} campus.escritura"
TICKET_SECRET = "clave-de-prueba-con-mas-de-treinta-y-dos-caracteres"
# The passphrase the human surface demands. It models what a deployment supplies out of band and
# what the connector token never carries; without it, writes cannot be approved at all.
# Each principal has its **own**, and that is the point: with one shared phrase, a test named "one
# person cannot open another's session" passes even if the code lets any phrase open anybody.
PASSPHRASE = "frase-de-paso-sintetica-de-prueba"
PASSPHRASE_BETA = "otra-frase-de-paso-sintetica-de-beta"
PASSPHRASES = {ALFA: PASSPHRASE, BETA: PASSPHRASE_BETA}
HUMAN_PASSWORDS = {subject_of(principal): phrase for principal, phrase in PASSPHRASES.items()}


@pytest.fixture
def writable_config() -> RemoteConfig:
    return RemoteConfig(
        issuer_url=ISSUER,
        resource_url=RESOURCE,
        scopes=(READ_SCOPE, "campus.escritura"),
        allow_simulated_identities=True,
        writes_enabled=True,
        ticket_secret=TICKET_SECRET,
        approval_ttl=120,
        human_passwords=HUMAN_PASSWORDS,
    ).validated()


@pytest_asyncio.fixture
async def writes_client(clock, store, state, writable_config) -> AsyncIterator[httpx.AsyncClient]:
    """A client over an app that does write, with the same in-process SDK path."""

    application = create_app(
        config=writable_config,
        store=store,
        state=state,
        clock=clock,
        register_log_filter=False,
        check_environment=False,
    )
    transport = httpx.ASGITransport(app=application)
    async with httpx.AsyncClient(
        transport=transport, base_url=ISSUER, follow_redirects=False
    ) as http:
        http.app = application  # type: ignore[attr-defined]
        yield http


async def write_token(client: httpx.AsyncClient, subject: str = ALFA) -> str:
    tokens = await tokens_for(client, subject=subject, scope=WRITE_SCOPES)
    return tokens["access_token"]


def csrf_of(page: str) -> str:
    """The CSRF mark the approval form carries, read from the page a person would see."""

    import re

    match = re.search(r'name="csrf" value="([^"]+)"', page)
    assert match, "la página de aprobación no trae marca CSRF"
    return match.group(1)


def passphrase_for(subject: str) -> str:
    """The phrase of one principal: never another's, so a broken check cannot hide behind it."""

    return PASSPHRASES.get(subject, PASSPHRASE)


async def human_login(
    client: httpx.AsyncClient, subject: str = ALFA, *, passphrase: str | None = None
) -> str:
    """Open a browser session for one fictional student and return its CSRF mark.

    This goes through the passphrase on purpose: the point of the surface is that a token holder
    cannot open it, so a test that skipped the phrase would be testing a different product.
    """

    response = await try_login(
        client,
        subject=subject,
        passphrase=passphrase_for(subject) if passphrase is None else passphrase,
    )
    assert response.status_code == 303, response.text
    assert SESSION_COOKIE_NAME in response.cookies or client.cookies.get(SESSION_COOKIE_NAME)
    page = await client.get("/humano/aprobar")
    assert page.status_code == 200, page.text
    return csrf_of(page.text)


async def try_login(
    client: httpx.AsyncClient, subject: str = ALFA, *, passphrase: str | None = None
) -> httpx.Response:
    return await client.post(
        "/humano/entrar",
        data={
            "principal": subject_of(subject),
            "passphrase": passphrase_for(subject) if passphrase is None else passphrase,
        },
    )


async def approve(
    client: httpx.AsyncClient,
    *,
    ticket_id: str,
    summary_digest: str,
    csrf: str,
    decision: str = "aprobar",
) -> httpx.Response:
    return await client.post(
        "/humano/aprobar",
        data={
            "csrf": csrf,
            "ticket_id": ticket_id,
            "summary_digest": summary_digest,
            "decision": decision,
        },
    )


async def preview(
    client: httpx.AsyncClient,
    token: str,
    action: str,
    payload: dict[str, Any],
    attachments: list[dict[str, Any]] | None = None,
) -> dict[str, Any]:
    arguments: dict[str, Any] = {"action": action, "payload": payload}
    if attachments is not None:
        arguments["attachments"] = attachments
    reply = await call_tool(client, token, "preview_escritura", arguments)
    assert reply.status_code == 200, reply.text
    return dict(reply.body or {})


async def execute(
    client: httpx.AsyncClient,
    token: str,
    *,
    action: str,
    payload: dict[str, Any],
    confirmation_token: str,
    idempotency_key: str,
    attachments: list[dict[str, Any]] | None = None,
) -> ToolReply:
    arguments: dict[str, Any] = {
        "action": action,
        "payload": payload,
        "confirmation_token": confirmation_token,
        "idempotency_key": idempotency_key,
    }
    if attachments is not None:
        arguments["attachments"] = attachments
    return await call_tool(client, token, "escribir", arguments)


SESSION_COOKIE_NAME = "campus_sesion_humana"


async def list_tools(client: httpx.AsyncClient, token: str) -> list[str]:
    app = getattr(client, "app", None)
    async with mcp_session(app, token) as session:
        listed = await session.list_tools()
    return [tool.name for tool in listed.tools]
