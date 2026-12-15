"""Idempotency keys, so a retried request cannot become a second write.

A remote surface sees retries that nobody asked for: a lost response, a client that
reconnects, an assistant that repeated the same tool call.  The rule is that one
``(principal, action, idempotency key)`` produces at most one provider call, and that
the same key with a different payload is an error instead of a silent overwrite.

Three states matter:

* ``applied`` — replay the stored result and never touch the provider again;
* ``rejected`` — the provider refused deterministically; replay the refusal;
* ``unknown`` — the provider may have applied it.  The record keeps
  ``do_not_retry`` and the adapter refuses to guess; only an explicit reconciliation
  against the provider can move it forward.
"""

from __future__ import annotations

import re
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Any, Literal

from .errors import IdempotencyConflict
from .principal import Principal

IdempotencyState = Literal["in_flight", "applied", "rejected", "unknown"]

_KEY = re.compile(r"[A-Za-z0-9._:-]{8,128}\Z")
DEFAULT_TTL_SECONDS = 24 * 60 * 60
MAX_ENTRIES = 2_000


@dataclass(slots=True)
class IdempotencyEntry:
    principal_key: str
    action: str
    key: str = field(repr=False)
    request_digest: str
    state: IdempotencyState = "in_flight"
    result: dict[str, Any] | None = None
    reason: str = ""
    updated_at: float = 0.0


@dataclass(frozen=True, slots=True)
class Reservation:
    """What ``IdempotencyStore.reserve`` decided about this request."""

    decision: Literal["new", "replay", "pending", "unknown"]
    entry: IdempotencyEntry | None = None


class IdempotencyStore:
    """Bounded in-memory store; the multiuser contract requires it to be durable."""

    def __init__(
        self,
        clock: Callable[[], float] = time.time,
        ttl_seconds: int = DEFAULT_TTL_SECONDS,
        max_entries: int = MAX_ENTRIES,
    ) -> None:
        self._clock = clock
        self._ttl = ttl_seconds
        self._max = max_entries
        self._entries: dict[tuple[str, str, str], IdempotencyEntry] = {}

    def reserve(
        self,
        principal: Principal,
        action: str,
        key: str,
        request_digest: str,
    ) -> Reservation:
        if not isinstance(key, str) or not _KEY.match(key):
            raise IdempotencyConflict(
                "idempotency_key debe tener entre 8 y 128 caracteres de [A-Za-z0-9._:-]"
            )
        now = self._clock()
        self._purge(now)
        ident = (principal.key, action, key)
        entry = self._entries.get(ident)
        if entry is None:
            if len(self._entries) >= self._max:
                self._evict_oldest()
            self._entries[ident] = IdempotencyEntry(
                principal_key=principal.key,
                action=action,
                key=key,
                request_digest=request_digest,
                state="in_flight",
                updated_at=now,
            )
            return Reservation("new")
        if entry.request_digest != request_digest:
            raise IdempotencyConflict(
                "Esta idempotency_key ya se usó con otra acción o con otros parámetros. "
                "Usa una clave nueva para un envío distinto."
            )
        if entry.state == "in_flight":
            return Reservation("pending", entry)
        if entry.state == "unknown":
            return Reservation("unknown", entry)
        return Reservation("replay", entry)

    def settle(
        self,
        principal: Principal,
        action: str,
        key: str,
        *,
        state: IdempotencyState,
        result: dict[str, Any] | None = None,
        reason: str = "",
    ) -> IdempotencyEntry:
        ident = (principal.key, action, key)
        entry = self._entries.get(ident)
        if entry is None:  # pragma: no cover - reserve always creates it
            raise KeyError("No hay una reserva de idempotencia para cerrar")
        entry.state = state
        entry.result = result
        entry.reason = reason
        entry.updated_at = self._clock()
        return entry

    def lookup(self, principal: Principal, action: str, key: str) -> IdempotencyEntry | None:
        return self._entries.get((principal.key, action, key))

    def release(self, principal: Principal, action: str, key: str) -> bool:
        """Drop a reservation that never reached the provider.

        A refusal *before* the write (a revoked grant, a stale resource version, a busy
        lock) proves nothing happened, so the key must stay usable: burning it would
        turn a recoverable conflict into a dead end.
        """

        ident = (principal.key, action, key)
        entry = self._entries.get(ident)
        if entry is None or entry.state != "in_flight":
            return False
        self._entries.pop(ident, None)
        return True

    def _purge(self, now: float) -> None:
        stale = [
            ident for ident, entry in self._entries.items() if now - entry.updated_at > self._ttl
        ]
        for ident in stale:
            self._entries.pop(ident, None)

    def _evict_oldest(self) -> None:
        oldest = min(self._entries.items(), key=lambda item: item[1].updated_at, default=None)
        if oldest is not None:
            self._entries.pop(oldest[0], None)


__all__ = ["IdempotencyEntry", "IdempotencyState", "IdempotencyStore", "Reservation"]
