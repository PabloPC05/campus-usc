"""The prototype app: standard OAuth, a consent page, and a read-only gateway underneath.

Assembly is deliberately boring, because the interesting part is what is missing: there is no
route that accepts a Campus session, no tool that takes a credential, and no deployment file in
this repository that serves this app. ``create_app`` exists so the tests can exercise the real
handlers instead of a description of them.

The gateway is the seam the transport pieces (MCP streamable HTTP, the connector packages, the
PWA) sit on: they authenticate with a bearer token issued here, then call
``Gateway.dispatch(principal, scopes, tool, arguments)``. That is why the HTTP surface below is
plain JSON and not a second MCP implementation.

Write path: declared, gated and refused. ``entregar`` requires the write scope, then the
gateway asks the ``WriteProvider`` — today :class:`SimulatedWrites`, which always refuses. When
the writes piece lands, it passes its own implementation to ``create_app(writes=...)`` and the
policy in between (scope, confirmation, single use) is unchanged.
"""

from __future__ import annotations

import html
import json
import logging
import re
import time
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from typing import Any

from mcp.server.auth.middleware.bearer_auth import (
    AuthenticatedUser,
    BearerAuthBackend,
    RequireAuthMiddleware,
)
from mcp.server.auth.routes import (
    build_resource_metadata_url,
    create_auth_routes,
    create_protected_resource_routes,
)
from mcp.server.auth.settings import ClientRegistrationOptions, RevocationOptions
from pydantic import AnyHttpUrl
from starlette.applications import Starlette
from starlette.middleware import Middleware
from starlette.middleware.authentication import AuthenticationMiddleware
from starlette.requests import Request
from starlette.responses import HTMLResponse, JSONResponse, RedirectResponse, Response
from starlette.routing import Mount, Route
from starlette.types import ASGIApp, Receive, Scope, Send

from . import fixtures
from .config import READ_SCOPE, WRITE_SCOPE, ConfigError, RemoteConfig
from .contract import (
    Principal,
    PrincipalNotFound,
    ReadProvider,
    ResourceNotFound,
    WriteIntent,
    WriteProvider,
    WriteRefused,
)
from .identity import IdentityAssertion, SimulatedIdentities
from .isolation import PrincipalCache, PrincipalRegistry, cache_key
from .logs import install as install_log_filter
from .oauth import AuthorizationServer, ConsentError
from .simulated import SimulatedReadProvider, SimulatedWrites
from .store import AuthStore
from .tokens import PrincipalTokenVerifier

logger = logging.getLogger(__name__)

_CACHE_CONTROL = {"Cache-Control": "no-store", "Pragma": "no-cache"}
# Names only. Sending one of these to a server that is not your own computer is exporting your
# Campus session, so the answer is a refusal before anything else runs.
_CREDENTIAL_HEADERS = {b"x-usc-moodle-session", b"x-usc-moodle-token"}
_MAX_ARGUMENT_BYTES = 4_096
_MAX_REVOCATION_BYTES = 64 * 1_024
# What `entregar` may carry. Anything else is refused before a WriteIntent exists, so a model
# cannot smuggle a Campus session into the write provider as an "argument".
_WRITE_ARGUMENTS = frozenset({"course_id", "target", "text", "confirmation_id"})
_CREDENTIAL_NAMES = frozenset(
    {
        "authorization",
        "cookie",
        "cookies",
        "moodle_session",
        "password",
        "sesskey",
        "session",
        "wstoken",
        "x-usc-moodle-session",
        "x-usc-moodle-token",
    }
)
# A value, not a key: the case where a model writes "manda esto: MoodleSession=…" into the text
# of a submission. Narrow on purpose, so ordinary prose about a "session" is not rejected.
_CREDENTIAL_VALUE = re.compile(r"(?i)(x-usc-moodle|moodlesession|sesskey|wstoken|\bsession\s*[=:])")


