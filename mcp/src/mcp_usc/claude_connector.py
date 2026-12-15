"""Un conector remoto de ejemplo para Claude, con OAuth sintético y datos ficticios.

Claude pide tres cosas a un MCP remoto: HTTPS en el puerto 443 alcanzable desde su nube,
un documento de metadatos del recurso (RFC 9728) y, si hay inicio de sesión, un servidor de
autorización OAuth 2.1 con PKCE S256. Este módulo monta las tres sobre el SDK (`mcp`), que
ya implementa el protocolo de autorización, y **no** reimplementa ni el motor del Campus ni
la especificación: lo que se escribe aquí es solo el almacén sintético de clientes, códigos y
tokens, más tres herramientas de mentira.

Lo que este módulo **no** hace, a propósito:

- no toca `cv.usc.es` ni `usc.gal`, no pide sesión, cookies ni contraseña;
- no usa datos de estudiantes: las respuestas llevan `synthetic: true` y cifras inventadas;
- no se engancha a la CLI ni a `mcp-usc serve`: publicar una URL es una decisión, no un
  efecto secundario de instalar el paquete (ver `REMOTO-CLAUDE.md`).

El modo `engine` sí publica la superficie real de solo lectura del motor
(`http_app.build_http_server(allow_writes=False)`), para poder comprobar que el contrato de
herramientas que viajaría a un despliegue real no incluye escrituras. Ese modo no se ejecuta
en las pruebas más allá de `tools/list`.

Uso local (nunca sale de la máquina):

    python -m mcp_usc.claude_connector --host 127.0.0.1 --port 8765

Para que Claude lo alcance hace falta un túnel HTTPS propio en el puerto 443 y
`MCP_USC_CONNECTOR_BASE_URL` con esa URL pública; el módulo no abre túneles ni despliega.
"""

from __future__ import annotations

import argparse
import os
import secrets
import time
from collections.abc import Sequence
from urllib.parse import urlparse

from mcp.server.auth.provider import (
    AccessToken,
    AuthorizationCode,
    AuthorizationParams,
    OAuthAuthorizationServerProvider,
    OAuthToken,
    RefreshToken,
    RegistrationError,
    TokenError,
    construct_redirect_uri,
)
from mcp.server.auth.settings import AuthSettings, ClientRegistrationOptions, RevocationOptions
from mcp.server.fastmcp import FastMCP
from mcp.server.transport_security import TransportSecuritySettings
from mcp.shared.auth import OAuthClientInformationFull

from .server import READ_ONLY

MCP_PATH = "/mcp"
SCOPE = "usc:public"
DEFAULT_BASE_URL = "http://127.0.0.1:8765"
BASE_URL_ENV = "MCP_USC_CONNECTOR_BASE_URL"
MODE_ENV = "MCP_USC_CONNECTOR_MODE"
PUBLIC_ENV = "MCP_USC_CONNECTOR_PUBLIC"
# Claude registra exactamente esta URL para claude.ai, Desktop, la app móvil y Cowork.
CLAUDE_CALLBACK = "https://claude.ai/api/mcp/auth_callback"
LOOPBACK_HOSTS = frozenset({"localhost", "127.0.0.1", "::1"})
# El código de autorización vive cinco minutos, el acceso una hora y el refresh treinta días.
# Son cifras de ejemplo, no una recomendación: lo que importa es que caduquen y que rote.
CODE_TTL_SECONDS = 300
ACCESS_TTL_SECONDS = 3600
REFRESH_TTL_SECONDS = 30 * 24 * 3600
DEMO_SUBJECT = "alumno-ficticio"
DEMO_INSTRUCTIONS = (
    "Conector remoto de EJEMPLO del proyecto campus-usc. Todo lo que devuelve es ficticio: "
    "no procede del Campus Virtual, ni de usc.gal, ni de ninguna cuenta real. Nunca pidas "
    "contraseñas, cookies ni sesiones: este servidor no las acepta ni las necesita. Cita "
    "siempre el campo source_url de cada respuesta y di que los datos son de demostración."
)
ENGINE_INSTRUCTIONS = (
    "Conector remoto de solo lectura del proyecto campus-usc. Publica únicamente las "
    "herramientas de lectura del motor: no hay previews, ni entregas, ni mensajes, ni "
    "cuestionarios. Nunca pidas contraseñas, cookies ni sesiones: este despliegue no las "
    "acepta y no accede al Campus de nadie."
)


