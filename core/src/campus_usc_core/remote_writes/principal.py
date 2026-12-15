"""Who the write belongs to, and what that principal is allowed to touch.

A remote surface serves several people at once, so an action has an owner: the pair
``(tenant, subject)`` the authentication layer resolved.  Nothing here knows a Moodle
password or a session cookie; the subject is an opaque identifier that the multiuser
server provides and the engine never sees.

Authorization is granular and defaults to deny: a grant names one scope *and* one
resource prefix, so "may write in the forum of course 12" is not "may write in any
forum".  ``require`` also returns a fingerprint of the grants that allowed the preview;
the adapter compares it before executing, which is how a revocation that lands between
the confirmation and the write turns into a refusal instead of a write.
"""

from __future__ import annotations

import hashlib
import re
import secrets
import time
from collections.abc import Callable
from dataclasses import dataclass

from .errors import PermissionDenied
from .inventory import SCOPES, RemoteAction

_IDENTIFIER = re.compile(r"[A-Za-z0-9._:-]{1,64}\Z")
_RESOURCE = re.compile(r"[A-Za-z0-9._:/-]{1,200}\Z")
MIN_GRANT_TTL = 60
MAX_GRANT_TTL = 24 * 60 * 60


@dataclass(frozen=True, slots=True)
class Principal:
    """The owner of a remote write, as the authentication layer identified them."""

    tenant: str
    subject: str

    def __post_init__(self) -> None:
        for name, value in (("tenant", self.tenant), ("subject", self.subject)):
            if not isinstance(value, str) or not _IDENTIFIER.match(value):
                raise ValueError(f"{name} no es un identificador válido")

    @property
    def key(self) -> str:
        return f"{self.tenant}/{self.subject}"


@dataclass(frozen=True, slots=True)
class Grant:
    """One permission: a scope, a resource prefix and an optional destructive right."""

    id: str
    tenant: str
    subject: str
    scope: str
    resource_prefix: str
    allow_destructive: bool
    expires_at: float

    def covers(self, resource: str, *, destructive: bool) -> bool:
        if destructive and not self.allow_destructive:
            return False
        if not self.resource_prefix:
            return True
        if resource == self.resource_prefix:
            return True
        return resource.startswith(f"{self.resource_prefix}/")


class AuthorizationService:
    """In-memory grants for the simulated provider.

    A multiuser deployment replaces this with a durable store behind the same three
    methods; the contract is documented in ``ESCRITURAS_REMOTAS.md``.
    """

    def __init__(self, clock: Callable[[], float] = time.time) -> None:
        self._clock = clock
        self._grants: dict[str, Grant] = {}
        self._revoked: set[str] = set()

    def grant(
        self,
        principal: Principal,
        scope: str,
        resource_prefix: str = "",
        *,
        ttl_seconds: int = 900,
        allow_destructive: bool = False,
    ) -> Grant:
        if scope not in SCOPES:
            raise ValueError(f"Permiso desconocido: {scope!r}")
        if not MIN_GRANT_TTL <= ttl_seconds <= MAX_GRANT_TTL:
            raise ValueError(f"ttl_seconds debe estar entre {MIN_GRANT_TTL} y {MAX_GRANT_TTL}")
        if resource_prefix and not _RESOURCE.match(resource_prefix):
            raise ValueError("resource_prefix no es válido")
        grant = Grant(
            id=secrets.token_hex(8),
            tenant=principal.tenant,
            subject=principal.subject,
            scope=scope,
            resource_prefix=resource_prefix,
            allow_destructive=allow_destructive,
            expires_at=self._clock() + ttl_seconds,
        )
        self._grants[grant.id] = grant
        return grant

    def revoke(self, grant_id: str) -> bool:
        if grant_id not in self._grants:
            return False
        self._grants.pop(grant_id, None)
        self._revoked.add(grant_id)
        return True

    def revoke_principal(self, principal: Principal) -> int:
        doomed = [
            grant.id
            for grant in self._grants.values()
            if grant.tenant == principal.tenant and grant.subject == principal.subject
        ]
        for grant_id in doomed:
            self.revoke(grant_id)
        return len(doomed)

    def active(self, principal: Principal, scope: str | None = None) -> tuple[Grant, ...]:
        now = self._clock()
        return tuple(
            grant
            for grant in self._grants.values()
            if grant.tenant == principal.tenant
            and grant.subject == principal.subject
            and grant.expires_at > now
            and (scope is None or grant.scope == scope)
        )

    def fingerprint(self, principal: Principal, action: RemoteAction, resource: str) -> str:
        """Stable hash of the grants that authorize this exact write."""

        applicable = sorted(
            grant.id
            for grant in self.active(principal, action.scope)
            if grant.covers(resource, destructive=action.destructive)
        )
        material = "|".join([principal.key, action.id, resource, *applicable])
        return hashlib.sha256(material.encode("utf-8")).hexdigest()

    def require(self, principal: Principal, action: RemoteAction, resource: str) -> str:
        """Return the grants fingerprint or refuse with ``PermissionDenied``."""

        grants = [
            grant
            for grant in self.active(principal, action.scope)
            if grant.covers(resource, destructive=action.destructive)
        ]
        if not grants:
            raise PermissionDenied(
                f"El principal no tiene un permiso que cubra {action.id} sobre {resource}."
            )
        return self.fingerprint(principal, action, resource)

    def describe(self, principal: Principal) -> list[dict[str, object]]:
        return [
            {
                "id": grant.id,
                "scope": grant.scope,
                "resource_prefix": grant.resource_prefix,
                "allow_destructive": grant.allow_destructive,
                "expires_in_seconds": max(0, int(grant.expires_at - self._clock())),
            }
            for grant in sorted(self.active(principal), key=lambda item: item.id)
        ]


__all__ = ["AuthorizationService", "Grant", "Principal"]
