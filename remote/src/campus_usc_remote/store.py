"""Grants and tokens, in this process's memory only, addressed by SHA-256 digest.

What is stored is a digest, not the token: a heap dump, a log line or an accidental ``repr``
of this object cannot be replayed as a bearer token. The plaintext exists once, in the
response of the endpoint that mints it, and nowhere else.

One documented exception: the client secret stays readable in memory, because the library's
client authenticator compares it in constant time against the registered value. A real
deployment would store a hash and own its ``/token`` handler; the tokens and codes here do not
have that excuse, and are digests.

Three properties the tests rely on, and which the call sites must not undermine:

* **single use** — authorization codes and pending consent requests are removed when taken,
  even when the exchange later fails;
* **expiry is checked on read** — an expired record is evicted and reported as missing, so a
  clock that jumps forward revokes rather than extends;
* **a family dies together** — a refresh token that is presented twice revokes its whole
  family (access tokens included), which is the standard answer to a stolen, rotated token.

The store is deliberately in-memory: one process, one dict, one lock. A second replica would
not see revocations, and the README says so instead of pretending otherwise.
"""

from __future__ import annotations

import hashlib
import secrets
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass, field

from mcp.shared.auth import OAuthClientInformationFull

_ACCESS_PREFIX = "ars_"  # recognisable on purpose: a leaked token is easy to grep for
_REFRESH_PREFIX = "rt_"
_CODE_PREFIX = "cd_"

# `/authorize` needs no credential, so it is the cheapest way to exhaust a process. These are
# caps, not tuning knobs: when they are reached the answer is a refusal, and expired rows are
# swept on every insert so a slow client cannot pin memory for ever.
MAX_PENDING_TOTAL = 2_000
MAX_PENDING_PER_CLIENT = 20
MAX_CODES = 4_000


class GrantStoreFull(RuntimeError):
    """The store is at its cap; the caller must refuse instead of allocating more."""


def digest(value: str) -> str:
    return hashlib.sha256(value.encode("utf-8")).hexdigest()


def _secret(prefix: str) -> str:
    return f"{prefix}{secrets.token_urlsafe(32)}"


@dataclass(slots=True)
class _Access:
    client_id: str
    subject: str
    scopes: tuple[str, ...]
    resource: str
    family_id: str
    issued_at: float
    expires_at: float


@dataclass(slots=True)
class _Refresh:
    client_id: str
    subject: str
    scopes: tuple[str, ...]
    resource: str
    family_id: str
    expires_at: float
    rotated: bool = False


@dataclass(frozen=True, slots=True)
class CodeRecord:
    client_id: str
    subject: str
    scopes: tuple[str, ...]
    resource: str
    code_challenge: str
    redirect_uri: str
    redirect_uri_provided_explicitly: bool
    expires_at: float


@dataclass(slots=True)
class PendingRequest:
    request_id: str
    client_id: str
    client_name: str
    scopes: tuple[str, ...]
    resource: str
    code_challenge: str
    redirect_uri: str
    redirect_uri_provided_explicitly: bool
    state: str | None
    expires_at: float


@dataclass(frozen=True, slots=True)
class TokenPair:
    # `repr=False`: the plaintext exists for the caller that writes the HTTP response, and a
    # future `logger.debug("%s", pair)` must not undo the rest of this module.
    access_token: str = field(repr=False)
    refresh_token: str = field(repr=False)
    expires_in: int
    scopes: tuple[str, ...]
    family_id: str


@dataclass(frozen=True, slots=True)
class AccessRecord:
    client_id: str
    subject: str
    scopes: tuple[str, ...]
    resource: str
    family_id: str
    expires_at: float


@dataclass(frozen=True, slots=True)
class RefreshRecord:
    client_id: str
    subject: str
    scopes: tuple[str, ...]
    resource: str
    family_id: str
    expires_at: float


@dataclass(slots=True)
class _State:
    clients: dict[str, OAuthClientInformationFull] = field(default_factory=dict)
    pending: dict[str, PendingRequest] = field(default_factory=dict)
    codes: dict[str, CodeRecord] = field(default_factory=dict)
    access: dict[str, _Access] = field(default_factory=dict)
    refresh: dict[str, _Refresh] = field(default_factory=dict)
    by_subject: dict[str, set[str]] = field(default_factory=dict)
    revoked_families: set[str] = field(default_factory=set)


