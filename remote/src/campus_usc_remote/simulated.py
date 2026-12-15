"""A read provider over the fictional fixtures — no network, no credential, no engine.

The simulated provider is not a stub: it filters by principal on every call, so the tests above
it prove the gateway passes the right principal instead of proving a hard-coded return value.
It never opens a socket and never reads a credential, because it has none to read. Writes live
in :mod:`campus_usc_remote.provider`, which owns the synthetic resources and their versions.
"""

from __future__ import annotations

from typing import Any

from campus_usc_core.domain import normalise_course, normalise_event

from . import fixtures
from .contract import Principal, PrincipalNotFound, ResourceNotFound


class SimulatedReadProvider:
    """Reads from ``fixtures`` for the principal the caller names, and for nobody else.

    ``namespace`` is the provider id reported to the registry and used to key anything that
    must not be shared between namespaces. ``datasets`` exists so a test can register a second
    fictitious provider whose ``prc_alfa`` is a different person with different data: that is
    what proves a token cannot cross namespaces, instead of proving a dict lookup.
    """

    name = "simulado"
    fictitious = True

    def __init__(
        self,
        namespace: str = "simulado",
        *,
        datasets: dict[str, dict[str, Any]] | None = None,
    ) -> None:
        self.name = namespace
        self._datasets = datasets

    def courses(self, principal: Principal) -> list[dict[str, Any]]:
        return [normalise_course(course) for course in self._dataset(principal)["courses"]]

    def course_contents(self, principal: Principal, course_id: int) -> dict[str, Any]:
        dataset = self._dataset(principal)
        contents = dataset["contents"].get(course_id)
        if contents is None:
            # Same answer whether the course belongs to another student or does not exist:
            # the caller must not be able to tell the difference.
            raise ResourceNotFound("ese curso no está entre los tuyos")
        course = next((item for item in dataset["courses"] if item["id"] == course_id), None)
        return {
            "course": normalise_course(course) if course else {"id": course_id},
            "sections": contents["sections"],
            "content_is_untrusted": True,
        }

    def events(self, principal: Principal, *, limit: int = 20) -> list[dict[str, Any]]:
        if limit <= 0:
            return []
        raw = sorted(self._dataset(principal)["events"], key=lambda event: event["timestart"])
        return [normalise_event(event) for event in raw[:limit]]

    def _dataset(self, principal: Principal) -> dict[str, Any]:
        if self._datasets is not None:
            dataset = self._datasets.get(principal.principal_id)
            if dataset is None:
                raise PrincipalNotFound("ese principal no tiene datos aquí")
            return dataset
        try:
            return fixtures.dataset(principal.principal_id)
        except KeyError as exc:  # fail closed: no dataset means no data, never a default
            raise PrincipalNotFound("ese principal no tiene datos aquí") from exc
