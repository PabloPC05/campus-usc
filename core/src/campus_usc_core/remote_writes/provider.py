"""The only endpoint the remote-write adapter is allowed to talk to: a simulator.

Nothing here reaches ``cv.usc.es``.  ``SimulatedWriteProvider`` owns a small fictional
campus (course 101 has a forum and a choice, assignment 4001 belongs to the student),
tracks a version per resource the way an ETag would, records every write it applies and
can be told to fail in the three ways that matter:

* ``denied`` — Moodle's own permissions forbid the write on that resource;
* ``reject`` — the write is refused before being applied;
* ``timeout_after`` — the write *is* applied and the response is lost, which is the
  only honest source of an uncertain outcome.

``RealWriteProvider`` exists so the seam is documented in code and not only in prose: a
reviewer sees the constructor that refuses, and the adapter refuses anything that is not
exactly the simulated class, so flipping a flag cannot enable real writes.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field
from typing import Any, Literal

from .attachments import SyntheticAttachment
from .errors import RemoteWriteError
from .inventory import RemoteAction

FaultMode = Literal["denied", "reject", "timeout_after"]


class ProviderDenied(RemoteWriteError):
    """The campus refuses this action on this resource; nothing was written."""

    code = "provider_denied"
    http_status = 403


class ProviderRejected(RemoteWriteError):
    """The campus rejected the request before applying it."""

    code = "provider_rejected"
    http_status = 422


class ProviderAmbiguous(RemoteWriteError):
    """The request may have been applied: no answer came back."""

    code = "provider_ambiguous"
    http_status = 504


@dataclass(frozen=True, slots=True)
class ProviderResult:
    applied: bool
    resource_version: int | None = None
    duplicate: bool = False
    detail: dict[str, Any] = field(default_factory=dict)


#: Fictional campus used by the tests: identifiers only, no real student anywhere.
DEFAULT_RESOURCES: Mapping[str, int] = {
    "course:101": 4,
    "course:101/cm:1501": 2,
    "course:101/forum:2001": 7,
    "course:101/forum:2001/post:2101": 3,
    "course:101/choice:3001": 5,
    "assignment:4001": 2,
    "course_module:4501": 2,
    "user:5001": 1,
    "calendar:self": 9,
    "calendar:event:6001": 1,
}


class SimulatedWriteProvider:
    """In-memory Moodle stand-in.  Never performs a network call."""

    simulated = True
    name = "simulated"

    def __init__(
        self,
        resources: Mapping[str, int] | None = None,
        *,
        denied: Sequence[str] = (),
    ) -> None:
        self._versions: dict[str, int | None] = dict(resources or DEFAULT_RESOURCES)
        self._denied: set[str] = set(denied)
        self._writes: list[dict[str, Any]] = []
        self._applied: dict[str, ProviderResult] = {}
        self._faults: dict[str, FaultMode] = {}

    # -- inspection ---------------------------------------------------------------
    @property
    def writes(self) -> tuple[dict[str, Any], ...]:
        return tuple(self._writes)

    def write_count(self, resource: str | None = None) -> int:
        if resource is None:
            return len(self._writes)
        return sum(1 for item in self._writes if item["resource"] == resource)

    def version_of(self, resource: str) -> int | None:
        return self._versions.get(resource)

    # -- test controls ------------------------------------------------------------
    def deny(self, resource: str) -> None:
        self._denied.add(resource)

    def allow(self, resource: str) -> None:
        self._denied.discard(resource)

    def inject_fault(self, resource: str, mode: FaultMode) -> None:
        self._faults[resource] = mode

    def clear_faults(self) -> None:
        self._faults.clear()

    def register(self, resource: str, version: int = 1) -> None:
        self._versions[resource] = version

    # -- provider contract --------------------------------------------------------
    async def version(self, resource: str) -> int | None:
        return self._versions.get(resource)

    async def permission(self, resource: str) -> bool:
        return resource not in self._denied

    async def lookup(self, idempotency_key: str) -> ProviderResult | None:
        return self._applied.get(idempotency_key)

    async def execute(
        self,
        *,
        action: RemoteAction,
        resource: str,
        payload: Mapping[str, Any],
        attachments: Sequence[SyntheticAttachment],
        idempotency_key: str,
    ) -> ProviderResult:
        if resource in self._denied:
            raise ProviderDenied(
                "El Campus no permite esta acción sobre este recurso con tu cuenta."
            )
        previous = self._applied.get(idempotency_key)
        if previous is not None:
            return ProviderResult(
                applied=previous.applied,
                resource_version=self._versions.get(resource),
                duplicate=True,
                detail=dict(previous.detail),
            )

        fault = self._faults.pop(resource, None)
        if fault == "reject":
            raise ProviderRejected("El Campus rechazó la petición sin aplicarla.")

        version = (self._versions.get(resource) or 0) + 1
        self._versions[resource] = version
        record = {
            "action": action.id,
            "engine_method": action.engine_method,
            "resource": resource,
            "payload": dict(payload),
            "attachments": [item.describe() for item in attachments],
            "version": version,
            "idempotency_key": idempotency_key,
        }
        self._writes.append(record)
        result = ProviderResult(
            applied=True,
            resource_version=version,
            detail={
                "engine_method": action.engine_method,
                "resource_version": version,
                "attachments": len(attachments),
            },
        )
        self._applied[idempotency_key] = result
        if fault == "timeout_after":
            raise ProviderAmbiguous(
                "La escritura se aplicó y la respuesta se perdió; no se puede confirmar "
                "el resultado."
            )
        return result


class RealWriteProvider:
    """The seam for a reviewed implementation.  It refuses to exist for now."""

    simulated = False
    name = "real"

    def __init__(self, *_args: Any, **_kwargs: Any) -> None:
        from .errors import RealWritesDisabled

        raise RealWritesDisabled(
            "Las escrituras reales en el Campus están deshabilitadas: requieren revisión "
            "de seguridad y autorización legítima. El adaptador solo acepta el proveedor "
            "simulado."
        )


__all__ = [
    "DEFAULT_RESOURCES",
    "FaultMode",
    "ProviderAmbiguous",
    "ProviderDenied",
    "ProviderRejected",
    "ProviderResult",
    "RealWriteProvider",
    "SimulatedWriteProvider",
]
