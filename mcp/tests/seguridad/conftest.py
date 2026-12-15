"""Fixtures of the security harness: one synthetic Campus, one real HTTP server.

Everything the remote deployment does with a student's credential is exercised here
against ``moodle_sintetico``; no test in this folder can reach the network, because the
engine's HTTP clients are given a ``MockTransport`` that refuses any other host.
"""

from __future__ import annotations

from collections.abc import Iterator

import httpx
import pytest
from arnes import _HTTP_ENV, TOKEN_MCP
from campus_usc_core.campus import _POOLED_CLIENTS, clear_identity_caches
from campus_usc_core.confirmations import ACTION_CONFIRMATIONS
from moodle_sintetico import Cuenta, MoodleSintetico
from starlette.testclient import TestClient

from mcp_usc.http_app import HttpOptions, create_app


@pytest.fixture()
def moodle(monkeypatch: pytest.MonkeyPatch) -> Iterator[MoodleSintetico]:
    """A fake Campus where every engine request lands, and nothing leaves the process."""

    campus = MoodleSintetico()
    transport = campus.transporte()
    original = httpx.AsyncClient.__init__

    def _always_synthetic(self: httpx.AsyncClient, *args: object, **kwargs: object) -> None:
        kwargs.setdefault("transport", transport)
        original(self, *args, **kwargs)

    monkeypatch.setattr(httpx.AsyncClient, "__init__", _always_synthetic)
    # Connections are pooled per event loop and identity is cached per credential: both
    # are process state, so they are reset around every test instead of leaking.
    _POOLED_CLIENTS.clear()
    clear_identity_caches()
    ACTION_CONFIRMATIONS.clear()
    for name in _HTTP_ENV:
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("USC_MOODLE_URL", "https://cv.usc.es")
    yield campus
    _POOLED_CLIENTS.clear()
    clear_identity_caches()
    ACTION_CONFIRMATIONS.clear()


@pytest.fixture()
def ada(moodle: MoodleSintetico) -> Cuenta:
    return moodle.ada


@pytest.fixture()
def bruno(moodle: MoodleSintetico) -> Cuenta:
    return moodle.bruno


def cliente_http(*, allow_writes: bool) -> TestClient:
    """The ASGI app as ``mcp serve --transport http`` would build it."""

    app = create_app(
        HttpOptions(verifier=("plain", TOKEN_MCP), allow_writes=allow_writes, serverless=False)
    )
    return TestClient(app)


@pytest.fixture()
def servidor(moodle: MoodleSintetico) -> Iterator[TestClient]:
    """The HTTP server as deployed for one deployment, with writes enabled."""

    with cliente_http(allow_writes=True) as cliente:
        yield cliente


@pytest.fixture()
def servidor_solo_lectura(moodle: MoodleSintetico) -> Iterator[TestClient]:
    with cliente_http(allow_writes=False) as cliente:
        yield cliente
