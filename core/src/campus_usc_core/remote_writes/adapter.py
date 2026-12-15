"""The remote-write adapter: preview, confirm, execute — never touch Moodle directly.

The adapter is a *policy* layer, not a second engine.  It knows nothing about Moodle
calls: the action table names the engine coroutine, and the provider performs it.  What
the adapter adds is the part that only a remote, multi-principal surface needs:

======================  =======================================================
requirement             where it lives
======================  =======================================================
inventory               ``inventory.ACTIONS`` (checked against the engine)
explicit confirmation   ``Approval`` with a ``user_direct`` channel, digest of
                        the summary the server produced
principal binding       ticket claims, re-checked at execution
exact action + payload  payload digest over the canonical payload
stable resource         ``build_resource`` (identifiers only, never titles)
expiration              ``TicketAuthority`` TTL (30–300 s)
single-use nonce        ``consume`` before the provider is touched
idempotency             ``IdempotencyStore`` keyed by principal + action + key
granular authorization  ``AuthorizationService`` scope + resource prefix
concurrency             ``ResourceLocks`` per principal and resource, plus the
                        resource version seen at preview
revocation              ``revoke``/``revoke_principal`` and the grants fingerprint
uncertain result        ``outcome="unknown"`` with ``do_not_retry`` and an
                        explicit ``reconcile``
======================  =======================================================

The confirmation is independent of untrusted content by construction: the token is
minted by the server, signed with a key the caller never sees, and its claims hold
identifiers and digests only.  A forum post, a course name or an assignment description
can be replayed into a prompt as often as it wants; none of them can produce a signature
or a matching summary digest.
"""

from __future__ import annotations

import hashlib
import json
import time
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from typing import Any

from .attachments import (
    AttachmentQuota,
    SyntheticAttachment,
    attachment_digest,
    validate_attachments,
)
from .audit import AuditTrail
from .concurrency import ResourceLocks
from .errors import (
    AuthorizationChanged,
    ConfirmationError,
    IdempotencyConflict,
    PermissionDenied,
    RealWritesDisabled,
    ResourceConflict,
)
from .idempotency import IdempotencyStore
from .inventory import (
    RemoteAction,
    build_resource,
    describe_inventory,
    get_action,
    payload_digest,
    require_available,
    validate_payload,
)
from .principal import AuthorizationService, Principal
from .provider import (
    ProviderDenied,
    ProviderRejected,
    SimulatedWriteProvider,
)
from .tickets import TicketAuthority, TicketClaims

#: Channels a confirmation may arrive through.  Anything else — text returned by a
#: course, a scraped page, an attachment, a model's own guess — is refused by name so
#: the refusal is legible in the audit trail.
USER_APPROVAL_CHANNEL = "user_direct"
UNTRUSTED_APPROVAL_CHANNELS = frozenset(
    {"content", "resource_text", "attachment", "web", "model", "tool_output"}
)

MAX_EXCERPT_CHARS = 280

#: Informational: the adapter refuses any provider that is not the simulated class, so
#: enabling real writes needs a reviewed change here and not a configuration flag.
REAL_WRITES_ENABLED = False


@dataclass(frozen=True, slots=True)
class Approval:
    """Proof that a human saw the server's summary and said yes.

    ``shown_digest`` is the digest of the summary the surface rendered; it is not a
    secret, it is evidence that the text the human approved is the text the server
    produced.
    """

    channel: str
    confirmation_id: str
    shown_digest: str


def _canonical(value: Any) -> bytes:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode(
        "utf-8"
    )


def _sha256(value: Any) -> str:
    return hashlib.sha256(_canonical(value)).hexdigest()


