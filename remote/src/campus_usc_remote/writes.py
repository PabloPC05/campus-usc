"""Remote writes: preview, human approval, and one compare-and-set application.

The order is the contract, and it is not negotiable:

1. **preview** — resolve the action, validate the payload and the attachment set, read the
   resource version, and record a :class:`~campus_usc_remote.approvals.Preview`. Nothing is
   written and no consent exists yet;
2. **approve** — a person, on the human surface, with a cookie session, sees that exact preview
   and agrees. This produces an :class:`~campus_usc_remote.approvals.Approval` that no tool can
   create (:mod:`campus_usc_remote.human`);
3. **execute** — the ticket, the approval, the nonce and the idempotency reservation are
   checked and spent in one transaction, and the version is compared and the write applied
   inside that *same* transaction when the provider shares this state store. A provider that
   mutates elsewhere is never given that promise: the reservation is written as ``unknown``
   before the call, and the mode is chosen by what the provider proves, not by a default.

Two audit findings are closed by that shape rather than by care:

* **time-of-check/time-of-use**: the version a human approved is compared *inside* the same
  transaction that increments it (:meth:`campus_usc_remote.provider.SimulatedWrites.apply`),
  so a second writer in between is a conflict, not a lost update;
* **idempotency without attachments**: the request digest covers the action, the payload
  digest **and** the attachment digest, so replaying a key with a different set of files is a
  conflict instead of a cached "applied" for something nobody approved.

Grants are configuration, not a method: they are fixed when the service is built and cannot be
widened by any request, which is what keeps the tool layer from granting itself permissions.
"""

from __future__ import annotations

import hashlib
import json
import time
from collections.abc import Callable, Mapping, Sequence
from contextlib import suppress
from dataclasses import dataclass
from types import MappingProxyType
from typing import Any, Literal

from .approvals import ApprovalRegistry, Preview, PreviewRegistry
from .attachments import SyntheticAttachment, attachment_digest, validate_attachments
from .audit import AuditFull, AuditTrail
from .contract import Principal, PrincipalNotFound, ProviderError, ResourceNotFound
from .inventory import (
    Action,
    ActionNotRemotely,
    ApprovalRequired,
    Conflict,
    Forbidden,
    IdempotencyConflict,
    PayloadInvalid,
    Revoked,
    TicketInvalid,
    Unavailable,
    UnknownAction,
    WriteError,
    build_resource,
    get_action,
    payload_digest,
    validate_payload,
)
from .provider import RESOURCES
from .state import StateStore, Transaction
from .tickets import TicketAuthority, TicketClaims

# A refusal that means "the request was rejected before anything was written": the caller learns
# the real code and the reservation is released. `Unavailable` is deliberately **not** here — it
# is what `_apply` raises when a provider does not answer at all, and an unanswered call is the
# single case where this surface is not entitled to say what happened to the store behind it.
_CERTAIN_REFUSALS = (
    ActionNotRemotely,
    ApprovalRequired,
    Conflict,
    Forbidden,
    IdempotencyConflict,
    PayloadInvalid,
    ResourceNotFound,
    Revoked,
    TicketInvalid,
    UnknownAction,
)

IDEMPOTENCY = "writes.idempotency"
IDEMPOTENCY_TTL = 24 * 3_600
MAX_IDEMPOTENCY_ROWS = 5_000
# The global ceiling alone lets one tenant fill the store and stop everybody else from writing,
# which is the same finding the audit trail had. Both are enforced.
MAX_IDEMPOTENCY_ROWS_PER_PRINCIPAL = 1_000
_KEY_CHARS = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._:-")
IdempotencyState = Literal["in_flight", "applied", "rejected", "unknown"]


def _canonical(value: Any) -> str:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False, default=str)


def _digest(value: Any) -> str:
    return hashlib.sha256(_canonical(value).encode("utf-8")).hexdigest()


