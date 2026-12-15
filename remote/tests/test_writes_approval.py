"""Consent: a write happens only after a person approves it on the human surface.

The rejected prototype let the caller build ``Approval("user_direct", preview_id, digest)`` from
two strings that ``preview`` itself returned, so a model could approve its own write. These
tests are the replacement for that model, and each one fails if any of the links disappears:

* no approval → no write, with a stable code and nothing applied;
* an approval for one student is worthless to another;
* an approval for payload A does not authorise payload B, nor a different attachment set, nor a
  different resource — the ticket and the approval are compared field by field;
* one approval is one write, and it expires;
* the CSRF mark is required, because a form without it is a form somebody else composed;
* the bearer token is not a session and cannot approve anything.
"""

from __future__ import annotations

import pytest

from campus_usc_remote.attachments import SyntheticAttachment, attachment_digest
from campus_usc_remote.state import InMemoryStateStore

from .conftest import (
    ALFA,
    BETA,
    approve,
    execute,
    human_login,
    preview,
    subject_of,
    write_token,
)

THREAD = "course:9101/forum:5001"
POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}
FILE = SyntheticAttachment(filename="practica.pdf", size=1_024, sha256="a" * 64)
FILE_JSON = [{"filename": "practica.pdf", "size": 1_024, "sha256": "a" * 64}]


def _version(state: InMemoryStateStore) -> int:
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", THREAD)
    assert row is not None
    return int(row["version"])


async def test_preview_describes_and_writes_nothing(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    assert body["requires_human_approval"] is True
    assert body["resource"] == THREAD
    assert body["resource_version"] == _version(state)
    assert body["confirmation_token"]
    # Nothing was written by a preview, and the approval surface is the only way forward.
    assert _version(state) == 3


async def test_execute_without_human_approval_writes_nothing(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0001",
    )
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "approval_required"
    assert _version(state) == 3


async def test_the_preview_values_are_not_a_forgery_kit(writes_client, state) -> None:
    """Two strings from `preview` used to be an approval. Now there is no such object."""

    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    attempts = [
        {"approval": "user_direct"},
        {"approval_channel": "user_direct"},
        {"shown_digest": body["summary_digest"]},
        {"preview_id": body["preview_id"]},
        {"confirmation_id": body["preview_id"], "channel": "user_direct"},
    ]
    from .conftest import call_tool

    for extra in attempts:
        reply = await call_tool(
            writes_client,
            token,
            "escribir",
            {
                "action": "foro.responder",
                "payload": POST,
                "confirmation_token": body["confirmation_token"],
                "idempotency_key": "clave-0002",
                **extra,
            },
        )
        # Either the declared schema refuses the invented field, or the server does: what never
        # happens is a write. There is no `approval` argument that means "a person said yes".
        assert reply.status_code in {400, 409}
        assert (reply.body or {}).get("applied") is not True
    assert _version(state) == 3


async def test_a_human_approval_makes_the_write_happen_once(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    approved = await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    assert approved.status_code == 303

    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0003",
    )
    assert reply.status_code == 200, reply.text
    assert (reply.body or {})["applied"] is True
    assert _version(state) == 4

    # Single use: the same ticket cannot write twice, with any key.
    again = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0004",
    )
    assert again.status_code == 409
    assert _version(state) == 4


async def test_an_approval_for_one_student_is_worthless_to_another(writes_client, state) -> None:
    alfa_token = await write_token(writes_client, ALFA)
    beta_token = await write_token(writes_client, BETA)
    body = await preview(writes_client, alfa_token, "foro.responder", POST)

    # Beta's browser session cannot even see Alfa's preview, and cannot approve it.
    beta_csrf = await human_login(writes_client, BETA)
    refused = await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=beta_csrf,
    )
    assert refused.status_code == 200  # rendered refusal, not an approval
    assert "No se pudo aprobar" in refused.text

    # And Beta's token cannot spend Alfa's ticket.
    reply = await execute(
        writes_client,
        beta_token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0005",
    )
    # Exactly one cause: the ticket belongs to another principal. Not "an approval is missing",
    # which would mean the isolation worked for the wrong reason.
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "confirmation_invalid"
    assert _version(state) == 3


async def test_an_approval_does_not_authorise_a_different_payload(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    other = {**POST, "text": "Otro texto que nadie aprobó."}
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=other,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0006",
    )
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "confirmation_invalid"
    assert _version(state) == 3


async def test_an_approval_does_not_authorise_a_different_attachment_set(
    writes_client, state
) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "entrega.subir", {"assignment_id": 7001}, FILE_JSON)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    swapped = [{"filename": "otra.pdf", "size": 2_048, "sha256": "b" * 64}]
    reply = await execute(
        writes_client,
        token,
        action="entrega.subir",
        payload={"assignment_id": 7001},
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0007",
        attachments=swapped,
    )
    assert reply.status_code == 409
    assert (reply.body or {})["code"] == "confirmation_invalid"
    with state.transaction() as transaction:
        assert transaction.get("sim.resources", "assignment:7001")["version"] == 1


async def test_an_approval_does_not_authorise_a_different_resource(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    elsewhere = {**POST, "forum_id": 5002}
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=elsewhere,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0008",
    )
    assert reply.status_code == 409
    assert _version(state) == 3