class RemoteWriteAdapter:
    """Confirm-and-execute for one simulated campus; real writes are refused."""

    def __init__(
        self,
        provider: SimulatedWriteProvider,
        *,
        authorizer: AuthorizationService | None = None,
        tickets: TicketAuthority | None = None,
        idempotency: IdempotencyStore | None = None,
        locks: ResourceLocks | None = None,
        audit: AuditTrail | None = None,
        quota: AttachmentQuota | None = None,
        clock: Callable[[], float] = time.time,
    ) -> None:
        if type(provider) is not SimulatedWriteProvider:
            raise RealWritesDisabled(
                "El adaptador de escrituras remotas solo acepta SimulatedWriteProvider. "
                "Habilitar el Campus real requiere revisión de seguridad y un cambio "
                "revisado en este módulo."
            )
        self._provider = provider
        self._authorizer = authorizer or AuthorizationService(clock)
        self._tickets = tickets or TicketAuthority(clock=clock)
        self._idempotency = idempotency or IdempotencyStore(clock)
        self._locks = locks or ResourceLocks()
        self._audit = audit or AuditTrail(clock=clock)
        self._quota = quota or AttachmentQuota()
        self._clock = clock

    # -- introspection ------------------------------------------------------------
    @property
    def audit(self) -> AuditTrail:
        return self._audit

    @property
    def tickets(self) -> TicketAuthority:
        return self._tickets

    @property
    def authorizer(self) -> AuthorizationService:
        return self._authorizer

    @staticmethod
    def inventory() -> list[dict[str, Any]]:
        return describe_inventory()

    def describe(self) -> dict[str, Any]:
        return {
            "provider": self._provider.name,
            "real_writes_enabled": REAL_WRITES_ENABLED,
            "ticket_ttl_seconds": self._tickets.ttl_seconds,
            "actions": len(describe_inventory()),
            "remotely_available": sum(
                1 for item in describe_inventory() if item["available_remotely"]
            ),
        }

    # -- preview ------------------------------------------------------------------
    async def preview(
        self,
        principal: Principal,
        action_id: str,
        payload: Mapping[str, Any],
        *,
        attachments: Sequence[SyntheticAttachment] | None = None,
    ) -> dict[str, Any]:
        """Describe the write the caller is about to confirm; nothing is written."""

        request_id = self._audit.new_request_id()
        action = require_available(get_action(action_id))
        clean = validate_payload(action, payload)
        files = validate_attachments(
            attachments,
            allowed=action.attachments,
            quota_remaining=self._quota.remaining(principal.key),
        )
        resource = build_resource(action, clean)

        try:
            fingerprint = self._authorizer.require(principal, action, resource)
        except PermissionDenied as exc:
            self._deny(request_id, principal, action, resource, exc.code, str(exc))
            raise

        if not await self._provider.permission(resource):
            self._deny(request_id, principal, action, resource, "provider_denied", "sin permiso")
            raise ProviderDenied(
                "El Campus no permite esta acción sobre este recurso con tu cuenta."
            )
        version = await self._provider.version(resource)
        if version is None:
            self._deny(request_id, principal, action, resource, "resource_unknown", "")
            raise ProviderDenied(
                f"El recurso {resource} no está visible para este principal en el Campus."
            )

        summary = self._summary(action, clean, resource, version, files)
        summary_digest = _sha256(summary)
        ticket = self._tickets.issue(
            principal,
            action=action.id,
            scope=action.scope,
            resource=resource,
            payload_digest=payload_digest(action, clean),
            attachment_digest=attachment_digest(files) if files else "",
            authorization=fingerprint,
            summary_digest=summary_digest,
            resource_version=version,
            destructive=action.destructive,
        )
        self._audit.record(
            request_id=request_id,
            tenant=principal.tenant,
            subject=principal.subject,
            action=action.id,
            resource=resource,
            decision="previewed",
            ticket_id=ticket.ticket_id,
            summary_digest=summary_digest,
            detail={"resource_version": version, "attachments": len(files)},
        )
        return {
            "request_id": request_id,
            "preview_id": ticket.ticket_id,
            "confirmation_token": ticket.token,
            "expires_in_seconds": ticket.expires_in_seconds,
            "requires_confirmation": True,
            "action": action.id,
            "scope": action.scope,
            "resource": resource,
            "resource_version": version,
            "destructive": action.destructive,
            "summary": summary,
            "summary_digest": summary_digest,
            "attachment_count": len(files),
            "confirmation_binds": [
                "principal",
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

    # -- execute ------------------------------------------------------------------
    async def execute(
        self,
        principal: Principal,
        action_id: str,
        payload: Mapping[str, Any],
        *,
        confirmation_token: str,
        approval: Approval,
        idempotency_key: str,
        attachments: Sequence[SyntheticAttachment] | None = None,
    ) -> dict[str, Any]:
        """Spend a confirmation and perform the write at most once."""

        request_id = self._audit.new_request_id()
        action = require_available(get_action(action_id))
        clean = validate_payload(action, payload)
        files = validate_attachments(
            attachments,
            allowed=action.attachments,
            quota_remaining=self._quota.remaining(principal.key),
        )
        resource = build_resource(action, clean)

        claims = self._tickets.verify(principal, confirmation_token)
        self._check_binding(action, clean, files, resource, claims)
        self._check_approval(approval, claims)

        reservation = self._idempotency.reserve(
            principal, action.id, idempotency_key, payload_digest(action, clean)
        )
        if reservation.decision == "replay":
            entry = reservation.entry
            state = entry.state if entry else "applied"
            replayed = self._response(
                request_id=request_id,
                action=action,
                resource=resource,
                resource_version=claims.resource_version,
                idempotency_key=idempotency_key,
                outcome="applied" if state == "applied" else "rejected",
                applied=state == "applied",
                replayed=True,
                detail=(entry.result if entry else None) or {},
            )
            self._audit.record(
                request_id=request_id,
                tenant=principal.tenant,
                subject=principal.subject,
                action=action.id,
                resource=resource,
                decision="replayed",
                reason=state,
                ticket_id=claims.ticket_id,
                idempotency_key=idempotency_key,
                detail={"state": state},
            )
            return replayed
        if reservation.decision == "pending":
            raise ResourceConflict(
                "Hay otra ejecución en curso con esta idempotency_key. No se envió nada nuevo."
            )
        if reservation.decision == "unknown":
            return self._unknown(
                principal=principal,
                request_id=request_id,
                action=action,
                resource=resource,
                resource_version=claims.resource_version,
                idempotency_key=idempotency_key,
                reason="Ya hubo un intento con resultado incierto para esta clave.",
                ticket_id=claims.ticket_id,
            )

        touched = False
        try:
            try:
                fingerprint = self._authorizer.require(principal, action, resource)
            except PermissionDenied as exc:
                raise AuthorizationChanged(
                    "Los permisos que autorizaron la vista previa cambiaron o se "
                    "revocaron. Solicita una nueva vista previa."
                ) from exc
            if fingerprint != claims.authorization:
                raise AuthorizationChanged(
                    "Los permisos que autorizaron la vista previa cambiaron o se "
                    "revocaron. Solicita una nueva vista previa."
                )
            if not await self._provider.permission(resource):
                raise ProviderDenied(
                    "El Campus ya no permite esta acción sobre este recurso con tu cuenta."
                )
            current = await self._provider.version(resource)
            if current != claims.resource_version:
                raise ResourceConflict(
                    "El recurso cambió desde la vista previa. Vuelve a revisarla antes de "
                    "confirmar: no se envió nada."
                )

            async with self._locks.hold(principal, resource):
                self._tickets.consume(claims)
                touched = True
                try:
                    result = await self._provider.execute(
                        action=action,
                        resource=resource,
                        payload=clean,
                        attachments=files,
                        idempotency_key=idempotency_key,
                    )
                except (ProviderDenied, ProviderRejected) as exc:
                    self._idempotency.settle(
                        principal,
                        action.id,
                        idempotency_key,
                        state="rejected",
                        result={"code": exc.code, "message": str(exc), "resource": resource},
                        reason=exc.code,
                    )
                    self._audit.record(
                        request_id=request_id,
                        tenant=principal.tenant,
                        subject=principal.subject,
                        action=action.id,
                        resource=resource,
                        decision="rejected",
                        reason=exc.code,
                        ticket_id=claims.ticket_id,
                        idempotency_key=idempotency_key,
                    )
                    raise
                except Exception as exc:
                    self._idempotency.settle(
                        principal,
                        action.id,
                        idempotency_key,
                        state="unknown",
                        result={"resource": resource},
                        reason=type(exc).__name__,
                    )
                    return self._unknown(
                        principal=principal,
                        request_id=request_id,
                        action=action,
                        resource=resource,
                        resource_version=await self._provider.version(resource),
                        idempotency_key=idempotency_key,
                        reason=str(exc) or "Sin respuesta del proveedor.",
                        ticket_id=claims.ticket_id,
                    )
        except BaseException:
            if not touched:
                self._idempotency.release(principal, action.id, idempotency_key)
            raise

        if files:
            self._quota.consume(principal.key, sum(item.size for item in files))
        outcome = "duplicate" if result.duplicate else "applied"
        detail = {
            "engine_method": action.engine_method,
            "resource": resource,
            "applied": result.applied,
            "duplicate": result.duplicate,
            "resource_version": result.resource_version,
            "provider": result.detail,
            "content_is_untrusted": True,
        }
        self._idempotency.settle(
            principal,
            action.id,
            idempotency_key,
            state="applied" if result.applied else "rejected",
            result=detail,
            reason=outcome,
        )
        self._audit.record(
            request_id=request_id,
            tenant=principal.tenant,
            subject=principal.subject,
            action=action.id,
            resource=resource,
            decision="applied" if result.applied else "rejected",
            reason=outcome,
            ticket_id=claims.ticket_id,
            idempotency_key=idempotency_key,
            detail={"resource_version": result.resource_version, "attachments": len(files)},
        )
        return self._response(
            request_id=request_id,
            action=action,
            resource=resource,
            resource_version=result.resource_version,
            idempotency_key=idempotency_key,
            outcome=outcome,
            applied=result.applied,
            replayed=False,
            detail=detail,
        )

    # -- reconciliation -----------------------------------------------------------
    async def reconcile(
        self,
        principal: Principal,
        action_id: str,
        idempotency_key: str,
    ) -> dict[str, Any]:
        """Ask the provider what really happened, instead of retrying blindly."""

        request_id = self._audit.new_request_id()
        action = get_action(action_id)
        entry = self._idempotency.lookup(principal, action.id, idempotency_key)
        if entry is None:
            raise IdempotencyConflict("No hay ningún intento registrado con esa clave.")
        if entry.state == "unknown":
            result = await self._provider.lookup(idempotency_key)
            if result is not None and result.applied:
                resource = _resource_from_result(entry.result) or ""
                detail = {
                    "engine_method": action.engine_method,
                    "applied": True,
                    "reconciled": True,
                    "resource_version": result.resource_version,
                    "provider": result.detail,
                    "content_is_untrusted": True,
                }
                self._idempotency.settle(
                    principal,
                    action.id,
                    idempotency_key,
                    state="applied",
                    result=detail,
                    reason="reconciled",
                )
                self._audit.record(
                    request_id=request_id,
                    tenant=principal.tenant,
                    subject=principal.subject,
                    action=action.id,
                    resource=resource,
                    decision="reconciled",
                    reason="applied",
                    idempotency_key=idempotency_key,
                )
                return self._response(
                    request_id=request_id,
                    action=action,
                    resource=resource,
                    resource_version=result.resource_version,
                    idempotency_key=idempotency_key,
                    outcome="applied",
                    applied=True,
                    replayed=False,
                    detail=detail,
                )
            return self._unknown(
                principal=principal,
                request_id=request_id,
                action=action,
                resource=_resource_from_result(entry.result) or "",
                resource_version=None,
                idempotency_key=idempotency_key,
                reason="El proveedor sigue sin confirmar el resultado; no reintentes a ciegas.",
                ticket_id=None,
            )
        applied = entry.state == "applied"
        return self._response(
            request_id=request_id,
            action=action,
            resource=_resource_from_result(entry.result) or "",
            resource_version=None,
            idempotency_key=idempotency_key,
            outcome="applied" if applied else "rejected",
            applied=applied,
            replayed=True,
            detail=entry.result or {},
        )

    # -- revocation ---------------------------------------------------------------
    def revoke_ticket(self, ticket_id: str) -> bool:
        return self._tickets.revoke(ticket_id)

    def revoke_principal(self, principal: Principal) -> int:
        """Withdraw every pending confirmation and every grant of one principal."""

        revoked = self._tickets.revoke_principal(principal)
        self._authorizer.revoke_principal(principal)
        return revoked

    # -- internals ----------------------------------------------------------------
    def _summary(
        self,
        action: RemoteAction,
        payload: Mapping[str, Any],
        resource: str,
        version: int | None,
        files: Sequence[SyntheticAttachment],
    ) -> dict[str, Any]:
        text_names = set(action.text_fields())
        structured = {name: value for name, value in payload.items() if name not in text_names}
        content: list[dict[str, Any]] = []
        for name in action.text_fields():
            value = payload.get(name)
            if value is None:
                continue
            text = value if isinstance(value, str) else "\n".join(value)
            content.append(
                {
                    "field": name,
                    "chars": len(text),
                    "sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(),
                    "excerpt": text[:MAX_EXCERPT_CHARS],
                    "content_is_untrusted": True,
                }
            )
        return {
            "action": action.id,
            "summary": action.summary,
            "scope": action.scope,
            "destructive": action.destructive,
            "resource": resource,
            "resource_version": version,
            "fields": structured,
            "content": content,
            "attachments": [item.describe() for item in files],
        }

    def _check_binding(
        self,
        action: RemoteAction,
        payload: Mapping[str, Any],
        files: Sequence[SyntheticAttachment],
        resource: str,
        claims: TicketClaims,
    ) -> None:
        if claims.action != action.id:
            raise ConfirmationError(
                "La confirmación se emitió para otra acción. Solicita una nueva vista previa."
            )
        if claims.scope != action.scope:
            raise ConfirmationError("El permiso del ticket no corresponde a la acción.")
        if claims.resource != resource:
            raise ConfirmationError(
                "La confirmación se emitió para otro recurso. Solicita una nueva vista previa."
            )
        if claims.payload_digest != payload_digest(action, payload):
            raise ConfirmationError(
                "Los parámetros no coinciden con los de la vista previa. La confirmación "
                "no se puede reutilizar para otro contenido."
            )
        if claims.attachment_digest != (attachment_digest(files) if files else ""):
            raise ConfirmationError(
                "Los adjuntos cambiaron después de la vista previa; no se envió nada."
            )
        if claims.destructive != action.destructive:
            raise ConfirmationError("La marca destructiva del ticket no coincide.")

    def _check_approval(self, approval: Approval, claims: TicketClaims) -> None:
        if not isinstance(approval, Approval):
            raise ConfirmationError("Se requiere una confirmación explícita del usuario.")
        if approval.channel != USER_APPROVAL_CHANNEL:
            if approval.channel in UNTRUSTED_APPROVAL_CHANNELS:
                raise ConfirmationError(
                    "La confirmación llegó por un canal no fiable (contenido del Campus, "
                    "web o el propio modelo). Solo vale una confirmación directa de la "
                    "persona."
                )
            raise ConfirmationError(
                f"Canal de confirmación desconocido: {approval.channel!r}. Solo vale "
                f"{USER_APPROVAL_CHANNEL!r}."
            )
        if approval.confirmation_id != claims.ticket_id:
            raise ConfirmationError("La confirmación no corresponde a esta vista previa.")
        if approval.shown_digest != claims.summary_digest:
            raise ConfirmationError(
                "La persona no aprobó el resumen que emitió el servidor. Renderiza el "
                "resumen tal cual y vuelve a pedir confirmación."
            )

    def _deny(
        self,
        request_id: str,
        principal: Principal,
        action: RemoteAction,
        resource: str,
        code: str,
        reason: str,
    ) -> None:
        self._audit.record(
            request_id=request_id,
            tenant=principal.tenant,
            subject=principal.subject,
            action=action.id,
            resource=resource,
            decision="denied",
            reason=code,
            detail={"message": reason},
        )

    def _response(
        self,
        *,
        request_id: str,
        action: RemoteAction,
        resource: str,
        resource_version: int | None,
        idempotency_key: str,
        outcome: str,
        applied: bool,
        replayed: bool,
        detail: dict[str, Any],
    ) -> dict[str, Any]:
        return {
            "ok": applied,
            "outcome": outcome,
            "request_id": request_id,
            "action": action.id,
            "resource": resource,
            "resource_version": resource_version,
            "idempotency_key": idempotency_key,
            "replayed": replayed,
            "do_not_retry": False,
            "detail": detail,
        }

    def _unknown(
        self,
        *,
        principal: Principal,
        request_id: str,
        action: RemoteAction,
        resource: str,
        resource_version: int | None,
        idempotency_key: str,
        reason: str,
        ticket_id: str | None,
    ) -> dict[str, Any]:
        self._audit.record(
            request_id=request_id,
            tenant=principal.tenant,
            subject=principal.subject,
            action=action.id,
            resource=resource,
            decision="unknown",
            reason=reason[:200],
            ticket_id=ticket_id,
            idempotency_key=idempotency_key,
        )
        return {
            "ok": False,
            "outcome": "unknown",
            "request_id": request_id,
            "action": action.id,
            "resource": resource,
            "resource_version": resource_version,
            "idempotency_key": idempotency_key,
            "replayed": False,
            "do_not_retry": True,
            "request_may_have_been_sent": True,
            "warning": (
                "No se pudo verificar el resultado. El Campus puede haber aplicado la "
                "acción; comprueba su estado con una lectura o usa reconcile() antes de "
                "decidir otra cosa."
            ),
            "content_is_untrusted": True,
        }


def _resource_from_result(result: Mapping[str, Any] | None) -> str | None:
    if not result:
        return None
    resource = result.get("resource")
    return resource if isinstance(resource, str) else None


__all__ = [
    "MAX_EXCERPT_CHARS",
    "REAL_WRITES_ENABLED",
    "UNTRUSTED_APPROVAL_CHANNELS",
    "USER_APPROVAL_CHANNEL",
    "Approval",
    "RemoteWriteAdapter",
]
