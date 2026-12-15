"""What happens when the provider is not ours: unknown outcomes, atomicity and quotas.

The simulated provider mutates inside the same state transaction as consent, so a failure rolls
everything back: either the write happened and consent is spent, or neither. A provider that
lives in another process cannot offer that, and pretending otherwise would be the "unknown result
without reconciliation" hole the independent review found. So there are two explicit modes:

* ``transactional_provider=True`` (the simulator): one unit of work, rollback on any failure;
* ``transactional_provider=False`` (a remote provider): the reservation is written as ``unknown``
  *before* the call, so an interrupted attempt is never retried blindly.

The last tests close the quota findings: a per-principal audit cap, and a write history that is
filtered by principal as well as by resource.
"""

from __future__ import annotations

from collections.abc import Sequence
from typing import Any

import pytest

from campus_usc_remote.approvals import ApprovalRegistry, PreviewRegistry
from campus_usc_remote.audit import AuditTrail
from campus_usc_remote.contract import Principal
from campus_usc_remote.isolation import PrincipalRegistry
from campus_usc_remote.provider import SimulatedWrites
from campus_usc_remote.simulated import SimulatedReadProvider
from campus_usc_remote.tickets import TicketAuthority
from campus_usc_remote.writes import IDEMPOTENCY, WriteService, grants_from_config

from .conftest import TICKET_SECRET, default_principal_map

THREAD = "course:9101/forum:5001"
POST = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta de prueba, sin datos reales."}


