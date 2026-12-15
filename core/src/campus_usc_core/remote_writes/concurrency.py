"""One write in flight per principal and resource.

Two confirmations for the same resource are a real possibility: a student taps twice,
or an assistant retries while the first request is still waiting.  The version guard in
the adapter catches a resource that moved *before* the preview; this lock catches the
overlap that happens *during* the write, where a version check alone cannot help.

The lock is per ``(principal, resource)``: two students answering the same forum are
legitimate and must not block each other.
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from contextlib import asynccontextmanager

from .errors import ResourceConflict
from .principal import Principal

MAX_HELD_PER_PRINCIPAL = 8


class ResourceLocks:
    def __init__(self) -> None:
        self._held: dict[str, set[str]] = {}

    def held(self, principal: Principal) -> tuple[str, ...]:
        return tuple(sorted(self._held.get(principal.key, ())))

    @asynccontextmanager
    async def hold(self, principal: Principal, resource: str) -> AsyncIterator[None]:
        mine = self._held.setdefault(principal.key, set())
        if resource in mine:
            raise ResourceConflict(
                f"Ya hay una escritura en curso sobre {resource}. Espera a que termine."
            )
        if len(mine) >= MAX_HELD_PER_PRINCIPAL:
            raise ResourceConflict(
                "Hay demasiadas escrituras en curso para este principal; espera a que "
                "terminen las anteriores."
            )
        mine.add(resource)
        try:
            yield
        finally:
            mine.discard(resource)
            if not mine:
                self._held.pop(principal.key, None)


__all__ = ["MAX_HELD_PER_PRINCIPAL", "ResourceLocks"]
