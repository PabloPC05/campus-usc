"""The human surface: a cookie session that approves writes, and that the model cannot reach.

Everything else in this package is reachable with a bearer token, which means everything else
is reachable from a tool call. Consent is the exception by construction: it lives behind a
session that only a browser can hold, established by a form a person submits, and no MCP tool,
route or argument in this package can create one.

Three properties, each with its own test:

* **a session is not a token** — ``/mcp`` refuses the cookie and the human routes refuse the
  bearer, so a leaked approval session cannot call tools and a leaked token cannot approve;
* **a form needs a CSRF token** — the session carries one, the form repeats it, and a
  cross-site submission is refused before the session is even read;
* **sessions expire, and expiring is revocation** — an expired or revoked session approves
  nothing, on the same clock that expires everything else.

The prototype's login is a list of fictional students, like the consent page of the OAuth
side. A real deployment replaces :meth:`HumanSessions.start` with a real authentication and
keeps the rest: this module is the seam, and it is the only one.
"""

from __future__ import annotations

import hashlib
import secrets
import time
from collections.abc import Callable
from dataclasses import dataclass

from .state import StateStore

SESSIONS = "human.sessions"
SESSION_COOKIE = "campus_sesion_humana"
SESSION_TTL = 30 * 60
MAX_SESSIONS = 200


def _digest(value: str) -> str:
    return hashlib.sha256(value.encode("utf-8")).hexdigest()


@dataclass(frozen=True, slots=True)
class HumanSession:
    """One browser session, for one principal, with the CSRF token its forms must repeat."""

    principal_key: str
    csrf: str
    expires_at: float


class HumanSessions:
    """Cookie sessions for the approval surface only. No MCP route accepts one."""

    def __init__(
        self,
        state: StateStore,
        *,
        clock: Callable[[], float] = time.time,
        ttl_seconds: int = SESSION_TTL,
    ) -> None:
        if ttl_seconds <= 0:
            raise ValueError("ttl_seconds debe ser positivo")
        self._state = state
        self._clock = clock
        self.ttl_seconds = ttl_seconds

    def start(self, principal_key: str) -> tuple[str, HumanSession]:
        """Open a session and return the cookie value plus what the page needs.

        The cookie is a random 32-byte value; only its digest is stored, so a dump of the state
        cannot be replayed as a browser session — the same rule the tokens follow.
        """

        if not principal_key.strip() or "/" not in principal_key:
            raise ValueError("principal_key debe ser provider/principal")
        cookie = secrets.token_urlsafe(32)
        session = HumanSession(
            principal_key=principal_key,
            csrf=secrets.token_urlsafe(24),
            expires_at=self._clock() + self.ttl_seconds,
        )
        with self._state.transaction() as transaction:
            if transaction.count(SESSIONS) >= MAX_SESSIONS:
                transaction.sweep_expired()
                if transaction.count(SESSIONS) >= MAX_SESSIONS:
                    raise RuntimeError("demasiadas sesiones humanas abiertas")
            transaction.put(
                SESSIONS,
                _digest(cookie),
                {
                    "principal_key": session.principal_key,
                    "csrf": session.csrf,
                    "expires_at": session.expires_at,
                },
                expires_at=session.expires_at,
            )
        return cookie, session

    def resolve(self, cookie: str | None) -> HumanSession | None:
        if not cookie:
            return None
        with self._state.transaction() as transaction:
            row = transaction.get(SESSIONS, _digest(cookie))
        if row is None:
            return None
        return HumanSession(
            principal_key=str(row["principal_key"]),
            csrf=str(row["csrf"]),
            expires_at=float(row["expires_at"]),
        )

    def stop(self, cookie: str | None) -> bool:
        if not cookie:
            return False
        with self._state.transaction() as transaction:
            return transaction.delete(SESSIONS, _digest(cookie))

    def stop_principal(self, principal_key: str) -> int:
        removed = 0
        with self._state.transaction() as transaction:
            for key, row in transaction.items(SESSIONS):
                if row.get("principal_key") != principal_key:
                    continue
                transaction.delete(SESSIONS, key)
                removed += 1
        return removed

    def check_csrf(self, cookie: str | None, token: str | None) -> bool:
        """Constant-time comparison against the session's own token."""

        session = self.resolve(cookie)
        if session is None or not token:
            return False
        return secrets.compare_digest(session.csrf, token)


__all__ = [
    "SESSION_COOKIE",
    "SESSION_TTL",
    "HumanSession",
    "HumanSessions",
]
