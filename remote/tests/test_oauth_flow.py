"""The standard flow, end to end, with the failures that matter.

Registration, PKCE, consent, token exchange and a real tool call — plus the requests that must
not succeed: no PKCE, wrong verifier, a code used twice, an unregistered client, a scope the
client was not registered for, and a consent page refreshed into a second answer.
"""

from __future__ import annotations

import pytest

from campus_usc_remote.config import READ_SCOPE

from .conftest import (
    ALFA,
    ISSUER,
    REDIRECT,
    RESOURCE,
    call_tool,
    consent,
    exchange,
    pkce,
    query_of,
    register,
    start_authorization,
    subject_of,
    tokens_for,
)


async def test_authorization_server_metadata_is_standard(client) -> None:
    response = await client.get("/.well-known/oauth-authorization-server")
    assert response.status_code == 200
    body = response.json()
    assert body["issuer"].rstrip("/") == ISSUER
    assert body["code_challenge_methods_supported"] == ["S256"]
    assert body["registration_endpoint"].endswith("/register")
    assert body["revocation_endpoint"].endswith("/revoke")
    assert READ_SCOPE in body["scopes_supported"]
    # The metadata must not advertise anything we do not serve.
    assert body.get("introspection_endpoint") is None


async def test_protected_resource_metadata_points_at_our_issuer(client) -> None:
    response = await client.get("/.well-known/oauth-protected-resource/mcp")
    assert response.status_code == 200
    body = response.json()
    assert body["resource"] == RESOURCE
    assert [item.rstrip("/") for item in body["authorization_servers"]] == [ISSUER]
    assert body["bearer_methods_supported"] == ["header"]


async def test_dynamic_registration_issues_a_public_client(client) -> None:
    registered = await register(client)
    assert registered["client_id"]
    # A public client (PKCE, no secret): the mobile case, and nothing to leak.
    assert registered.get("client_secret") is None
    assert registered["token_endpoint_auth_method"] == "none"


async def test_dynamic_registration_refuses_plain_http_redirects(client) -> None:
    response = await client.post(
        "/register",
        json={
            "redirect_uris": ["http://ejemplo.invalid/callback"],
            "token_endpoint_auth_method": "none",
        },
    )
    assert response.status_code == 400
    assert response.json()["error"] == "invalid_redirect_uri"


async def test_dynamic_registration_refuses_an_unknown_scope(client) -> None:
    response = await client.post(
        "/register",
        json={
            "redirect_uris": [REDIRECT],
            "token_endpoint_auth_method": "none",
            "scope": "campus.todo",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
        },
    )
    assert response.status_code == 400
    assert response.json()["error"] == "invalid_client_metadata"


async def test_full_flow_reaches_the_read_tool(client) -> None:
    tokens = await tokens_for(client, subject=ALFA)
    response = await call_tool(client, tokens["access_token"], "cursos")
    assert response.status_code == 200, response.text
    body = response.json()
    assert body["result"]["principal"] == ALFA
    courses = body["result"]["courses"]
    assert [course["id"] for course in courses] == [9101, 9102]
    assert all(course["content_is_untrusted"] for course in courses)


async def test_whoami_reports_the_principal_the_token_belongs_to(client) -> None:
    tokens = await tokens_for(client)
    response = await call_tool(client, tokens["access_token"], "whoami")
    assert response.status_code == 200, response.text
    assert response.json()["result"]["principal"] == ALFA
    assert response.json()["result"]["audience"] == RESOURCE


