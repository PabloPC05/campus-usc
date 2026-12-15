"""The single gateway: one catalogue, one dispatch, and the principal as the first argument.

Every surface of this package goes through :meth:`Gateway.call`, whether it arrives as an MCP
``tools/call``, as the human approval page listing pending previews, or as a test. That is the
answer to the "one engine, no duplication" requirement: there is no second implementation of
a tool for the MCP transport, and the transport is a thin adapter over this class.

The catalogue is deliberately small and explicit. A tool is either a read that goes through
the provider contract, or a write that goes through :class:`~campus_usc_remote.writes.WriteService`
— which means preview and execute, never an approval. There is no ``tools/call`` argument, in
any tool, that a model could use to approve its own write:

* ``preview_escritura`` describes a write and returns a ticket;
* ``escribir`` applies a write that *a person* approved already;
* ``cancelar_escritura`` cancels one's own pending ticket.

Approving is not a tool. It happens in :mod:`campus_usc_remote.human`, behind a cookie.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any

from .attachments import SyntheticAttachment
from .contract import Principal, PrincipalNotFound, ReadProvider, ResourceNotFound
from .inventory import PayloadInvalid, WriteError
from .isolation import PrincipalCache, PrincipalRegistry, cache_key
from .writes import WriteService

READ = "campus.lectura"
WRITE = "campus.escritura"
_CREDENTIAL_NAMES = frozenset(
    {
        "authorization",
        "cookie",
        "cookies",
        "moodle_session",
        "password",
        "sesskey",
        "session",
        "session_id",
        "token",
        "wstoken",
        "x-usc-moodle-session",
        "x-usc-moodle-token",
    }
)


@dataclass(frozen=True, slots=True)
class ToolSpec:
    name: str
    scope: str
    summary: str
    schema: Mapping[str, Any]
    write: bool = False


class GatewayError(Exception):
    """A refusal the transport maps to a JSON-RPC error, with a stable code."""

    def __init__(self, code: str, message: str, *, data: Mapping[str, Any] | None = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.data = dict(data or {})


TOOLS: dict[str, ToolSpec] = {
    "whoami": ToolSpec(
        name="whoami",
        scope=READ,
        summary="Qué principal responde a este token, con qué proveedor y qué scopes.",
        schema={"type": "object", "properties": {}, "additionalProperties": False},
    ),
    "cursos": ToolSpec(
        name="cursos",
        scope=READ,
        summary="Tus asignaturas ficticias, sin datos personales.",
        schema={"type": "object", "properties": {}, "additionalProperties": False},
    ),
    "contenido": ToolSpec(
        name="contenido",
        scope=READ,
        summary="Secciones y módulos de un curso tuyo, por id.",
        schema={
            "type": "object",
            "properties": {"course_id": {"type": "integer", "minimum": 1}},
            "required": ["course_id"],
            "additionalProperties": False,
        },
    ),
    "novedades": ToolSpec(
        name="novedades",
        scope=READ,
        summary="Próximos eventos de tus cursos, ordenados por fecha.",
        schema={
            "type": "object",
            "properties": {"limit": {"type": "integer", "minimum": 1, "maximum": 50}},
            "additionalProperties": False,
        },
    ),
    "preview_escritura": ToolSpec(
        name="preview_escritura",
        scope=WRITE,
        summary=(
            "Describe una escritura y devuelve una confirmación. No escribe y no aprueba: "
            "una persona tiene que aprobarla en la superficie humana del servidor."
        ),
        schema={
            "type": "object",
            "properties": {
                "action": {"type": "string"},
                "payload": {"type": "object"},
                "attachments": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "filename": {"type": "string"},
                            "size": {"type": "integer"},
                            "sha256": {"type": "string"},
                        },
                        "required": ["filename", "size", "sha256"],
                        "additionalProperties": False,
                    },
                },
            },
            "required": ["action", "payload"],
            "additionalProperties": False,
        },
        write=True,
    ),
    "escribir": ToolSpec(
        name="escribir",
        scope=WRITE,
        summary=(
            "Aplica una escritura previsualizada y aprobada por una persona. Sin aprobación "
            "humana previa en el servidor, responde approval_required y no escribe nada."
        ),
        schema={
            "type": "object",
            "properties": {
                "action": {"type": "string"},
                "payload": {"type": "object"},
                "confirmation_token": {"type": "string"},
                "idempotency_key": {"type": "string", "minLength": 8, "maxLength": 128},
                "attachments": {"type": "array", "items": {"type": "object"}},
            },
            "required": ["action", "payload", "confirmation_token", "idempotency_key"],
            "additionalProperties": False,
        },
        write=True,
    ),
    "cancelar_escritura": ToolSpec(
        name="cancelar_escritura",
        scope=WRITE,
        summary="Cancela una confirmación propia que todavía no se ha usado.",
        schema={
            "type": "object",
            "properties": {"preview_id": {"type": "string"}},
            "required": ["preview_id"],
            "additionalProperties": False,
        },
        write=True,
    ),
}


# One message per declared refusal code: ours, fixed, and free of anything a provider said.
_MESSAGE_FOR: dict[str, str] = {
    "unknown_action": "esa acción no existe en este catálogo",
    "action_not_available_remotely": "esa acción no se puede hacer en remoto",
    "payload_invalid": "el contenido no cumple el esquema de la acción",
    "permission_denied": "no hay permiso para esta acción sobre este recurso",
    "resource_conflict": "el recurso cambió: vuelve a revisar la vista previa",
    "idempotency_key_reused": "esa clave de idempotencia ya se usó para otra escritura",
    "approval_required": "esta escritura necesita una aprobación humana que no existe",
    "confirmation_invalid": "la confirmación no es válida para esta escritura",
    "confirmation_revoked": "la confirmación fue revocada",
    "writes_not_available": "esta superficie no puede completar la escritura ahora mismo",
    "real_writes_disabled": "esta superficie no escribe nada real",
    "write_error": "la escritura fue rechazada",
}


class Gateway:
    """One dispatch point for every tool, with the principal as the first argument."""

    def __init__(
        self,
        *,
        directory: PrincipalRegistry,
        audience: str,
        cache: PrincipalCache | None = None,
        writes: WriteService | None = None,
    ) -> None:
        self._directory = directory
        self._audience = audience
        self._cache = cache if cache is not None else PrincipalCache()
        self._writes = writes

    def catalogue(self, scopes: frozenset[str]) -> list[ToolSpec]:
        """The tools this token may use; a token without the write scope does not see them."""

        return [spec for spec in TOOLS.values() if spec.scope in scopes]

    def call(
        self,
        principal: Principal,
        scopes: frozenset[str],
        tool: str,
        arguments: Mapping[str, Any] | None = None,
    ) -> dict[str, Any]:
        spec = TOOLS.get(tool)
        if spec is None:
            raise GatewayError("desconocida", f"no existe la herramienta {tool!r}")
        if spec.scope not in scopes:
            raise GatewayError(
                "insufficient_scope",
                f"esta herramienta necesita el scope {spec.scope}",
                data={"scope": spec.scope},
            )
        arguments = dict(arguments or {})
        _reject_credentials(arguments)
        try:
            if spec.write:
                return self._write(principal, tool, arguments)
            return self._read(principal, tool, arguments)
        except WriteError as exc:
            # The code travels; the message does not. A provider's own `WriteError` can quote a
            # path or a row, and this text ends up in a tool result, which ends up in a model.
            raise GatewayError(
                exc.code, _MESSAGE_FOR.get(exc.code, "la escritura fue rechazada")
            ) from exc
        except ResourceNotFound:
            raise GatewayError("no_encontrado", "ese recurso no está entre los tuyos") from None
        except PrincipalNotFound:
            raise GatewayError(
                "invalid_token", "ese sujeto no corresponde a ninguna identidad"
            ) from None

    # -- reads -----------------------------------------------------------------------------

    def _read(
        self, principal: Principal, tool: str, arguments: Mapping[str, Any]
    ) -> dict[str, Any]:
        if tool == "whoami":
            return {
                "principal": principal.principal_id,
                "provider": principal.provider,
                "display_name": principal.display_name,
                "audience": self._audience,
                "content_is_untrusted": False,
            }
        provider: ReadProvider = self._directory.provider_for(principal)
        key = cache_key(tool, arguments)
        cached = self._cache.get(principal, self._audience, key)
        if cached is not None:
            return dict(cached) | {"cached": True}
        if tool == "cursos":
            result: Any = {"courses": provider.courses(principal)}
        elif tool == "contenido":
            course_id = arguments.get("course_id")
            if isinstance(course_id, bool) or not isinstance(course_id, int) or course_id < 1:
                raise GatewayError("argumentos_invalidos", "course_id debe ser un entero positivo")
            result = provider.course_contents(principal, course_id)
        elif tool == "novedades":
            raw = arguments.get("limit", 20)
            if isinstance(raw, bool) or not isinstance(raw, int):
                raise GatewayError("argumentos_invalidos", "limit debe ser un entero")
            result = {"events": provider.events(principal, limit=max(1, min(raw, 50)))}
        else:  # pragma: no cover - the catalogue is closed
            raise GatewayError("desconocida", f"herramienta no implementada: {tool}")
        payload = dict(result) | {"principal": principal.principal_id, "cached": False}
        self._cache.put(principal, self._audience, key, payload)
        return payload

    # -- writes ----------------------------------------------------------------------------

    def _write(
        self, principal: Principal, tool: str, arguments: Mapping[str, Any]
    ) -> dict[str, Any]:
        service = self._writes
        if service is None:
            raise GatewayError(
                "writes_not_available",
                "esta superficie no tiene escrituras configuradas",
            )
        if tool == "preview_escritura":
            return service.preview(
                principal,
                _text(arguments, "action"),
                _mapping(arguments, "payload"),
                attachments=_attachments(arguments),
            )
        if tool == "escribir":
            return service.execute(
                principal,
                _text(arguments, "action"),
                _mapping(arguments, "payload"),
                confirmation_token=_text(arguments, "confirmation_token"),
                idempotency_key=_text(arguments, "idempotency_key"),
                attachments=_attachments(arguments),
            )
        if tool == "cancelar_escritura":
            cancelled = service.cancel(principal, _text(arguments, "preview_id"))
            return {"cancelled": cancelled, "principal": principal.principal_id}
        raise GatewayError("desconocida", f"herramienta no implementada: {tool}")


def _reject_credentials(arguments: Mapping[str, Any]) -> None:
    """No tool takes a credential, and this is where that stops being a promise.

    The property is also checked statically (the catalogue declares the shapes), but a model can
    send an argument the schema does not declare, so the runtime check is the one that holds at
    the boundary.
    """

    message = "esta superficie no acepta credenciales del Campus, en ningún argumento"
    pending: list[Any] = [arguments]
    while pending:
        current = pending.pop()
        if isinstance(current, Mapping):
            for key, value in current.items():
                if str(key).casefold() in _CREDENTIAL_NAMES:
                    raise GatewayError("credential_not_accepted", message)
                pending.append(value)
        elif isinstance(current, str):
            if "moodlesession" in current.casefold():
                raise GatewayError("credential_not_accepted", message)
        elif isinstance(current, Sequence) and not isinstance(current, bytes):
            pending.extend(current)


def _text(arguments: Mapping[str, Any], name: str) -> str:
    value = arguments.get(name)
    if not isinstance(value, str) or not value.strip():
        raise GatewayError("argumentos_invalidos", f"{name} debe ser texto no vacío")
    return value


def _mapping(arguments: Mapping[str, Any], name: str) -> Mapping[str, Any]:
    value = arguments.get(name)
    if value is None:
        return {}
    if not isinstance(value, Mapping):
        raise GatewayError("argumentos_invalidos", f"{name} debe ser un objeto")
    return value


def _attachments(arguments: Mapping[str, Any]) -> tuple[SyntheticAttachment, ...]:
    raw = arguments.get("attachments")
    if raw is None:
        return ()
    if not isinstance(raw, Sequence) or isinstance(raw, str | bytes):
        raise GatewayError("argumentos_invalidos", "attachments debe ser una lista")
    files: list[SyntheticAttachment] = []
    for item in raw:
        if not isinstance(item, Mapping):
            raise GatewayError("argumentos_invalidos", "cada adjunto debe ser un objeto")
        try:
            files.append(
                SyntheticAttachment(
                    filename=str(item.get("filename", "")),
                    size=item.get("size"),  # type: ignore[arg-type]
                    sha256=str(item.get("sha256", "")),
                )
            )
        except PayloadInvalid as exc:
            raise GatewayError(exc.code, str(exc)) from exc
    return tuple(files)


def describe_tools() -> list[dict[str, Any]]:
    return [
        {"name": spec.name, "scope": spec.scope, "summary": spec.summary, "write": spec.write}
        for spec in TOOLS.values()
    ]


__all__ = [
    "READ",
    "TOOLS",
    "WRITE",
    "Gateway",
    "GatewayError",
    "ToolSpec",
    "describe_tools",
]