class RejectCredentialHeaders:
    """Answer 400 to any request that brings a Campus credential, without echoing it.

    The engine's message in a browserless server suggests pasting the session; in a multiuser
    service that suggestion is the attack. Refusing the header keeps the documented route
    closed, and refusing it *first* means no parser, no log line and no handler sees the value.
    """

    def __init__(self, app: ASGIApp) -> None:
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] == "http":
            names = {key.lower() for key, _ in scope.get("headers", [])}
            if names & _CREDENTIAL_HEADERS:
                body = json.dumps(
                    {
                        "error": "credential_header_not_accepted",
                        "error_description": (
                            "este servidor no acepta sesiones ni tokens del Campus: la identidad "
                            "llega por OAuth y no sirve para Moodle"
                        ),
                    }
                ).encode("utf-8")
                await send(
                    {
                        "type": "http.response.start",
                        "status": 400,
                        "headers": [
                            (b"content-type", b"application/json; charset=utf-8"),
                            (b"content-length", str(len(body)).encode("ascii")),
                            (b"cache-control", b"no-store"),
                        ],
                    }
                )
                await send({"type": "http.response.body", "body": body})
                return
        await self.app(scope, receive, send)


class PublicClientRevocation:
    """Let a public client revoke with only ``client_id``, as RFC 7009 describes.

    The SDK's revocation model declares ``client_secret`` with no default, so a client that
    correctly omits it (a public client has none) gets ``400 invalid_request`` before anything
    is revoked. Rather than ask every client to send a field it does not have, this adapter
    fills it for ``POST /revoke`` only: empty means "no secret", which is exactly what the
    registered public client has, and a confidential client's own secret is untouched.
    Upstream detail, not a design decision: if the model gains a default, this goes away.
    """

    def __init__(self, app: ASGIApp) -> None:
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if (
            scope["type"] != "http"
            or scope.get("path") != "/revoke"
            or scope.get("method") != "POST"
        ):
            await self.app(scope, receive, send)
            return
        body = b""
        more = True
        while more:
            message = await receive()
            body += message.get("body", b"")
            if len(body) > _MAX_REVOCATION_BYTES:
                # Reading a body to patch it means buffering it: the ADAPTER must not become the
                # unbounded allocation the route was protecting against.
                too_large = json.dumps({"error": "peticion_demasiado_grande"}).encode("utf-8")
                await send(
                    {
                        "type": "http.response.start",
                        "status": 413,
                        "headers": [
                            (b"content-type", b"application/json; charset=utf-8"),
                            (b"content-length", str(len(too_large)).encode("ascii")),
                            (b"cache-control", b"no-store"),
                        ],
                    }
                )
                await send({"type": "http.response.body", "body": too_large})
                return
            more = message.get("more_body", False)
        if b"client_secret" not in body:
            body = body + (b"&" if body else b"") + b"client_secret="
        patched = dict(scope)
        headers = [
            (key, value)
            for key, value in scope.get("headers", [])
            if key.lower() != b"content-length"
        ]
        headers.append((b"content-length", str(len(body)).encode("ascii")))
        patched["headers"] = headers
        replayed = False

        async def replay() -> dict[str, Any]:
            nonlocal replayed
            if replayed:
                return {"type": "http.disconnect"}
            replayed = True
            return {"type": "http.request", "body": body, "more_body": False}

        await self.app(patched, replay, send)


@dataclass(frozen=True, slots=True)
class ToolSpec:
    name: str
    scope: str
    summary: str
    write: bool = False


TOOLS: dict[str, ToolSpec] = {
    "whoami": ToolSpec(
        name="whoami",
        scope=READ_SCOPE,
        summary="Qué principal responde a este token y con qué scopes.",
    ),
    "cursos": ToolSpec(
        name="cursos", scope=READ_SCOPE, summary="Tus asignaturas ficticias, sin datos personales."
    ),
    "contenido": ToolSpec(
        name="contenido",
        scope=READ_SCOPE,
        summary="Secciones y módulos de un curso tuyo, por id.",
    ),
    "novedades": ToolSpec(
        name="novedades",
        scope=READ_SCOPE,
        summary="Próximos eventos de tus cursos, ordenados por fecha.",
    ),
    "entregar": ToolSpec(
        name="entregar",
        scope=WRITE_SCOPE,
        summary="Declarada y cerrada: este prototipo no escribe nada.",
        write=True,
    ),
}


