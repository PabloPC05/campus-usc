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
import pytest

from campus_usc_remote.app import create_app
from campus_usc_remote.approvals import ApprovalRegistry, PreviewRegistry
from campus_usc_remote.audit import AuditTrail
from campus_usc_remote.contract import Principal
from campus_usc_remote.isolation import PrincipalRegistry
from campus_usc_remote.provider import RESOURCES, SimulatedWrites
from campus_usc_remote.simulated import SimulatedReadProvider
from campus_usc_remote.state import StateError
from campus_usc_remote.tickets import TicketAuthority
from campus_usc_remote.writes import WriteService, grants_from_config

from .conftest import (
    ALFA,
    ISSUER,
    TICKET_SECRET,
    approve,
    call_tool,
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
        allow_unverified_writes=True,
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


class MuteProvider(SimulatedWrites):
    """Fails without answering, and lives outside our store: the reconciliation mode."""

    def __init__(self, state, clock) -> None:  # noqa: ANN001 - test double
        super().__init__(state, clock=clock)
        self.state_store = None

    def apply(self, *_: Any, **__: Any) -> Any:
        raise RuntimeError(f"sin respuesta del proveedor: {INTERNAL}")


async def test_with_a_full_trail_the_unknown_answer_still_arrives(
    writable_config, state, clock
) -> None:
    """N8: the rescue path used to audit too, so the answer it exists to give was unreachable.

    A write that already happened elsewhere plus a trail that cannot record it must still say
    "unknown, do not retry": a 503 there invites exactly the retry that `unknown` prevents.
    """

    trail = AuditTrail(state, clock=clock, max_entries=1)
    service = _service(state, clock, provider=MuteProvider(state, clock), audit=trail)
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)  # fills the only row
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-muda-0001",
        )
    assert reply.status_code == 200, reply.text
    assert (reply.body or {})["outcome"] == "unknown"
    assert (reply.body or {})["do_not_retry"] is True
    assert INTERNAL not in reply.text


class LyingProvider(SimulatedWrites):
    """Declares our store, writes in another one: the residual case a declaration cannot catch."""

    def __init__(self, state, other, *, clock) -> None:  # noqa: ANN001 - test double
        super().__init__(state, clock=clock)
        self._other = other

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
        from campus_usc_remote.provider import ApplyResult

        with self._other.transaction() as transaction:
            row = transaction.get(RESOURCES, resource) or {"version": expected_version or 3}
            transaction.put(RESOURCES, resource, {**dict(row), "version": int(row["version"]) + 1})
        return ApplyResult(version=(expected_version or 3) + 1)


async def test_a_provider_that_writes_elsewhere_is_not_taken_at_its_word(
    writable_config, state, clock
) -> None:
    """It says it shares our store; the version it reports is not the one we can see."""

    from campus_usc_remote.state import InMemoryStateStore

    other = InMemoryStateStore(clock=clock)
    service = _service(state, clock, provider=LyingProvider(state, other, clock=clock))
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-mentira-0001",
        )
    assert reply.status_code == 503
    assert (reply.body or {}).get("code") == "writes_not_available"
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", "course:9101/forum:5001")
        assert row is not None and int(row["version"]) == 3, "aquí no se escribió nada"
        assert transaction.count("writes.approvals") == 1, "el consentimiento no se gastó"
        assert transaction.count("writes.nonces") == 0


class BrokenTrail(AuditTrail):
    """Fails with a message that must never become model input."""

    def record(self, **fields: Any) -> Any:
        raise StateError(f"no se pudo leer {INTERNAL} /Users/pablo/credenciales.json")


async def test_anything_else_becomes_a_code_and_not_a_stack_trace(
    writable_config, state, clock
) -> None:
    """The boundary that had no catch-all: an escaped exception reached the model verbatim."""

    service = _service(state, clock, audit=BrokenTrail(state, clock=clock))
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        reply = await call_tool(
            client,
            token,
            "preview_escritura",
            {"action": "foro.responder", "payload": POST},
        )
    assert reply.status_code == 500
    assert (reply.body or {}).get("code") == "internal_error"
    assert INTERNAL not in reply.text
    assert "credenciales" not in reply.text


class NoVersion:
    """A provider result with no version: the check must refuse, not shrug."""

    applied = True


class NoVersionProvider(SimulatedWrites):
    def __init__(self, state, *, clock) -> None:  # noqa: ANN001 - test double
        super().__init__(state, clock=clock)

    def apply(self, *_: Any, **__: Any) -> Any:
        return NoVersion()


async def test_a_result_without_a_version_is_not_taken_as_a_write(
    writable_config, state, clock
) -> None:
    """A provider that will not say what it wrote gets no credit for writing anything."""

    service = _service(state, clock, provider=NoVersionProvider(state, clock=clock))
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-sin-version-0001",
        )
    assert reply.status_code == 503
    assert (reply.body or {}).get("code") == "writes_not_available"
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", "course:9101/forum:5001")
        assert row is not None and int(row["version"]) == 3


class SameVersionLie(SimulatedWrites):
    """Writes elsewhere and reports the version we already had: the exact hole that survived."""

    def __init__(self, state, other, *, clock) -> None:  # noqa: ANN001 - test double
        super().__init__(state, clock=clock)
        self._other = other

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
        from campus_usc_remote.provider import ApplyResult

        with self._other.transaction() as transaction:
            transaction.put(RESOURCES, resource, {"owner": principal.key, "version": 99})
        # The number we already had, so "the store shows what I say" is true without a write.
        return ApplyResult(version=expected_version or 3)


