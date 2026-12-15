"""The write provider: fictional resources, ownership checked, version compared atomically.

Two defects of the rejected prototype live here, and both are closed by construction rather
than by discipline:

* **ownership** — the provider knows who owns each resource. A write against somebody else's
  forum is answered exactly like a write against a resource that does not exist, so the caller
  cannot use this surface to discover what exists. Isolation does not depend on a grant whose
  resource prefix somebody forgot to set: the data itself is namespaced per principal;
* **check-and-act** — ``apply`` reads the ownership row, compares the expected version and
  mutates, all inside one state transaction. There is no window between "the version is what
  the human saw" and "write it", because the read and the write are the same transaction. That
  is what makes the TOCTOU audit finding impossible here instead of merely rarer.

Nothing in this module touches ``cv.usc.es`` or ``campus_usc_core``: the resources are the
synthetic ones of :mod:`campus_usc_remote.fixtures`, and the only effect of a successful write
is a new version and a new row in this process's state.
"""

from __future__ import annotations

import time
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from typing import Any

from . import fixtures
from .attachments import SyntheticAttachment
from .contract import Principal, ResourceNotFound
from .inventory import Conflict, Forbidden
from .state import StateStore

RESOURCES = "sim.resources"
WRITES = "sim.writes"


@dataclass(frozen=True, slots=True)
class ApplyResult:
    """What a successful write produced. ``version`` is the resource version after it."""

    version: int
    applied: bool = True
    detail: Mapping[str, Any] | None = None


class SimulatedWrites:
    """Writes over the synthetic dataset, one provider namespace, no network."""

    def __init__(
        self,
        state: StateStore,
        *,
        provider_id: str = fixtures.PROVIDER,
        clock: Callable[[], float] = time.time,
    ) -> None:
        self._state = state
        # What makes the atomic mode legitimate: `apply` mutates through this same store, so it
        # nests in the caller's transaction instead of committing behind its back.
        self.state_store = state
        self.resources_bucket = RESOURCES
        self.provider_id = provider_id
        self._clock = clock
        self.seed()

    def seed(self) -> int:
        """Load the synthetic ownership table once. Idempotent and safe to call twice."""

        seeded = 0
        with self._state.transaction() as transaction:
            for principal_id, resources in fixtures.WRITE_RESOURCES.items():
                owner = f"{self.provider_id}/{principal_id}"
                for resource, described in resources.items():
                    if transaction.get(RESOURCES, resource) is not None:
                        continue
                    transaction.put(
                        RESOURCES,
                        resource,
                        {
                            "owner": owner,
                            "kind": described["kind"],
                            "version": described["version"],
                        },
                    )
                    seeded += 1
        return seeded

    def snapshot(self, principal: Principal, resource: str) -> int | None:
        """The version a human would be shown, or ``None`` if the resource is not theirs."""
        with self._state.transaction() as transaction:
            row = transaction.get(RESOURCES, resource)
        if row is None or row.get("owner") != principal.key:
            return None
        return int(row["version"])

    def apply(
        self,
        principal: Principal,
        *,
        action_id: str,
        resource: str,
        payload: Mapping[str, Any],
        attachments: Sequence[SyntheticAttachment],
        expected_version: int | None,
    ) -> ApplyResult:
        """Compare-and-set: the version must still be the one approved, or nothing happens."""

        if expected_version is None:
            raise Conflict("esta escritura necesita una versión aprobada del recurso")
        with self._state.transaction() as transaction:
            row = transaction.get(RESOURCES, resource)
            if row is None or row.get("owner") != principal.key:
                # Same answer for "not yours" and "does not exist": no oracle.
                raise ResourceNotFound("ese recurso no está entre los tuyos")
            current = int(row["version"])
            if current != expected_version:
                raise Conflict(
                    "el recurso cambió desde la vista previa: no se envió nada, vuelve a revisarla"
                )
            version = current + 1
            transaction.put(
                RESOURCES,
                resource,
                {**dict(row), "version": version},
            )
            transaction.put(
                WRITES,
                f"{principal.key}|{resource}|{version}",
                {
                    "principal": principal.key,
                    "action": action_id,
                    "resource": resource,
                    "payload": dict(payload),
                    "attachments": [item.describe() for item in attachments],
                    "version": version,
                    "at": self._clock(),
                },
            )
        return ApplyResult(version=version, detail={"provider": self.provider_id})

    def history(self, principal: Principal, resource: str) -> tuple[Mapping[str, Any], ...]:
        """The synthetic effects of one resource, newest last. Used by tests and diagnostics."""

        with self._state.transaction() as transaction:
            rows = [
                row
                for _, row in transaction.items(WRITES)
                # Both, because a resource id can collide across principals in a deployment where
                # ids are not globally unique: one person's history is not another's.
                if row.get("resource") == resource and row.get("principal") == principal.key
            ]
        return tuple(sorted(rows, key=lambda row: int(row.get("version", 0))))


class NoWrites:
    """A provider that refuses every write, for a deployment that serves reads only."""

    def __init__(self, provider_id: str = fixtures.PROVIDER) -> None:
        self.provider_id = provider_id
        self.state_store = None

    def snapshot(self, principal: Principal, resource: str) -> int | None:
        raise Forbidden("esta superficie no escribe: no hay proveedor de escrituras")

    def apply(self, *_: Any, **__: Any) -> ApplyResult:
        raise Forbidden("esta superficie no escribe: no hay proveedor de escrituras")


__all__ = ["RESOURCES", "WRITES", "ApplyResult", "NoWrites", "SimulatedWrites"]