class Clock:
    def __init__(self, start: float = 1_800_000_000.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds


def _service(state, clock, provider, *, transactional: bool) -> WriteService:
    # The synthetic ownership table is the same for every provider: it is the fixture, not the
    # implementation, and both modes have to start from the same resources.
    SimulatedWrites(state, clock=clock).seed()
    directory = PrincipalRegistry(SimulatedReadProvider(), default_principal_map())
    return WriteService(
        state=state,
        directory=directory,
        provider=provider,
        tickets=TicketAuthority(
            state, secret=TICKET_SECRET.encode("utf-8"), clock=clock, ttl_seconds=120
        ),
        previews=PreviewRegistry(state, clock=clock),
        approvals=ApprovalRegistry(state, clock=clock, ttl_seconds=120),
        audit=AuditTrail(state, clock=clock),
        grants=grants_from_config(directory.known()),
        transactional_provider=transactional,
        clock=clock,
    )


class RemoteishProvider:
    """A provider that lives elsewhere: it mutates first and then loses the connection."""

    name = "remoto"
    provider_id = "remoto"

    def __init__(self, state) -> None:
        self.calls = 0
        self._state = state

    def snapshot(self, principal: Principal, resource: str) -> int | None:
        with self._state.transaction() as transaction:
            row = transaction.get("sim.resources", resource)
        if row is None or row.get("owner") != principal.key:
            return None
        return int(row["version"])

    def apply(
        self,
        principal: Principal,
        *,
        action_id: str,
        resource: str,
        payload: dict[str, Any],
        attachments: Sequence[Any],
        expected_version: int | None,
    ) -> Any:
        self.calls += 1
        # It does mutate — outside our transaction, on its own side — and then the call fails.
        with self._state.transaction() as transaction:
            row = transaction.get("sim.resources", resource) or {}
            transaction.put(
                "sim.resources", resource, {**dict(row), "version": int(row.get("version", 0)) + 1}
            )
        raise RuntimeError("se perdió la conexión con el proveedor")


class ExplodingTransactionalProvider(SimulatedWrites):
    """Mutates inside our transaction and then raises: the rollback must undo both."""

    def apply(self, principal: Principal, **kwargs: Any) -> Any:
        # The simulator's own mutation runs inside our transaction; the explosion afterwards is
        # what must undo it.
        super().apply(principal, **kwargs)
        raise RuntimeError("fallo después de escribir")


def _principal() -> Principal:
    return Principal(principal_id="prc_alfa", display_name="Estudiante Ficticio Alfa")


def test_a_non_transactional_failure_is_left_as_unknown_and_not_retried(state, clock) -> None:
    service = _service(state, clock, RemoteishProvider(state), transactional=False)
    principal = _principal()

    preview = service.preview(principal, "foro.responder", POST)
    approval = service.approvals.approve(
        principal_key=principal.key,
        ticket_id=preview["preview_id"],
        shown_digest=preview["summary_digest"],
        previews=service.previews,
    )
    assert approval.ticket_id == preview["preview_id"]

    with pytest.raises(RuntimeError):
        service.execute(
            principal,
            "foro.responder",
            POST,
            confirmation_token=preview["confirmation_token"],
            idempotency_key="clave-remota-0001",
        )

    with state.transaction() as transaction:
        row = transaction.get(IDEMPOTENCY, f"{principal.key}|foro.responder|clave-remota-0001")
    assert row is not None
    assert row["state"] == "unknown", "un intento interrumpido no puede quedar como 'applied'"

    # The retry does not guess and does not apply again: it says so, and stays retryable only by
    # a reconciliation with the provider.
    retry = service.execute(
        principal,
        "foro.responder",
        POST,
        confirmation_token=preview["confirmation_token"],
        idempotency_key="clave-remota-0001",
    )
    assert retry["outcome"] == "unknown"
    assert retry["do_not_retry"] is True
    assert _version(state) == 4  # the remote provider's own effect, counted once


def test_a_transactional_failure_rolls_back_the_write_and_the_consent(state, clock) -> None:
    provider = ExplodingTransactionalProvider(state, clock=clock)
    service = _service(state, clock, provider, transactional=True)
    principal = _principal()

    preview = service.preview(principal, "foro.responder", POST)
    service.approvals.approve(
        principal_key=principal.key,
        ticket_id=preview["preview_id"],
        shown_digest=preview["summary_digest"],
        previews=service.previews,
    )
    with pytest.raises(RuntimeError):
        service.execute(
            principal,
            "foro.responder",
            POST,
            confirmation_token=preview["confirmation_token"],
            idempotency_key="clave-atomica-0001",
        )

    # Nothing survived: no version bump, no nonce spent, no idempotency row, consent intact.
    assert _version(state) == 3
    with state.transaction() as transaction:
        assert transaction.count("writes.nonces") == 0
        assert transaction.count(IDEMPOTENCY) == 0
        assert transaction.count("writes.approvals") == 1

    # And the very same confirmation works once the provider behaves.
    healthy = _service(state, clock, SimulatedWrites(state, clock=clock), transactional=True)
    applied = healthy.execute(
        principal,
        "foro.responder",
        POST,
        confirmation_token=preview["confirmation_token"],
        idempotency_key="clave-atomica-0001",
    )
    assert applied["applied"] is True
    assert _version(state) == 4


def test_the_audit_cap_is_per_principal_not_only_global(state, clock) -> None:
    trail = AuditTrail(state, clock=clock, max_entries_per_principal=2)
    alfa = Principal("prc_alfa", "Alfa")
    beta = Principal("prc_beta", "Beta")

    def record(principal: Principal, index: int) -> None:
        trail.record(
            request_id=trail.new_request_id(),
            decision="previewed",
            provider=principal.provider,
            principal=principal.principal_id,
            action="foro.responder",
            resource=THREAD,
            detail={"index": index},
        )

    record(alfa, 1)
    record(alfa, 2)
    with pytest.raises(RuntimeError, match="este principal"):
        record(alfa, 3)
    # Beta is not starved by Alfa's cap: that was the point of the per-principal ceiling.
    record(beta, 1)
    assert trail.count() == 3
    assert len(trail.for_principal(alfa.key)) == 2
    assert len(trail.for_principal(beta.key)) == 1


def test_the_write_history_is_filtered_by_principal(state, clock) -> None:
    provider = SimulatedWrites(state, clock=clock)
    alfa = Principal("prc_alfa", "Alfa")
    beta = Principal("prc_beta", "Beta")

    provider.apply(
        alfa,
        action_id="foro.responder",
        resource=THREAD,
        payload={"text": "de alfa"},
        attachments=(),
        expected_version=provider.snapshot(alfa, THREAD),
    )
    # Beta does not own the thread, so its own history of it is empty even after Alfa's write.
    assert provider.snapshot(beta, THREAD) is None
    assert provider.history(beta, THREAD) == ()
    assert len(provider.history(alfa, THREAD)) == 1


def _version(state) -> int:
    with state.transaction() as transaction:
        row = transaction.get("sim.resources", THREAD)
    assert row is not None
    return int(row["version"])
