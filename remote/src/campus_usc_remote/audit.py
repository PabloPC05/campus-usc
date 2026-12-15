"""An append-only audit trail in the shared state, with no Campus content in it.

The rejected prototype kept a ``deque(maxlen=1000)``: the oldest entries disappeared, which is
the one thing an audit trail must not do, and it was exposed wholesale, so a caller read every
principal's history. Here each decision is one row in the same transactional store as
everything else, keyed so that time order is readable, with an expiry instead of silent
eviction, and read back *per principal*.

Rows carry identifiers, digests and stable decision codes. They never carry a payload text, a
filename, an exception message or a provider response: an audit that quotes what it audits
becomes a second copy of the data to protect.
"""

from __future__ import annotations

import secrets
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from typing import Any

from .state import StateStore

AUDIT = "writes.audit"
DEFAULT_TTL_SECONDS = 90 * 24 * 3_600
MAX_ENTRIES = 20_000
MAX_ENTRIES_PER_PRINCIPAL = 5_000


class AuditFull(RuntimeError):
    """The trail refuses another row.

    It is a refusal, not a fallback: an operation that cannot be traced is not performed. The
    write layer turns this into a stable ``writes_not_available`` answer so the cap reaches a
    caller as a code instead of as an internal message (and therefore never reaches a model).
    """


@dataclass(frozen=True, slots=True)
class AuditEntry:
    request_id: str
    decision: str
    provider: str
    principal: str
    action: str
    resource: str
    reason: str
    ticket_id: str
    idempotency_key: str
    detail: Mapping[str, Any]

    @property
    def principal_key(self) -> str:
        return f"{self.provider}/{self.principal}"

    def describe(self) -> dict[str, Any]:
        return {
            "request_id": self.request_id,
            "decision": self.decision,
            "action": self.action,
            "resource": self.resource,
            "reason": self.reason,
            "ticket_id": self.ticket_id,
            "idempotency_key": self.idempotency_key,
            "detail": dict(self.detail),
        }


class AuditTrail:
    """Writes one row per decision; reads them back for one principal only."""

    def __init__(
        self,
        state: StateStore,
        *,
        clock: Callable[[], float] = time.time,
        ttl_seconds: int = DEFAULT_TTL_SECONDS,
        max_entries: int = MAX_ENTRIES,
        max_entries_per_principal: int = MAX_ENTRIES_PER_PRINCIPAL,
    ) -> None:
        if ttl_seconds <= 0 or max_entries <= 0 or max_entries_per_principal <= 0:
            raise ValueError("ttl y topes deben ser positivos")
        self._state = state
        self._clock = clock
        self._ttl = ttl_seconds
        self._max = max_entries
        self._max_per_principal = max_entries_per_principal

    def new_request_id(self) -> str:
        # Opaque and unguessable: it is a correlation id, not a sequence a caller can walk.
        return f"req_{secrets.token_hex(8)}"

    def record(
        self,
        *,
        request_id: str,
        decision: str,
        provider: str,
        principal: str,
        action: str,
        resource: str,
        reason: str = "",
        ticket_id: str = "",
        idempotency_key: str = "",
        detail: Mapping[str, Any] | None = None,
    ) -> AuditEntry:
        entry = AuditEntry(
            request_id=request_id,
            decision=decision,
            provider=provider,
            principal=principal,
            action=action,
            resource=resource,
            reason=_code(reason),
            ticket_id=ticket_id,
            idempotency_key=idempotency_key,
            detail={key: _scalar(value) for key, value in (detail or {}).items()},
        )
        now = self._clock()
        key = f"{int(now * 1_000_000):020d}-{secrets.token_hex(4)}"
        with self._state.transaction() as transaction:
            # Both caps refuse instead of dropping history. The per-principal one exists because a
            # global ceiling lets one tenant fill the trail and stop everybody else from writing.
            if transaction.count(AUDIT) >= self._max:
                raise AuditFull("el registro de auditoría está lleno")
            mine = sum(
                1
                for _, row in transaction.items(AUDIT)
                if f"{row.get('provider')}/{row.get('principal')}" == entry.principal_key
            )
            if mine >= self._max_per_principal:
                raise AuditFull("el registro de auditoría de este principal está lleno")
            transaction.put(
                AUDIT,
                key,
                {
                    "request_id": entry.request_id,
                    "decision": entry.decision,
                    "provider": entry.provider,
                    "principal": entry.principal,
                    "action": entry.action,
                    "resource": entry.resource,
                    "reason": entry.reason,
                    "ticket_id": entry.ticket_id,
                    "idempotency_key": entry.idempotency_key,
                    "detail": dict(entry.detail),
                    "at": now,
                },
                expires_at=now + self._ttl,
            )
        return entry

    def for_principal(self, principal_key: str, *, limit: int = 50) -> tuple[dict[str, Any], ...]:
        """One principal's history, newest last. Nobody reads anybody else's."""

        with self._state.transaction() as transaction:
            rows = [
                (key, row)
                for key, row in transaction.items(AUDIT)
                if f"{row.get('provider')}/{row.get('principal')}" == principal_key
            ]
        rows.sort(key=lambda item: item[0])
        return tuple(dict(row) for _, row in rows[-limit:])

    def count(self) -> int:
        with self._state.transaction() as transaction:
            return transaction.count(AUDIT)


def _code(value: str) -> str:
    """A stable decision code: no free text from a provider reaches the trail."""

    text = str(value or "").strip()
    if not text:
        return ""
    allowed = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-")
    return text if all(char in allowed for char in text) and len(text) <= 64 else "otro"


def _scalar(value: Any) -> Any:
    """Detail values are small scalars; anything else is a code, not a copy of the data."""

    if isinstance(value, bool | int | float):
        return value
    if isinstance(value, str) and len(value) <= 64:
        return value
    return "…"


__all__ = ["AUDIT", "AuditEntry", "AuditFull", "AuditTrail"]