class AuthStore:
    """Client registrations, pending consents, codes and tokens for one process."""

    def __init__(self, *, clock: Callable[[], float] = time.time) -> None:
        self._clock = clock
        self._state = _State()
        self._lock = threading.RLock()

    # -- clients ---------------------------------------------------------------------------

    def save_client(self, client: OAuthClientInformationFull) -> None:
        if not client.client_id:
            raise ValueError("el cliente debe tener client_id")
        with self._lock:
            self._state.clients[client.client_id] = client

    def client(self, client_id: str) -> OAuthClientInformationFull | None:
        with self._lock:
            return self._state.clients.get(client_id)

    # -- pending consent -------------------------------------------------------------------

    def put_pending(self, pending: PendingRequest) -> None:
        with self._lock:
            self.sweep_locked()
            same_client = sum(
                1 for item in self._state.pending.values() if item.client_id == pending.client_id
            )
            if (
                len(self._state.pending) >= MAX_PENDING_TOTAL
                or same_client >= MAX_PENDING_PER_CLIENT
            ):
                raise GrantStoreFull("demasiadas peticiones de consentimiento pendientes")
            self._state.pending[pending.request_id] = pending

    def take_pending(self, request_id: str) -> PendingRequest | None:
        with self._lock:
            pending = self._state.pending.pop(request_id, None)
        if pending is None or pending.expires_at <= self._clock():
            return None
        return pending

    def pending_count(self) -> int:
        with self._lock:
            return len(self._state.pending)

    # -- authorization codes ---------------------------------------------------------------

    def issue_code(
        self,
        *,
        client_id: str,
        subject: str,
        scopes: tuple[str, ...],
        resource: str,
        code_challenge: str,
        redirect_uri: str,
        redirect_uri_provided_explicitly: bool,
        ttl: int,
    ) -> str:
        code = _secret(_CODE_PREFIX)
        record = CodeRecord(
            client_id=client_id,
            subject=subject,
            scopes=scopes,
            resource=resource,
            code_challenge=code_challenge,
            redirect_uri=redirect_uri,
            redirect_uri_provided_explicitly=redirect_uri_provided_explicitly,
            expires_at=self._clock() + ttl,
        )
        with self._lock:
            self.sweep_locked()
            if len(self._state.codes) >= MAX_CODES:
                raise GrantStoreFull("demasiados códigos pendientes")
            self._state.codes[digest(code)] = record
        return code

    def take_code(self, code: str) -> CodeRecord | None:
        with self._lock:
            record = self._state.codes.pop(digest(code), None)
        if record is None or record.expires_at <= self._clock():
            return None
        return record

    # -- tokens ----------------------------------------------------------------------------

    def issue_tokens(
        self,
        *,
        client_id: str,
        subject: str,
        scopes: tuple[str, ...],
        resource: str,
        access_ttl: int,
        refresh_ttl: int,
        family_id: str | None = None,
    ) -> TokenPair:
        now = self._clock()
        family = family_id or _secret("fam_")
        access_token = _secret(_ACCESS_PREFIX)
        refresh_token = _secret(_REFRESH_PREFIX)
        with self._lock:
            if family_id is not None and family_id in self._state.revoked_families:
                # A refresh token of a dead family must not mint anything, even if the record
                # is still in flight somewhere.
                raise KeyError("familia revocada")
            self._state.access[digest(access_token)] = _Access(
                client_id=client_id,
                subject=subject,
                scopes=scopes,
                resource=resource,
                family_id=family,
                issued_at=now,
                expires_at=now + access_ttl,
            )
            self._state.refresh[digest(refresh_token)] = _Refresh(
                client_id=client_id,
                subject=subject,
                scopes=scopes,
                resource=resource,
                family_id=family,
                expires_at=now + refresh_ttl,
            )
            self._state.by_subject.setdefault(subject, set()).update(
                {digest(access_token), digest(refresh_token)}
            )
        return TokenPair(
            access_token=access_token,
            refresh_token=refresh_token,
            expires_in=access_ttl,
            scopes=scopes,
            family_id=family,
        )

    def access(self, token: str) -> AccessRecord | None:
        key = digest(token)
        with self._lock:
            record = self._state.access.get(key)
            if record is None:
                return None
            if (
                record.expires_at <= self._clock()
                or record.family_id in self._state.revoked_families
            ):
                del self._state.access[key]
                self._state.by_subject.get(record.subject, set()).discard(key)
                return None
            return AccessRecord(
                client_id=record.client_id,
                subject=record.subject,
                scopes=record.scopes,
                resource=record.resource,
                family_id=record.family_id,
                expires_at=record.expires_at,
            )

    def refresh(self, token: str) -> RefreshRecord | None:
        key = digest(token)
        with self._lock:
            record = self._state.refresh.get(key)
            if record is None:
                return None
            if (
                record.expires_at <= self._clock()
                or record.family_id in self._state.revoked_families
            ):
                self._forget_refresh(key, record)
                return None
            return RefreshRecord(
                client_id=record.client_id,
                subject=record.subject,
                scopes=record.scopes,
                resource=record.resource,
                family_id=record.family_id,
                expires_at=record.expires_at,
            )

    def was_rotated(self, token: str) -> bool:
        """True when this refresh token was already exchanged: that is a reuse, not an error."""

        with self._lock:
            record = self._state.refresh.get(digest(token))
            return bool(record and record.rotated)

    def family_of(self, token: str) -> str | None:
        """The family of a token, even if it was rotated away, so a reuse can kill all of it."""

        key = digest(token)
        with self._lock:
            record = self._state.refresh.get(key) or self._state.access.get(key)
            return record.family_id if record else None

    def rotate_refresh(self, token: str) -> RefreshRecord | None:
        """Mark a refresh token as exchanged, keeping it so a reuse can be detected."""

        key = digest(token)
        with self._lock:
            record = self._state.refresh.get(key)
            if record is None or record.rotated:
                return None
            record.rotated = True
            return RefreshRecord(
                client_id=record.client_id,
                subject=record.subject,
                scopes=record.scopes,
                resource=record.resource,
                family_id=record.family_id,
                expires_at=record.expires_at,
            )

    def revoke_access(self, token: str) -> bool:
        key = digest(token)
        with self._lock:
            record = self._state.access.pop(key, None)
            if record is None:
                return False
            self._state.by_subject.get(record.subject, set()).discard(key)
            return True

    def revoke_refresh(self, token: str, *, whole_family: bool = True) -> bool:
        """Revoke a refresh token; by default its whole family goes with it."""

        key = digest(token)
        with self._lock:
            record = self._state.refresh.get(key)
            if record is None:
                return False
            if whole_family:
                return self.revoke_family(record.family_id) > 0
            self._forget_refresh(key, record)
            return True

    def revoke_family(self, family_id: str) -> int:
        with self._lock:
            self._state.revoked_families.add(family_id)
            removed = 0
            for key in [
                key for key, record in self._state.access.items() if record.family_id == family_id
            ]:
                subject = self._state.access[key].subject
                del self._state.access[key]
                self._state.by_subject.get(subject, set()).discard(key)
                removed += 1
            for key in [
                key for key, record in self._state.refresh.items() if record.family_id == family_id
            ]:
                subject = self._state.refresh[key].subject
                del self._state.refresh[key]
                self._state.by_subject.get(subject, set()).discard(key)
                removed += 1
            return removed

    def revoke_principal(self, subject: str) -> int:
        """Kill every token of one student: what a "sign out everywhere" asks for."""

        with self._lock:
            keys = self._state.by_subject.pop(subject, set())
            families = set()
            removed = 0
            for key in keys:
                if self._state.access.pop(key, None) is not None:
                    removed += 1
                record = self._state.refresh.pop(key, None)
                if record is not None:
                    families.add(record.family_id)
                    removed += 1
            self._state.revoked_families.update(families)
            return removed

    def counts(self) -> dict[str, int]:
        with self._lock:
            return {
                "clients": len(self._state.clients),
                "pending": len(self._state.pending),
                "codes": len(self._state.codes),
                "access": len(self._state.access),
                "refresh": len(self._state.refresh),
                "revoked_families": len(self._state.revoked_families),
            }

    def sweep(self) -> int:
        """Drop expired records; returns how many disappeared."""

        with self._lock:
            return self.sweep_locked()

    def sweep_locked(self) -> int:
        """`sweep` for a caller that already holds the lock."""

        now = self._clock()
        removed = 0
        for bucket in (
            self._state.codes,
            self._state.pending,
            self._state.access,
            self._state.refresh,
        ):
            expired = [key for key, item in bucket.items() if item.expires_at <= now]
            for key in expired:
                del bucket[key]
            removed += len(expired)

    def _forget_refresh(self, key: str, record: _Refresh) -> None:
        self._state.refresh.pop(key, None)
        self._state.by_subject.get(record.subject, set()).discard(key)