async def test_a_provider_that_reports_the_version_we_already_had_has_not_written(
    writable_config, state, clock
) -> None:
    """Comparing only "what you say" with "what I see" passes a provider that wrote nowhere.

    The approval was for version 3; after a real write the store must show something later. If it
    still shows 3, nothing happened here, whatever the provider reports.
    """

    from campus_usc_remote.state import InMemoryStateStore

    other = InMemoryStateStore(clock=clock)
    service = _service(state, clock, provider=SameVersionLie(state, other, clock=clock))
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-misma-version-0001",
        )
    assert reply.status_code == 503
    assert (reply.body or {}).get("code") == "writes_not_available"
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", "course:9101/forum:5001")
        assert row is not None and int(row["version"]) == 3
        assert transaction.count("writes.approvals") == 1
        assert transaction.count("writes.nonces") == 0


class RudeRefusal(SimulatedWrites):
    """A declared refusal that quotes a path, which is what a provider's own message looks like."""

    def apply(self, *_: Any, **__: Any) -> Any:
        from campus_usc_remote.inventory import Unavailable

        raise Unavailable(f"no se pudo abrir /Users/pablo/{INTERNAL}.json")


async def test_a_declared_refusal_does_not_publish_the_provider_words(
    writable_config, state, clock
) -> None:
    """The code travels, the message does not: it is our text, fixed per code."""

    service = _service(state, clock, provider=RudeRefusal(state, clock=clock))
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-grosera-0001",
        )
    assert reply.status_code == 503
    assert (reply.body or {}).get("code") == "writes_not_available"
    assert INTERNAL not in reply.text
    assert "/Users/pablo" not in reply.text


async def test_the_unverified_mode_has_to_be_asked_for(writable_config, state, clock) -> None:
    """A provider outside our store cannot be checked: enabling it is a decision, not a default."""

    from campus_usc_remote.approvals import ApprovalRegistry, PreviewRegistry
    from campus_usc_remote.isolation import PrincipalRegistry
    from campus_usc_remote.provider import SimulatedWrites
    from campus_usc_remote.simulated import SimulatedReadProvider
    from campus_usc_remote.tickets import TicketAuthority
    from campus_usc_remote.writes import WriteService, grants_from_config

    provider = SimulatedWrites(state, clock=clock)
    provider.state_store = None
    with pytest.raises(ValueError, match="allow_unverified_writes"):
        WriteService(
            state=state,
            directory=PrincipalRegistry(SimulatedReadProvider(), default_principal_map()),
            provider=provider,
            tickets=TicketAuthority(
                state, secret=TICKET_SECRET.encode("utf-8"), clock=clock, ttl_seconds=120
            ),
            previews=PreviewRegistry(state, clock=clock),
            approvals=ApprovalRegistry(state, clock=clock, ttl_seconds=120),
            audit=AuditTrail(state, clock=clock),
            grants=grants_from_config(default_principal_map().values()),
            clock=clock,
        )


async def test_a_version_that_does_not_advance_is_unknown_not_a_five_hundred(
    writable_config, state, clock
) -> None:
    """N15: after a write that happened elsewhere, any failure must still say "do not retry"."""

    from campus_usc_remote.state import InMemoryStateStore

    provider = SameVersionLie(state, InMemoryStateStore(clock=clock), clock=clock)
    provider.state_store = None  # the reconciliation mode: nothing here can be checked
    service = _service(state, clock, provider=provider)
    async with _client(writable_config, state, clock, service) as client:
        token = await write_token(client, ALFA)
        body = await _approved(client, token)
        reply = await execute(
            client,
            token,
            action="foro.responder",
            payload=POST,
            confirmation_token=body["confirmation_token"],
            idempotency_key="clave-no-avanza-0001",
        )
    assert reply.status_code == 200, reply.text
    assert (reply.body or {})["outcome"] == "unknown"
    assert (reply.body or {})["do_not_retry"] is True


async def test_healthz_answers_for_the_store(writable_config, state, clock) -> None:
    """A health check that never touches the thing that fails is decoration."""

    from campus_usc_remote.state import InMemoryStateStore, StateError

    class FlakyStore(InMemoryStateStore):
        broken = False

        def transaction(self, *args: Any, **kwargs: Any) -> Any:
            if self.broken:
                raise StateError(f"no se pudo abrir /Users/pablo/{INTERNAL}.db")
            return super().transaction(*args, **kwargs)

    store = FlakyStore(clock=clock)
    application = create_app(
        config=writable_config,
        state=store,
        register_log_filter=False,
        check_environment=False,
    )
    transport = httpx.ASGITransport(app=application)
    async with httpx.AsyncClient(transport=transport, base_url=ISSUER) as client:
        healthy = await client.get("/healthz")
        assert healthy.status_code == 200
        assert healthy.json()["status"] == "ok"
        # The store breaks after start-up, which is when a health check earns its place.
        store.broken = True
        degraded = await client.get("/healthz")
    assert degraded.status_code == 503
    assert degraded.json()["status"] == "degraded"
    assert INTERNAL not in degraded.text
