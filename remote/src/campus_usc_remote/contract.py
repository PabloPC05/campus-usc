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

from collections.abc import Mapping
from dataclasses import dataclass, field
from typing import Any, Protocol, runtime_checkable


class ProviderError(Exception):
    """Base class for every refusal a provider makes."""


class PrincipalNotFound(ProviderError):
    """There is no such principal here. Fail closed: never fall back to a default account."""


class ResourceNotFound(ProviderError):
    """The requested resource does not exist *for this principal*."""


class WriteRefused(ProviderError):
    """A write was attempted where writes are not available, or without its confirmation."""


@dataclass(frozen=True, slots=True)
class Principal:
    """The resource owner a request is answered for.

    ``principal_id`` is opaque and unique **per issuer**: it is not a university identifier,
    not an e-mail and not a student number, because the prototype must not need any of those.
    """

    principal_id: str
    display_name: str

    def __post_init__(self) -> None:
        if not self.principal_id or any(char.isspace() for char in self.principal_id):
            raise ValueError("principal_id debe ser un identificador opaco sin espacios")
        if not self.display_name.strip():
            raise ValueError("display_name no puede estar vacío")


@runtime_checkable
class ReadProvider(Protocol):
    """The read half of the contract.

    Every method takes the principal first: the answer is *that* principal's data or an
    error, never "the" data. Implementations must not keep a current user anywhere.
    """

    name: str

    def courses(self, principal: Principal) -> list[dict[str, Any]]:
        """The principal's courses, in the engine's shape (``campus_usc_core.domain``)."""

    def course_contents(self, principal: Principal, course_id: int) -> dict[str, Any]:
        """One course's sections and modules, for this principal only."""

    def events(self, principal: Principal, *, limit: int = 20) -> list[dict[str, Any]]:
        """Upcoming events, already filtered to this principal's courses."""


@dataclass(frozen=True, slots=True)
class WriteIntent:
    """A write, described as data so the policy can inspect it before anything happens.

    ``confirmation_id`` is not part of the intent: it is passed separately to
    :meth:`WriteProvider.apply` so that an intent built from model output can never carry
    its own permission.
    """

    action: str
    course_id: int | None = None
    target: str | None = None
    payload: Mapping[str, Any] = field(default_factory=dict)


@runtime_checkable
class WriteProvider(Protocol):
    """The write half of the contract, declared and not implemented in this prototype.

    Implementing it is a separate piece of work (see ``README.md``): the policy — scope,
    per-intent confirmation, one use, no Moodle contact — lives between the gateway and this
    protocol, so an implementation only executes an intent the policy already accepted.
    """

    name: str

    def apply(
        self, principal: Principal, intent: WriteIntent, *, confirmation_id: str
    ) -> dict[str, Any]:
        """Execute an accepted intent for this principal, or raise :class:`WriteRefused`."""


@runtime_checkable
class PrincipalDirectory(Protocol):
    """How the gateway goes from a token subject to a principal and its provider.

    ``resolve`` must raise :class:`PrincipalNotFound` for anything it does not know: an
    unknown subject is a 401, never a guest account.
    """

    def resolve(self, principal_id: str) -> Principal: ...

    def provider_for(self, principal: Principal) -> ReadProvider: ...
