"""The identity seam: who the resource owner is, asserted once, at consent time.

This is the one place a real deployment must not reuse. In the prototype the resource owners
are the fictional students of ``fixtures.py`` and the assertion is a form field; there is no
password, no session and no institutional login, because inventing one here would be exactly
the "paste your Campus cookie" door the roadmap closes.

A real deployment replaces :class:`SimulatedIdentities` with an assertion backed by a real
identity provider, and the rest of this package does not change: the only contract is "given a
consent submission, return the principal it belongs to, or ``None``". Anything it returns must
also be known to the principal registry, so an assertion that invents a principal gets a
refusal from the registry rather than a token.
"""

from __future__ import annotations

from typing import Protocol

from starlette.requests import Request

from .contract import Principal, PrincipalDirectory, PrincipalNotFound


class ConsentError(ValueError):
    """The consent request is unknown, expired or already used."""


class IdentityAssertion(Protocol):
    """Return the principal behind a consent submission, or ``None`` if it is not asserted."""

    name: str

    async def identify(self, request: Request) -> Principal | None: ...


class SimulatedIdentities:
    """Fictional identities, selected by a form field. Prototype seam, replaced in production."""

    name = "simulada"

    def __init__(self, directory: PrincipalDirectory) -> None:
        self._directory = directory

    async def identify(self, request: Request) -> Principal | None:
        form = await request.form()
        subject = form.get("subject")
        if not isinstance(subject, str) or not subject.strip():
            return None
        try:
            # The asserted identity is a `provider/principal` pair: a bare id would be
            # ambiguous the moment a second namespace exists.
            return self._directory.resolve_subject(subject.strip())
        except PrincipalNotFound:
            return None

    def choices(self) -> tuple[Principal, ...]:
        return self._directory.known()
