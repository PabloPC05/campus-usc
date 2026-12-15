"""Ajustes del correo universitario: la aplicación que registra el usuario, nunca la de otro.

Este módulo **no** trae un identificador de cliente por defecto. Un cliente público ajeno (el de
Thunderbird, el de Office, el de una CLI de Microsoft) tiene consentimiento en algunos tenants y
no en otros, y usarlo desde otro programa es exactamente lo que no se hace: el consentimiento se
pidió para ese programa, no para este. Por eso, si no hay ``MCP_USC_CORREO_CLIENT_ID``, el módulo
no arranca y lo dice; y si alguien pega ahí un cliente público conocido de otro software, tampoco.

Las dos vías de permiso delegado que existen para leer un buzón de Microsoft 365 desde un programa
local son distintas y se piden por separado:

* ``imap``: ``IMAP.AccessAsUser.All`` (y ``SMTP.Send`` para enviar) sobre outlook.office365.com,
  con XOAUTH2. Es la vía que habla IMAP/SMTP, no Microsoft Graph.
* ``graph``: ``Mail.Read`` (y ``Mail.Send`` / ``Mail.ReadWrite``) sobre Microsoft Graph.

Ninguna de las dos da nada sin que el tenant de la universidad lo consienta, y eso no lo puede
decidir un alumno. Ver ``docs/CORREO-CONTRATO-MOTOR.md``, apartado 3.
"""

from __future__ import annotations

import math
import os
import re
from dataclasses import dataclass

# Vías de permiso delegado. No son intercambiables: los ámbitos y el protocolo cambian.
VIA_IMAP = "imap"
VIA_GRAPH = "graph"
VIAS = (VIA_IMAP, VIA_GRAPH)

# Alcances incrementales: cada uno se pide aparte y se consiente aparte.
#
# No hay alcance de escritura del buzón (`Mail.ReadWrite`, ni mover ni marcar). No es un olvido: no
# hay motor que escriba, así que pedirlo sería pedir un permiso que nadie va a usar, y el
# consentimiento que se pide al tenant tiene que ser el que se usa. Cuando exista motor, será su
# propio alcance, con su propio consentimiento y su propia revisión.
ALCANCE_LECTURA = "lectura"
ALCANCE_ENVIO = "envio"
ALCANCES = (ALCANCE_LECTURA, ALCANCE_ENVIO)

IMAP_LECTURA = "https://outlook.office365.com/IMAP.AccessAsUser.All"
IMAP_ENVIO = "https://outlook.office365.com/SMTP.Send"
GRAPH_LECTURA = "https://graph.microsoft.com/Mail.Read"
GRAPH_ENVIO = "https://graph.microsoft.com/Mail.Send"
# ``offline_access``, ``openid`` y ``profile`` no se piden aquí a propósito: MSAL los añade él y
# rechaza que se los pases ("You cannot use any scope value that is reserved"). Lo que se pide en
# esta lista es **solo** el permiso del buzón, que es lo que el tenant tiene que consentir.

# Clientes públicos que pertenecen a otro programa. La lista no pretende ser completa: la regla de
# verdad es «no hay cliente por defecto», y esto es solo la red que impide pegar el más habitual.
# El de Thunderbird está comprobado en el motor que ya funciona de Pablo (ver CORREO-REUTILIZACION).
CLIENTES_DE_OTROS = frozenset(
    {
        "9e5f94bc-e8a4-4e73-b8be-63364c29d753",  # Thunderbird
        "d3590ed6-52b3-4102-aeff-aad2292ab01c",  # Microsoft Office
        "04b07795-8ddb-461a-bbee-02f9e1bf7b46",  # Azure CLI
        "1b730954-1685-4b74-9bfd-dac224a7b894",  # Azure PowerShell
        "ab9b8c07-8f02-4f72-87fa-80105867a763",  # OneDrive SyncEngine
    }
)

