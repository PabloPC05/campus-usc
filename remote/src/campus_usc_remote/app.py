"""The prototype app: standard OAuth, an MCP endpoint, and a human approval surface.

Assembly is deliberately boring, because the interesting part is what is missing: there is no
route that accepts a Campus session, no tool that takes a credential, and no deployment file in
this repository that serves this app. ``create_app`` exists so the tests exercise the real
handlers instead of a description of them.

The shape, from the outside:

* ``/.well-known/...`` — resource metadata (RFC 9728) and authorization-server metadata
  (RFC 8414), then ``/authorize``, ``/token``, ``/register`` and ``/revoke``, all served by the
  maintained ``mcp`` library over the provider in :mod:`campus_usc_remote.oauth`;
* ``/mcp`` — the one MCP surface, Streamable HTTP, bearer token required, tools from
  :mod:`campus_usc_remote.gateway` (see :mod:`campus_usc_remote.mcp_server`);
* ``/humano/...`` — the approval surface. Cookie session, no bearer token, no MCP tool, and the
  only place in the process that can record consent for a write;
* ``/healthz`` — a status word, with nothing about tokens, clients or principals in it.

The two credential types never meet: the MCP routes refuse a request that brings a Campus
credential header, and the human routes refuse one that brings a bearer token. The human session
is opened by proving a passphrase the token does not carry (``human.py``), so "the model approved
its own write" is not a policy but an unreachable state: without the phrase there is no session,
and without a session there is no approval.
"""

from __future__ import annotations

import html
import json
import logging
import time
from collections.abc import Mapping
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
from .approvals import ApprovalRegistry, PreviewRegistry
from .audit import AuditTrail
from .config import READ_SCOPE, ConfigError, RemoteConfig, reject_engine_environment
from .contract import Principal, PrincipalNotFound, ReadProvider
from .gateway import Gateway
from .human import SESSION_COOKIE, AuthenticationRefused, HumanSessions
from .identity import IdentityAssertion, SimulatedIdentities
from .isolation import PrincipalCache, PrincipalRegistry
from .logs import install as install_log_filter
from .mcp_server import McpSurface
from .oauth import AuthorizationServer, ConsentError
from .provider import SimulatedWrites
from .simulated import SimulatedReadProvider
from .state import InMemoryStateStore, StateStore, open_state
from .store import AuthStore
from .tickets import TicketAuthority
from .tokens import PrincipalTokenVerifier
from .writes import WriteService, grants_from_config

logger = logging.getLogger(__name__)

_CACHE_CONTROL = {"Cache-Control": "no-store", "Pragma": "no-cache"}
# Names only. Sending one of these to a server that is not your own computer is exporting your
# Campus session, so the answer is a refusal before anything else runs.
_CREDENTIAL_HEADERS = {b"x-usc-moodle-session", b"x-usc-moodle-token"}


class RejectCredentialHeaders:
    """Answer 400 to any request that brings a Campus credential, without echoing it."""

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


_MAX_REVOCATION_BYTES = 64 * 1_024


class PublicClientRevocation:
    """Let a public client revoke with only ``client_id``, as RFC 7009 describes."""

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
class _Human:
    """What a human request resolved to: a session, or the refusal to render."""

    principal: Principal | None
    csrf: str


def default_principals(provider: str = fixtures.PROVIDER) -> dict[str, Principal]:
    """The fictional students of ``fixtures``, as principals the registry knows."""

    return {
        principal_id: Principal(principal_id=principal_id, display_name=name, provider=provider)
        for principal_id, name in fixtures.PRINCIPALS.items()
    }


def _principal_of(request: Request) -> tuple[str, frozenset[str]] | None:
    user = request.user
    token = user.access_token if isinstance(user, AuthenticatedUser) else None
    if token is None or not token.subject:
        return None
    return token.subject, frozenset(token.scopes)


def _scopes_of(request: Request) -> frozenset[str]:
    credentials = request.auth
    return frozenset(credentials.scopes) if credentials is not None else frozenset()


def _same_origin(request: Request, issuer_url: str) -> bool:
    """True unless a browser tells us the form came from somewhere else."""

    site = request.headers.get("sec-fetch-site", "").casefold()
    if site == "cross-site":
        return False
    origin = request.headers.get("origin")
    if origin is None:
        return True
    return origin.rstrip("/") == issuer_url.rstrip("/")


