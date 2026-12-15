"""Server-side approval: the half of consent that the model cannot produce.

The rejected proposal — the one this module replaces — was an ``Approval`` object built by the
caller and checked with three string comparisons. It proved nothing: ``preview`` returned the
ticket id and the summary digest, so the model could copy both and claim a human had agreed.

Here consent is a *record* that only the human surface can write:

* ``preview`` (reachable from MCP) writes a :class:`Preview` — what the write would do, whose
  resource it is, and the digests of exactly that payload and that attachment set;
* ``approve`` (a separate HTML surface, its own cookie session, and no MCP tool anywhere that
  reaches it) copies those digests into an :class:`Approval`, or refuses if the human was shown
  a different digest;
* ``execute`` requires an Approval whose digests, principal, action, resource and version all
  equal the ticket's claims, and spends it in the same transaction that spends the nonce.

So there is no object a caller can forge, no flag a caller can set, and no channel name to
choose. A ticket without an approval is a description of a write; an approval without a ticket
is a stale row that expires. Both together are a write somebody was shown and agreed to.

Revocation is here too, because it has to be: the human surface can cancel an unspent approval,
and revoking a principal's tokens cancels every approval that principal had pending.
"""

from __future__ import annotations

import time
from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass

from .inventory import ApprovalRequired, Revoked, TicketInvalid
from .state import StateStore, Transaction
from .tickets import TicketClaims

PREVIEWS = "writes.previews"
APPROVALS = "writes.approvals"
MIN_APPROVAL_TTL = 30
MAX_APPROVAL_TTL = 300
MAX_OPEN_PREVIEWS = 40


@dataclass(frozen=True, slots=True)
class Preview:
    """What the write would do, as the server described it during ``preview``."""

    ticket_id: str
    provider: str
    principal: str
    action: str
    scope: str
    resource: str
    payload_digest: str
    attachment_digest: str
    summary_digest: str
    authorization: str
    resource_version: int | None
    destructive: bool
    summary: Mapping[str, object]
    expires_at: float

    @property
    def principal_key(self) -> str:
        return f"{self.provider}/{self.principal}"

    def bindings(self) -> dict[str, object]:
        """The fields an approval must repeat verbatim to count as consent for this write."""

        return {
            "provider": self.provider,
            "principal": self.principal,
            "action": self.action,
            "scope": self.scope,
            "resource": self.resource,
            "payload_digest": self.payload_digest,
            "attachment_digest": self.attachment_digest,
            "summary_digest": self.summary_digest,
            "authorization": self.authorization,
            "resource_version": self.resource_version,
        }


@dataclass(frozen=True, slots=True)
class Approval:
    """Consent, as recorded by the human surface. Never constructed from a tool argument."""

    ticket_id: str
    provider: str
    principal: str
    action: str
    scope: str
    resource: str
    payload_digest: str
    attachment_digest: str
    summary_digest: str
    authorization: str
    resource_version: int | None
    approved_at: float
    expires_at: float

    @property
    def principal_key(self) -> str:
        return f"{self.provider}/{self.principal}"


class PreviewRegistry:
    """Pending previews: what the human surface lists, and what an approval must match."""

    def __init__(self, state: StateStore, *, clock: Callable[[], float] = time.time) -> None:
        self._state = state
        self._clock = clock

    def record(self, preview: Preview) -> None:
        with self._state.transaction() as transaction:
            open_previews = [
                (ticket_id, row)
                for ticket_id, row in transaction.items(PREVIEWS)
                if row.get("principal_key") == preview.principal_key
            ]
            if len(open_previews) >= MAX_OPEN_PREVIEWS:
                raise ApprovalRequired(
                    "hay demasiadas vistas previas abiertas: aprueba o deja caducar alguna"
                )
            transaction.put(
                PREVIEWS,
                preview.ticket_id,
                {
                    **asdict(preview),
                    # Stored explicitly: `principal_key` is a property, so `asdict` does not
                    # include it, and every listing filters by it.
                    "principal_key": preview.principal_key,
                    "summary": dict(preview.summary),
                },
                expires_at=preview.expires_at,
            )

    def get(self, ticket_id: str) -> Preview | None:
        with self._state.transaction() as transaction:
            row = transaction.get(PREVIEWS, ticket_id)
        return _preview_of(row) if row else None

    def pending(self, principal_key: str) -> tuple[Preview, ...]:
        with self._state.transaction() as transaction:
            rows = [
                row
                for _, row in transaction.items(PREVIEWS)
                if row.get("principal_key") == principal_key
            ]
        previews = [_preview_of(row) for row in rows]
        return tuple(sorted(previews, key=lambda item: item.expires_at))

    def drop(self, transaction: Transaction, ticket_id: str) -> None:
        transaction.delete(PREVIEWS, ticket_id)


