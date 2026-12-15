"""Grants and tokens, addressed by SHA-256 digest, kept in the shared transactional state.

What is stored is a digest, not the token: a heap dump, a log line or an accidental ``repr``
of this object cannot be replayed as a bearer token. The plaintext exists once, in the
response of the endpoint that mints it, and nowhere else.

One documented exception: the client secret stays readable, because the library's client
authenticator compares it in constant time against the registered value. A real deployment
would store a hash and own its ``/token`` handler; the tokens and codes here do not have that
excuse, and are digests.

Three properties the tests rely on, and which the call sites must not undermine:

* **single use** — authorization codes and pending consent requests are read and deleted in
  one transaction, so two concurrent exchanges cannot both find the same record;
* **expiry is checked on read** — an expired row is dropped by the store and reported as
  missing, so a clock that jumps forward revokes rather than extends;
* **a family dies together** — a refresh token that is presented twice revokes its whole
  family (access tokens included), which is the standard answer to a stolen, rotated token.

The backend is :mod:`campus_usc_remote.state`: in memory by default, SQLite if a deployment
names a file. Both are one node. A second machine does not see revocations, and ``REMOTO.md``
says that instead of pretending otherwise.
"""

from __future__ import annotations

import hashlib
import secrets
import time
from collections.abc import Callable
from dataclasses import dataclass, field

from mcp.shared.auth import OAuthClientInformationFull

from .state import InMemoryStateStore, StateStore, Transaction

_ACCESS_PREFIX = "ars_"  # recognisable on purpose: a leaked token is easy to grep for
_REFRESH_PREFIX = "rt_"
_CODE_PREFIX = "cd_"

CLIENTS = "oauth.clients"
PENDING = "oauth.pending"
CODES = "oauth.codes"
ACCESS = "oauth.access"
REFRESH = "oauth.refresh"
REVOKED = "oauth.revoked"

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


@dataclass(frozen=True, slots=True)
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


def _record(value: dict[str, object]) -> dict[str, object]:
    """Normalise a decoded row: tuples come back from storage as lists."""

    normalised = dict(value)
    for key in ("scopes",):
        if key in normalised and isinstance(normalised[key], list):
            normalised[key] = tuple(normalised[key])
    return normalised


