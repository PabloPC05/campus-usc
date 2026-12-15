"""Arnés del paquete de ejemplo: el gateway se construye **a partir del manifiesto**.

La diferencia con `remote/tests/` no es de estilo, es de pregunta. Allí se pregunta si el
gateway cumple su contrato. Aquí se pregunta otra cosa: si el paquete que se distribuiría
—`remote/paquete-demo/` y `remote/claude/`— describe **al gateway que existe**.

Por eso la configuración del servidor no se escribe a mano en este fichero: se lee de
`paquete-demo/mcp.json` y de `manifiestos/connector.json`. Si el paquete dice un emisor, una
URL, un endpoint de registro o unos scopes que el servidor no sirve, la prueba no puede pasar,
porque el servidor se levanta con lo que el paquete promete y el flujo OAuth se ejecuta contra
esas direcciones.

El transporte es ASGI en proceso: no se abre ningún socket y no se sale de la máquina. No hay
dominio, ni certificado, ni cuenta.
"""

from __future__ import annotations

import base64
import hashlib
import json
import secrets
import sys
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlsplit

import httpx
import pytest
import pytest_asyncio
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client

from campus_usc_remote.app import create_app
from campus_usc_remote.config import READ_SCOPE, RemoteConfig
from campus_usc_remote.state import InMemoryStateStore
from campus_usc_remote.store import AuthStore

REMOTE = Path(__file__).resolve().parents[1]
PAQUETE = REMOTE / "paquete-demo"
CANAL_CLAUDE = REMOTE / "claude"
CONTRATO = REMOTE / "manifiestos" / "connector.json"

# `validar_paquete.py` y `empaquetar_paquete.py` viven en `remote/`, fuera del paquete
# instalado: se importan por ruta y no se copian aquí.
if str(REMOTE) not in sys.path:  # pragma: no cover - depende de cómo se invoque pytest
    sys.path.insert(0, str(REMOTE))

ALFA = "prc_alfa"
BETA = "prc_beta"
PROVIDER = "simulado"
REDIRECT = "https://cliente.example.invalid/callback"

WRITE_SCOPE = "campus.escritura"
TICKET_SECRET = "clave-de-prueba-con-mas-de-treinta-y-dos-caracteres"
PASSPHRASE_ALFA = "frase-de-paso-sintetica-de-prueba"
PASSPHRASE_BETA = "otra-frase-de-paso-sintetica-de-beta"
SESSION_COOKIE = "campus_sesion_humana"


def _leer(ruta: Path) -> dict[str, Any]:
    return json.loads(ruta.read_text(encoding="utf-8"))


@dataclass(frozen=True)
class Manifiesto:
    """Lo que el paquete promete, ya resuelto, más el contrato contra el que se mide."""

    paquete: dict[str, Any]
    mcp: dict[str, Any]
    contrato: dict[str, Any]

    @property
    def servidor(self) -> dict[str, Any]:
        return self.mcp["mcpServers"]["campus-remoto"]

    @property
    def autenticacion(self) -> dict[str, Any]:
        return self.servidor["extensions"]["com.openai"]["auth"]

    @property
    def issuer(self) -> str:
        return self.contrato["auth"]["issuer"]

    @property
    def resource(self) -> str:
        return self.servidor["url"]

    @property
    def scopes(self) -> tuple[str, ...]:
        return tuple(self.autenticacion["scopes"])

    @property
    def catalogo(self) -> frozenset[str]:
        return frozenset(herramienta["name"] for herramienta in self.contrato["tools"])


@pytest.fixture
def manifiesto() -> Manifiesto:
    return Manifiesto(
        paquete=_leer(PAQUETE / "plugin.json"),
        mcp=_leer(PAQUETE / "mcp.json"),
        contrato=_leer(CONTRATO),
    )