class ApprovalRegistry:
    """Approvals written by the human surface and spent by ``execute`` — nowhere else.

    ``approve`` is called from an HTML form with a cookie session of its own
    (:mod:`campus_usc_remote.human`). It is not exposed as an MCP tool, takes no bearer token,
    and refuses an approval whose visible digest is not the one the preview recorded.
    """

    def __init__(
        self,
        state: StateStore,
        *,
        clock: Callable[[], float] = time.time,
        ttl_seconds: int = 120,
    ) -> None:
        if not MIN_APPROVAL_TTL <= ttl_seconds <= MAX_APPROVAL_TTL:
            raise ValueError(
                f"ttl_seconds debe estar entre {MIN_APPROVAL_TTL} y {MAX_APPROVAL_TTL}"
            )
        self._state = state
        self._clock = clock
        self.ttl_seconds = ttl_seconds

    def approve(
        self,
        *,
        principal_key: str,
        ticket_id: str,
        shown_digest: str,
        previews: PreviewRegistry,
    ) -> Approval:
        """Record consent for exactly the preview whose digest the human saw."""

        with self._state.transaction() as transaction:
            row = transaction.get(PREVIEWS, ticket_id)
            if row is None:
                raise ApprovalRequired("esa vista previa no existe o ya caducó")
            preview = _preview_of(row)
            if preview.principal_key != principal_key:
                # A human session for one student cannot approve another student's write.
                raise ApprovalRequired("esa vista previa pertenece a otro principal")
            if preview.summary_digest != shown_digest:
                raise ApprovalRequired(
                    "el resumen que se muestra no es el de esta vista previa: vuelve a cargarla"
                )
            expires_at = min(preview.expires_at, self._clock() + self.ttl_seconds)
            approval = Approval(
                ticket_id=ticket_id,
                provider=preview.provider,
                principal=preview.principal,
                action=preview.action,
                scope=preview.scope,
                resource=preview.resource,
                payload_digest=preview.payload_digest,
                attachment_digest=preview.attachment_digest,
                summary_digest=preview.summary_digest,
                authorization=preview.authorization,
                resource_version=preview.resource_version,
                approved_at=self._clock(),
                expires_at=expires_at,
            )
            transaction.put(APPROVALS, ticket_id, asdict(approval), expires_at=expires_at)
            previews.drop(transaction, ticket_id)
            return approval

    def deny(self, *, principal_key: str, ticket_id: str, previews: PreviewRegistry) -> bool:
        """Drop a preview without approving it. Returns whether there was one to drop."""

        with self._state.transaction() as transaction:
            row = transaction.get(PREVIEWS, ticket_id)
            if row is None or row.get("principal_key") != principal_key:
                return False
            transaction.delete(PREVIEWS, ticket_id)
            return True

    def get(self, ticket_id: str) -> Approval | None:
        with self._state.transaction() as transaction:
            row = transaction.get(APPROVALS, ticket_id)
        return _approval_of(row) if row else None

    def require(self, transaction: Transaction, claims: TicketClaims) -> Approval:
        """The approval behind these claims, checked field by field inside a transaction.

        Every field of the ticket is compared, not just the identifier: consent for payload A
        is not consent for payload B even when both belong to the same ticket id.
        """

        row = transaction.get(APPROVALS, claims.ticket_id)
        if row is None:
            raise ApprovalRequired(
                "esta escritura necesita la aprobación de una persona en la superficie humana; "
                "el token del conector no basta"
            )
        approval = _approval_of(row)
        expected = {
            "provider": claims.provider,
            "principal": claims.principal,
            "action": claims.action,
            "scope": claims.scope,
            "resource": claims.resource,
            "payload_digest": claims.payload_digest,
            "attachment_digest": claims.attachment_digest,
            "summary_digest": claims.summary_digest,
            "authorization": claims.authorization,
            "resource_version": claims.resource_version,
        }
        actual = {
            "provider": approval.provider,
            "principal": approval.principal,
            "action": approval.action,
            "scope": approval.scope,
            "resource": approval.resource,
            "payload_digest": approval.payload_digest,
            "attachment_digest": approval.attachment_digest,
            "summary_digest": approval.summary_digest,
            "authorization": approval.authorization,
            "resource_version": approval.resource_version,
        }
        for field, value in expected.items():
            if actual[field] != value:
                raise TicketInvalid(
                    f"la aprobación no corresponde a esta escritura ({field}): pide una nueva"
                )
        if approval.expires_at <= self._clock():
            raise TicketInvalid("la aprobación ha caducado: pide una vista previa nueva")
        return approval

    def consume(self, transaction: Transaction, claims: TicketClaims) -> None:
        """Remove the approval; the ticket's nonce is spent by the ticket authority."""

        if not transaction.delete(APPROVALS, claims.ticket_id):
            raise TicketInvalid("la aprobación ya se consumió")

    def discard(self, transaction: Transaction, claims: TicketClaims) -> None:
        """Drop the approval behind these claims without insisting that it is there.

        Its nonce is spent by the time this is called, so the approval can never be used
        again, whatever happens next. Leaving it listed is worse than dropping it: the human
        surface shows "Aprobadas, esperando al conector" about something nobody can confirm.
        """

        transaction.delete(APPROVALS, claims.ticket_id)

    def revoke(self, *, principal_key: str, ticket_id: str) -> bool:
        """Cancel an unspent approval of one principal. Called from the human surface only."""

        with self._state.transaction() as transaction:
            row = transaction.get(APPROVALS, ticket_id)
            if row is None:
                return False
            if f"{row.get('provider')}/{row.get('principal')}" != principal_key:
                # Only the person who would have confirmed can cancel it.
                return False
            transaction.delete(APPROVALS, ticket_id)
            return True

    def revoke_principal(self, principal_key: str) -> int:
        """Drop every approval of one principal: what "sign out everywhere" means here."""

        removed = 0
        with self._state.transaction() as transaction:
            for ticket_id, row in transaction.items(APPROVALS):
                if f"{row.get('provider')}/{row.get('principal')}" != principal_key:
                    continue
                transaction.delete(APPROVALS, ticket_id)
                removed += 1
            for ticket_id, row in transaction.items(PREVIEWS):
                if row.get("principal_key") != principal_key:
                    continue
                transaction.delete(PREVIEWS, ticket_id)
        return removed

    def pending(self, principal_key: str) -> tuple[Approval, ...]:
        with self._state.transaction() as transaction:
            rows = [
                row
                for _, row in transaction.items(APPROVALS)
                if f"{row.get('provider')}/{row.get('principal')}" == principal_key
            ]
        return tuple(_approval_of(row) for row in rows)


def _preview_of(row: Mapping[str, object]) -> Preview:
    values = dict(row)
    summary = values.pop("summary", {})
    values.pop("principal_key", None)
    return Preview(**{**values, "summary": summary})  # type: ignore[arg-type]


def _approval_of(row: Mapping[str, object]) -> Approval:
    return Approval(**dict(row))  # type: ignore[arg-type]


__all__ = [
    "APPROVALS",
    "PREVIEWS",
    "Approval",
    "ApprovalRegistry",
    "Preview",
    "PreviewRegistry",
    "Revoked",
]