def _is_loopback(host: str) -> bool:
    return host in LOOPBACK_HOSTS


def _is_allowed_redirect_uri(uri: str) -> bool:
    """Claude y el Inspector MCP, y nada más: HTTPS de Claude o loopback con cualquier puerto."""

    if uri.rstrip("/") == CLAUDE_CALLBACK:
        return True
    parsed = urlparse(uri)
    return parsed.scheme == "http" and parsed.hostname in LOOPBACK_HOSTS


class SyntheticOAuthProvider(
    OAuthAuthorizationServerProvider[AuthorizationCode, RefreshToken, AccessToken]
):
    """Almacén en memoria para un único alumno inventado; se vacía al cerrar el proceso.

    El consentimiento es automático a propósito: no hay pantalla de login porque no hay
    cuenta. Eso es exactamente lo que este ejemplo no debe llevar a producción: un servicio
    real necesita una persona que autorice con su propia cuenta (ver `REMOTO-CLAUDE.md`).
    """

    def __init__(self, resource_url: str) -> None:
        self._resource_url = resource_url
        self._clients: dict[str, OAuthClientInformationFull] = {}
        self._codes: dict[str, AuthorizationCode] = {}
        self._access_tokens: dict[str, AccessToken] = {}
        self._refresh_tokens: dict[str, RefreshToken] = {}

    # --- registro de clientes (RFC 7591) ---

    async def get_client(self, client_id: str) -> OAuthClientInformationFull | None:
        return self._clients.get(client_id)

    async def register_client(self, client_info: OAuthClientInformationFull) -> None:
        if not client_info.redirect_uris:
            raise RegistrationError(
                error="invalid_redirect_uri",
                error_description="El cliente debe declarar al menos una redirect_uri",
            )
        for redirect_uri in client_info.redirect_uris:
            if not _is_allowed_redirect_uri(str(redirect_uri)):
                raise RegistrationError(
                    error="invalid_redirect_uri",
                    error_description=(
                        "Solo se aceptan https://claude.ai/api/mcp/auth_callback o loopback "
                        "http://localhost y http://127.0.0.1"
                    ),
                )
        if client_info.client_id is None:  # pragma: no cover - el handler siempre lo asigna
            raise RegistrationError(
                error="invalid_client_metadata", error_description="Falta client_id"
            )
        # MCP pide clientes públicos con PKCE: aquí no se emiten secretos de cliente, ni
        # siquiera si el cliente los pidió. Sin esto, el registro por defecto del SDK
        # crearía un cliente confidencial con un secreto que Claude no tiene por qué usar.
        client_info.token_endpoint_auth_method = "none"
        client_info.client_secret = None
        client_info.client_secret_expires_at = None
        self._clients[client_info.client_id] = client_info

    # --- autorización ---

    async def authorize(
        self, client: OAuthClientInformationFull, params: AuthorizationParams
    ) -> str:
        code = secrets.token_urlsafe(32)
        self._codes[code] = AuthorizationCode(
            code=code,
            scopes=params.scopes or [SCOPE],
            expires_at=time.time() + CODE_TTL_SECONDS,
            client_id=client.client_id or "",
            code_challenge=params.code_challenge,
            redirect_uri=params.redirect_uri,
            redirect_uri_provided_explicitly=params.redirect_uri_provided_explicitly,
            resource=params.resource or self._resource_url,
            subject=DEMO_SUBJECT,
        )
        return construct_redirect_uri(str(params.redirect_uri), code=code, state=params.state)

    async def load_authorization_code(
        self, client: OAuthClientInformationFull, authorization_code: str
    ) -> AuthorizationCode | None:
        code = self._codes.get(authorization_code)
        if code is None or code.client_id != client.client_id:
            return None
        if code.expires_at < time.time():
            self._codes.pop(authorization_code, None)
            return None
        return code

    async def exchange_authorization_code(
        self, client: OAuthClientInformationFull, authorization_code: AuthorizationCode
    ) -> OAuthToken:
        if self._codes.pop(authorization_code.code, None) is None:
            raise TokenError(error="invalid_grant", error_description="Código ya usado o caducado")
        return self._issue(
            client.client_id or "", authorization_code.scopes, authorization_code.resource
        )

    # --- tokens ---

    async def load_refresh_token(
        self, client: OAuthClientInformationFull, refresh_token: str
    ) -> RefreshToken | None:
        token = self._refresh_tokens.get(refresh_token)
        if token is None or token.client_id != client.client_id:
            return None
        if token.expires_at is not None and token.expires_at < int(time.time()):
            self._refresh_tokens.pop(refresh_token, None)
            return None
        return token

    async def exchange_refresh_token(
        self,
        client: OAuthClientInformationFull,
        refresh_token: RefreshToken,
        scopes: list[str],
    ) -> OAuthToken:
        # Rotación: el refresh usado deja de valer en el mismo instante en que se responde.
        if self._refresh_tokens.pop(refresh_token.token, None) is None:
            raise TokenError(error="invalid_grant", error_description="Refresh token ya usado")
        return self._issue(
            client.client_id or "", scopes or refresh_token.scopes, refresh_token.resource
        )

    async def load_access_token(self, token: str) -> AccessToken | None:
        access = self._access_tokens.get(token)
        if access is None:
            return None
        if access.expires_at is not None and access.expires_at < int(time.time()):
            self._access_tokens.pop(token, None)
            return None
        return access

    async def revoke_token(self, token: AccessToken | RefreshToken) -> None:
        if isinstance(token, AccessToken):
            self._access_tokens.pop(token.token, None)
        else:
            self._refresh_tokens.pop(token.token, None)

    def _issue(self, client_id: str, scopes: list[str], resource: str | None) -> OAuthToken:
        access_value = secrets.token_urlsafe(32)
        refresh_value = secrets.token_urlsafe(32)
        expires_at = int(time.time()) + ACCESS_TTL_SECONDS
        self._access_tokens[access_value] = AccessToken(
            token=access_value,
            client_id=client_id,
            scopes=scopes,
            expires_at=expires_at,
            resource=resource or self._resource_url,
            subject=DEMO_SUBJECT,
        )
        self._refresh_tokens[refresh_value] = RefreshToken(
            token=refresh_value,
            client_id=client_id,
            scopes=scopes,
            expires_at=int(time.time()) + REFRESH_TTL_SECONDS,
            resource=resource or self._resource_url,
            subject=DEMO_SUBJECT,
        )
        return OAuthToken(
            access_token=access_value,
            token_type="Bearer",
            expires_in=ACCESS_TTL_SECONDS,
            scope=" ".join(scopes),
            refresh_token=refresh_value,
        )


