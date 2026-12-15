"""Nothing sensitive in a log line, a health check or an error body.

The property is checked in three places, because there are three ways a token escapes: a log
record, an HTTP response that echoes what it was given, and the in-memory store being printed.
"""

from __future__ import annotations

import logging

from campus_usc_remote.logs import SensitiveDataFilter, redact
from campus_usc_remote.store import digest

from .conftest import (
    ALFA,
    call_tool,
    pkce,
    register,
    start_authorization,
    tokens_for,
)


def test_redaction_catches_bearer_and_parameters() -> None:
    assert "abc123" not in redact("Authorization: Bearer abc123")
    assert "abc123" not in redact("access_token=abc123")
    assert "abc123" not in redact("token: abc123")
    assert "abc123" not in redact("code=abc123")
    assert redact("Authorization: Bearer abc123").lower().count("redactado") == 1
    # `code_challenge` is public material and must not be mangled into an unreadable log.
    assert "code_challenge=abc123" in redact("code_challenge=abc123")


def test_the_filter_rewrites_the_record_before_a_handler_sees_it(caplog) -> None:
    logger = logging.getLogger("campus_usc_remote")
    logger.addFilter(SensitiveDataFilter())
    with caplog.at_level(logging.INFO, logger="campus_usc_remote"):
        logger.info("Authorization: Bearer secreto_de_prueba")
    assert "secreto_de_prueba" not in caplog.text
    assert "redactado" in caplog.text


async def test_a_full_flow_leaves_no_token_in_the_logs(client, caplog) -> None:
    with caplog.at_level(logging.DEBUG, logger="campus_usc_remote"):
        tokens = await tokens_for(client, subject=ALFA)
        await call_tool(client, tokens["access_token"], "cursos")
        # Also exercise the failures, which are the paths that usually leak.
        await call_tool(client, "ars_token_inventado", "cursos")
        await client.post("/consent", data={"request_id": "no_existe", "subject": ALFA})

    logged = "\n".join(record.getMessage() for record in caplog.records)
    for secret in (tokens["access_token"], tokens["refresh_token"], tokens["verifier"]):
        assert secret not in logged
    assert tokens["client"]["client_id"] not in logged


async def test_an_error_response_never_echoes_the_token(client) -> None:
    tokens = await tokens_for(client)
    rejected = await call_tool(client, tokens["access_token"][:-2], "cursos")
    assert rejected.status_code == 401, rejected.text
    assert tokens["access_token"] not in rejected.text

    nonsense = await call_tool(client, "ars_inventado", "cursos")
    assert nonsense.status_code == 401
    assert "ars_inventado" not in nonsense.text


async def test_the_store_keeps_only_digests(client, store) -> None:
    tokens = await tokens_for(client)
    # The point of the test is precisely what the store holds, so it reads the rows through the
    # transactional interface instead of a private dictionary: keys are digests, values never
    # carry a plaintext token.
    with store.state.transaction() as transaction:
        held = [key for key, _ in transaction.items("oauth.access")]
        rendered = repr(transaction.items("oauth.access"))
    assert tokens["access_token"] not in rendered
    assert tokens["refresh_token"] not in rendered
    assert digest(tokens["access_token"]) in held


async def test_health_and_metadata_do_not_publish_secrets(client) -> None:
    tokens = await tokens_for(client)
    for path in (
        "/healthz",
        "/.well-known/oauth-authorization-server",
        "/.well-known/oauth-protected-resource/v1",
    ):
        body = (await client.get(path)).text
        assert tokens["access_token"] not in body
        assert tokens["client"]["client_id"] not in body
        assert ALFA not in body


async def test_the_consent_page_does_not_contain_the_pkce_challenge(client) -> None:
    registered = await register(client)
    _, challenge = pkce()
    request_id = await start_authorization(client, registered["client_id"], challenge=challenge)
    page = (await client.get("/consent", params={"request_id": request_id})).text
    assert challenge not in page


def test_redaction_covers_json_quotes_and_campus_headers() -> None:
    assert "ars_secreto" not in redact('{"access_token": "ars_secreto123456"}')
    assert "ars_secreto" not in redact("Cookie: MoodleSession=ars_secreto123456")
    assert "ars_secreto" not in redact("x-usc-moodle-session=ars_secreto123456")
    assert "ars_secreto" not in redact("sesskey=ars_secreto123456")
    assert "ars_secreto" not in redact("quedó suelto ars_secreto123456 por el mensaje")
    assert redact('{"scope": "campus.lectura"}') == '{"scope": "campus.lectura"}'


def test_the_filter_runs_for_child_loggers_not_only_the_package(caplog, app) -> None:
    # The bug this covers: a filter on `campus_usc_remote` never sees records emitted by
    # `campus_usc_remote.tokens`, because logging applies filters on the emitting logger and on
    # handlers, not on ancestors.
    logging.getLogger("campus_usc_remote.tokens").warning(
        "Authorization: Bearer ars_secreto_de_prueba_0123456789"
    )
    assert "ars_secreto_de_prueba_0123456789" not in caplog.text
    assert "redactado" in caplog.text


async def test_a_token_pair_does_not_print_its_tokens(client, store) -> None:
    tokens = await tokens_for(client)
    pair = store.issue_tokens(
        client_id="c",
        subject=ALFA,
        scopes=("campus.lectura",),
        resource="http://127.0.0.1:9080/v1",
        access_ttl=900,
        refresh_ttl=3_600,
    )
    assert pair.access_token not in repr(pair)
    assert pair.refresh_token not in repr(pair)
    assert tokens["access_token"] not in repr(pair)
