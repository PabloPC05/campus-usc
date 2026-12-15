"""The actions a remote surface may ever offer, taken from the engine as it is.

This table is a *view* of the engine, not a second engine: every entry names the
``UscService`` coroutine that performs the action, so a remote surface never reimplements
a Moodle call.  ``mcp/tests/test_remote_writes_inventory.py`` walks the service with
``inspect`` and fails when a coroutine that takes ``confirmation_token`` is neither in
``ACTIONS`` nor explained in ``WRITE_EXCLUSIONS``: adding a write to the engine cannot
silently appear on the remote surface.

Two consequences of that rule are deliberate:

* assessed quizzes are present but ``available_remotely=False``, so the refusal is an
  explicit decision with a reason instead of an omission;
* the payload of every action is validated here, before any confirmation exists, so a
  token can never be bound to a payload the engine would interpret differently.
"""

from __future__ import annotations

import hashlib
import json
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from typing import Any, Literal

from .errors import ActionNotAvailableRemotely, PayloadError, UnknownActionError

FieldKind = Literal["int", "bool", "text", "choice", "text_list"]

MAX_INT = 2_147_483_647
MAX_SUBJECT_BYTES = 255
MAX_MESSAGE_BYTES = 1024 * 1024
MAX_DESCRIPTION_BYTES = 64 * 1024
MAX_ONLINE_TEXT_BYTES = 1024 * 1024
MAX_CHAT_MESSAGE_BYTES = 4_096
MAX_EVENT_DURATION = 366 * 24 * 60 * 60
MAX_EVENT_REPEATS = 52
MAX_CHOICE_OPTIONS = 20


@dataclass(frozen=True, slots=True)
class Field:
    """One declared payload field.

    ``const`` pins a value the caller cannot choose (accepting a submission statement);
    ``nullable`` marks an id that the caller may send as ``null`` when the other
    identifier of the pair is present.
    """

    name: str
    kind: FieldKind
    required: bool = True
    nullable: bool = False
    default: Any = None
    minimum: int | None = None
    maximum: int | None = None
    max_bytes: int = 0
    choices: tuple[str, ...] = ()
    const: Any = None


PayloadBuilder = Callable[[Mapping[str, Any]], str]
PayloadCheck = Callable[[Mapping[str, Any]], None]


@dataclass(frozen=True, slots=True)
class RemoteAction:
    """One engine action as a remote surface may see it."""

    id: str
    summary: str
    scope: str
    engine_method: str
    fields: tuple[Field, ...] = ()
    resource: PayloadBuilder | None = None
    resource_hint: str = ""
    checks: tuple[PayloadCheck, ...] = ()
    destructive: bool = False
    attachments: bool = False
    available_remotely: bool = True
    blocked_reason: str = ""

    def text_fields(self) -> tuple[str, ...]:
        """Fields whose value is user content and never trusted output."""

        return tuple(item.name for item in self.fields if item.kind in {"text", "text_list"})


def _id(name: str) -> Field:
    return Field(name, "int", minimum=1, maximum=MAX_INT)


def _optional_id(name: str, default: int = 0) -> Field:
    return Field(name, "int", required=False, default=default, minimum=0, maximum=MAX_INT)


def _submission_resource(payload: Mapping[str, Any]) -> str:
    assignment = payload.get("assignment_id")
    if assignment is not None:
        return f"assignment:{assignment}"
    return f"course_module:{payload['course_module_id']}"


def _exactly_one_identifier(payload: Mapping[str, Any]) -> None:
    present = [
        name for name in ("assignment_id", "course_module_id") if payload.get(name) is not None
    ]
    if len(present) != 1:
        raise PayloadError(
            "Indica exactamente uno de assignment_id o course_module_id: la entrega "
            "remota nunca adivina a qué recurso se refiere."
        )


def _course() -> tuple[Field, ...]:
    return (_id("course_id"),)


