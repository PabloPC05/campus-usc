"""The human surface: an authenticated cookie session that approves writes.

Everything else in this package is reachable with a bearer token, which means everything else is
reachable from a tool call. Consent is the exception by construction: it lives behind a session
that only a browser can hold, and that session is opened by **proving something the token does
not carry**.

The first version of this module did not authenticate anybody: it accepted the
``provider/principal`` from the form, so whoever held a bearer token could ask for an approval
session, approve its own preview and write. An independent review reproduced it in five HTTP
calls. The fix is the smallest honest one for a prototype: a passphrase per principal, supplied
by the operator out of band (``REMOTE_HUMAN_PASSWORDS``), verified in constant time against a
digest, with a throttle. It is a **seam**, not a login: a real deployment replaces
:meth:`HumanSessions.authenticate` with the institution's own authentication and keeps everything
else — the cookie, the CSRF mark, the expiry, and the fact that no tool can reach any of it.

Three properties, each with a test:

* **a session is not a token** — ``/mcp`` refuses the cookie and the human routes refuse the
  bearer, so a leaked approval session cannot call tools and a leaked token cannot approve;
* **a form needs a CSRF token** — the session carries one, the form repeats it, and a cross-site
  submission is refused before the session is read;
* **sessions expire, and expiring is revocation** — an expired or revoked session approves
  nothing, on the same clock that expires everything else.
"""

from __future__ import annotations

import hashlib
import secrets
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass

from .state import StateStore, Transaction

SESSIONS = "human.sessions"
FAILURES = "human.failures"
SESSION_COOKIE = "campus_sesion_humana"
SESSION_TTL = 30 * 60
MAX_SESSIONS = 200
MAX_FAILURES = 5
FAILURE_WINDOW = 15 * 60
# A lock that outlasts an attacker's effort is a lock on the person who can approve. After
# ``max_failures`` the surface pauses, and the pause grows but stops at MAX_BACKOFF: the owner
# waits at most a minute, while guessing has to keep spending requests forever.
MAX_BACKOFF = 60
BACKOFF_BASE = 2
# Failures are keyed by whatever principal the form names, so an unauthenticated caller can
# create rows. The ceiling keeps that from being a memory leak; once it is full, new keys are
# not tracked (the login is still refused, it just is not counted).
MAX_FAILURE_KEYS = 256


class AuthenticationRefused(Exception):
    """The passphrase is wrong, absent, throttled, or there is nothing to check it against."""