class Gateway:
    """One dispatch point for every surface, with the principal as the first argument."""

    def __init__(
        self,
        directory: PrincipalRegistry,
        config: RemoteConfig,
        cache: PrincipalCache,
        writes: WriteProvider | None = None,
    ) -> None:
        self._directory = directory
        self._config = config
        self._cache = cache
        self._writes = writes or SimulatedWrites()

    def catalogue(self) -> list[dict[str, Any]]:
        return [
            {"name": spec.name, "scope": spec.scope, "summary": spec.summary, "write": spec.write}
            for spec in TOOLS.values()
        ]

    def dispatch(
        self,
        principal: Principal,
        scopes: frozenset[str],
        tool: str,
        arguments: Mapping[str, Any] | None = None,
    ) -> tuple[int, dict[str, Any]]:
        spec = TOOLS.get(tool)
        if spec is None:
            return 404, {"error": "herramienta_desconocida"}
        if spec.scope not in scopes:
            return 403, {"error": "insufficient_scope", "scope": spec.scope}
        if spec.write:
            return self._write(principal, tool, arguments or {})

        arguments = arguments or {}
        key = cache_key(tool, arguments)
        cached = self._cache.get(principal, self._config.audience, key)
        if cached is not None:
            return 200, {"result": cached, "principal": principal.principal_id, "cached": True}
        try:
            result = self._read(principal, tool, arguments)
        except ResourceNotFound:
            return 404, {"error": "no_encontrado", "principal": principal.principal_id}
        except PrincipalNotFound:
            return 401, {"error": "invalid_token"}
        except (ArithmeticError, KeyError, TypeError, ValueError):
            return 400, {"error": "argumentos_invalidos"}
        self._cache.put(principal, self._config.audience, key, result)
        return 200, {"result": result, "principal": principal.principal_id, "cached": False}

    def _read(self, principal: Principal, tool: str, arguments: Mapping[str, Any]) -> Any:
        if tool == "whoami":
            return {
                "principal": principal.principal_id,
                "display_name": principal.display_name,
                "audience": self._config.audience,
            }
        provider: ReadProvider = self._directory.provider_for(principal)
        if tool == "cursos":
            return provider.courses(principal)
        if tool == "contenido":
            course_id = int(arguments["course_id"])
            return provider.course_contents(principal, course_id)
        if tool == "novedades":
            raw_limit = arguments.get("limit", 20)
            limit = max(1, min(int(raw_limit), 50))
            return provider.events(principal, limit=limit)
        raise TypeError(f"herramienta no implementada: {tool}")

    def _write(
        self, principal: Principal, tool: str, arguments: Mapping[str, Any]
    ) -> tuple[int, dict[str, Any]]:
        unknown = {key for key in arguments if key not in _WRITE_ARGUMENTS}
        credential = {
            key
            for key, value in arguments.items()
            if key.casefold() in _CREDENTIAL_NAMES or _CREDENTIAL_VALUE.search(str(value))
        }
        if unknown or credential:
            return 400, {"error": "argumentos_invalidos"}
        intent = WriteIntent(
            action=tool,
            course_id=arguments.get("course_id")
            if isinstance(arguments.get("course_id"), int)
            else None,
            target=arguments.get("target") if isinstance(arguments.get("target"), str) else None,
            payload={
                key: value
                for key, value in arguments.items()
                if key not in {"course_id", "target", "confirmation_id"}
            },
        )
        confirmation = arguments.get("confirmation_id")
        if not isinstance(confirmation, str) or not confirmation.strip():
            # No confirmation, no write — and in this prototype there is no confirmation flow at
            # all, so the answer is the same one a real deployment gives before consent exists.
            return 403, {"error": "writes_not_available"}
        try:
            self._writes.apply(principal, intent, confirmation_id=confirmation.strip())
        except WriteRefused:
            return 403, {"error": "writes_not_available"}
        return 200, {"result": {"applied": True}, "principal": principal.principal_id}


def default_principals() -> dict[str, Principal]:
    """The fictional students of ``fixtures``, as principals the registry knows."""

    return {
        principal_id: Principal(principal_id=principal_id, display_name=name)
        for principal_id, name in fixtures.PRINCIPALS.items()
    }


def _principal_of(request: Request) -> Principal | None:
    user = request.user
    token = user.access_token if isinstance(user, AuthenticatedUser) else None
    if token is None or not token.subject:
        return None
    try:
        # A subject is ours, but a defensive parse keeps a malformed one an answer (401) instead
        # of an exception on the way to one.
        return Principal(principal_id=token.subject, display_name=token.subject)
    except ValueError:
        return None


def _same_origin(request: Request, issuer_url: str) -> bool:
    """True unless a browser tells us the consent form came from somewhere else.

    Non-browser clients (tests, curl) send neither header, and the consent POST already needs a
    ``request_id`` this server minted; the check exists for the day the identity is real.
    """

    site = request.headers.get("sec-fetch-site", "").casefold()
    if site == "cross-site":
        return False
    origin = request.headers.get("origin")
    if origin is None:
        return True
    return origin.rstrip("/") == issuer_url.rstrip("/")