@dataclass(frozen=True, slots=True)
class Grant:
    """What a principal may write. Fixed when the service is built; never widened at runtime."""

    scope: str
    resource_prefix: str
    allow_destructive: bool = False

    def covers(self, *, scope: str, resource: str, destructive: bool) -> bool:
        if scope != self.scope:
            return False
        if destructive and not self.allow_destructive:
            return False
        # A prefix must be explicit. An empty prefix would mean "everything", and that default
        # was one of the findings: a grant with no resource scope is refused at construction.
        if not self.resource_prefix:
            return False
        return resource == self.resource_prefix or resource.startswith(f"{self.resource_prefix}/")


@dataclass(frozen=True, slots=True)
class Reservation:
    decision: Literal["new", "replay", "pending", "unknown"]
    state: IdempotencyState = "in_flight"
    result: Mapping[str, Any] | None = None


class WriteService:
    """The only path from a tool call to a mutation, with consent in the middle."""

    def __init__(
        self,
        *,
        state: StateStore,
        directory: Any,
        provider: Any,
        tickets: TicketAuthority,
        previews: PreviewRegistry,
        approvals: ApprovalRegistry,
        audit: AuditTrail,
        grants: Mapping[str, Sequence[Grant]],
        enabled: bool = True,
        transactional_provider: bool | None = None,
        allow_unverified_writes: bool = False,
        clock: Callable[[], float] = time.time,
    ) -> None:
        self._state = state
        self._directory = directory
        self._provider = provider
        self._tickets = tickets
        self.previews = previews
        self.approvals = approvals
        self.audit = audit
        # Immutable on purpose: `write.grant(...)` does not exist, so no request path can
        # widen its own permissions (the rejected prototype exposed `authorizer.grant`).
        self._grants = MappingProxyType({key: tuple(value) for key, value in grants.items()})
        self._enabled = enabled
        # Atomicity with consent is a property of the *provider*, not a setting: it holds exactly
        # when the provider mutates through this same state store (its `apply` then nests in our
        # transaction). Asking the provider closes the defect an independent review found in the
        # first version of this file, where `transactional_provider=True` was the default and a
        # provider wired to another store produced an applied write that answered "nothing was
        # sent". A caller may still force the other mode; it may not force a promise nobody keeps.
        proved = _shares_state(provider, state)
        if transactional_provider is True and not proved:
            raise ValueError(
                f"{type(provider).__name__} no demuestra escribir en este almacén: "
                "transactional_provider=True prometería una atomicidad que no existe"
            )
        self._transactional_provider = proved and transactional_provider is not False
        if not self._transactional_provider and not allow_unverified_writes:
            # A provider that does not share this store cannot have its writes verified from here:
            # all this surface can do is ask and record the answer. That is a mode for a future
            # reconciliation, not a default, and it is refused loudly instead of being assumed.
            raise ValueError(
                f"{type(provider).__name__} no escribe en este almacén: sin verificación, "
                "las escrituras exigen allow_unverified_writes explícito (no para un despliegue)"
            )
        self._clock = clock
        for principal_key, per_principal in self._grants.items():
            for grant in per_principal:
                if not grant.resource_prefix:
                    raise ValueError(
                        f"el permiso de {principal_key} necesita un resource_prefix explícito"
                    )

    # -- preview ---------------------------------------------------------------------------

    def preview(
        self,
        principal: Principal,
        action_id: str,
        payload: Mapping[str, Any] | None,
        *,
        attachments: Sequence[SyntheticAttachment] | None = None,
    ) -> dict[str, Any]:
        self._require_enabled()
        request_id = self.audit.new_request_id()
        action = get_action(action_id)
        clean = validate_payload(action, payload)
        files = validate_attachments(attachments, allowed=action.attachments)
        resource = build_resource(action, clean)

        fingerprint = self._fingerprint(principal, action, resource)
        version = self._provider.snapshot(principal, resource)
        if version is None:
            self._record(
                request_id=request_id,
                decision="refused",
                provider=principal.provider,
                principal=principal.principal_id,
                action=action.id,
                resource=resource,
                reason="resource_not_owned",
            )
            raise Forbidden("ese recurso no está entre los tuyos")

        summary = self._summary(action, clean, resource, version, files)
        summary_digest = _digest(summary)
        ticket = self._tickets.issue(
            provider=principal.provider,
            principal=principal.principal_id,
            action=action.id,
            scope=action.scope,
            resource=resource,
            payload_digest=payload_digest(action, clean),
            attachment_digest=attachment_digest(files),
            authorization=fingerprint,
            summary_digest=summary_digest,
            resource_version=version,
            destructive=action.destructive,
        )
        record = Preview(
            ticket_id=ticket.ticket_id,
            provider=principal.provider,
            principal=principal.principal_id,
            action=action.id,
            scope=action.scope,
            resource=resource,
            payload_digest=payload_digest(action, clean),
            attachment_digest=attachment_digest(files),
            summary_digest=summary_digest,
            authorization=fingerprint,
            resource_version=version,
            destructive=action.destructive,
            summary=summary,
            expires_at=self._clock() + ticket.expires_in_seconds,
        )
        # The trail comes first: if it refuses, no preview is left behind for a person to find
        # and approve, and the refusal is a code rather than an internal message.
        self._record(
            request_id=request_id,
            decision="previewed",
            provider=principal.provider,
            principal=principal.principal_id,
            action=action.id,
            resource=resource,
            ticket_id=ticket.ticket_id,
            detail={"resource_version": version, "attachments": len(files)},
        )
        self.previews.record(record)
        return {
            "request_id": request_id,
            "confirmation_token": ticket.token,
            "preview_id": ticket.ticket_id,
            "expires_in_seconds": ticket.expires_in_seconds,
            "action": action.id,
            "resource": resource,
            "resource_version": version,
            "destructive": action.destructive,
            "summary": summary,
            "summary_digest": summary_digest,
            "attachment_count": len(files),
            "requires_human_approval": True,
            "approval_surface": "una persona debe aprobarlo en la superficie humana del servidor",
            "confirmation_binds": [
                "principal+provider",
                "action",
                "payload_digest",
                "attachment_digest",
                "resource",
                "resource_version",
                "authorization",
                "expiration",
                "nonce",
            ],
        }

    # -- execute ---------------------------------------------------------------------------

    def execute(
        self,
        principal: Principal,
        action_id: str,
        payload: Mapping[str, Any] | None,
        *,
        confirmation_token: str,
        idempotency_key: str,
        attachments: Sequence[SyntheticAttachment] | None = None,
    ) -> dict[str, Any]:
        self._require_enabled()
        request_id = self.audit.new_request_id()
        action = get_action(action_id)
        clean = validate_payload(action, payload)
        files = validate_attachments(attachments, allowed=action.attachments)
        resource = build_resource(action, clean)
        _check_key(idempotency_key)

        claims = self._tickets.decode(confirmation_token)
        self._check_binding(action, clean, files, resource, claims)
        digest = self._request_digest(action, clean, files, resource)

        # Re-checked here and not only at construction: a provider whose wiring changes after
        # the service was built must not keep the original promise.
        if self._transactional_provider and _shares_state(self._provider, self._state):
            return self._execute_atomically(
                principal=principal,
                action=action,
                payload=clean,
                files=files,
                resource=resource,
                claims=claims,
                digest=digest,
                idempotency_key=idempotency_key,
                request_id=request_id,
            )
        return self._execute_with_reconciliation(
            principal=principal,
            action=action,
            payload=clean,
            files=files,
            resource=resource,
            claims=claims,
            digest=digest,
            idempotency_key=idempotency_key,
            request_id=request_id,
        )

    def _execute_atomically(
        self,
        *,
        principal: Principal,
        action: Action,
        payload: Mapping[str, Any],
        files: Sequence[SyntheticAttachment],
        resource: str,
        claims: TicketClaims,
        digest: str,
        idempotency_key: str,
        request_id: str,
    ) -> dict[str, Any]:
        """Consent, nonce, mutation and settlement in one transaction — or nothing at all.

        This is the shape the audit asked for. The provider mutates through the same state store,
        so its ``apply`` nests into this transaction: a revoke that lands while we are applying
        either happens before (and we refuse) or waits for the commit (and finds nothing to
        revoke). A failure rolls back the nonce, the approval and the idempotency reservation
        together, so a conflict is not a dead end and cannot leave "revoked" and "applied" true
        at the same time.
        """

        with self._state.transaction() as transaction:
            reservation = self._reserve(transaction, principal, action, idempotency_key, digest)
            if reservation.decision == "replay":
                self._audit(
                    request_id,
                    principal,
                    action,
                    resource,
                    "replayed",
                    reason=str(reservation.state),
                    ticket_id=claims.ticket_id,
                    idempotency_key=idempotency_key,
                )
                replayed = dict(reservation.result or {})
                replayed["replayed"] = True
                return replayed
            if reservation.decision == "pending":
                raise Conflict("hay otra ejecución en curso con esta idempotency_key")
            if reservation.decision == "unknown":
                return self._unknown(
                    request_id=request_id,
                    principal=principal,
                    action=action,
                    resource=resource,
                    claims=claims,
                    idempotency_key=idempotency_key,
                )
            self._require_consent(transaction, principal, action, resource, claims)
            result = self._apply(
                principal=principal,
                action_id=action.id,
                resource=resource,
                payload=payload,
                attachments=files,
                expected_version=claims.resource_version,
            )
            self._verify_mutation(transaction, resource, result, claims.resource_version)
            self.approvals.consume(transaction, claims)
            self.previews.drop(transaction, claims.ticket_id)
            detail = self._detail(principal, action, resource, result, request_id, idempotency_key)
            self._settle(transaction, principal, action, idempotency_key, "applied", detail)
            # Inside the transaction on purpose: if the trail is full, the write goes back with
            # it. An applied mutation nobody can trace is the one thing this surface must not do.
            self._audit(
                request_id,
                principal,
                action,
                resource,
                "applied",
                ticket_id=claims.ticket_id,
                idempotency_key=idempotency_key,
                detail={"resource_version": result.version},
            )
        return detail | {"replayed": False}

    def _execute_with_reconciliation(
        self,
        *,
        principal: Principal,
        action: Action,
        payload: Mapping[str, Any],
        files: Sequence[SyntheticAttachment],
        resource: str,
        claims: TicketClaims,
        digest: str,
        idempotency_key: str,
        request_id: str,
    ) -> dict[str, Any]:
        """The same flow for a provider that mutates outside our transaction.

        Here the outcome can genuinely be unknown, so the reservation is written as ``unknown``
        *before* the provider is touched and settled after. An interrupted call leaves it in
        ``unknown`` on purpose: a retry answers ``do_not_retry`` instead of applying a second
        time, and only a reconciliation against the provider can move it forward.
        """

        with self._state.transaction() as transaction:
            reservation = self._reserve(transaction, principal, action, idempotency_key, digest)
            if reservation.decision == "replay":
                replayed = dict(reservation.result or {})
                replayed["replayed"] = True
                return replayed
            if reservation.decision == "pending":
                raise Conflict("hay otra ejecución en curso con esta idempotency_key")
            if reservation.decision == "unknown":
                return self._unknown(
                    request_id=request_id,
                    principal=principal,
                    action=action,
                    resource=resource,
                    claims=claims,
                    idempotency_key=idempotency_key,
                )
            self._require_consent(transaction, principal, action, resource, claims)
            self._mark_unknown(transaction, principal, action, idempotency_key)

        try:
            result = self._apply(
                principal=principal,
                action_id=action.id,
                resource=resource,
                payload=payload,
                attachments=files,
                expected_version=claims.resource_version,
            )
        except _CERTAIN_REFUSALS:
            # A refusal that means "the request was rejected before anything was written" is a
            # **certain** non-write. Two things follow, and both were wrong before: the refusal
            # travels as itself — which is what the atomic mode already does with the same code —
            # and the reservation disappears, because a key marked `unknown` for a write that
            # certainly did not happen is poisoned for 24 hours and tells the connector the one
            # thing it must not be told here ("it may have happened"). The confirmation is spent
            # by now, so it goes with it: the caller needs a new preview, not a stranded one.
            self._release(principal, action, idempotency_key, claims)
            raise
        except Exception:
            # The provider did not answer for itself — or answered something that is not a
            # write — and here that is not a 503: the reservation is already `unknown`, so the
            # honest answer is "do not retry" rather than an error that invites one. Its message
            # never travels: `_unknown` is built from our own codes.
            return self._unknown(
                request_id=request_id,
                principal=principal,
                action=action,
                resource=resource,
                claims=claims,
                idempotency_key=idempotency_key,
            )
        try:
            self._require_advanced(claims, result)
            detail = self._detail(principal, action, resource, result, request_id, idempotency_key)
            with self._state.transaction() as transaction:
                self.approvals.consume(transaction, claims)
                self.previews.drop(transaction, claims.ticket_id)
                self._settle(transaction, principal, action, idempotency_key, "applied", detail)
                self._audit(
                    request_id,
                    principal,
                    action,
                    resource,
                    "applied",
                    ticket_id=claims.ticket_id,
                    idempotency_key=idempotency_key,
                    detail={"resource_version": result.version},
                )
        except Exception:
            # Anything at all after the call — a version that did not advance, a settle that
            # failed, a trail that cannot record — leaves one true answer: the outcome is
            # unknown to us, and the client must not retry. A 500 here would invite exactly that.
            return self._unknown(
                request_id=request_id,
                principal=principal,
                action=action,
                resource=resource,
                claims=claims,
                idempotency_key=idempotency_key,
            )
        return detail | {"replayed": False}

    def _verify_mutation(
        self,
        transaction: Transaction,
        resource: str,
        result: Any,
        approved_version: int | None,
    ) -> None:
        """Check that the provider mutated **this** store, as it declared it would.

        A provider that declares this state store and writes somewhere else is the residual case
        a declaration cannot catch, so it is caught here: the version the provider reports must
        be the version this transaction sees. If it is not, nothing of ours commits and the caller
        is told the write was not applied.
        """

        claimed = getattr(result, "version", None)
        row = transaction.get(_resource_bucket(self._provider), resource)
        seen = None if row is None else int(row.get("version", 0))
        # Three conditions, and each was a hole on its own: the provider has to report a version,
        # the store has to show that same version, and it has to be *later* than the one a person
        # approved. Without the last one, a provider that reports the version the store already
        # had — because it wrote somewhere else — passes as if it had written here.
        # Exactly one version later, and no other answer: the contract's `apply` is a
        # compare-and-set from the approved version, so `approved + 1` is what a write looks like,
        # a jump means the provider changed more than it was asked, and the same number means it
        # did not write here at all.
        expected_next = None if approved_version is None else int(approved_version) + 1
        unchanged = expected_next is None or seen is None or seen != expected_next
        if claimed is None or unchanged or seen != int(claimed):
            raise Unavailable(
                "el proveedor no escribió en el almacén que declaró: "
                "la escritura no se da por hecha"
            )

    def _require_advanced(self, claims: TicketClaims, result: Any) -> None:
        """The one thing a remote provider can still be held to: the version it reports.

        Nothing here can prove that a provider outside our store wrote anything — that is a limit
        of this mode, said in ``README.md`` and gated by ``allow_unverified_writes``. What it can
        refuse is an answer that contradicts the compare-and-set it was given.
        """

        claimed = getattr(result, "version", None)
        approved = claims.resource_version
        if approved is None or claimed is None or int(claimed) != int(approved) + 1:
            raise Unavailable(
                "el proveedor no confirmó un avance de una versión: el resultado no se afirma"
            )

    def _require_consent(
        self,
        transaction: Transaction,
        principal: Principal,
        action: Action,
        resource: str,
        claims: TicketClaims,
    ) -> None:
        self._tickets.require_live(transaction, claims, principal.key)
        self.approvals.require(transaction, claims)
        fingerprint = self._fingerprint(principal, action, resource)
        if fingerprint != claims.authorization:
            raise Forbidden(
                "los permisos que autorizaron la vista previa cambiaron: pide una nueva"
            )
        self._tickets.spend(transaction, claims)

    def _detail(
        self,
        principal: Principal,
        action: Action,
        resource: str,
        result: Any,
        request_id: str,
        idempotency_key: str,
    ) -> dict[str, Any]:
        return {
            "applied": True,
            "action": action.id,
            "resource": resource,
            "resource_version": result.version,
            "idempotency_key": idempotency_key,
            "request_id": request_id,
            "provider": self._provider.provider_id,
            "content_is_untrusted": True,
        }

    def _release(
        self,
        principal: Principal,
        action: Action,
        key: str,
        claims: TicketClaims,
    ) -> None:
        """Undo what a *certain* non-write left behind: the reservation and the spent consent.

        Only called when the provider refused with a declared code, so there is nothing to
        reconcile: no row of ours was written, and the same key must be usable again.
        """

        identifier = self._idempotency_id(principal, action, key)
        with self._state.transaction() as transaction:
            transaction.delete(IDEMPOTENCY, identifier)
            self.approvals.discard(transaction, claims)
            self.previews.drop(transaction, claims.ticket_id)

    def _discard_consent(self, claims: TicketClaims) -> None:
        """Drop an approval that is already spent, so it stops being offered to a person."""

        with suppress(Exception), self._state.transaction() as transaction:
            self.approvals.discard(transaction, claims)
            self.previews.drop(transaction, claims.ticket_id)

    def _mark_unknown(
        self,
        transaction: Transaction,
        principal: Principal,
        action: Action,
        key: str,
    ) -> None:
        identifier = self._idempotency_id(principal, action, key)
        row = transaction.get(IDEMPOTENCY, identifier) or {}
        transaction.put(
            IDEMPOTENCY,
            identifier,
            {
                "digest": row.get("digest", ""),
                "state": "unknown",
                "updated_at": self._clock(),
            },
            expires_at=self._clock() + IDEMPOTENCY_TTL,
        )

    # -- revocation and inspection ---------------------------------------------------------

    def cancel(self, principal: Principal, ticket_id: str) -> bool:
        """Cancel one's own pending confirmation before it is used."""

        if not isinstance(ticket_id, str) or not ticket_id:
            return False
        open_tickets = self._tickets.open_tickets(principal.key)
        if ticket_id not in open_tickets:
            return False
        revoked = self._tickets.revoke(ticket_id)
        with self._state.transaction() as transaction:
            transaction.delete("writes.previews", ticket_id)
        return revoked

    def pending(self, principal: Principal) -> tuple[Preview, ...]:
        return self.previews.pending(principal.key)

    def revoke_principal(self, principal: Principal) -> int:
        """Sign out everywhere for writes: tickets, previews and approvals go together."""

        revoke_all = self._tickets.revoke_principal(principal.key)
        return revoke_all + self.approvals.revoke_principal(principal.key)

    # -- internals -------------------------------------------------------------------------

    def _require_enabled(self) -> None:
        if not self._enabled:
            raise Unavailable(
                "las escrituras remotas están deshabilitadas: no hay superficie de aprobación "
                "humana configurada"
            )

    def _record(self, **fields: Any) -> None:
        """Audit one decision, or refuse. A write nobody can trace is a write we do not make.

        The trail raises :class:`~campus_usc_remote.audit.AuditFull` when a cap is reached; that
        becomes a stable ``writes_not_available`` refusal instead of an internal message reaching
        the caller (and therefore the model).
        """

        try:
            self.audit.record(**fields)
        except AuditFull as exc:
            raise Unavailable(
                "esta superficie no puede dejar constancia de la operación: se rechaza"
            ) from exc

    def _apply(self, **fields: Any) -> Any:
        """Call the provider, keeping its refusals and containing everything else.

        A provider's own exception message is internal: it can quote a row, a host or a file. So
        a failure that is not a declared refusal is reported as "no confirmation of the result"
        with a stable code, and the original travels as the cause for whoever reads the log.
        """

        try:
            return self._provider.apply(**fields)
        except (WriteError, ProviderError):
            raise
        except Exception as exc:
            raise Unavailable(
                "el proveedor no confirmó la escritura: el resultado no se puede afirmar"
            ) from exc

    def _fingerprint(self, principal: Principal, action: Action, resource: str) -> str:
        grants = self._grants.get(principal.key, ())
        if not any(
            grant.covers(scope=action.scope, resource=resource, destructive=action.destructive)
            for grant in grants
        ):
            raise Forbidden("no hay permiso para esta acción sobre este recurso")
        return _digest(
            {
                "principal": principal.key,
                "scope": action.scope,
                "resource": resource,
                "grants": sorted(f"{grant.scope}|{grant.resource_prefix}" for grant in grants),
                "destructive": action.destructive,
            }
        )

    def _check_binding(
        self,
        action: Action,
        payload: Mapping[str, Any],
        attachments: Sequence[SyntheticAttachment],
        resource: str,
        claims: TicketClaims,
    ) -> None:
        if claims.action != action.id:
            raise TicketInvalid("la confirmación es de otra acción")
        if claims.resource != resource:
            raise TicketInvalid("la confirmación es de otro recurso")
        if claims.payload_digest != payload_digest(action, payload):
            raise TicketInvalid("la confirmación es de otro contenido")
        if claims.attachment_digest != attachment_digest(attachments):
            raise TicketInvalid("la confirmación es de otro conjunto de adjuntos")
        if claims.destructive != action.destructive:
            raise TicketInvalid("la confirmación no coincide en si la acción es destructiva")

    def _request_digest(
        self,
        action: Action,
        payload: Mapping[str, Any],
        attachments: Sequence[SyntheticAttachment],
        resource: str,
    ) -> str:
        """The identity of a request: attachments included, or a replay lies about them."""

        return _digest(
            {
                "action": action.id,
                "payload": payload_digest(action, payload),
                "attachments": attachment_digest(attachments),
                "resource": resource,
            }
        )

    def _idempotency_id(self, principal: Principal, action: Action, key: str) -> str:
        return f"{principal.key}|{action.id}|{key}"

    def _reserve(
        self,
        transaction: Transaction,
        principal: Principal,
        action: Action,
        key: str,
        digest: str,
    ) -> Reservation:
        identifier = self._idempotency_id(principal, action, key)
        row = transaction.get(IDEMPOTENCY, identifier)
        now = self._clock()
        if row is None:
            if transaction.count(IDEMPOTENCY) >= MAX_IDEMPOTENCY_ROWS:
                # Never evict: an `unknown` row that disappears is a write that can happen twice.
                raise IdempotencyConflict(
                    "el almacén de idempotencia está lleno: no se acepta una escritura nueva"
                )
            prefix = f"{principal.key}|"
            mine = sum(
                1
                for identifier, _ in transaction.items(IDEMPOTENCY)
                if identifier.startswith(prefix)
            )
            if mine >= MAX_IDEMPOTENCY_ROWS_PER_PRINCIPAL:
                # The same reasoning as the audit trail's per-principal cap: a shared ceiling
                # would let one tenant spend the quota and refuse everybody else's writes.
                raise IdempotencyConflict(
                    "este principal ha agotado su cuota de escrituras sin caducar"
                )
            transaction.put(
                IDEMPOTENCY,
                identifier,
                {"digest": digest, "state": "in_flight", "updated_at": now},
                expires_at=now + IDEMPOTENCY_TTL,
            )
            return Reservation("new")
        if row.get("digest") != digest:
            # The digest covers the attachments too, so "same key, other files" lands here
            # instead of replaying a write nobody approved.
            raise IdempotencyConflict(
                "esta idempotency_key ya se usó para otra escritura: usa una clave nueva"
            )
        state = str(row.get("state", "in_flight"))
        if state == "in_flight":
            return Reservation("pending")
        if state == "unknown":
            return Reservation("unknown", "unknown", row.get("result") or {})
        return Reservation("replay", state, row.get("result") or {})

    def _settle(
        self,
        transaction: Transaction,
        principal: Principal,
        action: Action,
        key: str,
        state: IdempotencyState,
        result: Mapping[str, Any],
    ) -> None:
        identifier = self._idempotency_id(principal, action, key)
        row = transaction.get(IDEMPOTENCY, identifier) or {}
        transaction.put(
            IDEMPOTENCY,
            identifier,
            {
                "digest": row.get("digest", ""),
                "state": state,
                "result": dict(result),
                "updated_at": self._clock(),
            },
            expires_at=self._clock() + IDEMPOTENCY_TTL,
        )

    def _unknown(
        self,
        *,
        request_id: str,
        principal: Principal,
        action: Action,
        resource: str,
        claims: TicketClaims,
        idempotency_key: str,
    ) -> dict[str, Any]:
        # The trail may be what failed us in the first place. The client still gets the one answer
        # that matters here — do not retry — because a 503 would invite the retry that `unknown`
        # exists to prevent. Nothing of the provider is logged from here: the row is precisely
        # what the trail could not write.
        #
        # The consent is spent by the time we are here, so it is dropped: an approval whose nonce
        # is gone can never be confirmed, and listing it asks a person for an answer that no
        # longer exists.
        self._discard_consent(claims)
        with suppress(Unavailable):
            self._audit(
                request_id,
                principal,
                action,
                resource,
                "outcome_unknown",
                reason="do_not_retry",
                ticket_id=claims.ticket_id,
                idempotency_key=idempotency_key,
            )
        return {
            "applied": False,
            "outcome": "unknown",
            "do_not_retry": True,
            "resource": resource,
            "idempotency_key": idempotency_key,
            "request_id": request_id,
            "content_is_untrusted": True,
        }

    def _summary(
        self,
        action: Action,
        payload: Mapping[str, Any],
        resource: str,
        version: int,
        attachments: Sequence[SyntheticAttachment],
    ) -> dict[str, Any]:
        return {
            "action": action.id,
            "resource": resource,
            "resource_version": version,
            "destructive": action.destructive,
            "fields": dict(payload),
            "text_bytes": sum(
                len(str(value).encode("utf-8"))
                for key, value in payload.items()
                if isinstance(value, str)
            ),
            "attachments": [item.describe() for item in attachments],
            "content_is_untrusted": True,
        }

    def _audit(
        self,
        request_id: str,
        principal: Principal,
        action: Action,
        resource: str,
        decision: str,
        *,
        reason: str = "",
        ticket_id: str = "",
        idempotency_key: str = "",
        detail: Mapping[str, Any] | None = None,
    ) -> None:
        self._record(
            request_id=request_id,
            decision=decision,
            provider=principal.provider,
            principal=principal.principal_id,
            action=action.id,
            resource=resource,
            reason=reason,
            ticket_id=ticket_id,
            idempotency_key=idempotency_key,
            detail=detail,
        )


