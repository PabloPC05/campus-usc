"""La vuelta del navegador: un puerto local, una petición, y ni una línea de registro.

Se prueba con un servidor de verdad en 127.0.0.1 y una petición sintética: no hay Microsoft, ni
navegador, ni red externa. Lo que se comprueba es lo que puede filtrar un código de autorización:
que la línea de la petición no acabe en el registro, que la escucha no salga del bucle local y que
la ruta que no toca no se acepte.
"""

from __future__ import annotations

import logging
import urllib.error
import urllib.request

import pytest
from campus_usc_core.correo.loopback import EscuchaDeVuelta, VueltaInvalida


def _enviar(url: str, cuerpo: bytes, tipo: str = "application/x-www-form-urlencoded") -> int:
    peticion = urllib.request.Request(url, data=cuerpo, method="POST")
    peticion.add_header("Content-Type", tipo)
    try:
        with urllib.request.urlopen(peticion, timeout=5) as respuesta:  # noqa: S310 - es local
            return int(respuesta.status)
    except urllib.error.HTTPError as exc:
        return int(exc.code)


def _pedir(url: str) -> int:
    try:
        with urllib.request.urlopen(url, timeout=5) as respuesta:  # noqa: S310 - es local
            return int(respuesta.status)
    except urllib.error.HTTPError as exc:
        return int(exc.code)


def test_la_vuelta_llega_con_codigo_y_estado() -> None:
    with EscuchaDeVuelta() as escucha:
        url = f"{escucha.redirect_uri}/?code=codigo-sintetico&state=estado-sintetico"
        assert _pedir(url) == 200

        vuelta = escucha.esperar(5)

    assert vuelta.code == "codigo-sintetico"
    assert vuelta.state == "estado-sintetico"
    assert vuelta.error is None


def test_la_vuelta_llega_en_el_cuerpo_del_post() -> None:
    """``response_mode=form_post``: el código no queda en la barra del navegador."""

    with EscuchaDeVuelta() as escucha:
        codigo = _enviar(
            f"{escucha.redirect_uri}/", b"code=codigo-sintetico&state=estado-sintetico"
        )
        assert codigo == 200

        vuelta = escucha.esperar(5)

    assert vuelta.code == "codigo-sintetico"
    assert vuelta.state == "estado-sintetico"


def test_un_cuerpo_que_no_es_un_formulario_no_se_acepta() -> None:
    with EscuchaDeVuelta() as escucha:
        assert _enviar(f"{escucha.redirect_uri}/", b'{"code": "x"}', "application/json") == 415
        with pytest.raises(VueltaInvalida):
            escucha.esperar(0.2)


def test_un_cuerpo_demasiado_grande_no_se_lee() -> None:
    with EscuchaDeVuelta() as escucha:
        grande = b"code=" + b"x" * 8_000
        assert _enviar(f"{escucha.redirect_uri}/", grande) == 413
        with pytest.raises(VueltaInvalida):
            escucha.esperar(0.2)


def test_la_escucha_es_local_y_en_claro() -> None:
    with EscuchaDeVuelta() as escucha:
        assert escucha.redirect_uri.startswith("http://localhost:")
        puerto = int(escucha.redirect_uri.rsplit(":", 1)[1])
        assert puerto > 0


def test_la_escucha_mira_la_direccion_de_verdad() -> None:
    """No basta con que la URI diga «localhost»: se comprueba dónde está escuchando el servidor."""

    with EscuchaDeVuelta() as escucha:
        direcciones = escucha.direcciones
        puerto = escucha.puerto
        uri = escucha.redirect_uri

    assert "127.0.0.1" in direcciones, direcciones
    assert all(direccion in {"127.0.0.1", "::1"} for direccion in direcciones), direcciones
    assert uri == f"http://localhost:{puerto}"
    assert 0 < puerto < 65_536


def test_un_host_que_no_es_local_se_rechaza() -> None:
    with pytest.raises(VueltaInvalida):
        EscuchaDeVuelta("mal.example.com")


def test_sin_vuelta_a_tiempo_se_dice_y_no_se_inventa_nada() -> None:
    with EscuchaDeVuelta() as escucha, pytest.raises(VueltaInvalida, match="no volvió"):
        escucha.esperar(0.2)


def test_una_ruta_que_no_es_la_vuelta_no_se_acepta() -> None:
    with EscuchaDeVuelta() as escucha:
        assert _pedir(f"{escucha.redirect_uri}/otra-cosa?code=x") == 404
        with pytest.raises(VueltaInvalida):
            escucha.esperar(0.2)


def test_el_error_de_la_vuelta_se_conserva_para_contarlo() -> None:
    with EscuchaDeVuelta() as escucha:
        url = (
            f"{escucha.redirect_uri}/?error=access_denied&error_description=El+usuario+cancel%C3%B3"
        )
        assert _pedir(url) == 200

        vuelta = escucha.esperar(5)

    assert vuelta.error == "access_denied"
    assert "cancel" in (vuelta.error_description or "")


def test_el_codigo_no_aparece_ni_en_el_registro_ni_en_la_consola(
    caplog: pytest.LogCaptureFixture, capsys: pytest.CaptureFixture[str]
) -> None:
    """La línea de la petición lleva el código: el manejador no puede escribirla."""

    with caplog.at_level(logging.DEBUG), EscuchaDeVuelta() as escucha:
        assert _pedir(f"{escucha.redirect_uri}/?code=secreto-de-prueba&state=s") == 200
        escucha.esperar(5)

    salida = capsys.readouterr()
    assert "secreto-de-prueba" not in caplog.text
    assert "secreto-de-prueba" not in salida.out + salida.err
