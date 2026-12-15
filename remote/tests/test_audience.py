"""Audience: a token is a pass for this server and for nothing else.

Two halves are checked independently — the authorization server refuses to issue for another
resource, and the resource server refuses to accept a token whose audience is not its own, even
if that token is real and live. The second test mints such a token directly, which is the only
way to prove the verifier and not just the issuer.
"""

from __future__ import annotations

from campus_usc_remote.config import READ_SCOPE

from .conftest import (
    ALFA,
    ISSUER,
    REDIRECT,
    RESOURCE,
    call_tool,
    pkce,
    query_of,
    register,
    tokens_for,
)


async def test_authorization_refuses_a_resource_that_is_not_us(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    response = await client.get(
        "/authorize",
        params={
            "client_id": registered["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "resource": "https://otro-servidor.invalid/mcp",
            "scope": READ_SCOPE,
            "state": "s",
        },
    )
    assert response.status_code == 302
    params = query_of(response.headers["location"])
    assert params["error"] == "invalid_request"
    assert "code" not in params


async def test_authorization_without_resource_is_refused(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    response = await client.get(
        "/authorize",
        params={
            "client_id": registered["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "scope": READ_SCOPE,
            "state": "s",
        },
    )
    assert response.status_code == 302
    assert query_of(response.headers["location"])["error"] == "invalid_request"


async def test_a_live_token_for_another_audience_is_not_accepted(client, store) -> None:
    # Minted straight in the store: real token, valid signature-free record, wrong audience.
    pair = store.issue_tokens(
        client_id="cliente_ajeno",
        subject=ALFA,
        scopes=(READ_SCOPE,),
        resource="https://otro-servidor.invalid/mcp",
        access_ttl=900,
        refresh_ttl=3_600,
    )
    response = await call_tool(client, pair.access_token, "cursos")
    assert response.status_code == 401


async def test_trailing_slash_does_not_change_the_audience(client) -> None:
    tokens = await tokens_for(client, resource=f"{RESOURCE}/")
    response = await call_tool(client, tokens["access_token"], "cursos")
    assert response.status_code == 200


async def test_a_prefix_of_the_audience_is_not_the_audience(client, store) -> None:
    pair = store.issue_tokens(
        client_id="cliente_ajeno",
        subject=ALFA,
        scopes=(READ_SCOPE,),
        resource=f"{RESOURCE}extra",
        access_ttl=900,
        refresh_ttl=3_600,
    )
    response = await call_tool(client, pair.access_token, "cursos")
    assert response.status_code == 401


async def test_metadata_names_our_issuer_as_the_only_one(client) -> None:
    body = (await client.get("/.well-known/oauth-protected-resource/mcp")).json()
    assert [item.rstrip("/") for item in body["authorization_servers"]] == [ISSUER]
