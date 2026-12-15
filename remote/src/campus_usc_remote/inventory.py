"""The closed list of writes a remote surface may ask for, and how a payload is checked.

A remote surface that writes needs a list it cannot extend at runtime. This module is that
list: five actions, each with a declared shape, the granular scope it needs, whether it is
destructive, and whether it may carry attachments. Anything not here does not exist for the
remote surface, and :func:`require_action` fails closed with a reason instead of guessing.

The actions are *simulated*: they name a fixture record, not a ``UscService`` method. That is
deliberate and it is the difference with the rejected "engine" mode: a prototype that reuses
the engine's real methods would perform the write against a real Campus as soon as a
credential happened to exist on the host. Here there is nothing to reach: the provider that
implements these actions only knows the synthetic dataset of :mod:`campus_usc_remote.fixtures`.

Two functions carry the security weight:

* :func:`validate_payload` rejects undeclared fields, refuses ``True`` where an integer is
  expected (``bool`` is an ``int`` in Python, and ``{"course_id": True}`` must not become
  course 1), enforces ``const``/``min``/``max``/``max_bytes``, and measures bytes, not
  characters;
* :func:`payload_digest` canonicalises with sorted keys so the digest a human approves is a
  digest of exactly the bytes that will be applied.
"""

from __future__ import annotations

import hashlib
import json
import re
from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any

WRITE_SCOPE = "campus.escritura"

# Actions the engine can perform that must never be reachable remotely. Listing them is not
# what blocks them (the closed table above already does); it is what makes a future reader
# notice that the omission was a decision.
WRITE_EXCLUSIONS: dict[str, str] = {
    "mensaje.enviar": "mensajes privados entre estudiantes: no existe superficie remota para esto",
    "perfil.cambiar": "identidad y preferencias se cambian en el Campus, no por un asistente",
    "sesion.renovar": "renovar la sesión exige una persona delante; nunca es una herramienta",
    "entrega.borrar_archivos": "borrado masivo: fuera de alcance hasta que exista reconciliación",
}


class WriteError(Exception):
    """Base class for every refusal of the write layer."""

    code = "write_error"
    http_status = 400


class UnknownAction(WriteError):
    code = "unknown_action"
    http_status = 404


class ActionNotRemotely(WriteError):
    code = "action_not_available_remotely"
    http_status = 403


class PayloadInvalid(WriteError, ValueError):
    code = "payload_invalid"
    http_status = 422


class Forbidden(WriteError, PermissionError):
    code = "permission_denied"
    http_status = 403


class Conflict(WriteError):
    code = "resource_conflict"
    http_status = 409


class IdempotencyConflict(Conflict):
    """The same key was reused for a different write. The caller's retry logic is the bug."""

    code = "idempotency_key_reused"
    http_status = 409


class ApprovalRequired(WriteError):
    code = "approval_required"
    http_status = 409


class TicketInvalid(WriteError):
    code = "confirmation_invalid"
    http_status = 409


class Revoked(WriteError):
    code = "confirmation_revoked"
    http_status = 410


class Unavailable(WriteError):
    code = "writes_not_available"
    http_status = 503


@dataclass(frozen=True, slots=True)
class Field:
    """One declared payload field. Everything absent from a table is undeclared and refused."""

    name: str
    kind: str  # "text" | "int"
    required: bool = True
    min_value: int | None = None
    max_value: int | None = None
    max_bytes: int | None = None
    const: str | None = None
    nullable: bool = False


@dataclass(frozen=True, slots=True)
class Action:
    id: str
    summary: str
    fields: tuple[Field, ...]
    destructive: bool = False
    attachments: bool = False

    @property
    def scope(self) -> str:
        return WRITE_SCOPE

    def field(self, name: str) -> Field | None:
        return next((field for field in self.fields if field.name == name), None)


_ACTIONS: dict[str, Action] = {
    "foro.responder": Action(
        id="foro.responder",
        summary="Responder en un hilo de un foro de un curso tuyo.",
        fields=(
            Field("course_id", "int", min_value=1, max_value=10_000_000),
            Field("forum_id", "int", min_value=1, max_value=10_000_000),
            Field("text", "text", max_bytes=4_096),
        ),
    ),
    "foro.nueva_discusion": Action(
        id="foro.nueva_discusion",
        summary="Abrir una discusión nueva en un foro de un curso tuyo.",
        fields=(
            Field("course_id", "int", min_value=1, max_value=10_000_000),
            Field("forum_id", "int", min_value=1, max_value=10_000_000),
            Field("subject", "text", max_bytes=200),
            Field("text", "text", max_bytes=4_096),
        ),
    ),
    "entrega.subir": Action(
        id="entrega.subir",
        summary="Entregar un fichero en una tarea abierta de un curso tuyo.",
        fields=(
            Field("assignment_id", "int", min_value=1, max_value=10_000_000),
            Field("text", "text", required=False, max_bytes=2_048),
        ),
        attachments=True,
    ),
    "entrega.retirar": Action(
        id="entrega.retirar",
        summary="Retirar la entrega propia de una tarea (destructiva).",
        destructive=True,
        fields=(Field("assignment_id", "int", min_value=1, max_value=10_000_000),),
    ),
    "calendario.nuevo_evento": Action(
        id="calendario.nuevo_evento",
        summary="Crear un evento en el calendario de un curso tuyo.",
        fields=(
            Field("course_id", "int", min_value=1, max_value=10_000_000),
            Field("name", "text", max_bytes=200),
            Field("duedate", "int", min_value=1_600_000_000, max_value=2_200_000_000),
        ),
    ),
}

