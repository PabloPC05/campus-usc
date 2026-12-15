"""Fixtures del correo: todo lo que toca el sistema (llavero, MSAL, navegador) es de mentira."""

from __future__ import annotations

from typing import Any

import pytest
from arnes_correo import CLIENT_ID_PROPIO, EscuchaFalsa, LlaveroFalso, resultado_bueno
from campus_usc_core.correo import AjustesCorreo
from campus_usc_core.correo.boveda import BovedaTokens
from campus_usc_core.correo.loopback import RespuestaVuelta


@pytest.fixture(autouse=True)
def llavero(monkeypatch: pytest.MonkeyPatch) -> LlaveroFalso:
    """Sustituye el llavero del sistema entero: ni una lectura del de verdad."""

    from campus_usc_core.correo import boveda

    falso = LlaveroFalso()
    # El backend nativo de verdad no se toca: en la CI de Linux no hay Secret Service y el llavero
    # del portátil no debe ver una prueba. La comprobación del backend tiene sus propias pruebas.
    monkeypatch.setattr(
        boveda,
        "llavero_activo",
        lambda: boveda.Llavero(nombre="llavero de prueba", modulo="prueba"),
    )
    monkeypatch.setattr(boveda.keyring, "get_password", falso.get_password)
    monkeypatch.setattr(boveda.keyring, "set_password", falso.set_password)
    monkeypatch.setattr(boveda.keyring, "delete_password", falso.delete_password)
    return falso


@pytest.fixture(autouse=True)
def campus_intacto(monkeypatch: pytest.MonkeyPatch) -> None:
    """La sesión del Campus no se toca desde el correo: si alguien la llama, la prueba lo nota."""

    from campus_usc_core import credentials

    def inesperado(*_args: Any, **_kwargs: Any) -> None:
        raise AssertionError("el correo no puede tocar las credenciales del Campus")

    monkeypatch.setattr(credentials.keyring, "get_password", inesperado)
    monkeypatch.setattr(credentials.keyring, "set_password", inesperado)
    monkeypatch.setattr(credentials.keyring, "delete_password", inesperado)


@pytest.fixture
def ajustes() -> AjustesCorreo:
    return AjustesCorreo(client_id=CLIENT_ID_PROPIO, tenant="organizations", via="imap")


@pytest.fixture
def boveda(ajustes: AjustesCorreo) -> BovedaTokens:
    return BovedaTokens(servicio="mcp-usc-prueba", max_bytes=ajustes.max_cache_bytes)


@pytest.fixture
def vuelta_buena() -> RespuestaVuelta:
    return RespuestaVuelta(code="codigo-sintetico", state="estado-de-la-peticion")


@pytest.fixture
def escucha(vuelta_buena: RespuestaVuelta) -> EscuchaFalsa:
    return EscuchaFalsa(vuelta=vuelta_buena)


@pytest.fixture
def navegador_abierto() -> list[str]:
    return []


@pytest.fixture
def resultado_ok() -> dict[str, Any]:
    return resultado_bueno()
