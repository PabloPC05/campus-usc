"""Session lifecycle: revocation, replay and a cookie that is not a credential.

The remote server never stores a Moodle session; the cookie travels in a header per
request. What has to hold is that a credential which stops working stops working
immediately (no cached success), and that an invented cookie buys nothing.
"""

from __future__ import annotations

from arnes import llamar, todo_el_texto
from moodle_sintetico import Cuenta, MoodleSintetico


def test_a_revoked_token_stops_working_at_once(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    antes = llamar(servidor, "list_courses", {}, cuenta=ada)
    assert not antes.is_error, antes.texto

    moodle.revocar(ada)
    despues = llamar(servidor, "list_courses", {}, cuenta=ada)

    assert despues.is_error is True
    assert "ANA-SINT" not in todo_el_texto(despues.payload)
    assert "credencial" in despues.texto.casefold()


def test_revocation_also_forgets_the_cached_identity(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)
    assert len(moodle.funciones_de(ada, "core_webservice_get_site_info")) == 1

    moodle.revocar(ada)
    llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)
    llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)

    # Once the credential is dead, the identity is asked again instead of being assumed.
    assert len(moodle.funciones_de(ada, "core_webservice_get_site_info")) >= 2


def test_one_students_revocation_does_not_affect_another(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    moodle.revocar(ada)

    ajeno = llamar(servidor, "list_courses", {}, cuenta=ada)
    propio = llamar(servidor, "list_courses", {}, cuenta=bruno)

    assert ajeno.is_error is True
    assert not propio.is_error, propio.texto
    assert "ENF-SINT" in todo_el_texto(propio.payload)


def test_an_invented_session_cookie_buys_nothing(servidor, moodle: MoodleSintetico) -> None:
    respuesta = llamar(servidor, "list_courses", {}, cuenta=None, sesion="moodle-session-inventada")

    assert respuesta.is_error is True
    assert "ANA-SINT" not in todo_el_texto(respuesta.payload)
    # No REST call was attempted with a token: the session path has no token to send.
    assert not [
        peticion for peticion in moodle.peticiones if peticion.funcion.startswith("gradereport")
    ]


def test_a_request_for_a_page_of_another_student_is_refused_by_moodle(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    """The server does not re-check enrolment: Moodle does, and the error is honest."""

    respuesta = llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=bruno)

    assert respuesta.is_error is True
    assert "ANA-SINT" not in todo_el_texto(respuesta.payload)
    assert len(moodle.funciones_de(bruno, "gradereport_user_get_grade_items")) == 1


def test_the_moodle_cookie_header_is_stripped_before_the_tool_runs() -> None:
    """The credential header must not survive into the MCP layer, where logs and
    extensions could see it. The boundary is the only place that reads it."""

    from mcp_usc.http_app import ProtectedMCPApp, _without_sensitive_request_headers

    scope = {
        "type": "http",
        "path": "/mcp",
        "headers": [
            (b"authorization", b"Bearer x"),
            (b"x-usc-moodle-token", b"tok-sintetico"),
            (b"x-usc-moodle-session", b"cookie-sintetica"),
        ],
    }

    limpio = _without_sensitive_request_headers(scope)

    cabeceras = dict(limpio["headers"])
    assert b"x-usc-moodle-token" not in cabeceras
    assert b"x-usc-moodle-session" not in cabeceras
    assert cabeceras[b"authorization"] == b"Bearer x"
    # The original scope is untouched: the boundary does not mutate what it receives.
    assert len(scope["headers"]) == 3
    assert ProtectedMCPApp is not None
