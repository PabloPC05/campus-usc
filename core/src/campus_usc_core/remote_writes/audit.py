"""An append-only trail of what the remote-write layer decided, and why.

The trail exists to answer the question a security review always asks: *who asked for
this write, was it confirmed, and what happened*.  It therefore records identifiers,
digests and decisions, and stores no message body, no filename content and no course
text: the trail outlives the request, and the request's content belongs to the student.

Each entry is one attempt, from the preview to the outcome, joined by ``request_id``.
"""

from __future__ import annotations

import time
import uuid
from collections import deque
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from typing import Any, Literal

Decision = Literal[
    "previewed",
    "denied",
    "allowed",
    "replayed",
    "applied",
    "rejected",
    "conflict",
    "revoked",
    "unknown",
    "reconciled",
]

MAX_RECORDS = 1_000


@dataclass(frozen=True, slots=True)
class AuditRecord:
    at: float
    request_id: str
    tenant: str
    subject: str
    action: str
    resource: str
    decision: Decision
    reason: str = ""
    ticket_id: str | None = None
    idempotency_key: str | None = None
    summary_digest: str | None = None
    detail: dict[str, Any] | None = None

    def describe(self) -> dict[str, Any]:
        return {
            "at": self.at,
            "request_id": self.request_id,
            "principal": f"{self.tenant}/{self.subject}",
            "action": self.action,
            "resource": self.resource,
            "decision": self.decision,
            "reason": self.reason,
            "ticket_id": self.ticket_id,
            "idempotency_key": self.idempotency_key,
            "summary_digest": self.summary_digest,
            "detail": self.detail or {},
        }


class AuditTrail:
    def __init__(
        self,
        max_records: int = MAX_RECORDS,
        clock: Callable[[], float] = time.time,
    ) -> None:
        if max_records < 1:
            raise ValueError("max_records debe ser positivo")
        self._records: deque[AuditRecord] = deque(maxlen=max_records)
        self._clock = clock

    def new_request_id(self) -> str:
        return uuid.uuid4().hex

    def record(
        self,
        *,
        request_id: str,
        tenant: str,
        subject: str,
        action: str,
        resource: str,
        decision: Decision,
        reason: str = "",
        ticket_id: str | None = None,
        idempotency_key: str | None = None,
        summary_digest: str | None = None,
        detail: dict[str, Any] | None = None,
    ) -> AuditRecord:
        record = AuditRecord(
            at=self._clock(),
            request_id=request_id,
            tenant=tenant,
            subject=subject,
            action=action,
            resource=resource,
            decision=decision,
            reason=reason,
            ticket_id=ticket_id,
            idempotency_key=idempotency_key,
            summary_digest=summary_digest,
            detail=detail,
        )
        self._records.append(record)
        return record

    def records(self) -> tuple[AuditRecord, ...]:
        return tuple(self._records)

    def for_request(self, request_id: str) -> tuple[AuditRecord, ...]:
        return tuple(item for item in self._records if item.request_id == request_id)

    def for_principal(self, tenant: str, subject: str) -> tuple[AuditRecord, ...]:
        return tuple(
            item for item in self._records if item.tenant == tenant and item.subject == subject
        )

    def __iter__(self) -> Iterator[AuditRecord]:
        return iter(self.records())


__all__ = ["AuditRecord", "AuditTrail", "Decision"]
