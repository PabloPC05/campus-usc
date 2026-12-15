"""La caché de tokens: llavero o nada. Nunca un archivo en claro, nunca a medias.

El caso que importa es el del portátil sin llavero (o con el llavero bloqueado): lo correcto es
decir que no y no dejar el token en el disco. Y el de la lista que no cabe en una entrada del
llavero de Windows: rechazarla entera en vez de guardar la mitad.
"""

from __future__ import annotations

import pytest
from campus_usc_core.correo.boveda import (
    ENTRADA_CUENTA,
    ENTRADA_TOKENS,
    BovedaError,
    BovedaTokens,
    CacheDemasiadoGrande,
    SinLlavero,
    leer_json,
)
from keyring.errors import InitError, KeyringError, KeyringLocked, NoKeyringError


@pytest.mark.parametrize("error", [NoKeyringError(), KeyringLocked(), InitError()])
def test_sin_llavero_no_se_guarda_nada(monkeypatch: pytest.MonkeyPatch, error: Exception) -> None:
    from campus_usc_core.correo import boveda

    monkeypatch.setattr(
        boveda.keyring,
        "set_password",
        lambda *_args, **_kwargs: (_ for _ in ()).throw(error),
    )
    almacen = BovedaTokens(servicio="prueba")

    with pytest.raises(SinLlavero, match="llavero"):
        almacen.guardar_tokens('{"AccessToken": {}}')


def test_sin_llavero_la_lectura_tambien_falla_cerrada(monkeypatch: pytest.MonkeyPatch) -> None:
    from campus_usc_core.correo import boveda

    monkeypatch.setattr(
        boveda.keyring,
        "get_password",
        lambda *_args, **_kwargs: (_ for _ in ()).throw(NoKeyringError()),
    )

    with pytest.raises(SinLlavero):
        BovedaTokens(servicio="prueba").leer_tokens()


def test_un_fallo_del_llavero_se_cuenta_sin_repetir_el_valor(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    from campus_usc_core.correo import boveda

    def falla(*_args, **_kwargs):
        raise KeyringError("detalle del backend que no debe salir")

    monkeypatch.setattr(boveda.keyring, "get_password", falla)

    with pytest.raises(BovedaError) as capturado:
        BovedaTokens(servicio="prueba").leer_tokens()

    assert "detalle del backend" not in str(capturado.value)


def test_un_fallo_que_no_es_de_keyring_se_cuenta_sin_traza(monkeypatch: pytest.MonkeyPatch) -> None:
    """El Credential Manager de Windows relanza su propio error, que no es ``KeyringError``."""

    from campus_usc_core.correo import boveda

    def revienta(*_args, **_kwargs):
        raise RuntimeError("pywintypes.error: (1312, 'CredWrite', 'no se pudo')")

    monkeypatch.setattr(boveda.keyring, "set_password", revienta)

    with pytest.raises(BovedaError) as capturado:
        boveda.BovedaTokens(servicio="prueba").guardar_tokens('{"RefreshToken": {}}')

    assert "pywintypes" not in str(capturado.value)
    assert "No se ha guardado nada" in str(capturado.value)


def test_el_tope_por_defecto_cabe_en_el_llavero_de_windows(monkeypatch: pytest.MonkeyPatch) -> None:
    """El Administrador de credenciales admite unos 2560 bytes; el defecto tiene que caber."""

    from campus_usc_core.correo import boveda

    monkeypatch.setattr(boveda, "llavero_activo", lambda: boveda.Llavero("prueba", "prueba"))
    almacen = boveda.BovedaTokens(servicio="prueba")

    assert almacen.max_bytes <= 2_560


def test_lo_guardado_se_lee_igual(boveda: BovedaTokens) -> None:
    boveda.guardar_tokens('{"AccessToken": {"a": 1}}')

    assert boveda.leer_tokens() == '{"AccessToken": {"a": 1}}'
    assert boveda.hay_tokens() is True


def test_una_lista_demasiado_grande_no_se_guarda_a_medias() -> None:
    almacen = BovedaTokens(servicio="prueba", max_bytes=1_024)

    with pytest.raises(CacheDemasiadoGrande, match="no cabe"):
        almacen.guardar_tokens("x" * 2_048)


def test_una_lista_guardada_demasiado_grande_se_rechaza(monkeypatch: pytest.MonkeyPatch) -> None:
    from campus_usc_core.correo import boveda

    monkeypatch.setattr(boveda.keyring, "get_password", lambda *_args, **_kwargs: "x" * 3_000)

    with pytest.raises(CacheDemasiadoGrande):
        BovedaTokens(servicio="prueba", max_bytes=1_024).leer_tokens()


def test_la_cuenta_elegida_vive_en_el_llavero(boveda: BovedaTokens) -> None:
    boveda.elegir_cuenta("alumno@usc.es")

    assert boveda.cuenta_elegida() == "alumno@usc.es"
    boveda.olvidar_cuenta()
    assert boveda.cuenta_elegida() is None


def test_una_cuenta_con_saltos_de_linea_no_entra(boveda: BovedaTokens) -> None:
    with pytest.raises(BovedaError):
        boveda.elegir_cuenta("alumno@usc.es\nOtra: valor")


def test_borrar_lo_que_no_esta_no_es_un_error(boveda: BovedaTokens) -> None:
    boveda.borrar_tokens()
    boveda.olvidar_cuenta()

    assert boveda.hay_tokens() is False


def test_la_lista_ilegible_falla_cerrada() -> None:
    with pytest.raises(BovedaError, match="no se puede leer"):
        leer_json("no es json")

    with pytest.raises(BovedaError):
        leer_json("[1, 2, 3]")


def test_los_nombres_de_entrada_son_los_esperados() -> None:
    assert ENTRADA_TOKENS == "correo-lista-de-tokens"
    assert ENTRADA_CUENTA == "correo-cuenta-elegida"
