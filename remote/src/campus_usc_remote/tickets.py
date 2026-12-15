"""Confirmation tickets: signed envelopes that bind one exact write, and nothing else.

A ticket exists because the server minted it during its own preview. It is HMAC-signed with a
key the caller never sees, and its claims are identifiers and digests only — never a title, a
forum post or a filename. Text that came from the Campus can be replayed into the next prompt
as often as it likes; it cannot produce a signature.

``TicketClaims`` binds, in one place:

* the principal, as ``provider``/``principal`` (a ticket for one student is worthless to
  another, and worthless on another provider namespace);
* the action id and its scope;
* the canonical payload digest **and** the attachment-set digest;
* the stable resource id and the version seen at preview time;
* the fingerprint of the grants that authorised the preview;
* the digest of the summary a human is shown;
* a short expiry, a single-use nonce and a revocable ``ticket_id``.

What a ticket does **not** prove is consent. That is :mod:`campus_usc_remote.approvals`, which
is written by a human surface with its own session and cannot be reached by any MCP tool. The
two together are what :mod:`campus_usc_remote.writes` requires; either alone is refused.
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

from .inventory import Revoked, TicketInvalid
from .state import StateStore, Transaction

MIN_TTL = 30
MAX_TTL = 300
MAX_OPEN_PER_PRINCIPAL = 20
NONCES = "writes.nonces"
REVOKED_TICKETS = "writes.revoked_tickets"
OPEN_TICKETS = "writes.open_tickets"
_SHA256_HEX = 64


def _b64(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).decode("ascii").rstrip("=")


def _unb64(text: str) -> bytes:
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def _is_digest(value: str) -> bool:
    return (
        isinstance(value, str)
        and len(value) == _SHA256_HEX
        and all(char in "0123456789abcdef" for char in value)
    )


@dataclass(frozen=True, slots=True)
class TicketClaims:
    """What a ticket asserts. All of it must still hold at execution time."""

    ticket_id: str
    nonce: str
    provider: str
    principal: str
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
        return f"{self.provider}/{self.principal}"


@dataclass(frozen=True, slots=True)
class IssuedTicket:
    token: str
    ticket_id: str
    summary_digest: str
    expires_in_seconds: int


class TicketAuthority:
    """Issues and verifies tickets, and remembers what was spent.

    The state lives in the shared store, so a spent nonce survives a restart on the same node
    and a revocation is visible to the same process that would spend it. The key must be
    injected by anything that is not a test: two workers with two random keys would refuse each
    other's tickets (fail closed, but broken), so :meth:`from_secret` is what a deployment uses
    and the default is documented as a single-process prototype.
    """

    def __init__(
        self,
        state: StateStore,
        *,
        secret: bytes,
        clock: Callable[[], float] = time.time,
        ttl_seconds: int = 120,
    ) -> None:
        if not MIN_TTL <= ttl_seconds <= MAX_TTL:
            raise ValueError(f"ttl_seconds debe estar entre {MIN_TTL} y {MAX_TTL}")
        if not isinstance(secret, bytes | bytearray) or len(secret) < 32:
            raise ValueError("la clave de los tickets debe tener al menos 32 bytes")
        self._state = state
        self._secret = bytes(secret)
        self.ttl_seconds = ttl_seconds
        self._clock = clock

    def issue(
        self,
        *,
        provider: str,
        principal: str,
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
        if not _is_digest(payload_digest) or not _is_digest(summary_digest):
            raise TicketInvalid("los digests del ticket deben ser SHA-256 hexadecimales")
        now = self._clock()
        key = f"{provider}/{principal}"
        with self._state.transaction() as transaction:
            open_tickets = [
                (ticket_id, row)
                for ticket_id, row in transaction.items(OPEN_TICKETS)
                if row.get("principal_key") == key
            ]
            if len(open_tickets) >= MAX_OPEN_PER_PRINCIPAL:
                # `/preview` needs no credential of its own once a token exists, so the cap is
                # what stops one caller from pinning memory with open confirmations.
                raise TicketInvalid(
                    "hay demasiadas confirmaciones abiertas para este principal: "
                    "confirma o deja caducar las anteriores"
                )
            claims = TicketClaims(
                ticket_id=secrets.token_hex(16),
                nonce=secrets.token_hex(16),
                provider=provider,
                principal=principal,
                action=action,
                scope=scope,
                resource=resource,
                payload_digest=payload_digest,
                attachment_digest=attachment_digest,
                authorization=authorization,
                summary_digest=summary_digest,
                resource_version=resource_version,
                destructive=destructive,
                issued_at=int(now),
                expires_at=int(now) + self.ttl_seconds,
            )
            transaction.put(
                OPEN_TICKETS,
                claims.ticket_id,
                {"principal_key": key, "expires_at": claims.expires_at},
                expires_at=claims.expires_at,
            )
        return IssuedTicket(
            token=self._sign(claims),
            ticket_id=claims.ticket_id,
            summary_digest=claims.summary_digest,
            expires_in_seconds=self.ttl_seconds,
        )

    def decode(self, token: str) -> TicketClaims:
        """Signature, shape and expiry. Never touches the store: usable inside a transaction."""

        if not isinstance(token, str) or not token or len(token) > 2_000:
            raise TicketInvalid("se requiere un token de confirmación válido")
        try:
            payload, signature = token.split(".", 1)
        except ValueError:
            raise TicketInvalid("el token de confirmación está malformado") from None
        expected = hmac.new(self._secret, payload.encode("ascii"), hashlib.sha256).digest()
        try:
            given = _unb64(signature)
        except (ValueError, TypeError):
            raise TicketInvalid("el token de confirmación está malformado") from None
        if not hmac.compare_digest(expected, given):
            raise TicketInvalid("el token de confirmación no lo firmó este servidor")
        try:
            claims = TicketClaims(**json.loads(_unb64(payload)))
        except (ValueError, TypeError):
            raise TicketInvalid("el token de confirmación está malformado") from None
        if claims.expires_at <= self._clock():
            raise TicketInvalid("la confirmación ha caducado: pide una vista previa nueva")
        return claims

    def require_live(
        self, transaction: Transaction, claims: TicketClaims, principal_key: str
    ) -> None:
        """Everything that needs the store, checked inside the caller's transaction.

        Revocation and spending are checked here, under the same transaction that will spend
        them: a ``revoke`` that lands between a verification and its use is impossible, because
        there is no window between them.
        """

        if claims.principal_key != principal_key:
            raise TicketInvalid(
                "la confirmación pertenece a otro principal: cada persona confirma lo suyo"
            )
        if transaction.get(REVOKED_TICKETS, claims.ticket_id) is not None:
            raise Revoked("la confirmación se revocó antes de ejecutarse")
        if transaction.get(NONCES, claims.nonce) is not None:
            raise TicketInvalid("la confirmación ya se usó una vez: pide una vista previa nueva")

    def spend(self, transaction: Transaction, claims: TicketClaims) -> None:
        """Mark the nonce as used, inside the caller's transaction."""

        transaction.put(
            NONCES,
            claims.nonce,
            {"ticket_id": claims.ticket_id, "expires_at": claims.expires_at},
            expires_at=claims.expires_at + 60,
        )
        transaction.delete(OPEN_TICKETS, claims.ticket_id)

    def release(self, transaction: Transaction, claims: TicketClaims) -> None:
        """Give back a nonce when nothing was written, so a conflict is not a dead end."""

        transaction.delete(NONCES, claims.nonce)

    def revoke(self, ticket_id: str, *, ttl_seconds: int | None = None) -> bool:
        """Cancel a ticket that has not been spent. ``False`` when there was nothing to revoke."""

        ttl = ttl_seconds or self.ttl_seconds
        with self._state.transaction() as transaction:
            existed = transaction.get(OPEN_TICKETS, ticket_id) is not None
            if not existed and transaction.get(NONCES, _nonce_of(ticket_id)) is not None:
                return False
            transaction.put(
                REVOKED_TICKETS,
                ticket_id,
                {"revoked_at": self._clock()},
                expires_at=self._clock() + ttl + 60,
            )
            transaction.delete(OPEN_TICKETS, ticket_id)
        return existed

    def revoke_principal(self, principal_key: str, *, ttl_seconds: int | None = None) -> int:
        """Cancel every ticket still open for one principal."""

        killed = 0
        ttl = ttl_seconds or self.ttl_seconds
        with self._state.transaction() as transaction:
            for ticket_id, row in transaction.items(OPEN_TICKETS):
                if row.get("principal_key") != principal_key:
                    continue
                transaction.put(
                    REVOKED_TICKETS,
                    ticket_id,
                    {"revoked_at": self._clock()},
                    expires_at=self._clock() + ttl + 60,
                )
                transaction.delete(OPEN_TICKETS, ticket_id)
                killed += 1
        return killed

    def open_tickets(self, principal_key: str) -> tuple[str, ...]:
        with self._state.transaction() as transaction:
            return tuple(
                ticket_id
                for ticket_id, row in transaction.items(OPEN_TICKETS)
                if row.get("principal_key") == principal_key
            )

    def _sign(self, claims: TicketClaims) -> str:
        body = json.dumps(asdict(claims), sort_keys=True, separators=(",", ":")).encode("utf-8")
        payload = _b64(body)
        signature = hmac.new(self._secret, payload.encode("ascii"), hashlib.sha256).digest()
        return f"{payload}.{_b64(signature)}"


def _nonce_of(ticket_id: str) -> str:
    """A nonce is not the ticket id; this helper exists only to make ``revoke`` explicit."""

    return f"\x00{ticket_id}"


__all__ = [
    "MAX_OPEN_PER_PRINCIPAL",
    "IssuedTicket",
    "TicketAuthority",
    "TicketClaims",
]
