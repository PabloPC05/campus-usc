"""The one MCP surface: Streamable HTTP, official SDK, one gateway behind it.

This module replaces the REST ``/v1/tools`` of the previous prototype. The previous surface
answered JSON over custom paths, which meant a connector could not talk to it without a second
adapter and the MCP specification's own rules (initialize, capabilities, tool schemas,
``tools/list``, ``tools/call``) lived in prose. Here the protocol is the library's job:

* ``mcp.server.lowlevel.Server`` declares the capabilities and dispatches;
* ``StreamableHTTPSessionManager`` implements the transport;
* the tools are thin wrappers over :class:`campus_usc_remote.gateway.Gateway`, so there is no
  second implementation of anything a tool does.

Three decisions worth stating because they are security decisions, not style:

**Stateless transport.** ``stateless=True`` means no session table, no ``Mcp-Session-Id``
bookkeeping and no resumability. The reason is identity: with sessions, a session id created
for one principal is a handle somebody else could present, and every code path that resolves a
principal would need a second rule ("also check the session's owner"). With a stateless
transport the identity of a call is the bearer token of *that* HTTP request, resolved by the
same verifier as everything else, and there is no session to get wrong. The cost is that the
server offers no server-initiated streams; the MCP specification allows it and clients handle
the 202/JSON answers.

**Authentication before the protocol.** The session manager is mounted behind the SDK's
``AuthenticationMiddleware`` and ``RequireAuthMiddleware``, and the token verifier lives in
:mod:`campus_usc_remote.tokens`. An unauthenticated request never reaches a handler, so there
is no "authenticated enough to list tools" state to reason about.

**No approval here.** ``tools/call`` can reach ``preview_escritura``, ``escribir`` and
``cancelar_escritura``. It cannot reach approval: that is an HTML form in
:mod:`campus_usc_remote.human`, with a cookie, and nothing in this file mentions it.
"""

from __future__ import annotations

import json
from collections.abc import Iterable
from typing import Any

from mcp.server.auth.middleware.bearer_auth import AuthenticatedUser
from mcp.server.lowlevel import Server
from mcp.server.streamable_http_manager import StreamableHTTPSessionManager
from mcp.types import (
    CallToolResult,
    TextContent,
    Tool,
)
from starlette.requests import Request

from . import __version__
from .contract import Principal, PrincipalNotFound
from .gateway import TOOLS, Gateway, GatewayError

SERVER_NAME = "campus-usc-remoto"


class IdentityError(Exception):
    """A request reached a handler without a resolvable identity."""


def principal_of(request: Request | None, directory: Any) -> tuple[Principal, frozenset[str]]:
    """The principal and scopes of *this* request, or a refusal.

    The request object comes from the protocol layer's own context, so it is the HTTP request
    being served, not something a caller passed in. A token whose subject is not a registered
    ``provider/principal`` pair is refused here, which is the last place before a provider call.
    """

    user = getattr(request, "user", None) if request is not None else None
    token = user.access_token if isinstance(user, AuthenticatedUser) else None
    if token is None or not token.subject:
        raise IdentityError("la petición no lleva una identidad verificada")
    try:
        principal = directory.resolve_subject(token.subject)
    except PrincipalNotFound as exc:
        raise IdentityError("el sujeto del token no es un principal conocido") from exc
    return principal, frozenset(token.scopes)


def build_server(gateway: Gateway, directory: Any) -> Server:
    """A protocol server whose tools are the gateway's catalogue, and nothing else."""

    server: Server = Server(SERVER_NAME, version=__version__)

    def _identity() -> tuple[Principal, frozenset[str]]:
        context = server.request_context
        request = context.request if context is not None else None
        return principal_of(request if isinstance(request, Request) else None, directory)

    @server.list_tools()
    async def list_tools() -> list[Tool]:
        _, scopes = _identity()
        return [
            Tool(
                name=spec.name,
                description=spec.summary,
                inputSchema=dict(spec.schema),
                annotations={
                    "readOnlyHint": not spec.write,
                    "destructiveHint": False,
                    "openWorldHint": False,
                },
            )
            for spec in gateway.catalogue(scopes)
        ]

    @server.call_tool()
    async def call_tool(name: str, arguments: dict[str, Any] | None) -> CallToolResult:
        principal, scopes = _identity()
        try:
            payload = gateway.call(principal, scopes, name, arguments or {})
        except GatewayError as exc:
            return _refusal(exc)
        except Exception:
            # The boundary, and the last place a stack trace could become model input: whatever
            # escaped carries a path, a row or a host in its message. It becomes a stable code
            # with our own words, and the details stay in the process.
            return _refusal(GatewayError("internal_error", "la herramienta no pudo completarse"))
        return CallToolResult(
            content=[TextContent(type="text", text=json.dumps(payload, ensure_ascii=False))],
            structuredContent=payload,
            isError=False,
        )

    return server


def _refusal(error: GatewayError) -> CallToolResult:
    """A refusal a client can branch on: a stable ``code``, a message, no data echoed back."""

    body = {"code": error.code, "message": error.message, "data": error.data}
    return CallToolResult(
        content=[TextContent(type="text", text=json.dumps(body, ensure_ascii=False))],
        structuredContent=body,
        isError=True,
    )


class McpSurface:
    """The ASGI handler and the lifespan the session manager needs.

    ``Starlette`` runs the lifespan of an ASGI app only if it is given one, and the manager
    refuses to serve outside its ``run()`` context. Both are wired here so an app built by
    :func:`campus_usc_remote.app.create_app` is complete: a test that forgets the lifespan gets
    a clear failure instead of a hang.
    """

    def __init__(self, gateway: Gateway, directory: Any, *, stateless: bool = True) -> None:
        self.server = build_server(gateway, directory)
        self._stateless = stateless
        self._managers: list[StreamableHTTPSessionManager] = []

    def _new_manager(self) -> StreamableHTTPSessionManager:
        return StreamableHTTPSessionManager(
            self.server,
            stateless=self._stateless,
            json_response=True,
            # Both are explicit decisions, not defaults inherited from a library upgrade: a
            # request body has a ceiling, and there is no SSE retry hint because the transport
            # is stateless.
            max_request_body_size=1_048_576,
        )

    async def __call__(self, scope: Any, receive: Any, send: Any) -> None:
        if not self._managers:
            raise RuntimeError(
                "el gestor de sesiones MCP no está arrancado: falta el lifespan de la aplicación"
            )
        await self._managers[-1].handle_request(scope, receive, send)

    def lifespan(self) -> Any:
        """One run of the session manager.

        A fresh manager per run, because the SDK forbids reusing one after its ``run()`` has
        completed: a deployment starts this once (Starlette's lifespan) and the tests start it
        around each protocol exchange, in the same task that uses it.
        """

        surface = self

        class _Lifespan:
            async def __aenter__(self) -> None:
                self._manager = surface._new_manager()
                self._context = self._manager.run()
                await self._context.__aenter__()
                surface._managers.append(self._manager)

            async def __aexit__(self, *exc_info: object) -> None:
                await self._context.__aexit__(*exc_info)
                surface._managers.remove(self._manager)

        return _Lifespan()


def tool_names() -> Iterable[str]:
    return tuple(TOOLS)
