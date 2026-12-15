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
    TICKET_SECRET,
    approve,
    human_login,
    passphrase_for,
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
        pepper=TICKET_SECRET,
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
    # Beta's phrase with Alfa's principal: a real phrase, just not Alfa's. The earlier version of
    # this test used a phrase that belonged to nobody, so it passed even with the check removed.
    response = await try_login(writes_client, ALFA, passphrase=passphrase_for(BETA))
    assert response.status_code == 403
    with state.transaction() as transaction:
        assert transaction.count("human.sessions") == 0
    # And the opposite order, which is the same property from the other side.
    swapped = await try_login(writes_client, BETA, passphrase=passphrase_for(ALFA))
    assert swapped.status_code == 403
    assert (await try_login(writes_client, BETA)).status_code == 303


async def test_the_login_page_does_not_list_who_can_approve(writes_client) -> None:
    """An unauthenticated page that names the approvers is a target list, not a login."""

    page = await writes_client.get("/humano/entrar")
    assert page.status_code == 200
    for principal in (ALFA, BETA):
        assert principal not in page.text
    assert subject_of(ALFA) not in page.text
    assert "Frase de" not in page.text


def test_the_throttle_locks_the_owner_out_for_a_minute_at_most(state, clock) -> None:
    """The other side of the throttle: it must not hand an attacker a free denial of approvals.

    With a 15-minute lock, five unauthenticated POSTs every window kept the person who can
    approve from approving. The pause is now bounded: it grows, and stops at a minute.
    """

    from campus_usc_remote.human import MAX_BACKOFF

    sessions = HumanSessions(
        state,
        passwords={subject_of(ALFA): PASSPHRASE},
        pepper=TICKET_SECRET,
        clock=clock,
        max_failures=2,
        failure_window=600,
    )

    def wrong() -> None:
        with pytest.raises(AuthenticationRefused):
            sessions.authenticate(
                principal_key=subject_of(ALFA), passphrase="mal", same_origin=True
            )

    wrong()
    wrong()
    with pytest.raises(AuthenticationRefused):
        sessions.authenticate(
            principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
        )
    # After the first pause, the owner is back: one wait, not a quarter of an hour.
    clock.advance(2)
    cookie = sessions.authenticate(
        principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
    )
    assert sessions.resolve(cookie) is not None

    # Keep failing and the pause never grows past the ceiling, whatever the attacker spends.
    for _ in range(12):
        wrong()
        clock.advance(MAX_BACKOFF)
    clock.advance(MAX_BACKOFF)
    sessions.authenticate(principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True)


def test_rotating_the_passphrase_ends_the_sessions_the_old_one_opened(state, clock) -> None:
    """Otherwise "change the phrase" only stops new logins and leaves every cookie approving."""

    from campus_usc_remote.state import InMemoryStateStore

    old = HumanSessions(
        state, passwords={subject_of(ALFA): PASSPHRASE}, pepper=TICKET_SECRET, clock=clock
    )
    cookie = old.authenticate(
        principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
    )
    assert old.resolve(cookie) is not None

    rotated = HumanSessions(
        state,
        passwords={subject_of(ALFA): "una-frase-nueva-de-verdad"},
        pepper=TICKET_SECRET,
        clock=clock,
    )
    assert rotated.resolve(cookie) is None, "una sesión abierta con la frase vieja no sobrevive"
    with state.transaction() as transaction:
        assert transaction.count("human.sessions") == 0
    # The state is still the same object: nothing was reset, the row was refused and dropped.
    assert isinstance(state, InMemoryStateStore)


def test_the_failure_counter_is_bounded(state, clock) -> None:
    """Anybody can name any principal in the form, so the counter cannot grow without a ceiling."""

    from campus_usc_remote.human import MAX_FAILURE_KEYS

    sessions = HumanSessions(
        state,
        passwords={subject_of(ALFA): PASSPHRASE},
        pepper=TICKET_SECRET,
        clock=clock,
        max_failures=1,
    )
    for index in range(MAX_FAILURE_KEYS + 50):
        with pytest.raises(AuthenticationRefused):
            sessions.authenticate(
                principal_key=f"simulado/inventado-{index}",
                passphrase="mal",
                same_origin=True,
            )
    with state.transaction() as transaction:
        assert transaction.count("human.failures") <= MAX_FAILURE_KEYS


def test_without_passphrases_there_is_no_human_surface(state, clock) -> None:
    sessions = HumanSessions(state, passwords={}, pepper=TICKET_SECRET, clock=clock)
    assert sessions.configured is False
    with pytest.raises(AuthenticationRefused):
        sessions.authenticate(
            principal_key=subject_of(ALFA), passphrase="cualquiera", same_origin=True
        )
    # And no session can be started directly either: the seam is closed, not just the form.
    with pytest.raises(AuthenticationRefused):
        sessions.start(subject_of(ALFA))


def test_filling_the_counter_with_invented_names_does_not_switch_the_throttle_off(
    state, clock
) -> None:
    """The bypass the bounded counter introduced, and why the key is not the form's string.

    Failures used to be keyed by whatever name the form sent, and a full bucket made the counter
    stop counting: 256 invented names bought 200 free attempts on a real principal, with no pause
    at all. Names that cannot approve now share one bucket, so there is nothing to fill.
    """

    from campus_usc_remote.human import FAILURES, MAX_FAILURE_KEYS

    sessions = HumanSessions(
        state,
        passwords={subject_of(ALFA): PASSPHRASE},
        pepper=TICKET_SECRET,
        clock=clock,
        max_failures=2,
        failure_window=600,
    )
    for index in range(MAX_FAILURE_KEYS + 50):
        with pytest.raises(AuthenticationRefused):
            sessions.authenticate(
                principal_key=f"simulado/inventado-{index}", passphrase="mal", same_origin=True
            )
    with state.transaction() as transaction:
        # One configured principal, one shared bucket: the store cannot be filled by naming.
        assert transaction.count(FAILURES) <= 2

    for _ in range(2):
        with pytest.raises(AuthenticationRefused):
            sessions.authenticate(
                principal_key=subject_of(ALFA), passphrase="mal", same_origin=True
            )
    with pytest.raises(AuthenticationRefused):
        sessions.authenticate(
            principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
        )


def test_the_state_does_not_hold_anything_that_lets_a_phrase_be_guessed(state, clock) -> None:
    """The session row is the file that survives a restart: it must not be a phrase oracle."""

    import hashlib

    from campus_usc_remote.human import SESSIONS, digest

    sessions = HumanSessions(
        state, passwords={subject_of(ALFA): PASSPHRASE}, pepper=TICKET_SECRET, clock=clock
    )
    cookie = sessions.authenticate(
        principal_key=subject_of(ALFA), passphrase=PASSPHRASE, same_origin=True
    )
    with state.transaction() as transaction:
        row = transaction.get(SESSIONS, digest(cookie))
    assert row is not None
    assert row["credential"] != hashlib.sha256(PASSPHRASE.encode()).hexdigest()
    assert PASSPHRASE not in str(dict(row))


def test_the_human_surface_refuses_to_run_without_a_pepper(state, clock) -> None:
    """An unkeyed digest is guessable offline, so configuring phrases without a secret fails."""

    with pytest.raises(ValueError, match="pepper"):
        HumanSessions(state, passwords={subject_of(ALFA): PASSPHRASE}, clock=clock)
