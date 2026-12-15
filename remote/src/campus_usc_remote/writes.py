"""Remote writes: preview, human approval, and one compare-and-set application.

The order is the contract, and it is not negotiable:

1. **preview** — resolve the action, validate the payload and the attachment set, read the
   resource version, and record a :class:`~campus_usc_remote.approvals.Preview`. Nothing is
   written and no consent exists yet;
2. **approve** — a person, on the human surface, with a cookie session, sees that exact preview
   and agrees. This produces an :class:`~campus_usc_remote.approvals.Approval` that no tool can
   create (:mod:`campus_usc_remote.human`);
3. **execute** — the ticket, the approval, the nonce and the idempotency reservation are
   checked and spent in one transaction, and only then is the version compared and the write
   applied inside a second transaction that reads and writes the same row.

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
from dataclasses import dataclass
from types import MappingProxyType
from typing import Any, Literal

from .approvals import ApprovalRegistry, Preview, PreviewRegistry
from .attachments import SyntheticAttachment, attachment_digest, validate_attachments
from .audit import AuditTrail
from .contract import Principal, PrincipalNotFound, ProviderError
from .inventory import (
    Action,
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
from .state import StateStore, Transaction
from .tickets import TicketAuthority, TicketClaims

IDEMPOTENCY = "writes.idempotency"
IDEMPOTENCY_TTL = 24 * 3_600
MAX_IDEMPOTENCY_ROWS = 5_000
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
            self.audit.record(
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
        self.previews.record(record)
        self.audit.record(
            request_id=request_id,
            decision="previewed",
            provider=principal.provider,
            principal=principal.principal_id,
            action=action.id,
            resource=resource,
            ticket_id=ticket.ticket_id,
            detail={"resource_version": version, "attachments": len(files)},
        )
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
            # Consent and single use, verified and reserved in the same transaction that will
            # be rolled back if the compare-and-set below finds a newer version.
            self._tickets.require_live(transaction, claims, principal.key)
            self.approvals.require(transaction, claims)
            fingerprint = self._fingerprint(principal, action, resource)
            if fingerprint != claims.authorization:
                raise Forbidden(
                    "los permisos que autorizaron la vista previa cambiaron: pide una nueva"
                )
            self._tickets.spend(transaction, claims)

        try:
            result = self._provider.apply(
                principal,
                action_id=action.id,
                resource=resource,
                payload=clean,
                attachments=files,
                expected_version=claims.resource_version,
            )
        except BaseException as exc:
            # Nothing was written, so the nonce goes back and the key stays usable: a conflict
            # must not burn the confirmation nor turn a retry into a dead end.
            with self._state.transaction() as transaction:
                self._tickets.release(transaction, claims)
                transaction.delete(
                    IDEMPOTENCY, self._idempotency_id(principal, action, idempotency_key)
                )
            if isinstance(exc, WriteError):
                raise
            if isinstance(exc, ProviderError):
                # A provider refusal is a policy answer, not an outage: map it without
                # inventing a new code and without echoing the provider's message.
                raise Forbidden("ese recurso no está entre los tuyos") from exc
            raise Unavailable("el proveedor no respondió: no se aplicó nada") from exc

        detail = {
            "applied": True,
            "action": action.id,
            "resource": resource,
            "resource_version": result.version,
            "idempotency_key": idempotency_key,
            "request_id": request_id,
            "provider": self._provider.provider_id,
            "content_is_untrusted": True,
        }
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
        return detail | {"replayed": False}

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
        self.audit.record(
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