def digest(value: str) -> str:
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
        passwords: Mapping[str, str] | None = None,
        clock: Callable[[], float] = time.time,
        ttl_seconds: int = SESSION_TTL,
        max_failures: int = MAX_FAILURES,
        failure_window: float = FAILURE_WINDOW,
    ) -> None:
        if ttl_seconds <= 0:
            raise ValueError("ttl_seconds debe ser positivo")
        self._state = state
        self._clock = clock
        self.ttl_seconds = ttl_seconds
        self._max_failures = max_failures
        self._failure_window = failure_window
        self._max_backoff = MAX_BACKOFF
        # Only digests are kept: this object can be repr'd in a traceback without leaking a
        # passphrase, and the plaintext never leaves the configuration object.
        self._passwords = {key: digest(value) for key, value in (passwords or {}).items() if value}

    @property
    def configured(self) -> bool:
        """Whether anybody can open a session at all. No passphrases means no approvals."""

        return bool(self._passwords)

    def known(self, principal_key: str) -> bool:
        return principal_key in self._passwords

    def authenticate(
        self,
        *,
        principal_key: str,
        passphrase: str,
        same_origin: bool,
    ) -> str:
        """Check the passphrase and open the session; return the cookie value.

        Failures are indistinguishable on purpose: an unknown principal, a wrong passphrase and
        a throttled principal all raise the same error, and the caller renders one message. What
        this does **not** do is accept a request that did not come from a browser form of this
        origin — the same check the OAuth consent step makes.
        """

        if not same_origin:
            raise AuthenticationRefused("origen no permitido")
        if not self.configured:
            raise AuthenticationRefused("no hay ninguna identidad configurada para aprobar")
        refused = ""
        with self._state.transaction() as transaction:
            if self._lock_remaining(transaction, principal_key) > 0:
                # Raising inside the block would roll it back; the failure count has to survive
                # the failure, or the throttle would never fill.
                raise AuthenticationRefused("demasiados intentos")
            expected = self._passwords.get(principal_key)
            given = digest(passphrase or "")
            # Constant-time even when the principal is unknown: compare against a digest of the
            # same shape so the timing does not answer "does this principal exist?".
            reference = expected or digest(secrets.token_hex(32))
            matched = secrets.compare_digest(reference, given)
            if expected is None or not matched:
                self._record_failure(transaction, principal_key)
                refused = "no se pudo acreditar la identidad"
            else:
                transaction.delete(FAILURES, principal_key)
        if refused:
            raise AuthenticationRefused(refused)
        return self.start(principal_key)[0]

    def start(self, principal_key: str) -> tuple[str, HumanSession]:
        """Open a session. Callers must have authenticated first (see :meth:`authenticate`)."""

        if principal_key not in self._passwords:
            raise AuthenticationRefused("ese principal no puede aprobar en este servidor")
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
                    raise AuthenticationRefused("demasiadas sesiones humanas abiertas")
            transaction.put(
                SESSIONS,
                digest(cookie),
                {
                    "principal_key": session.principal_key,
                    "csrf": session.csrf,
                    "expires_at": session.expires_at,
                    # The credential this session was opened with, not the credential itself:
                    # rotating the passphrase has to end the sessions the old one opened, and
                    # otherwise there is no way for an operator to close them.
                    "credential": self._passwords[principal_key],
                },
                expires_at=session.expires_at,
            )
        return cookie, session

    def resolve(self, cookie: str | None) -> HumanSession | None:
        """The session behind a cookie, if it is still the session the current phrase opened.

        A rotated passphrase leaves no live session behind: the stored digest stops matching and
        the row is dropped on sight. Without this, "change the phrase" would only stop *new*
        logins while every cookie issued before kept approving.
        """

        if not cookie:
            return None
        identifier = digest(cookie)
        with self._state.transaction() as transaction:
            row = transaction.get(SESSIONS, identifier)
            if row is None:
                return None
            current = self._passwords.get(str(row.get("principal_key", "")))
            if current is None or not secrets.compare_digest(
                current, str(row.get("credential", ""))
            ):
                transaction.delete(SESSIONS, identifier)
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
            return transaction.delete(SESSIONS, digest(cookie))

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

    def _lock_remaining(self, transaction: Transaction, principal_key: str) -> float:
        """Seconds the surface is still paused for this principal. Zero means "try now".

        The pause starts at ``max_failures`` and doubles with every further failure, capped at
        :data:`MAX_BACKOFF`. A lock tied to a 15-minute window would let anybody deny approvals
        to the one person who can give them with five requests; a bounded one cannot, and the
        owner only ever waits a minute.
        """

        row = transaction.get(FAILURES, principal_key)
        if row is None:
            return 0.0
        count = int(row.get("count", 0))
        if count < self._max_failures:
            return 0.0
        last = float(row.get("at", 0.0))
        delay = min(self._max_backoff, BACKOFF_BASE ** (count - self._max_failures + 1))
        return max(0.0, last + delay - self._clock())

    def _record_failure(self, transaction: Transaction, principal_key: str) -> None:
        row = transaction.get(FAILURES, principal_key)
        if row is None and transaction.count(FAILURES) >= MAX_FAILURE_KEYS:
            # Bounded, because the key comes from an unauthenticated form: no new row, and the
            # refusal above still happens either way.
            transaction.sweep_expired()
            if transaction.count(FAILURES) >= MAX_FAILURE_KEYS:
                return
        count = int((row or {}).get("count", 0)) + 1
        transaction.put(
            FAILURES,
            principal_key,
            {"count": count, "at": self._clock()},
            expires_at=self._clock() + self._failure_window,
        )


__all__ = [
    "FAILURES",
    "MAX_FAILURES",
    "SESSION_COOKIE",
    "SESSION_TTL",
    "AuthenticationRefused",
    "HumanSession",
    "HumanSessions",
    "digest",
]
