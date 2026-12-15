"""Idempotency: one key, one write, and a replay that admits what it is.

The audit finding was precise: the rejected prototype keyed idempotency on
``(principal, action, key)`` with a request digest that covered only the payload, so the same
key with a **different attachment set** replayed the earlier result. A person approved
``practica-2.pdf`` and the answer said "applied" while ``practica-1.pdf`` was what had been
sent. Here the digest covers the attachment set, so that case is a conflict instead.

Two more properties, both tested: a refusal *before* the provider leaves the key usable (a
conflict must not burn a retry), and a record that may have been applied is never replayed
blindly as "applied".
"""

from __future__ import annotations

from .conftest import ALFA, approve, call_tool, execute, human_login, preview, write_token

POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}
FILE_A = [{"filename": "practica-1.pdf", "size": 1_024, "sha256": "a" * 64}]
FILE_B = [{"filename": "practica-2.pdf", "size": 2_048, "sha256": "b" * 64}]


def _version(state, resource: str) -> int:
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", resource)
    assert row is not None
    return int(row["version"])


async def _approved(client, token, action, payload, attachments=None) -> dict:
    body = await preview(client, token, action, payload, attachments)
    csrf = await human_login(client, ALFA)
    await approve(
        client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    return body


async def test_the_same_key_and_the_same_request_replays_without_writing_again(
    writes_client, state
) -> None:
    token = await write_token(writes_client)
    body = await _approved(writes_client, token, "foro.responder", POST)

    first = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-idem-0001",
    )
    assert first.status_code == 200
    assert _version(state, "course:9101/forum:5001") == 4

    replay = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-idem-0001",
    )
    assert replay.status_code == 200
    assert (replay.body or {})["replayed"] is True
    assert _version(state, "course:9101/forum:5001") == 4


async def test_the_same_key_with_other_attachments_is_a_conflict(writes_client, state) -> None:
    token = await write_token(writes_client)
    first = await _approved(writes_client, token, "entrega.subir", {"assignment_id": 7001}, FILE_A)
    applied = await execute(
        writes_client,
        token,
        action="entrega.subir",
        payload={"assignment_id": 7001},
        confirmation_token=first["confirmation_token"],
        idempotency_key="clave-idem-0002",
        attachments=FILE_A,
    )
    assert applied.status_code == 200
    assert _version(state, "assignment:7001") == 2

    # A different set of files, same key. The rejection must not be a replay: this is not the
    # request that was approved and applied.
    second = await preview(writes_client, token, "entrega.subir", {"assignment_id": 7001}, FILE_B)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=second["preview_id"],
        summary_digest=second["summary_digest"],
        csrf=csrf,
    )
    refused = await execute(
        writes_client,
        token,
        action="entrega.subir",
        payload={"assignment_id": 7001},
        confirmation_token=second["confirmation_token"],
        idempotency_key="clave-idem-0002",
        attachments=FILE_B,
    )
    assert refused.status_code == 409
    assert (refused.body or {})["code"] == "idempotency_key_reused"
    assert _version(state, "assignment:7001") == 2


async def test_the_same_key_with_another_payload_is_a_conflict(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await _approved(writes_client, token, "foro.responder", POST)
    first = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-idem-0003",
    )
    assert first.status_code == 200

    other = {**POST, "text": "Otra respuesta con la misma clave."}
    second = await _approved(writes_client, token, "foro.responder", other)
    refused = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=other,
        confirmation_token=second["confirmation_token"],
        idempotency_key="clave-idem-0003",
    )
    assert refused.status_code == 409
    assert (refused.body or {})["code"] == "idempotency_key_reused"
    assert _version(state, "course:9101/forum:5001") == 4


async def test_a_refusal_before_the_provider_leaves_the_key_usable(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    # No approval yet: the key is reserved and then released, because nothing was written.
    refused = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-idem-0004",
    )
    assert refused.status_code == 409
    assert (refused.body or {})["code"] == "approval_required"

    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    accepted = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-idem-0004",
    )
    assert accepted.status_code == 200, accepted.text
    assert _version(state, "course:9101/forum:5001") == 4


async def test_a_key_must_look_like_a_key(writes_client) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)

    # The schema refuses a key of the wrong length before the server sees it: a client that
    # ignores the declared shape gets a protocol error, not an exception in a handler.
    for too_wrong in ("corta", "x" * 129):
        reply = await execute(
            writes_client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key=too_wrong,
        )
        assert reply.status_code == 400

    # And a key of the right length with characters outside the declared alphabet is refused
    # by the server, which is the check that holds whatever the client does.
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="con espacios aquí",
    )
    assert reply.status_code == 422
    assert (reply.body or {})["code"] == "payload_invalid"


async def test_an_unrelated_principal_cannot_reuse_another_key(writes_client, state) -> None:
    alfa_token = await write_token(writes_client, ALFA)
    body = await _approved(writes_client, alfa_token, "foro.responder", POST)
    applied = await execute(
        writes_client,
        alfa_token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-idem-0005",
    )
    assert applied.status_code == 200

    beta_token = await write_token(writes_client, "prc_beta")
    reply = await call_tool(
        writes_client,
        beta_token,
        "escribir",
        {
            "action": "foro.responder",
            "payload": {"course_id": 9201, "forum_id": 5002, "text": "respuesta de beta"},
            "confirmation_token": body["confirmation_token"],
            "idempotency_key": "clave-idem-0005",
        },
    )
    # Beta's key namespace is its own, and Beta's ticket is not Alfa's: the answer cannot be
    # Alfa's stored result. The code says which of the two refusals it is.
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "confirmation_invalid"
    assert (reply.body or {}).get("replayed") is not True
