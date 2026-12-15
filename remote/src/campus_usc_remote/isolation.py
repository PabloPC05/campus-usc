"""Per-principal isolation: the registry, and a cache that cannot answer for the wrong student.

Two rules, both enforced in code rather than in a paragraph:

* an unknown ``principal_id`` raises :class:`~campus_usc_remote.contract.PrincipalNotFound`;
  there is no default account and no "first one found" fallback;
* every cache key is namespaced by principal **and** audience, and a lookup that does not name
  its principal raises :class:`IsolationError` before touching the dictionary. A hit whose
  stored principal is not the one asked for is dropped and reported as a miss, so even a
  corrupted or reused key cannot hand one student's data to another.
"""

from __future__ import annotations

import hashlib
import json
import threading
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from typing import Any

from .contract import Principal, PrincipalNotFound, ReadProvider


class IsolationError(RuntimeError):
    """A lookup that did not name its principal. A programming error, refused at once."""


def cache_key(tool: str, arguments: Mapping[str, Any] | None = None) -> str:
    """A stable key for one tool call: sorted JSON, so ``{a,b}`` and ``{b,a}`` agree."""

    payload = json.dumps(arguments or {}, sort_keys=True, separators=(",", ":"), default=str)
    digest = hashlib.sha256(payload.encode("utf-8")).hexdigest()[:32]
    return f"{tool}:{digest}"


class PrincipalRegistry:
    """The only way from a token subject to a principal and to a provider for that principal."""

    def __init__(self, provider: ReadProvider, principals: Mapping[str, Principal]) -> None:
        if not principals:
            # A registry with nobody in it would accept every login and then fail at the first
            # read; refusing now keeps the failure where a deployment can see it.
            raise IsolationError("el registro de principales no puede estar vacío")
        self._provider = provider
        self._principals = dict(principals)

    def resolve(self, principal_id: str) -> Principal:
        principal = self._principals.get(principal_id)
        if principal is None:
            raise PrincipalNotFound("ese principal no existe en este servidor")
        return principal

    def provider_for(self, principal: Principal) -> ReadProvider:
        # Membership, not just non-emptiness: a Principal built elsewhere must still be one of
        # ours before it reaches a provider.
        self.resolve(principal.principal_id)
        return self._provider

    def known(self) -> tuple[Principal, ...]:
        return tuple(self._principals.values())


@dataclass(frozen=True, slots=True)
class CacheEntry:
    value: Any
    principal_id: str
    audience: str
    expires_at: float


class PrincipalCache:
    """A short-lived cache whose entries belong to exactly one principal and one audience."""

    def __init__(
        self,
        *,
        ttl: float = 60.0,
        max_entries: int = 512,
        clock: Callable[[], float] = time.monotonic,
    ) -> None:
        if ttl <= 0:
            raise ValueError("ttl debe ser positivo")
        if max_entries <= 0:
            raise ValueError("max_entries debe ser positivo")
        self._ttl = ttl
        self._max_entries = max_entries
        self._clock = clock
        self._entries: dict[tuple[str, str, str], CacheEntry] = {}
        self._lock = threading.RLock()
        self._hits = 0
        self._misses = 0
        self._refused = 0

    def get(self, principal: Principal, audience: str, key: str) -> Any | None:
        namespace = self._namespace(principal, audience)
        full_key = (*namespace, key)
        now = self._clock()
        with self._lock:
            entry = self._entries.get(full_key)
            if entry is None:
                self._misses += 1
                return None
            if entry.expires_at <= now:
                del self._entries[full_key]
                self._misses += 1
                return None
            if entry.principal_id != principal.principal_id or entry.audience != audience:
                # Cannot happen through this API; if it ever does, the answer is a miss and the
                # entry disappears instead of being served to the wrong principal.
                del self._entries[full_key]
                self._misses += 1
                return None
            self._hits += 1
            return entry.value

    def put(self, principal: Principal, audience: str, key: str, value: Any) -> None:
        namespace = self._namespace(principal, audience)
        now = self._clock()
        with self._lock:
            if len(self._entries) >= self._max_entries:
                self._evict_expired(now)
            if len(self._entries) >= self._max_entries:
                # Still full: drop the oldest expiry, never another principal's live entry
                # silently. The prototype is small on purpose; an LRU belongs with a real store.
                oldest = min(self._entries, key=lambda item: self._entries[item].expires_at)
                del self._entries[oldest]
            self._entries[(*namespace, key)] = CacheEntry(
                value=value,
                principal_id=principal.principal_id,
                audience=audience,
                expires_at=now + self._ttl,
            )

    def invalidate(self, principal: Principal) -> int:
        with self._lock:
            keys = [key for key in self._entries if key[0] == principal.principal_id]
            for key in keys:
                del self._entries[key]
            return len(keys)

    def clear(self) -> None:
        with self._lock:
            self._entries.clear()

    def stats(self) -> dict[str, int]:
        with self._lock:
            return {
                "entries": len(self._entries),
                "hits": self._hits,
                "misses": self._misses,
                "refused": self._refused,
            }

    def _namespace(self, principal: Principal, audience: str) -> tuple[str, str]:
        if not isinstance(principal, Principal) or not principal.principal_id.strip():
            self._refused += 1
            raise IsolationError("la caché exige un principal con identificador")
        if not audience.strip():
            self._refused += 1
            raise IsolationError("la caché exige la audiencia del token")
        return principal.principal_id, audience.rstrip("/")

    def _evict_expired(self, now: float) -> None:
        for key in [key for key, entry in self._entries.items() if entry.expires_at <= now]:
            del self._entries[key]