class AuthStore:
    """Client registrations, pending consents, codes and tokens for one deployment."""

    def __init__(
        self,
        *,
        clock: Callable[[], float] = time.time,
        state: StateStore | None = None,
    ) -> None:
        self._clock = clock
        self._state = state if state is not None else InMemoryStateStore(clock=clock)

    @property
    def state(self) -> StateStore:
        return self._state

    # -- clients ---------------------------------------------------------------------------

    def save_client(self, client: OAuthClientInformationFull) -> None:
        if not client.client_id:
            raise ValueError("el cliente debe tener un client_id")
        with self._state.transaction() as transaction:
            transaction.put(CLIENTS, client.client_id, client.model_dump(mode="json"))

    def client(self, client_id: str) -> OAuthClientInformationFull | None:
        with self._state.transaction() as transaction:
            row = transaction.get(CLIENTS, client_id)
        if row is None:
            return None
        return OAuthClientInformationFull.model_validate(row)

    # -- pending consent -------------------------------------------------------------------

    def put_pending(self, pending: PendingRequest) -> None:
        with self._state.transaction() as transaction:
            transaction.sweep_expired()
            same_client = sum(
                1
                for _, row in transaction.items(PENDING)
                if row.get("client_id") == pending.client_id
            )
            if (
                transaction.count(PENDING) >= MAX_PENDING_TOTAL
                or same_client >= MAX_PENDING_PER_CLIENT
            ):
                raise GrantStoreFull("demasiadas peticiones de consentimiento pendientes")
            transaction.put(
                PENDING, pending.request_id, _plain(pending), expires_at=pending.expires_at
            )

    def take_pending(self, request_id: str) -> PendingRequest | None:
        # Read and delete in one transaction: two concurrent submissions of the same consent
        # form cannot both find a request, which is the whole point of "single use".
        with self._state.transaction() as transaction:
            row = transaction.get(PENDING, request_id)
            if row is None:
                return None
            transaction.delete(PENDING, request_id)
        return PendingRequest(**_record(row))

    def pending_count(self) -> int:
        with self._state.transaction() as transaction:
            return transaction.count(PENDING)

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
            scopes=tuple(scopes),
            resource=resource,
            code_challenge=code_challenge,
            redirect_uri=redirect_uri,
            redirect_uri_provided_explicitly=redirect_uri_provided_explicitly,
            expires_at=self._clock() + ttl,
        )
        with self._state.transaction() as transaction:
            transaction.sweep_expired()
            if transaction.count(CODES) >= MAX_CODES:
                raise GrantStoreFull("demasiados códigos pendientes")
            transaction.put(CODES, digest(code), _plain(record), expires_at=record.expires_at)
        return code

    def take_code(self, code: str) -> CodeRecord | None:
        key = digest(code)
        with self._state.transaction() as transaction:
            row = transaction.get(CODES, key)
            if row is None:
                return None
            transaction.delete(CODES, key)
        return CodeRecord(**_record(row))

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
        with self._state.transaction() as transaction:
            if family_id is not None and transaction.get(REVOKED, family_id) is not None:
                # A refresh token of a dead family must not mint anything, even if the record
                # is still in flight somewhere.
                raise KeyError("familia revocada")
            transaction.put(
                ACCESS,
                digest(access_token),
                {
                    "client_id": client_id,
                    "subject": subject,
                    "scopes": list(scopes),
                    "resource": resource,
                    "family_id": family,
                    "expires_at": now + access_ttl,
                },
                expires_at=now + access_ttl,
            )
            transaction.put(
                REFRESH,
                digest(refresh_token),
                {
                    "client_id": client_id,
                    "subject": subject,
                    "scopes": list(scopes),
                    "resource": resource,
                    "family_id": family,
                    "rotated": False,
                    "expires_at": now + refresh_ttl,
                },
                expires_at=now + refresh_ttl,
            )
        return TokenPair(
            access_token=access_token,
            refresh_token=refresh_token,
            expires_in=access_ttl,
            scopes=tuple(scopes),
            family_id=family,
        )

    def access(self, token: str) -> AccessRecord | None:
        key = digest(token)
        with self._state.transaction() as transaction:
            row = transaction.get(ACCESS, key)
            if row is None:
                return None
            if (
                row["family_id"] != ""
                and transaction.get(REVOKED, str(row["family_id"])) is not None
            ):
                transaction.delete(ACCESS, key)
                return None
        return AccessRecord(
            client_id=str(row["client_id"]),
            subject=str(row["subject"]),
            scopes=tuple(row["scopes"]),
            resource=str(row["resource"]),
            family_id=str(row["family_id"]),
            expires_at=float(row.get("expires_at", 0.0)),
        )

    def refresh(self, token: str) -> RefreshRecord | None:
        key = digest(token)
        with self._state.transaction() as transaction:
            row = transaction.get(REFRESH, key)
            if row is None:
                return None
            if transaction.get(REVOKED, str(row["family_id"])) is not None:
                transaction.delete(REFRESH, key)
                return None
        return RefreshRecord(
            client_id=str(row["client_id"]),
            subject=str(row["subject"]),
            scopes=tuple(row["scopes"]),
            resource=str(row["resource"]),
            family_id=str(row["family_id"]),
            expires_at=float(row.get("expires_at", 0.0)),
        )

    def was_rotated(self, token: str) -> bool:
        """True when this refresh token was already exchanged: that is a reuse, not an error."""

        with self._state.transaction() as transaction:
            row = transaction.get(REFRESH, digest(token))
        return bool(row and row.get("rotated"))

    def family_of(self, token: str) -> str | None:
        """The family of a token, even if it was rotated away, so a reuse can kill all of it."""

        key = digest(token)
        with self._state.transaction() as transaction:
            row = transaction.get(REFRESH, key) or transaction.get(ACCESS, key)
        return str(row["family_id"]) if row else None

    def rotate_refresh(self, token: str) -> RefreshRecord | None:
        """Mark a refresh token as exchanged, keeping it so a reuse can be detected."""

        key = digest(token)
        with self._state.transaction() as transaction:
            row = transaction.get(REFRESH, key)
            if row is None or row.get("rotated"):
                return None
            updated = dict(row)
            updated["rotated"] = True
            transaction.put(REFRESH, key, updated, expires_at=_expiry(row))
        return RefreshRecord(
            client_id=str(row["client_id"]),
            subject=str(row["subject"]),
            scopes=tuple(row["scopes"]),
            resource=str(row["resource"]),
            family_id=str(row["family_id"]),
            expires_at=_expiry(row) or 0.0,
        )

    # -- revocation ------------------------------------------------------------------------

    def revoke_access(self, token: str) -> bool:
        key = digest(token)
        with self._state.transaction() as transaction:
            transaction.sweep_expired()
            return transaction.delete(ACCESS, key)

    def revoke_refresh(self, token: str, *, whole_family: bool = True) -> bool:
        """Revoke a refresh token; by default its whole family goes with it."""

        key = digest(token)
        with self._state.transaction() as transaction:
            row = transaction.get(REFRESH, key)
            if row is None:
                return False
            if whole_family:
                return self._revoke_family(transaction, str(row["family_id"])) > 0
            transaction.delete(REFRESH, key)
            return True

    def revoke_family(self, family_id: str) -> int:
        with self._state.transaction() as transaction:
            return self._revoke_family(transaction, family_id)

    def revoke_principal(self, subject: str) -> int:
        """Kill every token of one student: what a "sign out everywhere" asks for.

        The authorization codes still in flight go with the tokens. A code is not a token, but
        exchanging one *mints* a token family, so leaving it alive would mean the principal is
        signed out and can be signed back in with something already handed out — measured
        against 73e459e: the live access token answered 401 and the outstanding code answered
        200. A pending consent request cannot be swept here because it names nobody until it is
        answered; that one is documented in ``REMOTO.md`` rather than silently kept.
        """

        removed = 0
        with self._state.transaction() as transaction:
            transaction.sweep_expired()
            families: set[str] = set()
            for bucket in (ACCESS, REFRESH):
                for key, row in transaction.items(bucket):
                    if row.get("subject") != subject:
                        continue
                    families.add(str(row["family_id"]))
                    transaction.delete(bucket, key)
                    removed += 1
            for key, row in transaction.items(CODES):
                if row.get("subject") == subject:
                    transaction.delete(CODES, key)
            for family in families:
                transaction.put(
                    REVOKED,
                    family,
                    {"revoked_at": self._clock()},
                    expires_at=self._clock() + _REVOKED_TTL,
                )
        return removed

    def counts(self) -> dict[str, int]:
        with self._state.transaction() as transaction:
            return {
                "clients": transaction.count(CLIENTS),
                "pending": transaction.count(PENDING),
                "codes": transaction.count(CODES),
                "access": transaction.count(ACCESS),
                "refresh": transaction.count(REFRESH),
                "revoked_families": transaction.count(REVOKED),
            }

    def sweep(self) -> int:
        """Drop expired records; returns how many disappeared."""

        return self._state.sweep()

    def _revoke_family(self, transaction: Transaction, family_id: str) -> int:
        removed = 0
        for bucket in (ACCESS, REFRESH):
            for key, row in transaction.items(bucket):
                if row.get("family_id") != family_id:
                    continue
                transaction.delete(bucket, key)
                removed += 1
        transaction.put(
            REVOKED,
            family_id,
            {"revoked_at": self._clock()},
            expires_at=self._clock() + _REVOKED_TTL,
        )
        return removed


# A revocation has to outlive the tokens it kills, or a replay of a rotated refresh token
# would be accepted again once the marker expired.
_REVOKED_TTL = 90 * 24 * 3_600


def _plain(record: object) -> dict[str, object]:
    """A dataclass as a JSON-safe row, with tuples flattened to lists."""

    values: dict[str, object] = {}
    for name in record.__dataclass_fields__:  # type: ignore[attr-defined]
        value = getattr(record, name)
        values[name] = list(value) if isinstance(value, tuple) else value
    return values


def _expiry(row: dict[str, object]) -> float | None:
    expires_at = row.get("expires_at")
    if isinstance(expires_at, int | float):
        return float(expires_at)
    return None


__all__ = [
    "AccessRecord",
    "AuthStore",
    "CodeRecord",
    "GrantStoreFull",
    "PendingRequest",
    "RefreshRecord",
    "TokenPair",
    "digest",
]