def _scopes_of(request: Request) -> frozenset[str]:
    credentials = request.auth
    return frozenset(credentials.scopes) if credentials is not None else frozenset()


def _render_consent(pending: Any, choices: tuple[Principal, ...], issuer_url: str) -> str:
    """A page with no scripts, no fonts and no trackers: it lists fictional students."""

    options = "".join(
        f'<li><button name="subject" value="{html.escape(principal.principal_id)}" type="submit">'
        f"{html.escape(principal.display_name)}</button></li>"
        for principal in choices
    )
    action = html.escape(f"{issuer_url}/consent")
    return f"""<!doctype html>
<html lang="es">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Autorizar (prototipo con datos ficticios)</title></head>
<body>
<h1>Autorizar {html.escape(pending.client_name)}</h1>
<p>Esto es un <strong>prototipo con datos ficticios</strong>. No hay contraseña, no hay sesión del
Campus y no hay nada que pegar aquí.</p>
<p>Scopes pedidos: <code>{html.escape(" ".join(pending.scopes))}</code></p>
<p>Elige una identidad inventada:</p>
<form method="post" action="{action}">
<input type="hidden" name="request_id" value="{html.escape(pending.request_id)}">
<ul>{options}</ul>
</form>
<form method="post" action="{action}">
<input type="hidden" name="request_id" value="{html.escape(pending.request_id)}">
<button name="deny" value="1" type="submit">Denegar</button>
</form>
</body>
</html>"""


