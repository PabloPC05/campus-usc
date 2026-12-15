"""The human surface: who gets in, what they can do, and what a token cannot do.

The independent review of the first version of this package found the hole that matters: the
login form accepted the ``provider/principal`` from the form and nothing else, so whoever held a
bearer token could open an approval session, approve its own preview and write. Five HTTP calls,
no forgery needed.

These tests are the replacement. They assert the three things that make the surface a *separate
channel* rather than a second door:

* opening a session requires a passphrase that the connector token does not carry, and every
  failure looks the same (unknown principal, wrong phrase, throttled);
* a bearer token is refused outright on the human routes, and a human cookie is refused outright
  on the MCP surface;
* repeated failures throttle, and a session expires and stops approving.
"""

from __future__ import annotations

import pytest

from campus_usc_remote.human import AuthenticationRefused, HumanSessions

from .conftest import (
    ALFA,
    BETA,
    PASSPHRASE,
    approve,
    human_login,
    preview,
    subject_of,
    try_login,
    write_token,
)

POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}


async def test_a_wrong_passphrase_opens_nothing(writes_client, state) -> None:
    for passphrase in ("", "no-es-la-frase", PASSPHRASE.upper()):
        response = await try_login(writes_client, ALFA, passphrase=passphrase)
        assert response.status_code == 403
        assert "No se pudo acreditar" in response.text
    with state.transaction() as transaction:
        assert transaction.count("human.sessions") == 0


async def test_an_unknown_principal_looks_exactly_like_a_wrong_passphrase(writes_client) -> None:
    wrong_phrase = await try_login(writes_client, ALFA, passphrase="otra-cosa")
    unknown = await writes_client.post(
        "/humano/entrar",
        data={"principal": "simulado/prc_fantasma", "passphrase": PASSPHRASE},
    )
    bare = await writes_client.post(
        "/humano/entrar", data={"principal": "prc_alfa", "passphrase": PASSPHRASE}
    )
    assert {wrong_phrase.status_code, unknown.status_code, bare.status_code} == {403}
    assert wrong_phrase.text == unknown.text == bare.text


async def test_the_right_passphrase_opens_a_session_with_a_hardened_cookie(writes_client) -> None:
    response = await try_login(writes_client, ALFA)
    assert response.status_code == 303
    cookie_header = response.headers["set-cookie"]
    assert "HttpOnly" in cookie_header
    assert "SameSite=strict" in cookie_header
    assert "Path=/" in cookie_header
    assert response.headers["location"] == "/humano/aprobar"
    # The passphrase never comes back in the response.
    assert PASSPHRASE not in response.text


async def test_the_passphrase_is_not_in_the_page_and_not_in_the_cookie(writes_client) -> None:
    await human_login(writes_client, ALFA)
    page = await writes_client.get("/humano/aprobar")
    assert page.status_code == 200
    assert PASSPHRASE not in page.text
    cookie = writes_client.cookies.get("campus_sesion_humana")
    assert cookie and PASSPHRASE not in cookie


async def test_a_bearer_token_cannot_open_a_session(writes_client) -> None:
    token = await write_token(writes_client, ALFA)
    for passphrase in ("", PASSPHRASE):
        response = await writes_client.post(
            "/humano/entrar",
            data={"principal": subject_of(ALFA), "passphrase": passphrase},
            headers={"authorization": f"Bearer {token}"},
        )
        assert response.status_code == 400
        assert response.json()["error"] == "bearer_not_accepted_here"


async def test_a_human_cookie_cannot_call_tools(writes_client) -> None:
    await human_login(writes_client, ALFA)
    response = await writes_client.post(
        "/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        headers={"accept": "application/json, text/event-stream"},
    )
    # The cookie travelled automatically in the jar: the MCP surface answers 401 because a cookie
    # is not a bearer token.
    assert response.status_code == 401
    assert "invalid_token" in response.text


async def test_repeated_failures_throttle_the_principal(writes_client, state, clock) -> None:
    sessions = HumanSessions(
        state,
        passwords={subject_of(ALFA): PASSPHRASE},
        clock=clock,
        max_failures=3,
        failure_window=600,
    )
    for _ in range(3):
        with pytest.raises(AuthenticationRefused):
            sessions.authenticate(
                principal_key=subject_of(ALFA), passphrase="mal", same_origin=True
            )
    # Even the right phrase is refused now: the throttle is on the principal, not the guess.
    with pytest.raises(AuthenticationRefused):
        sessions.authenticate(
            principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
        )
    clock.advance(601)
    cookie = sessions.authenticate(
        principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
    )
    assert sessions.resolve(cookie) is not None


async def test_a_cross_site_login_is_refused(writes_client, state) -> None:
    response = await writes_client.post(
        "/humano/entrar",
        data={"principal": subject_of(ALFA), "passphrase": PASSPHRASE},
        headers={"origin": "https://atacante.example", "sec-fetch-site": "cross-site"},
    )
    assert response.status_code == 403
    with state.transaction() as transaction:
        assert transaction.count("human.sessions") == 0


async def test_a_session_expires_and_stops_approving(writes_client, state, clock) -> None:
    token = await write_token(writes_client, ALFA)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    clock.advance(31 * 60)
    refused = await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    # No session means no way past the redirect: the old CSRF mark is worthless too.
    assert refused.status_code in {303, 307}


async def test_logout_ends_the_session(writes_client, state) -> None:
    await human_login(writes_client, ALFA)
    page = await writes_client.get("/humano/aprobar")
    csrf = page.text.split('name="csrf" value="')[1].split('"')[0]
    out = await writes_client.post("/humano/salir", data={"csrf": csrf})
    assert out.status_code == 303
    with state.transaction() as transaction:
        assert transaction.count("human.sessions") == 0


async def test_one_person_cannot_open_anothers_session(writes_client, state) -> None:
    # Beta's phrase is Beta's own; using it with Alfa's principal is a failure, not a session.
    response = await writes_client.post(
        "/humano/entrar",
        data={"principal": subject_of(ALFA), "passphrase": PASSPHRASE + "-de-beta"},
    )
    assert response.status_code == 403
    beta = await try_login(writes_client, BETA)
    assert beta.status_code == 303


def test_without_passphrases_there_is_no_human_surface(state, clock) -> None:
    sessions = HumanSessions(state, passwords={}, clock=clock)
    assert sessions.configured is False
    with pytest.raises(AuthenticationRefused):
        sessions.authenticate(
            principal_key=subject_of(ALFA), passphrase="cualquiera", same_origin=True
        )
    # And no session can be started directly either: the seam is closed, not just the form.
    with pytest.raises(AuthenticationRefused):
        sessions.start(subject_of(ALFA))