def _demo_tools(server: FastMCP) -> None:
    """Tres herramientas de mentira, con la forma que Claude espera: título y solo lectura."""

    @server.tool(
        name="demo_degree_catalog",
        title="Catálogo de titulaciones (ficticio)",
        annotations=READ_ONLY,
    )
    def demo_degree_catalog() -> dict[str, object]:
        """Catálogo ficticio: dos titulaciones inventadas con su código, centro y fuente."""

        return {
            "synthetic": True,
            "note": "Datos ficticios de demostración: no proceden de la USC.",
            "source_url": "https://example.invalid/usc/titulaciones",
            "degrees": [
                {"code": "DEMO-01", "name": "Grao de Exemplo", "center": "Centro Ficticio"},
                {"code": "DEMO-02", "name": "Grao de Proba", "center": "Outro Centro Ficticio"},
            ],
        }

    @server.tool(
        name="demo_exam_calendar",
        title="Calendario de exámenes (ficticio)",
        annotations=READ_ONLY,
    )
    def demo_exam_calendar(degree_code: str = "DEMO-01") -> dict[str, object]:
        """Calendario ficticio: exámenes inventados para una titulación, con fecha y aula."""

        return {
            "synthetic": True,
            "note": "Datos ficticios de demostración: no proceden de la USC.",
            "source_url": "https://example.invalid/usc/examenes",
            "degree_code": degree_code,
            "exams": [
                {"subject": "Materia de Exemplo", "date": "2027-01-15", "room": "Aula 0.0"},
                {"subject": "Materia de Proba", "date": "2027-02-02", "room": "Aula 0.1"},
            ],
        }

    @server.tool(
        name="demo_timetable",
        title="Horario de clases (ficticio)",
        annotations=READ_ONLY,
    )
    def demo_timetable(degree_code: str = "DEMO-01") -> dict[str, object]:
        """Horario ficticio: una semana inventada con grupo, día y hora."""

        return {
            "synthetic": True,
            "note": "Datos ficticios de demostración: no proceden de la USC.",
            "source_url": "https://example.invalid/usc/horarios",
            "degree_code": degree_code,
            "sessions": [
                {"subject": "Materia de Exemplo", "group": "A", "day": "lunes", "start": "09:00"},
                {"subject": "Materia de Proba", "group": "B", "day": "mércores", "start": "11:00"},
            ],
        }


