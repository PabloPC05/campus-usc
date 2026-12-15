"""Arnés del correo: un llavero de mentira, un motor de mentira y ningún Microsoft de verdad.

Ninguna prueba de este directorio abre un navegador, escribe en el llavero real del portátil,
llama a Microsoft ni usa la cuenta de nadie: el flujo delegado se prueba con un motor falso y con
una vuelta de navegador sintética, y lo que se comprueba es lo que importa —que el estado se
valida, que la cuenta es la que se pidió, que un error de consentimiento se cuenta y que de aquí
no sale un token.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

from campus_usc_core.correo.loopback import RespuestaVuelta
from keyring.errors import PasswordDeleteError

# Un identificador inventado con forma de GUID: no es el de nadie ni el de una aplicación real.
CLIENT_ID_PROPIO = "11111111-2222-4333-8444-555555555555"
CLIENTE_THUNDERBIRD = "9e5f94bc-e8a4-4e73-b8be-63364c29d753"
TOKEN_QUE_NO_PUEDE_SALIR = "token-que-no-puede-salir"


class LlaveroFalso:
    """El mínimo de ``keyring`` que usa el módulo, en un diccionario."""

    def __init__(self) -> None:
        self.valores: dict[tuple[str, str], str] = {}
        self.llamadas: list[tuple[str, str, str]] = []

    def get_password(self, servicio: str, entrada: str) -> str | None:
        self.llamadas.append(("get", servicio, entrada))
        return self.valores.get((servicio, entrada))

    def set_password(self, servicio: str, entrada: str, valor: str) -> None:
        self.llamadas.append(("set", servicio, entrada))
        self.valores[(servicio, entrada)] = valor

    def delete_password(self, servicio: str, entrada: str) -> None:
        self.llamadas.append(("delete", servicio, entrada))
        if (servicio, entrada) not in self.valores:
            raise PasswordDeleteError("no existe")
        del self.valores[(servicio, entrada)]


@dataclass
class MotorFalso:
    """``MotorTokens`` de mentira: dice lo que se le pide y apunta lo que se le hace."""

    cuentas_iniciales: list[dict[str, Any]] = field(default_factory=list)
    resultado: dict[str, Any] = field(default_factory=dict)
    serializacion: str = '{"AccessToken": {"inventado": {}}}'
    iniciados: list[str] = field(default_factory=list)
    completados: list[tuple[dict[str, Any], dict[str, str]]] = field(default_factory=list)
    quitadas: list[str] = field(default_factory=list)
    _cuentas: list[dict[str, Any]] = field(default_factory=list)
    _guardado: bool = False

    def __post_init__(self) -> None:
        self._cuentas = [dict(cuenta) for cuenta in self.cuentas_iniciales]

    def iniciar(self, redirect_uri: str) -> dict[str, Any]:
        self.iniciados.append(redirect_uri)
        return {
            "auth_uri": (
                "https://login.microsoftonline.com/organizations/oauth2/v2.0/authorize"
                "?client_id=inventado&code_challenge=inventado"
            ),
            "state": "estado-de-la-peticion",
            "code_verifier": "verificador",
        }

    def completar(self, flujo: dict[str, Any], respuesta: dict[str, str]) -> dict[str, Any]:
        self.completados.append((flujo, respuesta))
        if not self.resultado.get("error") and self.resultado.get("access_token"):
            usuario = str((self.resultado.get("id_token_claims") or {}).get("preferred_username"))
            self._cuentas.append({"username": usuario, "environment": "usc.es"})
            self._guardado = True
        return self.resultado

    def cuentas(self) -> list[dict[str, Any]]:
        return [dict(cuenta) for cuenta in self._cuentas]

    def quitar(self, cuenta: dict[str, Any]) -> None:
        self.quitadas.append(str(cuenta.get("username")))
        self._cuentas = [item for item in self._cuentas if item != cuenta]
        self._guardado = True

    def serializar(self) -> str | None:
        return self.serializacion if self._guardado else None


@dataclass
class EscuchaFalsa:
    """La vuelta del navegador, sin abrir ningún puerto."""

    vuelta: RespuestaVuelta
    cerrada: bool = False

    def __enter__(self) -> EscuchaFalsa:
        return self

    def __exit__(self, *_excepcion: object) -> None:
        self.cerrada = True

    @property
    def redirect_uri(self) -> str:
        return "http://localhost:53682"

    def esperar(self, timeout: float) -> RespuestaVuelta:
        return self.vuelta

    def cerrar(self) -> None:
        self.cerrada = True


def resultado_bueno(usuario: str = "alumno@usc.es") -> dict[str, Any]:
    return {
        "access_token": TOKEN_QUE_NO_PUEDE_SALIR,
        "expires_in": 3_600,
        "scope": "https://outlook.office365.com/IMAP.AccessAsUser.All offline_access",
        "id_token_claims": {"preferred_username": usuario, "tid": "tenant-inventado"},
    }
