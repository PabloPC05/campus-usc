"""Registro: lo que el servidor escribe de una petición no puede llevar un secreto.

Un endpoint remoto registra lo que pasa (avisos de configuración, errores de autenticación,
peticiones rechazadas) y ese registro acaba en un colector, en un `docker logs` o en una consola
que alguien pega en un informe. El token de Moodle de un alumno y el token del propio endpoint no
pueden estar ahí, ni en el mensaje ni en los argumentos.

La prueba se hace con el servidor real del arnés (dos alumnos sintéticos, sin red) y con el
detector probado antes: un control positivo planta el token en un registro y exige que el detector
lo encuentre. Sin eso, «no hay secretos en el registro» puede querer decir «no miré ningún
registro», que es exactamente el fallo C-01 que #32 encontró en la prueba de la caché.
"""

from __future__ import annotations

import logging

import pytest
from arnes import TOKEN_MCP, llamar, rpc
from moodle_sintetico import Cuenta, MoodleSintetico

from mcp_usc.http_app import HttpOptions, create_app

_LOGGERS = ("mcp_usc", "mcp_usc.http_app", "campus_usc_core")


def _fugas(registros: list[logging.LogRecord], buscados: list[str]) -> list[str]:
    """Los mensajes del registro que contienen alguno de esos textos."""

    encontrados = []
    for registro in registros:
        mensaje = registro.getMessage()
        if any(buscado in mensaje for buscado in buscados):
            encontrados.append(mensaje)
    return encontrados


def test_el_detector_ve_un_registro_con_un_token(caplog: pytest.LogCaptureFixture) -> None:
    """Control positivo: si el detector no ve esto, no vería una fuga de verdad."""

    with caplog.at_level(logging.DEBUG):
        logging.getLogger("mcp_usc").warning("token de prueba %s", TOKEN_MCP)

    assert _fugas(caplog.records, [TOKEN_MCP]) == ["token de prueba " + TOKEN_MCP]


def test_el_aviso_de_configuracion_no_repite_el_token(
    caplog: pytest.LogCaptureFixture, monkeypatch: pytest.MonkeyPatch
) -> None:
    """El único camino que avisa por configuración: dice qué falta, no qué token hay."""

    monkeypatch.setenv("MCP_USC_STATE_SECRET", "")
    with caplog.at_level(logging.DEBUG):
        create_app(HttpOptions(verifier=None, allow_writes=False, serverless=True))

    assert caplog.records, "el aviso esperado no se emitió: la prueba no miró nada"
    assert _fugas(caplog.records, [TOKEN_MCP]) == []


def test_un_ciclo_real_no_escribe_el_token_del_alumno(
    servidor,
    moodle: MoodleSintetico,
    ada: Cuenta,
    caplog: pytest.LogCaptureFixture,
) -> None:
    """Lectura buena, rechazo por token inválido y petición sin credencial: ningún secreto."""

    for nombre in _LOGGERS:
        logging.getLogger(nombre).setLevel(logging.DEBUG)

    with caplog.at_level(logging.DEBUG):
        llamar(servidor, "list_courses", {}, cuenta=ada)
        llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)
        rechazada = llamar(servidor, "list_courses", {}, cuenta=ada, autorizacion="Bearer malo")
        sin_credencial = llamar(servidor, "list_courses", {}, cuenta=None)

    assert rechazada.status in {401, 403}
    assert sin_credencial.is_error is True
    assert caplog.records, "el ciclo no dejó ningún registro: la prueba no miró nada"
    assert _fugas(caplog.records, [ada.token, TOKEN_MCP, ada.fullname]) == []


def test_el_token_del_alumno_no_viaja_en_una_peticion_que_falla(
    servidor, moodle: MoodleSintetico, ada: Cuenta, caplog: pytest.LogCaptureFixture
) -> None:
    """El error de una herramienta se cuenta sin el cuerpo de la petición."""

    with caplog.at_level(logging.DEBUG):
        fallo = rpc(
            servidor,
            "tools/call",
            {"name": "no_existe", "arguments": {}},
            cabeceras={"x-usc-moodle-token": ada.token},
        )

    assert fallo.status == 200
    assert "no_existe" in str(fallo.body) or fallo.body.get("error")
    assert _fugas(caplog.records, [ada.token]) == []