async def test_authorization_requires_pkce(client) -> None:
    registered = await register(client)
    response = await client.get(
        "/authorize",
        params={
            "client_id": registered["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "resource": RESOURCE,
            "state": "s",
            "scope": READ_SCOPE,
        },
    )
    # The handler redirects the error back to a client it can validate; what matters is that
    # no code is issued.
    assert response.status_code == 302
    params = query_of(response.headers["location"])
    assert params["error"] == "invalid_request"
    assert "code" not in params


async def test_wrong_verifier_is_invalid_grant(client) -> None:
    registered = await register(client)
    verifier, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    code = query_of(await consent(client, request_id))["code"]
    response = await exchange(client, registered["client_id"], code, verifier + "x")
    assert response.status_code == 400
    assert response.json()["error"] == "invalid_grant"


async def test_a_code_works_once(client) -> None:
    registered = await register(client)
    verifier, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    code = query_of(await consent(client, request_id))["code"]
    first = await exchange(client, registered["client_id"], code, verifier)
    assert first.status_code == 200
    second = await exchange(client, registered["client_id"], code, verifier)
    assert second.status_code == 400
    assert second.json()["error"] == "invalid_grant"


async def test_unknown_client_cannot_start_an_authorization(client) -> None:
    _, challenge = pkce()
    response = await client.get(
        "/authorize",
        params={
            "client_id": "cliente_inventado",
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "resource": RESOURCE,
            "scope": READ_SCOPE,
        },
    )
    assert response.status_code == 400
    assert response.json()["error"] == "invalid_request"


async def test_scope_the_client_did_not_register_is_refused(client) -> None:
    registered = await register(client, scope=READ_SCOPE)
    _, challenge = pkce()
    response = await client.get(
        "/authorize",
        params={
            "client_id": registered["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "resource": RESOURCE,
            "scope": "campus.escritura",
        },
    )
    assert response.status_code == 302
    assert query_of(response.headers["location"])["error"] == "invalid_scope"


async def test_redirect_uri_must_match_the_authorization_request(client) -> None:
    registered = await register(client)
    verifier, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    code = query_of(await consent(client, request_id))["code"]
    response = await exchange(
        client, registered["client_id"], code, verifier, redirect_uri=f"{ISSUER}/otro"
    )
    assert response.status_code == 400
    assert response.json()["error"] in {"invalid_request", "invalid_grant"}


async def test_denied_consent_returns_access_denied_and_no_code(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    request_id = await start_authorization(
        client, registered["client_id"], challenge=challenge, state="estado-9"
    )
    location = await consent(client, request_id, deny=True)
    params = query_of(location)
    assert params["error"] == "access_denied"
    assert params["state"] == "estado-9"
    assert "code" not in params


async def test_consent_request_is_single_use(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    await consent(client, request_id)
    second = await client.post(
        "/consent", data={"request_id": request_id, "subject": subject_of(ALFA)}
    )
    assert second.status_code == 410


async def test_consent_page_lists_fictional_identities_and_no_credential_field(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    response = await client.get("/consent", params={"request_id": request_id})
    assert response.status_code == 200
    page = response.text
    assert "Estudiante Ficticio Alfa" in page
    assert 'type="password"' not in page
    assert "prototipo con datos ficticios" in page
    # The page names the client and nothing else: no client_id, no challenge, no token.
    assert "Cliente de prueba" in page
    assert registered["client_id"] not in page
    assert challenge not in page


async def test_confidential_client_must_authenticate_at_the_token_endpoint(client) -> None:
    registered = await register(client, auth_method="client_secret_post")
    assert registered.get("client_secret")
    verifier, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    code = query_of(await consent(client, request_id))["code"]
    without = await exchange(client, registered["client_id"], code, verifier)
    assert without.status_code == 401

    verifier2, challenge2 = pkce()
    request_id2 = await start_authorization(client, registered["client_id"], challenge=challenge2)
    code2 = query_of(await consent(client, request_id2))["code"]
    with_secret = await exchange(
        client,
        registered["client_id"],
        code2,
        verifier2,
        client_secret=registered["client_secret"],
    )
    assert with_secret.status_code == 200, with_secret.text


@pytest.mark.parametrize("path", ["/token", "/revoke"])
async def test_confidential_endpoints_require_client_authentication(client, path) -> None:
    response = await client.post(path, data={"grant_type": "authorization_code"})
    assert response.status_code in {400, 401}


async def test_a_cross_site_consent_post_is_refused_and_issues_no_code(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    response = await client.post(
        "/consent",
        data={"request_id": request_id, "subject": subject_of(ALFA)},
        headers={"origin": "https://atacante.example", "sec-fetch-site": "cross-site"},
    )
    assert response.status_code == 403
    assert "code=" not in response.text

    # The legitimate same-origin submission still works afterwards.
    location = await client.post(
        "/consent",
        data={"request_id": request_id, "subject": subject_of(ALFA)},
        headers={"origin": ISSUER, "sec-fetch-site": "same-origin"},
    )
    assert location.status_code == 303
    assert "code" in query_of(location.headers["location"])


async def test_pending_authorizations_are_capped_per_client(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    for _ in range(20):
        await start_authorization(client, registered["client_id"], challenge=pkce()[1])
    refused = await client.get(
        "/authorize",
        params={
            "client_id": registered["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": pkce()[1],
            "code_challenge_method": "S256",
            "resource": RESOURCE,
            "scope": READ_SCOPE,
            "state": "s",
        },
    )
    assert refused.status_code == 302
    params = query_of(refused.headers["location"])
    assert params["error"] == "temporarily_unavailable"
    assert "code" not in params


async def test_expired_authorizations_are_swept(client, clock, config) -> None:
    registered = await register(client)
    for _ in range(20):
        await start_authorization(client, registered["client_id"], challenge=pkce()[1])
    clock.advance(config.pending_ttl + 1)
    allowed = await client.get(
        "/authorize",
        params={
            "client_id": registered["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": pkce()[1],
            "code_challenge_method": "S256",
            "resource": RESOURCE,
            "scope": READ_SCOPE,
            "state": "s",
        },
    )
    assert allowed.status_code == 302
    assert "request_id" in query_of(allowed.headers["location"])
