"""Fail-closed errors of the remote-write layer.

Every error carries a stable ``code`` and the HTTP status a remote surface should answer
with, so the multiuser server maps them without guessing and without leaking Moodle
details.  A remote caller is expected to switch on ``code``; messages are for humans.
"""

from __future__ import annotations


class RemoteWriteError(Exception):
    """Base class for every refusal of the remote-write layer."""

    code = "remote_write_error"
    http_status = 400


class UnknownActionError(RemoteWriteError):
    code = "unknown_action"
    http_status = 404


class ActionNotAvailableRemotely(RemoteWriteError):
    """The action exists in the engine but must never run from a remote surface."""

    code = "action_not_available_remotely"
    http_status = 403


class PayloadError(RemoteWriteError, ValueError):
    """The payload does not fit the declared shape of the action."""

    code = "payload_invalid"
    http_status = 422


class PermissionDenied(RemoteWriteError, PermissionError):
    """No grant covers this principal, scope and resource."""

    code = "permission_denied"
    http_status = 403


class ConfirmationError(RemoteWriteError):
    """The confirmation is missing, expired, reused, tampered with or came from content."""

    code = "confirmation_invalid"
    http_status = 409


class TicketRevoked(RemoteWriteError):
    code = "confirmation_revoked"
    http_status = 410


class AuthorizationChanged(RemoteWriteError):
    """The grants that allowed the preview are no longer in force."""

    code = "authorization_changed"
    http_status = 403


class ResourceConflict(RemoteWriteError):
    """The resource moved since the preview, or another write holds it."""

    code = "resource_conflict"
    http_status = 409


class IdempotencyConflict(RemoteWriteError):
    code = "idempotency_key_reused"
    http_status = 409


class OutcomeUnknown(RemoteWriteError):
    """The provider may have applied the write and the adapter cannot prove it did not."""

    code = "outcome_unknown"
    http_status = 504


class RealWritesDisabled(RemoteWriteError):
    code = "real_writes_disabled"
    http_status = 503