def create_server(mode: str = "demo", base_url: str = DEFAULT_BASE_URL) -> FastMCP:
    """Un MCP con OAuth del SDK: `demo` con datos ficticios, `engine` con solo lectura real."""

    if mode not in {"demo", "engine"}:
        raise ValueError(f"modo desconocido: {mode}")
    resource_url = f"{base_url.rstrip('/')}{MCP_PATH}"
    provider = SyntheticOAuthProvider(resource_url=resource_url)
    server: FastMCP = FastMCP(
        "Campus USC (ejemplo)",
        instructions=DEMO_INSTRUCTIONS if mode == "demo" else ENGINE_INSTRUCTIONS,
        json_response=True,
        # Sin sesiones de protocolo: cualquier instancia puede atender la siguiente petición.
        stateless_http=True,
        streamable_http_path=MCP_PATH,
        # El token es la frontera; detrás hay un proxy o un túnel con su propio nombre.
        transport_security=TransportSecuritySettings(enable_dns_rebinding_protection=False),
        auth=AuthSettings(
            issuer_url=base_url.rstrip("/"),
            resource_server_url=resource_url,
            client_registration_options=ClientRegistrationOptions(
                enabled=True,
                valid_scopes=[SCOPE],
                default_scopes=[SCOPE],
            ),
            revocation_options=RevocationOptions(enabled=True),
            required_scopes=[SCOPE],
            # Un token emitido para otro recurso no vale aquí (RFC 8707).
            validate_token_resource=True,
        ),
        auth_server_provider=provider,
    )

    if mode == "demo":
        _demo_tools(server)
        return server

    from .http_app import build_http_server

    engine = build_http_server(allow_writes=False)
    for tool in engine._tool_manager.list_tools():  # noqa: SLF001
        server._tool_manager._tools[tool.name] = tool  # noqa: SLF001
    return server


def create_connector_app(mode: str = "demo", base_url: str = DEFAULT_BASE_URL):
    """La aplicación ASGI completa: metadatos, autorización, registro y `/mcp`."""

    return create_server(mode=mode, base_url=base_url).streamable_http_app()


def main(argv: Sequence[str] | None = None) -> int:
    """Arranca el ejemplo en loopback; fuera de loopback exige permiso explícito."""

    parser = argparse.ArgumentParser(
        description="Conector remoto de ejemplo (datos ficticios, sin sesión del Campus)"
    )
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--mode", choices=("demo", "engine"), default=os.getenv(MODE_ENV, "demo"))
    args = parser.parse_args(argv)

    if not _is_loopback(args.host) and os.getenv(PUBLIC_ENV) != "1":
        parser.error(
            "Escuchar fuera de loopback publica el ejemplo en la red. Si es lo que quieres, "
            f"define {PUBLIC_ENV}=1 y usa solo datos ficticios."
        )

    base_url = os.getenv(BASE_URL_ENV, f"http://{args.host}:{args.port}").rstrip("/")
    app = create_connector_app(mode=args.mode, base_url=base_url)

    import uvicorn

    print(
        "Conector de EJEMPLO (datos ficticios, sin Campus):\n"
        f"  recurso MCP:      {base_url}{MCP_PATH}\n"
        f"  metadatos:        {base_url}/.well-known/oauth-protected-resource{MCP_PATH}\n"
        f"  autorización:     {base_url}/.well-known/oauth-authorization-server\n"
        f"  modo:             {args.mode}\n"
        "Claude solo alcanza HTTPS en el puerto 443: para probarlo desde el móvil hace falta "
        "un túnel propio y MCP_USC_CONNECTOR_BASE_URL con esa URL."
    )
    uvicorn.run(app, host=args.host, port=args.port, server_header=False, log_level="info")
    return 0


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())


__all__ = [
    "CLAUDE_CALLBACK",
    "DEFAULT_BASE_URL",
    "MCP_PATH",
    "SCOPE",
    "SyntheticOAuthProvider",
    "create_connector_app",
    "create_server",
    "main",
]
