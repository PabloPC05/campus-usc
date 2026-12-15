"""Confirmation tickets: opaque, signed, single-use and bound to one exact write.

The rule this module enforces is the one that matters for a remote assistant: trust in
the *content* must never become trust in the *action*.  A ticket exists only because the
server created it in answer to its own preview, it is signed with a key the caller never
sees, and its claims contain identifiers and digests only — never a title, a forum post
or an assignment description.  Text returned by Moodle can be replayed into the next
prompt as often as it likes; it cannot produce a signature.

``claims`` binds, in one place:

* the principal (``tenant``/``subject``) the write belongs to;
* the exact action id and its granular scope;
* the canonical payload digest and the attachment-set digest;
* the stable resource id and the resource version seen at preview time;
* the fingerprint of the grants that authorized the preview;
* a short expiration and a single-use nonce, with a ``ticket_id`` that can be revoked.
"""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import secrets
import time
from collections.abc import Callable
from dataclasses import asdict, dataclass

from .errors import ConfirmationError, TicketRevoked
from .principal import Principal

MIN_TTL = 30
MAX_TTL = 300
MAX_PENDING_PER_PRINCIPAL = 20
_SHA256_HEX = 64


def _b64(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).decode("ascii").rstrip("=")


def _unb64(text: str) -> bytes:
    padding = "=" * (-len(text) % 4)
    return base64.urlsafe_b64decode(text + padding)


def _digest_ok(value: str) -> bool:
    return (
        isinstance(value, str)
        and len(value) == _SHA256_HEX
        and all(char in "0123456789abcdef" for char in value)
    )


@dataclass(frozen=True, slots=True)
class TicketClaims:
    """What a ticket asserts.  All of it must still hold at execution time."""

    ticket_id: str
    nonce: str
    tenant: str
    subject: str
    action: str
    scope: str
    resource: str
    payload_digest: str
    attachment_digest: str
    authorization: str
    summary_digest: str
    resource_version: int | None
    destructive: bool
    issued_at: int
    expires_at: int

    @property
    def principal_key(self) -> str:
        return f"{self.tenant}/{self.subject}"


@dataclass(frozen=True, slots=True)
class IssuedTicket:
    """The opaque handle a client echoes back, plus what the UI needs to show."""

    token: str
    ticket_id: str
    summary_digest: str
    expires_in_seconds: int


