"""Shared helpers for the remote-write suites: fictional students, fake clock, no network.

Everything here is synthetic.  There is no Moodle session, no cookie, no token and no
student data: the provider is ``SimulatedWriteProvider`` and the principals are strings.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Any

from campus_usc_core.remote_writes import (
    Approval,
    AttachmentQuota,
    AuditTrail,
    AuthorizationService,
    IdempotencyStore,
    Principal,
    RemoteWriteAdapter,
    ResourceLocks,
    SimulatedWriteProvider,
    SyntheticAttachment,
    TicketAuthority,
)

TENANT = "sim"
STUDENT = Principal(TENANT, "student-1")
OTHER_STUDENT = Principal(TENANT, "student-2")

ALL_SCOPES = (
    "campus.write.completion",
    "campus.write.calendar",
    "campus.write.forum",
    "campus.write.choice",
    "campus.write.assignment",
    "campus.write.message",
)


class FakeClock:
    """Monotonic-enough clock with explicit advancement; never reads the real time."""

    def __init__(self, start: float = 1_700_000_000.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds


def build_world(
    *,
    resources: Mapping[str, int] | None = None,
    tenant_wide_grants: bool = True,
    ttl_seconds: int = 120,
) -> tuple[RemoteWriteAdapter, SimulatedWriteProvider, AuthorizationService, FakeClock]:
    """A complete adapter wired to the simulator, with grants for one fictional student."""

    clock = FakeClock()
    provider = SimulatedWriteProvider(resources)
    authorizer = AuthorizationService(clock)
    adapter = RemoteWriteAdapter(
        provider,
        authorizer=authorizer,
        tickets=TicketAuthority(ttl_seconds=ttl_seconds, clock=clock),
        idempotency=IdempotencyStore(clock),
        locks=ResourceLocks(),
        audit=AuditTrail(clock=clock),
        quota=AttachmentQuota(),
        clock=clock,
    )
    if tenant_wide_grants:
        grant_everything(authorizer, STUDENT)
    return adapter, provider, authorizer, clock


def grant_everything(
    authorizer: AuthorizationService,
    principal: Principal,
    *,
    allow_destructive: bool = True,
    ttl_seconds: int = 900,
) -> None:
    for scope in ALL_SCOPES:
        authorizer.grant(
            principal,
            scope,
            "",
            ttl_seconds=ttl_seconds,
            allow_destructive=allow_destructive,
        )


def approval_for(preview: Mapping[str, Any], channel: str = "user_direct") -> Approval:
    return Approval(
        channel=channel,
        confirmation_id=preview["preview_id"],
        shown_digest=preview["summary_digest"],
    )


async def preview(
    adapter: RemoteWriteAdapter,
    action: str,
    payload: Mapping[str, Any],
    *,
    principal: Principal = STUDENT,
    attachments: Sequence[SyntheticAttachment] | None = None,
) -> dict[str, Any]:
    return await adapter.preview(principal, action, payload, attachments=attachments)


async def execute(
    adapter: RemoteWriteAdapter,
    action: str,
    payload: Mapping[str, Any],
    ticket: Mapping[str, Any],
    *,
    key: str,
    principal: Principal = STUDENT,
    channel: str = "user_direct",
    attachments: Sequence[SyntheticAttachment] | None = None,
    shown_digest: str | None = None,
) -> dict[str, Any]:
    approval = approval_for(ticket, channel)
    if shown_digest is not None:
        approval = Approval(channel, approval.confirmation_id, shown_digest)
    return await adapter.execute(
        principal,
        action,
        payload,
        confirmation_token=ticket["confirmation_token"],
        approval=approval,
        idempotency_key=key,
        attachments=attachments,
    )


FORUM_PAYLOAD: dict[str, Any] = {
    "course_id": 101,
    "forum_id": 2001,
    "subject": "Duda sobre el tema 3",
    "message": "Hola, ¿el examen entra en el tema 3? Gracias.",
}

MESSAGE_PAYLOAD: dict[str, Any] = {"recipient_user_id": 5001, "text": "¿Nos vemos mañana?"}

SUBMISSION_FILE = SyntheticAttachment(
    filename="practica-1.pdf", content=b"%PDF-1.4 synthetic fixture, not a real document\n"
)