_ACTIONS: tuple[RemoteAction, ...] = (
    RemoteAction(
        id="progreso.marcar_actividad",
        summary="Marcar a mano el estado de finalización de una actividad.",
        scope="campus.write.completion",
        engine_method="update_activity_completion_status_manually",
        fields=(*_course(), _id("cmid"), Field("completed", "bool")),
        resource=lambda p: f"course:{p['course_id']}/cm:{p['cmid']}",
        resource_hint="course:{course_id}/cm:{cmid}",
    ),
    RemoteAction(
        id="progreso.completar_curso",
        summary="Dar por completado un curso mediante autoevaluación.",
        scope="campus.write.completion",
        engine_method="mark_course_self_completed",
        fields=_course(),
        resource=lambda p: f"course:{p['course_id']}",
        resource_hint="course:{course_id}",
    ),
    RemoteAction(
        id="calendario.crear_evento",
        summary="Crear un evento en el calendario personal.",
        scope="campus.write.calendar",
        engine_method="create_personal_calendar_event",
        fields=(
            Field("name", "text", max_bytes=MAX_SUBJECT_BYTES),
            Field("timestart", "int", minimum=0, maximum=MAX_INT),
            Field(
                "description", "text", required=False, default="", max_bytes=MAX_DESCRIPTION_BYTES
            ),
            Field(
                "duration",
                "int",
                required=False,
                default=0,
                minimum=0,
                maximum=MAX_EVENT_DURATION,
            ),
            Field(
                "repeats",
                "int",
                required=False,
                default=0,
                minimum=0,
                maximum=MAX_EVENT_REPEATS,
            ),
        ),
        resource=lambda _p: "calendar:self",
        resource_hint="calendar:self",
    ),
    RemoteAction(
        id="calendario.eliminar_evento",
        summary="Eliminar un evento del calendario.",
        scope="campus.write.calendar",
        engine_method="delete_personal_calendar_event",
        fields=(
            _id("event_id"),
            Field("scope", "choice", choices=("single", "all"), required=False, default="single"),
        ),
        resource=lambda p: f"calendar:event:{p['event_id']}",
        resource_hint="calendar:event:{event_id}",
        destructive=True,
    ),
    RemoteAction(
        id="foro.nueva_discusion",
        summary="Abrir una discusión nueva en un foro.",
        scope="campus.write.forum",
        engine_method="create_forum_discussion",
        fields=(
            *_course(),
            _id("forum_id"),
            Field("subject", "text", max_bytes=MAX_SUBJECT_BYTES),
            Field("message", "text", max_bytes=MAX_MESSAGE_BYTES),
            _optional_id("group_id"),
        ),
        resource=lambda p: f"course:{p['course_id']}/forum:{p['forum_id']}",
        resource_hint="course:{course_id}/forum:{forum_id}",
    ),
    RemoteAction(
        id="foro.responder",
        summary="Responder a una publicación de un foro.",
        scope="campus.write.forum",
        engine_method="reply_forum_post",
        fields=(
            *_course(),
            _id("forum_id"),
            _id("parent_post_id"),
            Field("message", "text", max_bytes=MAX_MESSAGE_BYTES),
            Field("subject", "text", required=False, nullable=True, max_bytes=MAX_SUBJECT_BYTES),
            _optional_id("group_id"),
        ),
        resource=lambda p: (
            f"course:{p['course_id']}/forum:{p['forum_id']}/post:{p['parent_post_id']}"
        ),
        resource_hint="course:{course_id}/forum:{forum_id}/post:{parent_post_id}",
    ),
    RemoteAction(
        id="eleccion.responder",
        summary="Responder una actividad de elección (Choice).",
        scope="campus.write.choice",
        engine_method="submit_choice_response",
        fields=(
            *_course(),
            _id("choice_id"),
            Field(
                "option_texts",
                "text_list",
                minimum=1,
                maximum=MAX_CHOICE_OPTIONS,
                max_bytes=MAX_SUBJECT_BYTES,
            ),
        ),
        resource=lambda p: f"course:{p['course_id']}/choice:{p['choice_id']}",
        resource_hint="course:{course_id}/choice:{choice_id}",
    ),
    RemoteAction(
        id="eleccion.retirar",
        summary="Retirar la respuesta registrada en una actividad de elección.",
        scope="campus.write.choice",
        engine_method="cancel_choice_response",
        fields=(*_course(), _id("choice_id")),
        resource=lambda p: f"course:{p['course_id']}/choice:{p['choice_id']}",
        resource_hint="course:{course_id}/choice:{choice_id}",
        destructive=True,
    ),
    RemoteAction(
        id="entrega.guardar_texto",
        summary="Guardar el texto en línea de una entrega, sin enviarla.",
        scope="campus.write.assignment",
        engine_method="save_online_submission",
        fields=(
            Field("assignment_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
            Field("online_text", "text", max_bytes=MAX_ONLINE_TEXT_BYTES),
            Field("course_module_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
        ),
        resource=_submission_resource,
        resource_hint="assignment:{assignment_id} | course_module:{course_module_id}",
        checks=(_exactly_one_identifier,),
    ),
    RemoteAction(
        id="entrega.reemplazar_archivos",
        summary="Reemplazar los archivos de una entrega por adjuntos nuevos.",
        scope="campus.write.assignment",
        engine_method="replace_submission_files",
        fields=(
            Field("assignment_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
            Field("course_module_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
        ),
        resource=_submission_resource,
        resource_hint="assignment:{assignment_id} | course_module:{course_module_id}",
        checks=(_exactly_one_identifier,),
        attachments=True,
    ),
    RemoteAction(
        id="entrega.borrar_archivos",
        summary="Borrar los archivos de una entrega.",
        scope="campus.write.assignment",
        engine_method="delete_submission_files",
        fields=(
            Field("assignment_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
            Field("course_module_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
        ),
        resource=_submission_resource,
        resource_hint="assignment:{assignment_id} | course_module:{course_module_id}",
        checks=(_exactly_one_identifier,),
        destructive=True,
    ),
    RemoteAction(
        id="entrega.enviar",
        summary="Enviar una entrega para calificación.",
        scope="campus.write.assignment",
        engine_method="submit_assignment",
        fields=(
            Field("assignment_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
            Field("accept_submission_statement", "bool", const=True),
            Field("course_module_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
        ),
        resource=_submission_resource,
        resource_hint="assignment:{assignment_id} | course_module:{course_module_id}",
        checks=(_exactly_one_identifier,),
    ),
    RemoteAction(
        id="entrega.retirar",
        summary="Retirar por completo una entrega enviada.",
        scope="campus.write.assignment",
        engine_method="remove_submission",
        fields=(
            Field("assignment_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
            Field("course_module_id", "int", nullable=True, minimum=1, maximum=MAX_INT),
        ),
        resource=_submission_resource,
        resource_hint="assignment:{assignment_id} | course_module:{course_module_id}",
        checks=(_exactly_one_identifier,),
        destructive=True,
    ),
    RemoteAction(
        id="mensaje.enviar",
        summary="Enviar un mensaje directo a otra persona del campus.",
        scope="campus.write.message",
        engine_method="send_message",
        fields=(
            _id("recipient_user_id"),
            Field("text", "text", max_bytes=MAX_CHAT_MESSAGE_BYTES),
        ),
        resource=lambda p: f"user:{p['recipient_user_id']}",
        resource_hint="user:{recipient_user_id}",
    ),
    RemoteAction(
        id="cuestionario.iniciar",
        summary="Iniciar un intento de cuestionario.",
        scope="campus.write.quiz",
        engine_method="start_quiz",
        available_remotely=False,
        blocked_reason=(
            "Un cuestionario es una actividad evaluada: iniciar, guardar o entregar "
            "respuestas desde un asistente automatiza la evaluación."
        ),
    ),
    RemoteAction(
        id="cuestionario.guardar_respuestas",
        summary="Guardar respuestas de un intento de cuestionario.",
        scope="campus.write.quiz",
        engine_method="save_quiz_answers",
        available_remotely=False,
        blocked_reason=(
            "Guardar respuestas de un cuestionario evaluado no se ofrece desde una "
            "superficie remota."
        ),
    ),
    RemoteAction(
        id="cuestionario.entregar",
        summary="Entregar un intento de cuestionario.",
        scope="campus.write.quiz",
        engine_method="finish_quiz",
        available_remotely=False,
        blocked_reason=(
            "Entregar un cuestionario evaluado es una acción del alumno en Moodle, no "
            "del asistente."
        ),
    ),
)

ACTIONS: Mapping[str, RemoteAction] = {action.id: action for action in _ACTIONS}

#: Scopes the grants of a principal may name.
SCOPES: frozenset[str] = frozenset(action.scope for action in _ACTIONS)

#: Engine coroutines that take a ``confirmation_token`` but are not remote writes, each
#: with the reason a reviewer needs.  The inventory test keeps this list exhaustive.
WRITE_EXCLUSIONS: Mapping[str, str] = {
    "student_action": "dispatcher genérico: expondría funciones fuera del inventario",
    "_read_campus_page": "ayudante privado de lectura con confirmación de estado",
    "inspect_discussion_posts": "solo marca publicaciones como leídas; no escribe contenido",
    "inspect_my_grades": "solo refresca la caché de calificaciones del alumno",
    "inspect_forum_discussions": "solo refresca el listado de discusiones",
    "inspect_quiz_page": "solo refresca una página de cuestionario",
    "inspect_submission_status": "solo refresca el estado de una entrega",
    "inspect_quiz_attempt": "solo refresca un intento ya existente",
    "download_course_files": "escribe en el disco del cliente, no en Moodle",
}


def get_action(action_id: str) -> RemoteAction:
    """Resolve an action id, refusing anything the table does not declare."""

    try:
        return ACTIONS[action_id]
    except KeyError:
        raise UnknownActionError(f"Acción desconocida: {action_id!r}") from None


def require_available(action: RemoteAction) -> RemoteAction:
    """Fail closed for actions present in the engine but forbidden remotely."""

    if not action.available_remotely:
        raise ActionNotAvailableRemotely(action.blocked_reason or "Acción no disponible")
    return action


def _reject_nul(value: str, name: str) -> None:
    if "\x00" in value:
        raise PayloadError(f"El campo {name!r} contiene un byte nulo")


def _validate_text(item: Field, value: Any) -> str:
    if not isinstance(value, str):
        raise PayloadError(f"El campo {item.name!r} debe ser texto")
    _reject_nul(value, item.name)
    clean = value.strip() if item.name in {"subject", "text"} else value
    if not clean.strip():
        raise PayloadError(f"El campo {item.name!r} no puede estar vacío")
    size = len(clean.encode("utf-8"))
    if item.max_bytes and size > item.max_bytes:
        raise PayloadError(
            f"El campo {item.name!r} ocupa {size} bytes y el máximo son {item.max_bytes}"
        )
    return clean


def _validate_int(item: Field, value: Any) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise PayloadError(f"El campo {item.name!r} debe ser un entero")
    if item.minimum is not None and value < item.minimum:
        raise PayloadError(f"El campo {item.name!r} no puede ser menor que {item.minimum}")
    if item.maximum is not None and value > item.maximum:
        raise PayloadError(f"El campo {item.name!r} no puede ser mayor que {item.maximum}")
    return value


def _validate_text_list(item: Field, value: Any) -> list[str]:
    if not isinstance(value, Sequence) or isinstance(value, (str, bytes)):
        raise PayloadError(f"El campo {item.name!r} debe ser una lista de textos")
    items = list(value)
    if item.minimum is not None and len(items) < item.minimum:
        raise PayloadError(f"El campo {item.name!r} necesita al menos {item.minimum} valores")
    if item.maximum is not None and len(items) > item.maximum:
        raise PayloadError(f"El campo {item.name!r} admite como mucho {item.maximum} valores")
    clean = [_validate_text(item, entry) for entry in items]
    if len(set(clean)) != len(clean):
        raise PayloadError(f"El campo {item.name!r} repite valores")
    return clean


def validate_payload(action: RemoteAction, payload: Mapping[str, Any]) -> dict[str, Any]:
    """Normalise and bound a payload, rejecting anything the table does not declare.

    The returned mapping is the canonical form: it is what the confirmation binds and
    what a later call must reproduce byte for byte.
    """

    if not isinstance(payload, Mapping):
        raise PayloadError("El payload debe ser un objeto")
    declared = {item.name for item in action.fields}
    unknown = sorted(set(payload) - declared)
    if unknown:
        raise PayloadError(f"Campos no declarados para {action.id}: {', '.join(unknown)}")

    clean: dict[str, Any] = {}
    for item in action.fields:
        if item.name not in payload:
            if item.required and not item.nullable:
                raise PayloadError(f"Falta el campo obligatorio {item.name!r}")
            if item.required and item.nullable:
                raise PayloadError(
                    f"El campo {item.name!r} es obligatorio: envíalo como null si no aplica"
                )
            clean[item.name] = item.default
            continue
        value = payload[item.name]
        if value is None:
            if not item.nullable:
                raise PayloadError(f"El campo {item.name!r} no admite null")
            clean[item.name] = None
            continue
        if item.kind == "int":
            clean[item.name] = _validate_int(item, value)
        elif item.kind == "bool":
            if not isinstance(value, bool):
                raise PayloadError(f"El campo {item.name!r} debe ser booleano")
            clean[item.name] = value
        elif item.kind == "text":
            clean[item.name] = _validate_text(item, value)
        elif item.kind == "choice":
            if value not in item.choices:
                raise PayloadError(
                    f"El campo {item.name!r} debe ser uno de {', '.join(item.choices)}"
                )
            clean[item.name] = value
        elif item.kind == "text_list":
            clean[item.name] = _validate_text_list(item, value)
        else:  # pragma: no cover - the Literal makes this unreachable
            raise PayloadError(f"Tipo de campo no soportado: {item.kind}")
        if item.const is not None and clean[item.name] != item.const:
            raise PayloadError(f"El campo {item.name!r} debe ser {item.const!r}")

    for check in action.checks:
        check(clean)
    return clean


def build_resource(action: RemoteAction, payload: Mapping[str, Any]) -> str:
    """Stable resource id built only from validated identifiers, never from titles.

    Renaming a forum thread, editing a message or translating a course must not move the
    confirmation to another resource; only numeric identifiers do.
    """

    require_available(action)
    if action.resource is None:  # pragma: no cover - guarded by require_available
        raise ActionNotAvailableRemotely("La acción no declara recurso")
    resource = action.resource(payload)
    if not resource or len(resource) > 200 or "\x00" in resource:
        raise PayloadError("No se pudo construir un recurso estable para la acción")
    return resource


def payload_digest(action: RemoteAction, payload: Mapping[str, Any]) -> str:
    """Digest of the canonical payload, plus the action id it belongs to."""

    canonical = json.dumps(
        {"action": action.id, "payload": dict(payload)},
        ensure_ascii=False,
        sort_keys=True,
        separators=(",", ":"),
    ).encode("utf-8")
    return hashlib.sha256(canonical).hexdigest()


def describe_inventory() -> list[dict[str, Any]]:
    """Public description of the table, for documentation and tool metadata."""

    described: list[dict[str, Any]] = []
    for action in _ACTIONS:
        item: dict[str, Any] = {
            "id": action.id,
            "summary": action.summary,
            "scope": action.scope,
            "engine_method": action.engine_method,
            "destructive": action.destructive,
            "attachments": action.attachments,
            "available_remotely": action.available_remotely,
            "resource": action.resource_hint,
            "fields": [
                {
                    "name": entry.name,
                    "kind": entry.kind,
                    "required": entry.required,
                    "nullable": entry.nullable,
                    "max_bytes": entry.max_bytes,
                    "choices": list(entry.choices),
                }
                for entry in action.fields
            ],
        }
        if not action.available_remotely:
            item["blocked_reason"] = action.blocked_reason
        described.append(item)
    return described


__all__ = [
    "ACTIONS",
    "SCOPES",
    "WRITE_EXCLUSIONS",
    "Field",
    "RemoteAction",
    "build_resource",
    "describe_inventory",
    "get_action",
    "payload_digest",
    "require_available",
    "validate_payload",
]