_GUID = re.compile(r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")
_DOMINIO = re.compile(r"^[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?$")
_AUTORIDADES_GENERICAS = frozenset({"organizations", "common", "consumers"})


class AjustesInvalidos(ValueError):
    """La configuración del correo no sirve; el mensaje dice qué cambiar, nunca un secreto."""


def _entero(nombre: str, defecto: int, minimo: int, maximo: int) -> int:
    bruto = os.getenv(nombre, "").strip()
    if not bruto:
        return defecto
    try:
        valor = int(bruto)
    except ValueError:
        raise AjustesInvalidos(f"{nombre} tiene que ser un número entero") from None
    if not minimo <= valor <= maximo:
        raise AjustesInvalidos(f"{nombre} tiene que estar entre {minimo} y {maximo}")
    return valor


def _flotante(nombre: str, defecto: float, minimo: float, maximo: float) -> float:
    bruto = os.getenv(nombre, "").strip()
    if not bruto:
        return defecto
    try:
        valor = float(bruto)
    except ValueError:
        raise AjustesInvalidos(f"{nombre} tiene que ser un número") from None
    if not math.isfinite(valor) or not minimo <= valor <= maximo:
        raise AjustesInvalidos(f"{nombre} tiene que estar entre {minimo} y {maximo}")
    return valor


def validar_client_id(valor: str) -> str:
    """Un identificador de aplicación propio: un GUID, y no uno de otro programa."""

    limpio = valor.strip()
    if not _GUID.match(limpio):
        raise AjustesInvalidos(
            "MCP_USC_CORREO_CLIENT_ID tiene que ser el identificador (GUID) de la aplicación que "
            "hayas registrado tú en Microsoft Entra"
        )
    if limpio.casefold() in CLIENTES_DE_OTROS:
        raise AjustesInvalidos(
            "Ese identificador de cliente es de otro programa (por ejemplo, el de Thunderbird). "
            "No se usa: su consentimiento vale para ese programa, no para este. Registra tu propia "
            "aplicación y pon su identificador."
        )
    return limpio


def validar_tenant(valor: str) -> str:
    """``organizations``/``common``/``consumers``, el GUID del tenant o su dominio."""

    limpio = valor.strip().rstrip("/")
    if limpio.casefold() in _AUTORIDADES_GENERICAS:
        return limpio.casefold()
    if _GUID.match(limpio):
        return limpio
    if _DOMINIO.match(limpio) and "." in limpio and "/" not in limpio:
        return limpio
    raise AjustesInvalidos(
        "MCP_USC_CORREO_TENANT tiene que ser organizations, common, el identificador del tenant "
        "de la universidad o su dominio (por ejemplo, usc.es)"
    )


def ambitos(via: str, alcance: str) -> tuple[str, ...]:
    """Lo mínimo para cada vía y cada alcance; nunca de aplicación ni de buzones compartidos."""

    if via not in VIAS:
        raise AjustesInvalidos(f"vía desconocida: {via}")
    if alcance not in ALCANCES:
        raise AjustesInvalidos(f"alcance desconocido: {alcance}")
    if via == VIA_IMAP:
        elegidos = [IMAP_LECTURA]
        if alcance == ALCANCE_ENVIO:
            elegidos.append(IMAP_ENVIO)
    else:
        elegidos = [GRAPH_LECTURA]
        if alcance == ALCANCE_ENVIO:
            elegidos.append(GRAPH_ENVIO)
    return tuple(elegidos)


@dataclass(frozen=True, slots=True)
class AjustesCorreo:
    """Lo que hace falta para hablar con Entra: aplicación propia, tenant y alcance."""

    client_id: str
    tenant: str = "organizations"
    via: str = VIA_IMAP
    alcance: str = ALCANCE_LECTURA
    espera_segundos: float = 300.0
    max_cache_bytes: int = 2_400
    # Dónde escucha la vuelta del navegador. Solo 127.0.0.1 o localhost, y solo http.
    host_vuelta: str = "localhost"

    @classmethod
    def from_env(cls) -> AjustesCorreo:
        client_id = os.getenv("MCP_USC_CORREO_CLIENT_ID", "").strip()
        if not client_id:
            raise AjustesInvalidos(
                "Falta MCP_USC_CORREO_CLIENT_ID: el correo solo usa una aplicación registrada por "
                "ti. Este módulo no trae identificador de cliente y no usa el de otro programa."
            )
        via = os.getenv("MCP_USC_CORREO_VIA", VIA_IMAP).strip().casefold() or VIA_IMAP
        alcance = os.getenv("MCP_USC_CORREO_ALCANCE", ALCANCE_LECTURA).strip().casefold()
        host = (
            os.getenv("MCP_USC_CORREO_VUELTA_HOST", "localhost").strip().casefold() or "localhost"
        )
        if host not in {"localhost", "127.0.0.1"}:
            raise AjustesInvalidos(
                "MCP_USC_CORREO_VUELTA_HOST solo admite localhost o 127.0.0.1: la vuelta del "
                "navegador no puede salir de tu equipo"
            )
        return cls(
            client_id=validar_client_id(client_id),
            tenant=validar_tenant(os.getenv("MCP_USC_CORREO_TENANT", "organizations")),
            via=via if via in VIAS else _via_invalida(via),
            alcance=alcance or ALCANCE_LECTURA,
            espera_segundos=_flotante("MCP_USC_CORREO_ESPERA", 300.0, 30.0, 900.0),
            max_cache_bytes=_entero("MCP_USC_CORREO_MAX_CACHE_BYTES", 2_400, 1_024, 65_536),
            host_vuelta=host,
        )

    def __post_init__(self) -> None:
        # Los campos se validan también aquí: los tests y quien construya el objeto a mano no
        # pueden saltarse la regla de «ningún cliente de otro programa».
        object.__setattr__(self, "client_id", validar_client_id(self.client_id))
        object.__setattr__(self, "tenant", validar_tenant(self.tenant))
        if self.via not in VIAS:
            raise AjustesInvalidos(f"vía desconocida: {self.via}")
        if self.alcance not in ALCANCES:
            raise AjustesInvalidos(f"alcance desconocido: {self.alcance}")
        if self.host_vuelta not in {"localhost", "127.0.0.1"}:
            raise AjustesInvalidos("la vuelta del navegador solo puede ser local")
        if not 1_024 <= self.max_cache_bytes <= 65_536:
            raise AjustesInvalidos("max_cache_bytes fuera de rango")
        if not math.isfinite(self.espera_segundos) or not 30.0 <= self.espera_segundos <= 900.0:
            raise AjustesInvalidos("espera_segundos fuera de rango")

    @property
    def autoridad(self) -> str:
        return f"https://login.microsoftonline.com/{self.tenant}"

    @property
    def ambitos(self) -> tuple[str, ...]:
        return ambitos(self.via, self.alcance)


def _via_invalida(valor: str) -> str:
    raise AjustesInvalidos(f"vía desconocida: {valor}. Usa imap o graph.")


def correo_habilitado() -> bool:
    """El módulo es opcional: sin esta variable el servidor MCP no cambia en nada."""

    return os.getenv("MCP_USC_CORREO", "").strip().casefold() in {"1", "si", "sí", "true", "yes"}