async def test_an_approval_expires(writes_client, state, clock) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    # Past the approval's 120 s but inside the token's 900 s: exactly the window where a stale
    # approval must not be usable.
    clock.advance(400)
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0009",
    )
    assert reply.status_code == 409
    assert _version(state) == 3


async def test_a_revoked_approval_cannot_be_used(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    revoked = await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
        decision="revocar",
    )
    assert revoked.status_code == 303

    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0010",
    )
    assert reply.status_code == 410
    assert (reply.body or {})["code"] == "confirmation_revoked"
    assert _version(state) == 3


async def test_the_csrf_mark_is_required_to_approve(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    await human_login(writes_client, ALFA)
    for mark in ("", "inventada"):
        refused = await approve(
            writes_client,
            ticket_id=body["preview_id"],
            summary_digest=body["summary_digest"],
            csrf=mark,
        )
        assert refused.status_code == 200
        assert "Falta la marca" in refused.text
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0011",
    )
    assert reply.status_code == 409
    assert _version(state) == 3


async def test_a_cross_site_approval_post_is_refused(writes_client, state) -> None:
    token = await write_token(writes_client)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    refused = await writes_client.post(
        "/humano/aprobar",
        data={
            "csrf": csrf,
            "ticket_id": body["preview_id"],
            "summary_digest": body["summary_digest"],
            "decision": "aprobar",
        },
        headers={"origin": "https://atacante.example", "sec-fetch-site": "cross-site"},
    )
    assert refused.status_code == 403
    reply = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-0012",
    )
    assert reply.status_code == 409


async def test_the_approval_page_shows_the_whole_text_and_its_digest(writes_client) -> None:
    token = await write_token(writes_client)
    long_text = "Principio. " + ("relleno " * 60) + "FINAL-DEL-MENSAJE."
    body = await preview(writes_client, token, "foro.responder", {**POST, "text": long_text})
    await human_login(writes_client, ALFA)
    page = await writes_client.get("/humano/aprobar")
    assert page.status_code == 200
    # No truncation: a person approving a summary that hides the end approves another thing.
    assert "FINAL-DEL-MENSAJE." in page.text
    assert body["summary_digest"] in page.text
    assert "no es de fiar" in page.text


async def test_writes_are_off_unless_configured(client) -> None:
    # The default fixture's app is read-only: the write scope does not exist, the write tools are
    # not in the catalogue, and the human surface is inert.
    from .conftest import call_tool, tokens_for

    tokens = await tokens_for(client)
    reply = await call_tool(
        client,
        tokens["access_token"],
        "preview_escritura",
        {"action": "foro.responder", "payload": POST},
    )
    assert reply.status_code == 403
    assert (reply.body or {})["code"] == "insufficient_scope"
    page = await client.get("/humano/aprobar")
    assert page.status_code in {303, 307}


async def test_the_attachment_digest_is_order_independent() -> None:
    first = SyntheticAttachment(filename="a.pdf", size=10, sha256="c" * 64)
    second = SyntheticAttachment(filename="b.pdf", size=20, sha256="d" * 64)
    assert attachment_digest([first, second]) == attachment_digest([second, first])


@pytest.mark.parametrize(
    "bad",
    [
        {"filename": "../fuera.pdf", "size": 10, "sha256": "a" * 64},
        {"filename": "sin-ruta.pdf", "size": 0, "sha256": "a" * 64},
        {"filename": "x.pdf", "size": 10, "sha256": "no-es-un-digest"},
    ],
)
async def test_a_malformed_attachment_is_refused(writes_client, bad) -> None:
    from .conftest import call_tool

    token = await write_token(writes_client)
    reply = await call_tool(
        writes_client,
        token,
        "preview_escritura",
        {"action": "entrega.subir", "payload": {"assignment_id": 7001}, "attachments": [bad]},
    )
    assert reply.status_code == 422
    assert (reply.body or {})["code"] == "payload_invalid"


async def test_a_resource_that_is_not_yours_is_not_found(writes_client) -> None:
    token = await write_token(writes_client, ALFA)
    from .conftest import call_tool

    # 5002 belongs to Beta: Alfa gets the same answer as for a resource that does not exist.
    reply = await call_tool(
        writes_client,
        token,
        "preview_escritura",
        {
            "action": "foro.responder",
            "payload": {"course_id": 9201, "forum_id": 5002, "text": "no es mío"},
        },
    )
    assert reply.status_code == 403
    assert subject_of(ALFA) == "simulado/prc_alfa"


async def test_only_the_owner_can_cancel_an_approval(writes_client, state) -> None:
    """A registry-level check with no test in the first version: `revoke` compares the owner."""

    token = await write_token(writes_client, ALFA)
    body = await preview(writes_client, token, "foro.responder", POST)
    csrf = await human_login(writes_client, ALFA)
    await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    beta_csrf = await human_login(writes_client, BETA)
    # Beta is signed in on its own surface and tries to cancel Alfa's approval.
    refused = await approve(
        writes_client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=beta_csrf,
        decision="revocar",
    )
    assert refused.status_code in {200, 303}
    with state.transaction() as transaction:
        assert transaction.count("writes.approvals") == 1, "la aprobación de Alfa sigue en pie"
    # Alfa's approval still works, which is the point of refusing the other person's revoke.
    applied = await execute(
        writes_client,
        token,
        action="foro.responder",
        payload=POST,
        confirmation_token=body["confirmation_token"],
        idempotency_key="clave-propietario-0001",
    )
    assert applied.status_code == 200
