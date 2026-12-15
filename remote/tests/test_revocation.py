"""Revocation that is immediate, complete, and only yours.

Four claims, each with its own test:

* revoking an access token kills that token;
* revoking a refresh token kills the whole family, access tokens included — otherwise
  "revoked" would mean "until it expires";
* a client cannot revoke somebody else's token, and the attempt does not leak whether it exists;
* a refresh token presented twice is treated as theft: the family dies, including the tokens the
  legitimate rotation just produced.
"""

from __future__ import annotations

from .conftest import (
    ALFA,
    call_tool,
    refresh,
    register,
    subject_of,
    tokens_for,
)


async def _revoke(client, client_id: str, token: str, *, hint: str | None = None, secret=None):
    data = {"token": token, "client_id": client_id}
    if hint:
        data["token_type_hint"] = hint
    if secret:
        data["client_secret"] = secret
    return await client.post("/revoke", data=data)


async def test_revoking_an_access_token_stops_it(client) -> None:
    tokens = await tokens_for(client)
    client_id = tokens["client"]["client_id"]
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 200
    response = await _revoke(client, client_id, tokens["access_token"], hint="access_token")
    assert response.status_code == 200
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 401


async def test_revoking_the_refresh_token_kills_the_access_token_too(client) -> None:
    tokens = await tokens_for(client)
    client_id = tokens["client"]["client_id"]
    response = await _revoke(client, client_id, tokens["refresh_token"], hint="refresh_token")
    assert response.status_code == 200

    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 401
    renewed = await refresh(client, client_id, tokens["refresh_token"])
    assert renewed.status_code == 400
    assert renewed.json()["error"] == "invalid_grant"


async def test_another_client_cannot_revoke_my_token(client) -> None:
    tokens = await tokens_for(client)
    other = await register(client)
    response = await _revoke(client, other["client_id"], tokens["access_token"])
    # RFC 7009 asks for 200 even when nothing happens: the endpoint must not be an oracle.
    assert response.status_code == 200
    assert (await call_tool(client, tokens["access_token"], "cursos")).status_code == 200


async def test_revoking_an_unknown_token_is_not_an_oracle(client) -> None:
    registered = await register(client)
    response = await _revoke(client, registered["client_id"], "ars_token_inventado")
    assert response.status_code == 200
    assert response.content == b""


async def test_signing_out_everywhere_kills_every_token_of_that_principal(client, store) -> None:
    first = await tokens_for(client, subject=ALFA)
    second = await tokens_for(client, subject=ALFA)
    assert (await call_tool(client, first["access_token"], "cursos")).status_code == 200
    assert store.revoke_principal(subject_of(ALFA)) >= 2
    assert (await call_tool(client, first["access_token"], "cursos")).status_code == 401
    assert (await call_tool(client, second["access_token"], "cursos")).status_code == 401


async def test_a_rotated_refresh_token_used_twice_kills_the_family(client) -> None:
    tokens = await tokens_for(client)
    client_id = tokens["client"]["client_id"]
    rotated = await refresh(client, client_id, tokens["refresh_token"])
    assert rotated.status_code == 200
    fresh = rotated.json()
    assert (await call_tool(client, fresh["access_token"], "cursos")).status_code == 200

    # Reuse of the old refresh token is the signal of a stolen token, not a retry.
    reuse = await refresh(client, client_id, tokens["refresh_token"])
    assert reuse.status_code == 400
    assert reuse.json()["error"] == "invalid_grant"

    # The family dies together, including what the legitimate rotation produced.
    assert (await call_tool(client, fresh["access_token"], "cursos")).status_code == 401
    assert (await refresh(client, client_id, fresh["refresh_token"])).status_code == 400