def _resource_bucket(provider: Any) -> str:
    """The bucket a provider keeps its resource versions in; used to verify its own claim."""

    return str(getattr(provider, "resources_bucket", RESOURCES))


def _shares_state(provider: Any, state: StateStore) -> bool:
    """Whether the provider proves it mutates inside this store's transactions.

    The question is asked of the provider, never assumed: an object that does not declare a store
    is treated as remote, which is the safe side of the mistake.
    """

    return getattr(provider, "state_store", None) is state


def _check_key(key: str) -> None:
    if (
        not isinstance(key, str)
        or not 8 <= len(key) <= 128
        or any(char not in _KEY_CHARS for char in key)
    ):
        raise PayloadInvalid(
            "idempotency_key debe tener entre 8 y 128 caracteres de [A-Za-z0-9._:-]"
        )


def grants_from_config(
    principals: Sequence[Principal], *, prefixes: Mapping[str, str] | None = None
) -> dict[str, tuple[Grant, ...]]:
    """Default grants for the synthetic principals: one prefix each, no wildcards.

    A deployment writes this map itself. Nothing in the request path can extend it, and a grant
    without a resource prefix is refused at construction instead of silently covering
    everything.
    """

    from . import fixtures

    result: dict[str, tuple[Grant, ...]] = {}
    for principal in principals:
        resources = fixtures.writable_resource_ids(principal.principal_id)
        if not resources:
            continue
        prefixes_for_principal = (prefixes or {}).get(principal.key)
        if prefixes_for_principal:
            result[principal.key] = (
                Grant(
                    scope="campus.escritura",
                    resource_prefix=prefixes_for_principal,
                    allow_destructive=True,
                ),
            )
            continue
        result[principal.key] = tuple(
            Grant(
                scope="campus.escritura",
                resource_prefix=resource,
                allow_destructive=True,
            )
            for resource in resources
        )
    return result


__all__ = [
    "IDEMPOTENCY",
    "Grant",
    "Reservation",
    "WriteService",
    "grants_from_config",
    "ApprovalRequired",
    "Conflict",
    "Revoked",
    "TicketInvalid",
    "UnknownAction",
    "Unavailable",
    "PrincipalNotFound",
]
