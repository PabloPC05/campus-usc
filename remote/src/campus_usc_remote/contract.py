"""The provider contract: what a remote deployment may ask for, and what it may never receive.

Two halves, deliberately separate:

* :class:`ReadProvider` — courses, contents and events for **one** principal.
* :class:`WriteProvider` — a declared intent, answered by whoever implements writes. This
  repository's prototype ships no write implementation beyond a refusal, because the roadmap
  allows mutations only locally and with confirmation.

The property that matters is a negative one, and it is checkable: **no method in this module
takes a credential**. There is no ``session``, ``cookie``, ``token``, ``password`` or
``sesskey`` parameter anywhere, so a remote deployment physically cannot ask a student for
their Campus session through a provider call. ``remote/tests/test_contract.py`` walks every
signature and fails if one appears.

The other half of the property is that every method takes the :class:`Principal` it answers
for. A provider that ignores the principal is a bug the isolation tests catch, not a design
option, so the argument is not optional and not defaulted.
"""

from __future__ import annotations

import re
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any, Protocol, runtime_checkable

# A provider namespace is opaque and short: it is not a domain, not a URL and not a Moodle
# identifier, because a remote surface has no reason to name the university anywhere.
_PROVIDER = re.compile(r"[a-z0-9][a-z0-9_-]{0,31}\Z")


class ProviderError(Exception):
    """Base class for every refusal a provider makes."""


class PrincipalNotFound(ProviderError):
    """There is no such principal here. Fail closed: never fall back to a default account."""


class ResourceNotFound(ProviderError):
    """The requested resource does not exist *for this principal*."""


@dataclass(frozen=True, slots=True)
class Principal:
    """The resource owner a request is answered for, inside one provider namespace.

    ``principal_id`` is opaque and unique **per provider**: it is not a university identifier,
    not an e-mail and not a student number, because the prototype must not need any of those.
    ``provider`` is what makes an identity a pair: two namespaces may both know
    ``prc_alfa`` and they are different people, so a token subject carries both and the
    registry resolves the pair, never the bare id.
    """

    principal_id: str
    display_name: str
    provider: str = "simulado"

    def __post_init__(self) -> None:
        if not self.principal_id or any(char.isspace() for char in self.principal_id):
            raise ValueError("principal_id debe ser un identificador opaco sin espacios")
        if not self.display_name.strip():
            raise ValueError("display_name no puede estar vacío")
        if not _PROVIDER.match(self.provider):
            raise ValueError("provider debe ser un identificador opaco en minúsculas")

    @property
    def key(self) -> str:
        """``provider/principal``: the pair every store, ticket and cache is keyed by."""

        return f"{self.provider}/{self.principal_id}"

    @property
    def subject(self) -> str:
        """What a token's ``sub`` carries. Parsed by :func:`parse_subject`."""

        return self.key


def parse_subject(subject: str) -> tuple[str, str]:
    """Split a token subject into ``(provider, principal_id)``, refusing anything odd."""

    if not isinstance(subject, str) or subject.count("/") != 1:
        raise ValueError("el sujeto debe tener la forma provider/principal")
    provider, principal_id = subject.split("/", 1)
    if not _PROVIDER.match(provider) or not principal_id.strip():
        raise ValueError("el sujeto debe tener la forma provider/principal")
    return provider, principal_id


@runtime_checkable
class ReadProvider(Protocol):
    """The read half of the contract.

    Every method takes the principal first: the answer is *that* principal's data or an
    error, never "the" data. Implementations must not keep a current user anywhere.
    """

    name: str
    # A provider that is not a simulation has no business behind a remote surface: the whole
    # point of the prototype is that there is nothing real to reach. The registry refuses any
    # provider whose ``fictitious`` is not exactly ``True``, so wiring a real one is an obvious
    # edit that a test catches instead of a plausible-looking import.
    fictitious: bool

    def courses(self, principal: Principal) -> list[dict[str, Any]]:
        """The principal's courses, in the engine's shape (``campus_usc_core.domain``)."""

    def course_contents(self, principal: Principal, course_id: int) -> dict[str, Any]:
        """One course's sections and modules, for this principal only."""

    def events(self, principal: Principal, *, limit: int = 20) -> list[dict[str, Any]]:
        """Upcoming events, already filtered to this principal's courses."""


@runtime_checkable
class WriteProvider(Protocol):
    """The write half of the contract: compare-and-set over synthetic resources.

    Two methods, and their order is the security property. ``snapshot`` is what a preview shows
    a person; ``apply`` re-reads the version **inside the same transaction** that mutates, so the
    value a person approved cannot change between the check and the write. A provider that
    implemented ``apply`` as "read, then write" would reintroduce the time-of-check/time-of-use
    hole this prototype was audited for, which is why the expected version is a parameter of the
    mutation and not a separate call.

    ``state_store`` is the third obligation, and it is an attribute rather than a method because
    it is not an operation: atomicity with consent cannot be assumed, it holds only when ``apply``
    mutates inside the *caller's* transaction, which is true exactly when the provider mutates
    through the same :class:`~campus_usc_remote.state.StateStore` object (nesting is a property of
    that store, not of the provider). Declare it, or declare ``None`` and be served through the
    ``unknown``-before-call path: slower to recover and honest about it, never a write that
    happened while the answer said otherwise.

    Neither method takes a credential, and ``apply`` refuses a resource the principal does not
    own with the same answer as one that does not exist.
    """

    name: str
    provider_id: str
    # The store whose transactions ``apply`` mutates inside, or ``None`` when the provider lives
    # elsewhere. Left unset, it is read as ``None``: the safe side of the mistake.
    state_store: Any

    def snapshot(self, principal: Principal, resource: str) -> int | None:
        """The version of ``resource`` for this principal, or ``None`` if it is not theirs."""

    def apply(
        self,
        principal: Principal,
        *,
        action_id: str,
        resource: str,
        payload: Mapping[str, Any],
        attachments: Sequence[Any],
        expected_version: int | None,
    ) -> Any:
        """Apply the write if the version still matches, or raise."""


@runtime_checkable
class PrincipalDirectory(Protocol):
    """How the gateway goes from a token subject to a principal and its provider.

    ``resolve_subject`` must raise :class:`PrincipalNotFound` for anything it does not know:
    an unknown subject is a 401, never a guest account.
    """

    def resolve(self, principal_id: str) -> Principal: ...

    def resolve_subject(self, subject: str) -> Principal: ...

    def provider_for(self, principal: Principal) -> ReadProvider: ...
