"""Expiry, with a clock the test controls: a token that has lived its life stops working.

The important one is not "the access token expires" — every implementation does that — but that
expiry is checked when the token is read, not only when it is issued, and that the refresh token
survives an expired access token (otherwise the user is asked to log in every fifteen minutes).
"""

from __future__ import annotations

import pytest

from .conftest import (
    call_tool,
    consent,
    exchange,
    pkce,
    query_of,
    refresh,
    register,
    start_authorization,
    tokens_for,
)


async def test_access_token_stops_working_when_it_expires(client, clock, config) -> None:
    tokens = await tokens_for(client)
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 200
    clock.advance(config.access_ttl + 1)
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 401


async def test_refresh_survives_an_expired_access_token(client, clock, config) -> None:
    tokens = await tokens_for(client)
    clock.advance(config.access_ttl + 5)
    renewed = await refresh(client, tokens["client"]["client_id"], tokens["refresh_token"])
    assert renewed.status_code == 200, renewed.text
    body = renewed.json()
    assert body["access_token"] != tokens["access_token"]
    assert body["refresh_token"] != tokens["refresh_token"]
    assert (await call_tool(client, body["access_token"], "cursos")).status_code == 200


async def test_refresh_token_expires_too(client, clock, config) -> None:
    tokens = await tokens_for(client)
    clock.advance(config.refresh_ttl + 1)
    response = await refresh(client, tokens["client"]["client_id"], tokens["refresh_token"])
    assert response.status_code == 400
    assert response.json()["error"] == "invalid_grant"


async def test_authorization_code_expires(client, clock, config) -> None:
    registered = await register(client)
    verifier, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    code = query_of(await consent(client, request_id))["code"]
    clock.advance(config.code_ttl + 1)
    response = await exchange(client, registered["client_id"], code, verifier)
    assert response.status_code == 400
    assert response.json()["error"] == "invalid_grant"


async def test_consent_request_expires(client, clock, config) -> None:
    registered = await register(client)
    _, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    clock.advance(config.pending_ttl + 1)
    response = await client.post(
        "/consent", data={"request_id": request_id, "subject": "simulado/prc_alfa"}
    )
    assert response.status_code == 410


async def test_an_expired_access_token_does_not_come_back_when_the_clock_does(
    client, clock, config
) -> None:
    tokens = await tokens_for(client)
    clock.advance(config.access_ttl + 1)
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 401
    # The record was evicted on the failed read; winding the clock back is not a restore.
    clock.now -= config.access_ttl + 1
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 401


@pytest.mark.parametrize("seconds", [60, 900, 1_200])
async def test_expiry_is_relative_to_issue_time(client, clock, config, seconds) -> None:
    tokens = await tokens_for(client)
    clock.advance(seconds)
    response = await call_tool(client, tokens["access_token"], "cursos")
    assert response.status_code == (200 if seconds < config.access_ttl else 401)