class FakeClock:
    """Reloj movible, para que las caducidades sean deterministas."""

    def __init__(self, start: float = 1_800_000_000.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds


@pytest.fixture
def clock() -> FakeClock:
    return FakeClock()


@pytest.fixture
def store(clock: FakeClock) -> AuthStore:
    return AuthStore(clock=clock)


@pytest.fixture
def state(clock: FakeClock) -> InMemoryStateStore:
    return InMemoryStateStore(clock=clock)


def _config(manifiesto: Manifiesto, scopes: tuple[str, ...], **extra: Any) -> RemoteConfig:
    """La configuración que el paquete declara, ni una coma más."""

    return RemoteConfig(
        issuer_url=manifiesto.issuer,
        resource_url=manifiesto.resource,
        scopes=scopes,
        allow_simulated_identities=True,
        **extra,
    ).validated()


@pytest.fixture
def config(manifiesto: Manifiesto) -> RemoteConfig:
    return _config(manifiesto, manifiesto.scopes)


@pytest_asyncio.fixture
async def client(manifiesto, config, store, state, clock) -> AsyncIterator[httpx.AsyncClient]:
    """Cliente HTTP contra el servidor levantado con lo que el paquete dice ser."""

    application = create_app(
        config=config,
        store=store,
        state=state,
        clock=clock,
        register_log_filter=True,
        check_environment=False,
    )
    transport = httpx.ASGITransport(app=application)
    async with httpx.AsyncClient(
        transport=transport, base_url=manifiesto.issuer, follow_redirects=False
    ) as http:
        http.app = application  # type: ignore[attr-defined]
        yield http


@pytest.fixture
def writable_config(manifiesto: Manifiesto) -> RemoteConfig:
    return _config(
        manifiesto,
        (READ_SCOPE, WRITE_SCOPE),
        writes_enabled=True,
        ticket_secret=TICKET_SECRET,
        approval_ttl=120,
        human_passwords={
            f"{PROVIDER}/{ALFA}": PASSPHRASE_ALFA,
            f"{PROVIDER}/{BETA}": PASSPHRASE_BETA,
        },
    )


@pytest_asyncio.fixture
async def writes_client(
    manifiesto, writable_config, store, state, clock
) -> AsyncIterator[httpx.AsyncClient]:
    application = create_app(
        config=writable_config,
        store=store,
        state=state,
        clock=clock,
        register_log_filter=False,
        check_environment=False,
    )
    transport = httpx.ASGITransport(app=application)
    async with httpx.AsyncClient(
        transport=transport, base_url=manifiesto.issuer, follow_redirects=False
    ) as http:
        http.app = application  # type: ignore[attr-defined]
        yield http


def pkce() -> tuple[str, str]:
    verifier = secrets.token_urlsafe(48)
    challenge = (
        base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    )
    return verifier, challenge


def bearer(token: str) -> dict[str, str]:
    return {"Authorization": f"Bearer {token}"}


def query_of(location: str) -> dict[str, str]:
    return {key: values[0] for key, values in parse_qs(urlsplit(location).query).items()}


async def tokens_for(
    client: httpx.AsyncClient,
    manifiesto: Manifiesto,
    *,
    subject: str = ALFA,
    scope: str | None = None,
) -> dict[str, Any]:
    """El flujo entero: descubrimiento, registro, PKCE, consentimiento y token.

    Cada URL sale del manifiesto del paquete, no de una constante del test.
    """

    scope = scope or " ".join(manifiesto.scopes)
    response = await client.post(
        manifiesto.autenticacion["registrationUrl"],
        json={
            "redirect_uris": [REDIRECT],
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "client_name": "Cliente de prueba del paquete",
            "scope": scope,
        },
    )
    assert response.status_code == 201, response.text
    registrado = response.json()

    verifier, challenge = pkce()
    response = await client.get(
        manifiesto.autenticacion["authorizationUrl"],
        params={
            "client_id": registrado["client_id"],
            "redirect_uri": REDIRECT,
            "response_type": "code",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "state": "estado-1",
            "scope": scope,
            "resource": manifiesto.resource,
        },
    )
    assert response.status_code == 302, response.text
    peticion = query_of(response.headers["location"])["request_id"]

    response = await client.post(
        "/consent", data={"request_id": peticion, "subject": f"{PROVIDER}/{subject}"}
    )
    assert response.status_code == 303, response.text
    code = query_of(response.headers["location"])["code"]

    response = await client.post(
        manifiesto.autenticacion["tokenUrl"],
        data={
            "grant_type": "authorization_code",
            "client_id": registrado["client_id"],
            "code": code,
            "code_verifier": verifier,
            "redirect_uri": REDIRECT,
        },
    )
    assert response.status_code == 200, response.text
    cuerpo = response.json()
    cuerpo["client"] = registrado
    cuerpo["verifier"] = verifier
    return cuerpo


def _factory(app: Any):  # noqa: ANN202 - es el protocolo que espera el SDK
    def build(
        headers: dict[str, str] | None = None,
        timeout: httpx.Timeout | None = None,
        auth: httpx.Auth | None = None,
    ) -> httpx.AsyncClient:
        return httpx.AsyncClient(
            transport=httpx.ASGITransport(app=app),
            base_url="https://gateway.example.invalid",
            headers=headers,
            auth=auth,
            timeout=timeout or httpx.Timeout(10.0),
        )

    return build


@asynccontextmanager
async def mcp_session(app: Any, token: str) -> AsyncIterator[ClientSession]:
    """Sesión real del SDK, en proceso, contra la URL que declara el paquete."""

    headers = bearer(token)
    async with (
        app.router.lifespan_context(app),
        streamable_http_client(
            "https://gateway.example.invalid/mcp", http_client=_factory(app)(headers=headers)
        ) as (read, write, _),
        ClientSession(read, write) as session,
    ):
        await session.initialize()
        yield session


async def list_tools(client: httpx.AsyncClient, token: str) -> list[str]:
    app = getattr(client, "app", None)
    async with mcp_session(app, token) as session:
        listado = await session.list_tools()
    return [herramienta.name for herramienta in listado.tools]


async def call_tool(
    client: httpx.AsyncClient, token: str, tool: str, arguments: dict[str, Any] | None = None
) -> dict[str, Any]:
    """Una llamada de herramienta por el SDK; devuelve el contenido estructurado."""

    app = getattr(client, "app", None)
    async with mcp_session(app, token) as session:
        resultado = await session.call_tool(tool, arguments or {})
    return {
        "isError": resultado.isError,
        "content": resultado.structuredContent or {},
    }


async def human_login(
    client: httpx.AsyncClient, subject: str = ALFA, *, passphrase: str | None = None
) -> str:
    """Abre la sesión de navegador de una persona ficticia y devuelve su marca CSRF."""

    frase = passphrase or (PASSPHRASE_ALFA if subject == ALFA else PASSPHRASE_BETA)
    response = await client.post(
        "/humano/entrar",
        data={"principal": f"{PROVIDER}/{subject}", "passphrase": frase},
    )
    assert response.status_code == 303, response.text
    page = await client.get("/humano/aprobar")
    assert page.status_code == 200, page.text
    match = __import__("re").search(r'name="csrf" value="([^"]+)"', page.text)
    assert match, "la página de aprobación no trae marca CSRF"
    return match.group(1)