class TicketAuthority:
    """Issues and verifies confirmation tickets for one process.

    ``secret`` must be injected by a multiuser deployment: a ticket is signed by the
    worker that issued it, so several workers need the same key and a durable
    revocation list.  The default random key is for the simulated provider only.
    """

    def __init__(
        self,
        secret: bytes | None = None,
        ttl_seconds: int = 120,
        clock: Callable[[], float] = time.time,
    ) -> None:
        if not MIN_TTL <= ttl_seconds <= MAX_TTL:
            raise ValueError(f"ttl_seconds debe estar entre {MIN_TTL} y {MAX_TTL}")
        self._secret = secret or secrets.token_bytes(32)
        self.ttl_seconds = ttl_seconds
        self._clock = clock
        self._used: dict[str, float] = {}
        self._revoked: dict[str, float] = {}
        self._pending: dict[str, dict[str, float]] = {}

    def issue(
        self,
        principal: Principal,
        *,
        action: str,
        scope: str,
        resource: str,
        payload_digest: str,
        attachment_digest: str,
        authorization: str,
        summary_digest: str,
        resource_version: int | None,
        destructive: bool,
    ) -> IssuedTicket:
        if not _digest_ok(payload_digest) or not _digest_ok(summary_digest):
            raise ConfirmationError("Los digests del ticket no son SHA-256 hexadecimales")
        now = self._clock()
        self._purge(now)
        self._bound_pending(principal.key, now)
        claims = TicketClaims(
            ticket_id=secrets.token_hex(16),
            nonce=secrets.token_hex(16),
            tenant=principal.tenant,
            subject=principal.subject,
            action=action,
            scope=scope,
            resource=resource,
            payload_digest=payload_digest,
            attachment_digest=attachment_digest or "",
            authorization=authorization,
            summary_digest=summary_digest,
            resource_version=resource_version,
            destructive=destructive,
            issued_at=int(now),
            expires_at=int(now) + self.ttl_seconds,
        )
        token = self._sign(claims)
        self._pending.setdefault(principal.key, {})[claims.ticket_id] = claims.expires_at
        return IssuedTicket(
            token=token,
            ticket_id=claims.ticket_id,
            summary_digest=claims.summary_digest,
            expires_in_seconds=self.ttl_seconds,
        )

    def verify(self, principal: Principal, token: str) -> TicketClaims:
        """Decode and check a ticket without spending it."""

        claims = self._decode(token)
        now = self._clock()
        if claims.expires_at <= now:
            raise ConfirmationError("La confirmación ha caducado. Solicita una nueva vista previa.")
        if claims.ticket_id in self._revoked:
            raise TicketRevoked("La confirmación fue revocada antes de ejecutarse.")
        if claims.tenant != principal.tenant or claims.subject != principal.subject:
            raise ConfirmationError(
                "La confirmación pertenece a otro principal. Cada persona confirma sus "
                "propias escrituras."
            )
        if claims.nonce in self._used:
            raise ConfirmationError(
                "La confirmación ya se usó una vez. Solicita una nueva vista previa."
            )
        return claims

    def consume(self, claims: TicketClaims) -> None:
        """Spend the nonce.  Called immediately before the provider is touched."""

        now = self._clock()
        self._purge(now)
        if claims.nonce in self._used:
            raise ConfirmationError(
                "La confirmación ya se usó una vez. Solicita una nueva vista previa."
            )
        self._used[claims.nonce] = claims.expires_at + 60
        self._pending.get(claims.principal_key, {}).pop(claims.ticket_id, None)

    def revoke(self, ticket_id: str, ttl_seconds: int | None = None) -> bool:
        """Cancel a ticket that has not been spent yet."""

        now = self._clock()
        self._revoked[ticket_id] = now + (ttl_seconds or self.ttl_seconds) + 60
        return True

    def revoke_principal(self, principal: Principal) -> int:
        """Cancel every unspent ticket of one principal."""

        killed = 0
        for ticket_id in list(self._pending.get(principal.key, {})):
            self.revoke(ticket_id)
            self._pending[principal.key].pop(ticket_id, None)
            killed += 1
        return killed

    def _sign(self, claims: TicketClaims) -> str:
        body = json.dumps(asdict(claims), sort_keys=True, separators=(",", ":")).encode("utf-8")
        payload = _b64(body)
        signature = hmac.new(self._secret, payload.encode("ascii"), hashlib.sha256).digest()
        return f"{payload}.{_b64(signature)}"

    def _decode(self, token: str) -> TicketClaims:
        if not isinstance(token, str) or not token or len(token) > 2_000:
            raise ConfirmationError("Se requiere un token de confirmación válido")
        try:
            payload, signature = token.split(".", 1)
        except ValueError:
            raise ConfirmationError("El token de confirmación está malformado") from None
        expected = hmac.new(self._secret, payload.encode("ascii"), hashlib.sha256).digest()
        try:
            given = _unb64(signature)
        except (ValueError, TypeError):
            raise ConfirmationError("El token de confirmación está malformado") from None
        if not hmac.compare_digest(expected, given):
            raise ConfirmationError("El token de confirmación no está firmado por este servidor.")
        try:
            data = json.loads(_unb64(payload))
            claims = TicketClaims(**data)
        except (ValueError, TypeError, KeyError):
            raise ConfirmationError("El token de confirmación está malformado") from None
        return claims

    def _bound_pending(self, principal_key: str, now: float) -> None:
        pending = {
            ticket: expiry
            for ticket, expiry in self._pending.get(principal_key, {}).items()
            if expiry > now
        }
        if len(pending) >= MAX_PENDING_PER_PRINCIPAL:
            raise ConfirmationError(
                "Hay demasiadas confirmaciones abiertas para este principal. Confirma o "
                "deja caducar las anteriores."
            )
        self._pending[principal_key] = pending

    def _purge(self, now: float) -> None:
        self._used = {nonce: expiry for nonce, expiry in self._used.items() if expiry > now}
        self._revoked = {ticket: expiry for ticket, expiry in self._revoked.items() if expiry > now}
        self._pending = {
            key: {ticket: expiry for ticket, expiry in tickets.items() if expiry > now}
            for key, tickets in self._pending.items()
        }


__all__ = [
    "MAX_PENDING_PER_PRINCIPAL",
    "IssuedTicket",
    "TicketAuthority",
    "TicketClaims",
]
