"""Time of check, time of use: the version a person approved is compared where it is written.

The audit of the rejected prototype found the exact shape of the bug: it read
``provider.version(resource)``, compared it with the ticket, and only four lines later took a
lock that did not even exclude a second principal — so a write by somebody else in between was
silently lost. Here the comparison is a parameter of the mutation and happens inside the same
transaction that increments the version, so the window does not exist to be raced.

These tests exercise it at both levels: the provider's compare-and-set, and the whole flow with
another writer landing between the preview and the execute.
"""

from __future__ import annotations

import asyncio

from campus_usc_remote.contract import Principal
from campus_usc_remote.inventory import Conflict
from campus_usc_remote.provider import SimulatedWrites

from .conftest import (
    ALFA,
    approve,
    execute,
    human_login,
    mcp_session,
    preview,
    write_token,
)

THREAD = "course:9101/forum:5001"
POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}
ALFA_PRINCIPAL = Principal(principal_id=ALFA, display_name="Estudiante Ficticio Alfa")


def _version(state, resource: str = THREAD) -> int:
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", resource)
    assert row is not None
    return int(row["version"])


async def _another_writer(state, clock) -> None:
    """Somebody else's write on the same resource, between the preview and the execute."""

    provider = SimulatedWrites(state, clock=clock)
    provider.apply(
        ALFA_PRINCIPAL,
        action_id="foro.responder",
        resource=THREAD,
        payload={"text": "otra respuesta"},
        attachments=(),
        expected_version=_version(state),
    )


def test_the_provider_compares_and_sets_in_one_call(state, clock) -> None:
    provider = SimulatedWrites(state, clock=clock)
    assert provider.snapshot(ALFA_PRINCIPAL, THREAD) == 3

    # Somebody bumps the version first: the apply with the old expectation must refuse.
    provider.apply(
        ALFA_PRINCIPAL,
        action_id="foro.responder",
        resource=THREAD,
        payload={},
        attachments=(),
        expected_version=3,
    )
    assert provider.snapshot(ALFA_PRINCIPAL, THREAD) == 4
    try:
        provider.apply(
            ALFA_PRINCIPAL,
            action_id="foro.responder",
            resource=THREAD,
            payload={},
            attachments=(),
            expected_version=3,
        )
    except Conflict:
        pass
    else:  # pragma: no cover - the compare-and-set is the point of this file
        raise AssertionError("el proveedor aceptó una versión vieja")
    assert provider.snapshot(ALFA_PRINCIPAL, THREAD) == 4


def test_the_provider_refuses_a_write_without_an_expected_version(state, clock) -> None:
    provider = SimulatedWrites(state, clock=clock)
    try:
        provider.apply(
            ALFA_PRINCIPAL,
            action_id="foro.responder",
            resource=THREAD,
            payload={},
            attachments=(),
            expected_version=None,
        )
    except Conflict:
        pass
    else:  # pragma: no cover
        raise AssertionError("el proveedor escribió sin versión esperada")


async def test_a_write_that_lands_between_preview_and_execute_is_a_conflict(
    writes_client, state, clock
) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )

    await _another_writer(state, clock)
    assert _version(state) == 4

    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-toctou-1",
    )
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "resource_conflict"
    # The other writer's version stands: nothing of ours was applied on top of it.
    assert _version(state) == 4


async def test_after_a_conflict_the_confirmation_is_not_burned(writes_client, state, clock) -> None:
    """A conflict proves nothing happened, so a fresh preview and approval must still work."""

    token = await write_token(writes_client)
    first = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=first["preview_id"],
        summary_digest=first["summary_digest"],
        csrf=csrf,
    )
    await _another_writer(state, clock)
    refused = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=first["confirmation_token"],
        idempotency_key="clave-toctou-2",
    )
    assert refused.status_code == 409

    # A new preview sees the new version; approving it writes exactly once.
    second = await preview(writes_client, token, "foro.responder", POST)
    assert second["resource_version"] == 4
    await approve(
        writes_client,
        ticket_id=second["preview_id"],
        summary_digest=second["summary_digest"],
        csrf=csrf,
    )
    accepted = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=second["confirmation_token"],
        idempotency_key="clave-toctou-3",
    )
    assert accepted.status_code == 200, accepted.text
    assert _version(state) == 5


async def test_two_concurrent_executions_of_one_confirmation_apply_once(
    writes_client, state
) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )

    # Two tool calls in flight on the same connection: the race the nonce and the approval have
    # to survive is between two requests, not between two transports.
    async with mcp_session(writes_client.app, token) as session:
        replies = await asyncio.gather(
            session.call_tool(
                "escribir",
                {
                    "action": "foro.responder",
                    "payload": POST,
                    "confirmation_token": body["confirmation_token"],
                    "idempotency_key": "clave-concurrente-a",
                },
            ),
            session.call_tool(
                "escribir",
                {
                    "action": "foro.responder",
                    "payload": POST,
                    "confirmation_token": body["confirmation_token"],
                    "idempotency_key": "clave-concurrente-b",
                },
            ),
        )
    applied = [reply for reply in replies if not reply.isError]
    refused = [reply for reply in replies if reply.isError]
    assert len(applied) == 1
    assert len(refused) == 1
    # One write, not two: the nonce and the approval are spent in the same transaction.
    assert _version(state) == 4


async def test_another_principal_never_sees_the_resource(writes_client, state) -> None:
    beta_token = await write_token(writes_client, "prc_beta")
    from .conftest import call_tool

    reply = await call_tool(
        writes_client,
        beta_token,
        "preview_escritura",
        {
            "action": "foro.responder",
            "payload": {"course_id": 9101, "forum_id": 5001, "text": "no es mío"},
        },
    )
    assert reply.status_code == 403
    assert _version(state) == 3