ACTIONS: Mapping[str, Action] = _ACTIONS
_IDENTIFIER = re.compile(r"[a-z0-9_.]+/[a-z0-9_.]+:[0-9]+(?:/[a-z0-9_.]+:[0-9]+)*\Z")
_MAX_TEXT_BYTES = 8_192


def get_action(action_id: str) -> Action:
    if not isinstance(action_id, str):
        raise UnknownAction("el identificador de acción debe ser texto")
    action = _ACTIONS.get(action_id)
    if action is None:
        if action_id in WRITE_EXCLUSIONS:
            raise ActionNotRemotely(WRITE_EXCLUSIONS[action_id])
        raise UnknownAction(f"no existe la acción remota {action_id!r}")
    return action


def validate_payload(action: Action, payload: Mapping[str, Any] | None) -> dict[str, Any]:
    """Return the payload with only declared fields, or raise :class:`PayloadInvalid`."""

    if payload is None:
        payload = {}
    if not isinstance(payload, Mapping):
        raise PayloadInvalid("los argumentos deben ser un objeto")
    declared = {field.name for field in action.fields}
    stray = sorted(set(payload) - declared)
    if stray:
        raise PayloadInvalid(f"campos no declarados para {action.id}: {', '.join(stray)}")
    clean: dict[str, Any] = {}
    for field in action.fields:
        value = payload.get(field.name)
        if value is None:
            if field.required and not field.nullable:
                raise PayloadInvalid(f"falta {field.name}")
            if field.required and field.nullable:
                clean[field.name] = None
            continue
        if field.kind == "int":
            # `bool` is an `int` subclass: without this check `{"course_id": True}` becomes 1.
            if isinstance(value, bool) or not isinstance(value, int):
                raise PayloadInvalid(f"{field.name} debe ser un número entero")
            if field.min_value is not None and value < field.min_value:
                raise PayloadInvalid(f"{field.name} no puede ser menor que {field.min_value}")
            if field.max_value is not None and value > field.max_value:
                raise PayloadInvalid(f"{field.name} no puede ser mayor que {field.max_value}")
            clean[field.name] = value
            continue
        if not isinstance(value, str):
            raise PayloadInvalid(f"{field.name} debe ser texto")
        if "\x00" in value:
            raise PayloadInvalid(f"{field.name} no puede contener bytes nulos")
        raw = value.encode("utf-8")
        limit = field.max_bytes or _MAX_TEXT_BYTES
        if len(raw) > limit:
            raise PayloadInvalid(f"{field.name} supera {limit} bytes")
        if field.const is not None and value != field.const:
            raise PayloadInvalid(f"{field.name} debe ser exactamente {field.const!r}")
        clean[field.name] = value
    return clean


def build_resource(action: Action, payload: Mapping[str, Any]) -> str:
    """The stable resource id, from validated identifiers only.

    A title or a subject never takes part: renaming a forum in the Campus must not turn the
    thing a person approved into a different thing.
    """

    if action.id.startswith("foro."):
        return f"course:{payload['course_id']}/forum:{payload['forum_id']}"
    if action.id.startswith("entrega."):
        return f"assignment:{payload['assignment_id']}"
    if action.id == "calendario.nuevo_evento":
        return f"course:{payload['course_id']}/calendar"
    raise UnknownAction(f"sin recurso declarado para {action.id!r}")


def is_resource_id(value: str) -> bool:
    return bool(_IDENTIFIER.match(value))


def payload_digest(action: Action, payload: Mapping[str, Any]) -> str:
    body = json.dumps(
        {"action": action.id, "payload": dict(payload)},
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
    )
    return hashlib.sha256(body.encode("utf-8")).hexdigest()


def describe_inventory() -> list[dict[str, Any]]:
    """The catalogue, for a document or a test: no secrets, no runtime state."""

    return [
        {
            "id": action.id,
            "summary": action.summary,
            "scope": action.scope,
            "destructive": action.destructive,
            "attachments": action.attachments,
            "fields": [
                {"name": field.name, "kind": field.kind, "required": field.required}
                for field in action.fields
            ],
        }
        for action in _ACTIONS.values()
    ]


__all__ = [
    "ACTIONS",
    "WRITE_EXCLUSIONS",
    "WRITE_SCOPE",
    "Action",
    "ActionNotRemotely",
    "ApprovalRequired",
    "Conflict",
    "Field",
    "Forbidden",
    "IdempotencyConflict",
    "PayloadInvalid",
    "Revoked",
    "TicketInvalid",
    "Unavailable",
    "UnknownAction",
    "WriteError",
    "build_resource",
    "describe_inventory",
    "get_action",
    "is_resource_id",
    "payload_digest",
    "validate_payload",
]
