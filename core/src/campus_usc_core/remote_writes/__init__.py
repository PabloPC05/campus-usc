"""Remote writes: confirmation-gated, principal-bound, and only against a simulator.

This package is the policy layer a remote MCP surface needs before it may write anything
on behalf of a student.  It adds no Moodle call: the action table names the ``UscService``
coroutine that already exists, and the provider performs it.  The only provider wired is
``SimulatedWriteProvider``; ``RemoteWriteAdapter`` refuses anything else, so real writes
stay disabled until a reviewed change replaces that guard.

Typical flow, always against the simulator::

    adapter = RemoteWriteAdapter(SimulatedWriteProvider())
    authorizer.grant(principal, "campus.write.forum", "course:101")
    preview = await adapter.preview(principal, "foro.nueva_discusion", payload)
    result = await adapter.execute(
        principal,
        "foro.nueva_discusion",
        payload,
        confirmation_token=preview["confirmation_token"],
        approval=Approval("user_direct", preview["preview_id"], preview["summary_digest"]),
        idempotency_key="req-0001-abc",
    )
"""

from __future__ import annotations

from .adapter import (
    REAL_WRITES_ENABLED,
    UNTRUSTED_APPROVAL_CHANNELS,
    USER_APPROVAL_CHANNEL,
    Approval,
    RemoteWriteAdapter,
)
from .attachments import (
    ALLOWED_EXTENSIONS,
    MAX_FILE_BYTES,
    MAX_FILES,
    MAX_TOTAL_BYTES,
    AttachmentQuota,
    SyntheticAttachment,
    attachment_digest,
    validate_attachments,
)
from .audit import AuditRecord, AuditTrail
from .concurrency import ResourceLocks
from .errors import (
    ActionNotAvailableRemotely,
    AuthorizationChanged,
    ConfirmationError,
    IdempotencyConflict,
    PayloadError,
    PermissionDenied,
    RealWritesDisabled,
    RemoteWriteError,
    ResourceConflict,
    TicketRevoked,
    UnknownActionError,
)
from .idempotency import IdempotencyStore
from .inventory import (
    ACTIONS,
    SCOPES,
    WRITE_EXCLUSIONS,
    RemoteAction,
    build_resource,
    describe_inventory,
    get_action,
    payload_digest,
    validate_payload,
)
from .principal import AuthorizationService, Grant, Principal
from .provider import (
    ProviderAmbiguous,
    ProviderDenied,
    ProviderRejected,
    ProviderResult,
    RealWriteProvider,
    SimulatedWriteProvider,
)
from .tickets import IssuedTicket, TicketAuthority, TicketClaims

__all__ = [
    "ACTIONS",
    "ALLOWED_EXTENSIONS",
    "MAX_FILES",
    "MAX_FILE_BYTES",
    "MAX_TOTAL_BYTES",
    "REAL_WRITES_ENABLED",
    "SCOPES",
    "UNTRUSTED_APPROVAL_CHANNELS",
    "USER_APPROVAL_CHANNEL",
    "WRITE_EXCLUSIONS",
    "ActionNotAvailableRemotely",
    "Approval",
    "AttachmentQuota",
    "AuditRecord",
    "AuditTrail",
    "AuthorizationChanged",
    "AuthorizationService",
    "ConfirmationError",
    "Grant",
    "IdempotencyConflict",
    "IdempotencyStore",
    "IssuedTicket",
    "PayloadError",
    "PermissionDenied",
    "Principal",
    "ProviderAmbiguous",
    "ProviderDenied",
    "ProviderRejected",
    "ProviderResult",
    "RealWriteProvider",
    "RealWritesDisabled",
    "RemoteAction",
    "RemoteWriteAdapter",
    "RemoteWriteError",
    "ResourceConflict",
    "ResourceLocks",
    "SimulatedWriteProvider",
    "SyntheticAttachment",
    "TicketAuthority",
    "TicketClaims",
    "TicketRevoked",
    "UnknownActionError",
    "attachment_digest",
    "build_resource",
    "describe_inventory",
    "get_action",
    "payload_digest",
    "validate_attachments",
    "validate_payload",
]