def _render_consent(pending: Any, choices: tuple[Principal, ...], issuer_url: str) -> str:
    """A page with no scripts, no fonts and no trackers: it lists fictional students."""

    options = "".join(
        f'<li><button name="subject" value="{html.escape(principal.key)}" type="submit">'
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


def _page(title: str, body: str, *, status_code: int = 200) -> HTMLResponse:
    return HTMLResponse(
        "<!doctype html><html lang='es'><head><meta charset='utf-8'>"
        "<meta name='viewport' content='width=device-width, initial-scale=1'>"
        f"<title>{html.escape(title)}</title></head><body>{body}</body></html>",
        status_code=status_code,
        headers=_CACHE_CONTROL,
    )


def _render_approval_form(preview: Any, csrf: str) -> str:
    """One preview, rendered so a person can check it before agreeing.

    The full text is shown, not a truncated excerpt: approving a summary that hides the end of
    the message is approving something else. The digest is printed next to it, which is what
    the approval binds.
    """

    fields = dict(preview.summary.get("fields", {}))
    rows = "".join(
        f"<tr><th>{html.escape(str(key))}</th><td><pre>{html.escape(str(value))}</pre></td></tr>"
        for key, value in fields.items()
    )
    attachments = preview.summary.get("attachments") or []
    files = (
        "<ul>"
        + "".join(
            f"<li><code>{html.escape(str(item.get('filename')))}</code> "
            f"({html.escape(str(item.get('size')))} bytes, sha256 "
            f"<code>{html.escape(str(item.get('sha256')))}</code>)</li>"
            for item in attachments
        )
        + "</ul>"
        if attachments
        else "<p>Sin adjuntos.</p>"
    )
    return f"""<section>
<h2>{html.escape(preview.action)}</h2>
<p>Recurso <code>{html.escape(preview.resource)}</code>, versión
<code>{html.escape(str(preview.resource_version))}</code>
{"<strong>(destructiva)</strong>" if preview.destructive else ""}</p>
<table>{rows}</table>
<p>Adjuntos:</p>{files}
<p>Huella de esta vista previa: <code>{html.escape(preview.summary_digest)}</code></p>
<p><em>El contenido de arriba viene del Campus y no es de fiar: revísalo antes de aprobar.</em></p>
<form method="post" action="/humano/aprobar">
<input type="hidden" name="csrf" value="{html.escape(csrf)}">
<input type="hidden" name="ticket_id" value="{html.escape(preview.ticket_id)}">
<input type="hidden" name="summary_digest" value="{html.escape(preview.summary_digest)}">
<button name="decision" value="aprobar" type="submit">Aprobar esta escritura</button>
<button name="decision" value="denegar" type="submit">Denegar</button>
</form>
</section>"""


def create_app(
    *,
    config: RemoteConfig | None = None,
    store: AuthStore | None = None,
    state: StateStore | None = None,
    provider: ReadProvider | None = None,
    writes: WriteService | None = None,
    identities: IdentityAssertion | None = None,
    principals: Mapping[str, Principal] | None = None,
    clock: Any = None,
    cache_ttl: float = 60.0,
    register_log_filter: bool = True,
    check_environment: bool = True,
) -> Starlette:
    """Build the prototype. Every dependency is injectable so tests can prove each seam."""

    if register_log_filter:
        install_log_filter()
    if check_environment:
        reject_engine_environment()
    cfg = (config or RemoteConfig.from_environment()).validated()
    now = clock or time.time

    shared_state = state or (store.state if store is not None else InMemoryStateStore(clock=now))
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

    auth_store = store or AuthStore(clock=now, state=shared_state)
    server = AuthorizationServer(cfg, auth_store, directory, clock=now)
    verifier = PrincipalTokenVerifier(server, cfg, directory)

    write_service = writes
    if write_service is None and cfg.writes_enabled:
        write_provider = SimulatedWrites(shared_state, clock=now)
        tickets = TicketAuthority(
            shared_state,
            secret=(cfg.ticket_secret or "").encode("utf-8"),
            clock=now,
            ttl_seconds=cfg.approval_ttl,
        )
        write_service = WriteService(
            state=shared_state,
            directory=directory,
            provider=write_provider,
            tickets=tickets,
            previews=PreviewRegistry(shared_state, clock=now),
            approvals=ApprovalRegistry(shared_state, clock=now, ttl_seconds=cfg.approval_ttl),
            audit=AuditTrail(shared_state, clock=now),
            grants=grants_from_config(directory.known()),
            enabled=True,
            clock=now,
        )
    if write_service is not None and not cfg.writes_enabled:
        # An injected service is what a test does; the configuration still decides whether the
        # surface offers writes at all, so a test cannot accidentally prove writes are on.
        raise ConfigError("se ha inyectado un servicio de escrituras con writes_enabled=false")

    gateway = Gateway(
        directory=directory,
        audience=cfg.audience,
        cache=PrincipalCache(ttl=cache_ttl),
        writes=write_service,
    )
    # Keyed with the deployment secret, so a copy of the state is not a copy of the phrases.
    human = HumanSessions(
        shared_state,
        passwords=cfg.human_passwords,
        pepper=cfg.ticket_secret or "",
        clock=now,
    )
    metadata_url = build_resource_metadata_url(AnyHttpUrl(cfg.resource_url))

    async def healthz(_: Request) -> Response:
        # It answers for the thing that can fail: a read and a write round trip in the store. A
        # report that says "ok" without touching it is decoration, not a health check.
        try:
            with shared_state.transaction() as transaction:
                transaction.put("health", "probe", {"at": now()})
                healthy = transaction.get("health", "probe") is not None
        except Exception:
            healthy = False
        body = {
            "status": "ok" if healthy else "degraded",
            "surface": "mcp-remoto",
            "writes": "on" if write_service is not None else "off",
            "state": "desconocido" if not healthy else shared_state.describe()["backend"],
        }
        return JSONResponse(body, status_code=200 if healthy else 503, headers=_CACHE_CONTROL)

    async def consent_page(request: Request) -> Response:
        pending = server.pending(request.query_params.get("request_id", ""))
        if pending is None:
            return _page(
                "Sin petición",
                "<p>Esta petición ya no existe. Vuelve a empezar desde tu cliente.</p>",
                status_code=410,
            )
        choices = directory.known() if isinstance(identities, SimulatedIdentities) else ()
        page = _render_consent(pending, choices, cfg.issuer_url)
        return HTMLResponse(page, headers=_CACHE_CONTROL)

    async def consent_submit(request: Request) -> Response:
        if not _same_origin(request, cfg.issuer_url):
            return _page("Origen no permitido", "<p>Origen no permitido.</p>", status_code=403)
        form = await request.form()
        request_id = form.get("request_id")
        if not isinstance(request_id, str) or not request_id:
            return _page("Falta request_id", "<p>Falta request_id.</p>")
        principal = None if form.get("deny") else await _identify(identities, request)
        try:
            location = await server.complete_consent(request_id, principal)
        except ConsentError:
            return _page(
                "Sin petición",
                "<p>Esta petición ya no existe.</p>",
                status_code=410,
            )
        return RedirectResponse(location, status_code=303, headers=_CACHE_CONTROL)

    # -- human approval surface --------------------------------------------------------------

    def _human(request: Request) -> _Human:
        cookie = request.cookies.get(SESSION_COOKIE)
        session = human.resolve(cookie)
        if session is None:
            return _Human(principal=None, csrf="")
        try:
            principal = directory.resolve_subject(session.principal_key)
        except PrincipalNotFound:
            return _Human(principal=None, csrf="")
        return _Human(principal=principal, csrf=session.csrf)

    async def human_login_page(_: Request) -> Response:
        # No directory here. The page used to list every identity that could approve, which was
        # a target list served to anybody: the principal is typed, and a wrong one is answered
        # exactly like a wrong phrase.
        if not human.configured:
            return _page(
                "Sin superficie de aprobación",
                "<p>Este servidor no tiene ninguna identidad configurada para aprobar. "
                "Las escrituras no se pueden confirmar.</p>",
            )
        return _page(
            "Aprobar escrituras (prototipo)",
            "<h1>Aprobar escrituras</h1>"
            "<p>Esto es un <strong>prototipo con datos ficticios</strong>. Para aprobar hay que "
            "acreditar la identidad y su frase, que se configura fuera del servidor y "
            "<em>no</em> viaja en el token del conector: sin ella el asistente no aprueba "
            "nada.</p>"
            '<form method="post" action="/humano/entrar">'
            "<label>Identidad (<code>proveedor/principal</code>) "
            '<input type="text" name="principal" autocomplete="username" required></label> '
            '<label>Frase <input type="password" name="passphrase" '
            'autocomplete="current-password" required></label> '
            '<button type="submit">Entrar</button></form>',
        )

    async def human_login(request: Request) -> Response:
        form = await request.form()
        try:
            cookie = human.authenticate(
                principal_key=_str(form.get("principal")),
                passphrase=_str(form.get("passphrase")),
                same_origin=_same_origin(request, cfg.issuer_url),
            )
        except AuthenticationRefused:
            # One message for every cause — unknown principal, wrong phrase, throttled, nothing
            # configured — because distinguishing them answers questions the caller may not ask.
            return _page(
                "No se pudo entrar",
                "<p>No se pudo acreditar esa identidad. Revisa la frase.</p>",
                status_code=403,
            )
        response = RedirectResponse("/humano/aprobar", status_code=303, headers=_CACHE_CONTROL)
        response.set_cookie(
            SESSION_COOKIE,
            cookie,
            httponly=True,
            samesite="strict",
            secure=cfg.issuer_url.startswith("https://"),
            path="/",
            max_age=human.ttl_seconds,
        )
        return response

    async def human_logout(request: Request) -> Response:
        human.stop(request.cookies.get(SESSION_COOKIE))
        response = RedirectResponse("/humano/entrar", status_code=303, headers=_CACHE_CONTROL)
        response.delete_cookie(SESSION_COOKIE, path="/")
        return response

    async def human_pending(request: Request) -> Response:
        who = _human(request)
        if who.principal is None:
            return RedirectResponse("/humano/entrar", status_code=303, headers=_CACHE_CONTROL)
        if write_service is None:
            return _page(
                "Sin escrituras",
                "<p>Esta superficie no tiene escrituras habilitadas.</p>",
            )
        pending = write_service.pending(who.principal)
        waiting = write_service.approvals.pending(who.principal.key)
        approvals_html = (
            "<h2>Aprobadas, esperando al conector</h2><ul>"
            + "".join(
                f"<li><code>{html.escape(approval.ticket_id)}</code> "
                f"({html.escape(approval.action)}, {html.escape(approval.resource)})"
                f'<form method="post" action="/humano/aprobar">'
                f'<input type="hidden" name="csrf" value="{html.escape(who.csrf)}">'
                f'<input type="hidden" name="ticket_id" value="{html.escape(approval.ticket_id)}">'
                '<button name="decision" value="revocar" type="submit">Revocar</button>'
                "</form></li>"
                for approval in waiting
            )
            + "</ul>"
            if waiting
            else ""
        )
        body = (
            f"<h1>Escrituras pendientes de {html.escape(who.principal.display_name)}</h1>"
            "<p>Nada se escribe hasta que pulses Aprobar. Cada aprobación vale para una sola "
            "escritura y caduca.</p>"
            + (
                "".join(_render_approval_form(preview, who.csrf) for preview in pending)
                or "<p>No hay nada pendiente.</p>"
            )
            + approvals_html
            # The session's CSRF mark is on every page, not only next to a form: a page that
            # carries no mark cannot be used, and saying so once is clearer than per form.
            + '<form method="post" action="/humano/salir">'
            f'<input type="hidden" name="csrf" value="{html.escape(who.csrf)}">'
            '<button type="submit">Salir</button></form>'
        )
        return _page("Aprobar escrituras", body)

    async def human_decide(request: Request) -> Response:
        who = _human(request)
        if who.principal is None:
            return RedirectResponse("/humano/entrar", status_code=303, headers=_CACHE_CONTROL)
        if write_service is None:
            return _page("Sin escrituras", "<p>Esta superficie no tiene escrituras.</p>")
        if not _same_origin(request, cfg.issuer_url):
            return _page("Origen no permitido", "<p>Origen no permitido.</p>", status_code=403)
        form = await request.form()
        if not human.check_csrf(request.cookies.get(SESSION_COOKIE), _str(form.get("csrf"))):
            return _page("CSRF", "<p>Falta la marca de este formulario. Recarga la página.</p>")
        ticket_id = _str(form.get("ticket_id"))
        decision = _str(form.get("decision"))
        if decision == "revocar":
            write_service.approvals.revoke(principal_key=who.principal.key, ticket_id=ticket_id)
            write_service.cancel(who.principal, ticket_id)
        elif decision == "denegar":
            write_service.approvals.deny(
                principal_key=who.principal.key,
                ticket_id=ticket_id,
                previews=write_service.previews,
            )
            write_service.cancel(who.principal, ticket_id)
        elif decision == "aprobar":
            try:
                write_service.approvals.approve(
                    principal_key=who.principal.key,
                    ticket_id=ticket_id,
                    shown_digest=_str(form.get("summary_digest")),
                    previews=write_service.previews,
                )
            except Exception:
                # Never echo the reason: it can name another principal's ticket.
                return _page(
                    "No se pudo aprobar",
                    "<p>Esa vista previa ya no existe o no es tuya. Vuelve a la lista.</p>",
                )
        else:
            return _page("Decisión desconocida", "<p>Decisión desconocida.</p>")
        return RedirectResponse("/humano/aprobar", status_code=303, headers=_CACHE_CONTROL)

    # -- the MCP surface --------------------------------------------------------------------

    surface = McpSurface(gateway, directory, stateless=True)
    protected_mcp = AuthenticationMiddleware(
        RequireAuthMiddleware(
            surface,
            required_scopes=[READ_SCOPE],
            resource_metadata_url=metadata_url,
        ),
        backend=BearerAuthBackend(verifier, resource_server_url=AnyHttpUrl(cfg.resource_url)),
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
        Route("/humano/entrar", human_login_page, methods=["GET"]),
        Route("/humano/entrar", human_login, methods=["POST"]),
        Route("/humano/salir", human_logout, methods=["POST"]),
        Route("/humano/aprobar", human_pending, methods=["GET"]),
        Route("/humano/aprobar", human_decide, methods=["POST"]),
        # Mounted at the root so both `/mcp` and `/mcp/` reach the same handler: a mount with a
        # prefix answers 307 to the slash form, and a client that does not follow redirects
        # would see an authentication error instead of a protocol error.
        Mount("/", app=_McpPath(_BearerOnly(protected_mcp))),
    ]

    return Starlette(
        routes=routes,
        middleware=[
            Middleware(RejectCredentialHeaders),
            Middleware(_NoBearerOnHumanSurface),
            Middleware(PublicClientRevocation),
        ],
        lifespan=lambda app: surface.lifespan(),
    )


class _NoBearerOnHumanSurface:
    """The human routes answer 400 to a request that brings a bearer token.

    A cookie is not a token and a token is not a session. Ignoring the header would be enough to
    "not authorise" the caller, but it would also let a client believe it was being authorised —
    and the previous version of this file claimed the routes refused it while they did not.
    """

    def __init__(self, app: ASGIApp) -> None:
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] == "http":
            path = scope.get("path", "")
            if path == "/humano" or path.startswith("/humano/"):
                headers = {key.lower(): value for key, value in scope.get("headers", [])}
                if b"authorization" in headers:
                    body = json.dumps(
                        {
                            "error": "bearer_not_accepted_here",
                            "error_description": (
                                "esta superficie se acredita con una frase en el formulario, no "
                                "con el token del conector"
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


class _McpPath:
    """Only `/mcp` (with or without the trailing slash) reaches the MCP surface."""

    def __init__(self, app: ASGIApp) -> None:
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] == "http" and scope.get("path", "").rstrip("/") != "/mcp":
            body = json.dumps({"error": "not_found"}).encode("utf-8")
            await send(
                {
                    "type": "http.response.start",
                    "status": 404,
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


class _BearerOnly:
    """The MCP mount refuses a browser session: the two credential types never mix.

    A cookie is not a bearer token and must not become one by accident. Answering 401 with a
    pointer to the metadata is what a client that sent the wrong thing needs to hear.
    """

    def __init__(self, app: ASGIApp) -> None:
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] == "http":
            headers = {key.lower(): value for key, value in scope.get("headers", [])}
            if b"cookie" in headers and b"authorization" not in headers:
                body = json.dumps(
                    {
                        "error": "invalid_token",
                        "error_description": (
                            "esta superficie usa un bearer token; la sesión del navegador no "
                            "sirve aquí"
                        ),
                    }
                ).encode("utf-8")
                await send(
                    {
                        "type": "http.response.start",
                        "status": 401,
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


async def _identify(identities: IdentityAssertion, request: Request) -> Principal | None:
    return await identities.identify(request)


def _str(value: Any) -> str:
    return value if isinstance(value, str) else ""


def open_store(config: RemoteConfig) -> StateStore:
    """The state a configuration names, opened once. Used by ``__main__`` and by tests."""

    return open_state(config.state_url)


__all__ = [
    "PublicClientRevocation",
    "RejectCredentialHeaders",
    "create_app",
    "default_principals",
    "open_store",
]
