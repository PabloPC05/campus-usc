"""Shared fixtures: a real app over fictional data, a fake clock and the OAuth helpers.

No test here talks to the network, and none needs a Campus account: the whole point of the
prototype is that the flow can be exercised end to end without one.
"""

from __future__ import annotations

import base64
import hashlib
import secrets
from collections.abc import AsyncIterator
from typing import Any
from urllib.parse import parse_qs, urlsplit

import httpx
import pytest
import pytest_asyncio

from campus_usc_remote.app import create_app
from campus_usc_remote.config import READ_SCOPE, RemoteConfig
from campus_usc_remote.store import AuthStore

ISSUER = "http://127.0.0.1:9080"
RESOURCE = f"{ISSUER}/v1"
REDIRECT = f"{ISSUER}/callback"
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
def app(config: RemoteConfig, store: AuthStore, clock: FakeClock):
    return create_app(config=config, store=store, clock=clock)


@pytest_asyncio.fixture
async def client(app) -> AsyncIterator[httpx.AsyncClient]:
    transport = httpx.ASGITransport(app=app)
    async with httpx.AsyncClient(
        transport=transport, base_url=ISSUER, follow_redirects=False
    ) as http:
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


async def consent(
    client: httpx.AsyncClient, request_id: str, subject: str = ALFA, *, deny: bool = False
) -> str:
    data = {"request_id": request_id}
    if deny:
        data["deny"] = "1"
    else:
        data["subject"] = subject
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


async def call_tool(
    client: httpx.AsyncClient, token: str, tool: str, arguments: dict[str, Any] | None = None
) -> httpx.Response:
    return await client.post(
        f"/v1/tools/{tool}", json={"arguments": arguments or {}}, headers=bearer(token)
    )
