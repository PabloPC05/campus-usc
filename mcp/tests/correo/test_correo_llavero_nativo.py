"""El llavero nativo de cada sistema, y el fallo cerrado cuando no lo hay.

El módulo tiene que valer igual en macOS, Windows y Linux. Lo que cambia entre ellos es una sola
cosa, el almacén de credenciales del sistema, y por eso lo único que se comprueba por nombre es
*cuál* está activo: Keychain, Administrador de credenciales, Secret Service o KWallet. Cualquier
otro backend —el que no guarda nada y el que guarda en un archivo en claro— no sirve para un token
de un buzón, y se rechaza antes de escribir nada.
"""

from __future__ import annotations

import pytest
from campus_usc_core.correo import boveda
from campus_usc_core.correo.boveda import (
    ALMACENES_NATIVOS,
    BovedaTokens,
    SinLlavero,
    estado_llavero,
    llavero_activo,
)

# La comprobación de verdad, guardada antes de que las fixtures la sustituyan.
_COMPROBACION_REAL = llavero_activo


@pytest.fixture(autouse=True)
def _sin_llavero_de_mentira(monkeypatch: pytest.MonkeyPatch) -> None:
    """Aquí se prueba el backend nativo: se devuelve la comprobación real del conftest."""

    monkeypatch.setattr(boveda, "llavero_activo", _COMPROBACION_REAL)


def _backend(monkeypatch: pytest.MonkeyPatch, modulo: str, nombre: str = "Falso") -> object:
    clase = type(nombre, (), {})
    clase.__module__ = modulo
    instancia = clase()
    monkeypatch.setattr(boveda.keyring, "get_keyring", lambda: instancia)
    return instancia


@pytest.mark.parametrize("modulo", list(ALMACENES_NATIVOS))
def test_el_almacen_nativo_de_cada_sistema_vale(
    monkeypatch: pytest.MonkeyPatch, modulo: str
) -> None:
    _backend(monkeypatch, modulo)

    activo = llavero_activo()

    assert activo.modulo == modulo
    assert activo.nombre == ALMACENES_NATIVOS[modulo]


def test_el_llavero_del_sistema_se_nombra_en_el_estado(monkeypatch: pytest.MonkeyPatch) -> None:
    _backend(monkeypatch, "keyring.backends.SecretService")

    estado = estado_llavero()

    assert estado["disponible"] is True
    assert "Secret Service" in estado["almacen"]


@pytest.mark.parametrize(
    "modulo",
    ["keyrings.alt.file", "keyring.backends.fail", "keyring.backends.null"],
)
def test_un_backend_sin_proteccion_se_rechaza(monkeypatch: pytest.MonkeyPatch, modulo: str) -> None:
    """Ni el que no guarda nada, ni el que guarda en claro: los dos fallan cerrados."""

    _backend(monkeypatch, modulo)

    with pytest.raises(SinLlavero, match="no es el del sistema"):
        llavero_activo()

    with pytest.raises(SinLlavero):
        BovedaTokens(servicio="prueba").guardar_tokens('{"AccessToken": {}}')


def test_un_backend_desconocido_no_se_da_por_bueno(monkeypatch: pytest.MonkeyPatch) -> None:
    _backend(monkeypatch, "mi.paquete.de.terceros")

    with pytest.raises(SinLlavero, match="No reconozco"):
        llavero_activo()

    assert estado_llavero()["disponible"] is False


def test_sin_backend_utilizable_el_estado_lo_cuenta(monkeypatch: pytest.MonkeyPatch) -> None:
    from keyring.errors import NoKeyringError

    def sin_llavero() -> None:
        raise NoKeyringError()

    monkeypatch.setattr(boveda.keyring, "get_keyring", sin_llavero)

    estado = estado_llavero()

    assert estado["disponible"] is False
    assert "macOS" in estado["motivo"] and "Windows" in estado["motivo"]


def test_una_cadena_de_llaveros_hereda_la_exigencia(monkeypatch: pytest.MonkeyPatch) -> None:
    """El backend de cadena es legítimo, pero no puede colar un eslabón sin protección."""

    clase = type("Cadena", (), {"__module__": "keyring.backends.chainer"})
    bueno = type("Bueno", (), {"__module__": "keyring.backends.SecretService"})()
    malo = type("Malo", (), {"__module__": "keyrings.alt.file"})()
    cadena = clase()
    cadena.backends = [bueno]
    monkeypatch.setattr(boveda.keyring, "get_keyring", lambda: cadena)

    assert "Secret Service" in llavero_activo().nombre

    cadena.backends = [bueno, malo]
    with pytest.raises(SinLlavero):
        llavero_activo()

    cadena.backends = []
    with pytest.raises(SinLlavero):
        llavero_activo()


def test_un_backend_que_revienta_no_propaga_la_traza(monkeypatch: pytest.MonkeyPatch) -> None:
    def revienta() -> None:
        raise RuntimeError("detalle interno del backend")

    monkeypatch.setattr(boveda.keyring, "get_keyring", revienta)

    with pytest.raises(SinLlavero) as capturado:
        llavero_activo()

    assert "detalle interno" not in str(capturado.value)
