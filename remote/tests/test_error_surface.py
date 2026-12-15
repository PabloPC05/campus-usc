"""What the client sees when the write layer fails: a code, and nothing of ours.

An independent review found that a provider exception and a full audit trail reached the caller
as an uncoded tool error carrying the internal message ("el proveedor se cayó", "el registro de
auditoría está lleno"), which is the opposite of what the rest of this package does with a
provider's words. Both are now refusals with a stable code, and these are the tests that fail if
that regresses: they go through the real MCP surface with the real SDK, not through the service.
"""

from __future__ import annotations

from collections.abc import AsyncIterator, Sequence
from contextlib import asynccontextmanager
from typing import Any

import httpx

from campus_usc_remote.app import create_app
from campus_usc_remote.approvals import ApprovalRegistry, PreviewRegistry
from campus_usc_remote.audit import AuditTrail
from campus_usc_remote.contract import Principal
from campus_usc_remote.isolation import PrincipalRegistry
from campus_usc_remote.provider import SimulatedWrites
from campus_usc_remote.simulated import SimulatedReadProvider
from campus_usc_remote.tickets import TicketAuthority
from campus_usc_remote.writes import WriteService, grants_from_config

from .conftest import (
    ALFA,
    ISSUER,
    TICKET_SECRET,
    approve,
    default_principal_map,
    execute,
    human_login,
    preview,
    write_token,
)

POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}
INTERNAL = "secreto-interno-que-no-debe-salir"


class ExplodingProvider(SimulatedWrites):
    """A provider that fails with its own words, as a real one eventually will."""

    def apply(
        self,
        principal: Principal,
        *,
        action_id: str,
        resource: str,
        payload: Any,
        attachments: Sequence[Any],
        expected_version: int | None,
    ) -> Any:
        raise RuntimeError(f"el proveedor se cayó: {INTERNAL} /etc/leso")


def _service(state, clock, *, provider=None, audit=None) -> WriteService:
    directory = PrincipalRegistry(SimulatedReadProvider(), default_principal_map())
    return WriteService(
        state=state,
        directory=directory,
        provider=provider or SimulatedWrites(state, clock=clock),
        tickets=TicketAuthority(
            state, secret=TICKET_SECRET.encode("utf-8"), clock=clock, ttl_seconds=120
        ),
        previews=PreviewRegistry(state, clock=clock),
        approvals=ApprovalRegistry(state, clock=clock, ttl_seconds=120),
        audit=audit or AuditTrail(state, clock=clock),
        grants=grants_from_config(directory.known()),
        clock=clock,
    )


@asynccontextmanager
async def _client(writable_config, state, clock, service) -> AsyncIterator[httpx.AsyncClient]:
    application = create_app(
        config=writable_config,
        state=state,
        writes=service,
        clock=clock,
        register_log_filter=False,
        check_environment=False,
    )
    transport = httpx.ASGITransport(app=application)
    async with httpx.AsyncClient(
        transport=transport, base_url=ISSUER, follow_redirects=False
    ) as client:
        client.app = application  # type: ignore[attr-defined]
        yield client


async def _approved(client: httpx.AsyncClient, token: str) -> dict[str, Any]:
    body = await preview(client, token, "foro.responder", POST)
    csrf = await human_login(client, ALFA)
    approved = await approve(
        client,
        ticket_id=body["preview_id"],
        summary_digest=body["summary_digest"],
        csrf=csrf,
    )
    assert approved.status_code in {200, 303}
    return body


async def test_a_provider_failure_reaches_the_client_as_a_stable_code(
    writable_config, state, clock
) -> None:
    service = _service(state, clock, provider=ExplodingProvider(state, clock=clock))
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-fallo-0001",
        )
    assert reply.status_code == 503
    assert (reply.body or {}).get("code") == "writes_not_available"
    assert INTERNAL not in reply.text, "el mensaje del proveedor no puede llegar al modelo"
    assert "leso" not in reply.text


async def test_a_full_audit_trail_refuses_the_write_with_a_code(
    writable_config, state, clock
) -> None:
    """The trail is inside the transaction: a refusal there is a write that did not happen."""

    trail = AuditTrail(state, clock=clock, max_entries=1)
    service = _service(state, clock, audit=trail)
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)  # fills the only row the trail accepts
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-auditoria-0001",
        )
    assert reply.status_code == 503
    assert (reply.body or {}).get("code") == "writes_not_available"
    assert "auditoría" not in reply.text
    assert "lleno" not in reply.text
    # Nothing survived the refusal: same version, approval intact, no idempotency row.
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", "course:9101/forum:5001")
        assert row is not None and int(row["version"]) == 3
        assert transaction.count("writes.approvals") == 1
        assert transaction.count("writes.idempotency") == 0