def create_app(
    *,
    config: RemoteConfig | None = None,
    store: AuthStore | None = None,
    provider: ReadProvider | None = None,
    writes: WriteProvider | None = None,
    identities: IdentityAssertion | None = None,
    principals: Mapping[str, Principal] | None = None,
    clock: Callable[[], float] | None = None,
    cache_ttl: float = 60.0,
    register_log_filter: bool = True,
) -> Starlette:
    """Build the prototype. Every dependency is injectable so tests can prove each seam."""

    if register_log_filter:
        install_log_filter()
    cfg = (config or RemoteConfig.from_environment()).validated()
    now = clock or time.time

    directory = PrincipalRegistry(
        provider or SimulatedReadProvider(), principals or default_principals()
    )
    if identities is None:
        if not cfg.allow_simulated_identities:
            raise ConfigError(
                "no hay aserción de identidad: pasa identities=... o activa explícitamente "
                "allow_simulated_identities (solo para el prototipo con datos ficticios)"
            )
        identities = SimulatedIdentities(directory)

    server = AuthorizationServer(cfg, store or AuthStore(clock=now), directory, clock=now)
    verifier = PrincipalTokenVerifier(server, cfg, directory)
    gateway = Gateway(directory, cfg, PrincipalCache(ttl=cache_ttl), writes)

    metadata_url = build_resource_metadata_url(AnyHttpUrl(cfg.resource_url))

    async def healthz(_: Request) -> Response:
        # Nothing about tokens, clients or principals: a health check is not a status board.
        return JSONResponse({"status": "ok", "surface": "solo-lectura"}, headers=_CACHE_CONTROL)

    async def consent_page(request: Request) -> Response:
        pending = server.pending(request.query_params.get("request_id", ""))
        if pending is None:
            return HTMLResponse(
                "<!doctype html><html lang='es'><body><p>Esta petición ya no existe. "
                "Vuelve a empezar desde tu cliente.</p></body></html>",
                status_code=410,
                headers=_CACHE_CONTROL,
            )
        choices = directory.known() if isinstance(identities, SimulatedIdentities) else ()
        return HTMLResponse(
            _render_consent(pending, choices, cfg.issuer_url), headers=_CACHE_CONTROL
        )

    async def consent_submit(request: Request) -> Response:
        if not _same_origin(request, cfg.issuer_url):
            # Once `identity.py` is a real login, a cross-site POST here would issue a code for
            # the victim's identity to the attacker's client. The check has to exist before that
            # day, not after: RFC 6819 §4.4.1.9.
            return HTMLResponse(
                "<!doctype html><html lang='es'><body><p>Origen no permitido.</p></body></html>",
                status_code=403,
                headers=_CACHE_CONTROL,
            )
        form = await request.form()
        request_id = form.get("request_id")
        if not isinstance(request_id, str) or not request_id:
            return HTMLResponse("<!doctype html><p>Falta request_id.</p>", status_code=400)
        principal = None if form.get("deny") else await identities.identify(request)
        try:
            location = await server.complete_consent(request_id, principal)
        except ConsentError:
            return HTMLResponse(
                "<!doctype html><html lang='es'><body><p>Esta petición ya no existe.</p>"
                "</body></html>",
                status_code=410,
                headers=_CACHE_CONTROL,
            )
        return RedirectResponse(location, status_code=303, headers=_CACHE_CONTROL)

    async def list_tools(request: Request) -> Response:
        principal = _principal_of(request)
        if principal is None:
            return JSONResponse({"error": "invalid_token"}, status_code=401, headers=_CACHE_CONTROL)
        return JSONResponse(
            {"tools": gateway.catalogue(), "principal": principal.principal_id},
            headers=_CACHE_CONTROL,
        )

    async def call_tool(request: Request) -> Response:
        principal = _principal_of(request)
        if principal is None:
            return JSONResponse({"error": "invalid_token"}, status_code=401, headers=_CACHE_CONTROL)
        try:
            known = directory.resolve(principal.principal_id)
        except PrincipalNotFound:
            return JSONResponse({"error": "invalid_token"}, status_code=401, headers=_CACHE_CONTROL)
        body: Any = None
        declared = request.headers.get("content-length", "")
        if declared.isdigit() and int(declared) > _MAX_ARGUMENT_BYTES:
            return JSONResponse(
                {"error": "peticion_demasiado_grande"}, status_code=413, headers=_CACHE_CONTROL
            )
        raw = b""
        async for chunk in request.stream():
            raw += chunk
            if len(raw) > _MAX_ARGUMENT_BYTES:
                return JSONResponse(
                    {"error": "peticion_demasiado_grande"}, status_code=413, headers=_CACHE_CONTROL
                )
        if raw:
            try:
                body = json.loads(raw)
            except ValueError:
                return JSONResponse(
                    {"error": "json_invalido"}, status_code=400, headers=_CACHE_CONTROL
                )
        arguments = body.get("arguments") if isinstance(body, dict) else None
        if arguments is not None and not isinstance(arguments, dict):
            return JSONResponse(
                {"error": "argumentos_invalidos"}, status_code=400, headers=_CACHE_CONTROL
            )
        status, payload = gateway.dispatch(
            known,
            _scopes_of(request),
            request.path_params.get("name", "whoami"),
            arguments or {},
        )
        response = JSONResponse(payload, status_code=status, headers=_CACHE_CONTROL)
        if status == 403 and payload.get("error") == "insufficient_scope":
            response.headers["WWW-Authenticate"] = (
                f'Bearer error="insufficient_scope", scope="{payload.get("scope", "")}", '
                f'resource_metadata="{metadata_url}"'
            )
        return response

    protected = Starlette(
        routes=[
            Route("/whoami", call_tool, methods=["POST"]),
            Route("/tools", list_tools, methods=["GET"]),
            Route("/tools/{name}", call_tool, methods=["POST"]),
        ],
        middleware=[
            Middleware(
                AuthenticationMiddleware,
                backend=BearerAuthBackend(
                    verifier, resource_server_url=AnyHttpUrl(cfg.resource_url)
                ),
            ),
            Middleware(
                RequireAuthMiddleware,
                required_scopes=[READ_SCOPE],
                resource_metadata_url=metadata_url,
            ),
        ],
    )

    routes = [
        *create_protected_resource_routes(
            AnyHttpUrl(cfg.resource_url),
            [AnyHttpUrl(cfg.issuer_url)],
            scopes_supported=list(cfg.scopes),
            resource_name="Campus USC (prototipo simulado)",
        ),
        *create_auth_routes(
            server,
            AnyHttpUrl(cfg.issuer_url),
            service_documentation_url=(
                AnyHttpUrl(cfg.documentation_url) if cfg.documentation_url else None
            ),
            client_registration_options=ClientRegistrationOptions(
                enabled=cfg.client_registration,
                client_secret_expiry_seconds=cfg.client_secret_ttl,
                valid_scopes=list(cfg.scopes),
                default_scopes=[READ_SCOPE],
            ),
            revocation_options=RevocationOptions(enabled=True),
        ),
        Route("/consent", consent_page, methods=["GET"]),
        Route("/consent", consent_submit, methods=["POST"]),
        Route("/healthz", healthz, methods=["GET"]),
        Mount("/v1", app=protected),
    ]

    return Starlette(
        routes=routes,
        middleware=[Middleware(RejectCredentialHeaders), Middleware(PublicClientRevocation)],
    )
