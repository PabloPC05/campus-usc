"""Data protection: what leaves the server, what stays, and what is never quoted.

The threat here is not an attacker; it is an ordinary tool answer. A credential, an
internal field or a cookie that appears once in a transcript ends up in a chat log, a bug
report or another model's context. These tests read every answer as a string and look for
the things that must never be there, then check the limits that keep an answer bounded.
"""

from __future__ import annotations

import pytest
from arnes import llamar, todo_el_texto
from moodle_sintetico import Cuenta, MoodleSintetico

HERRAMIENTAS_DE_LECTURA = (
    ("list_courses", {}),
    ("auth_status", {}),
    ("get_my_grades", {"course_id": 101}),
    ("list_course_resources", {"course_id": 101}),
    ("list_course_contents", {"course_id": 101}),
)


def test_no_answer_quotes_a_credential_token_or_cookie(
    servidor, ada: Cuenta, bruno: Cuenta
) -> None:
    for herramienta, argumentos in HERRAMIENTAS_DE_LECTURA:
        respuesta = llamar(servidor, herramienta, argumentos, cuenta=ada)
        texto = respuesta.texto
        assert ada.token not in texto, herramienta
        assert bruno.token not in texto, herramienta
        assert "Bearer" not in texto, herramienta


def test_fields_that_look_secret_are_dropped_from_moodle_payloads(servidor, ada: Cuenta) -> None:
    """Moodle echoes whatever the plugin decided to return; the engine filters by name."""

    respuesta = llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)
    texto = todo_el_texto(respuesta.payload)

    assert "hunter2-sintetico" not in texto
    assert "tok-filtrado-sintetico" not in texto
    assert "sesskey-sintetico" not in texto
    # ...and the useful part survived the filtering.
    assert "Examen ficticio de la unidad 1" in texto


def test_a_student_sees_their_own_data_and_not_another_students(
    servidor, ada: Cuenta, bruno: Cuenta
) -> None:
    de_ada = todo_el_texto(
        llamar(servidor, "get_my_grades", {"course_id": 101}, cuenta=ada).payload
    )
    de_bruno = todo_el_texto(
        llamar(servidor, "get_my_grades", {"course_id": 201}, cuenta=bruno).payload
    )

    assert ada.fullname in de_ada
    assert bruno.fullname not in de_ada
    assert bruno.fullname in de_bruno
    assert ada.fullname not in de_bruno


@pytest.mark.parametrize(
    ("herramienta", "argumentos"),
    [
        ("get_my_grades", {"course_id": 0}),
        ("get_my_grades", {"course_id": -1}),
        ("list_course_resources", {"course_id": 0}),
        ("list_course_contents", {"course_id": -5}),
        ("read_course_resource", {"resource_token": ""}),
        ("read_course_resource", {"resource_token": "x", "max_bytes": 0}),
        ("read_course_resource", {"resource_token": "x", "max_chars": 0}),
        ("read_course_resource", {"resource_token": "x", "max_pdf_pages": 0}),
        ("list_course_resources", {"course_id": 101, "limit": 10_000}),
    ],
)
def test_parameters_outside_the_documented_range_are_refused(
    servidor, moodle: MoodleSintetico, ada: Cuenta, herramienta: str, argumentos: dict
) -> None:
    antes = len(moodle.peticiones)
    respuesta = llamar(servidor, herramienta, argumentos, cuenta=ada)
    despues = [peticion.funcion for peticion in moodle.peticiones[antes:]]

    assert respuesta.is_error is True, (herramienta, argumentos)
    # Identifying the caller before validating an id is not a leak, but no data-bearing
    # call may happen: only the cached identity of the credential is allowed.
    assert set(despues) <= {"core_webservice_get_site_info"}, despues


def test_a_resource_token_over_the_size_limit_is_refused_without_parsing(
    servidor, ada: Cuenta
) -> None:
    respuesta = llamar(
        servidor, "read_course_resource", {"resource_token": "a" * 9_000 + ".firma"}, cuenta=ada
    )

    assert respuesta.is_error is True
    assert "no procede" in respuesta.texto or "caducado" in respuesta.texto


def test_the_answer_of_a_listing_is_bounded(servidor, ada: Cuenta) -> None:
    respuesta = llamar(
        servidor, "list_course_resources", {"course_id": 101, "limit": 1}, cuenta=ada
    )

    assert not respuesta.is_error, respuesta.texto
    assert len(respuesta.payload["items"]) == 1
    assert respuesta.payload["total_count"] >= 3
    assert respuesta.payload["downloaded"] is False


def test_the_server_does_not_keep_the_students_credential_in_process_state(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    """After the request, the shared HTTP client and the settings hold no credential."""

    from campus_usc_core.campus import _POOLED_CLIENTS
    from campus_usc_core.request_credentials import current_moodle_session, current_moodle_token
    from campus_usc_core.settings import Settings

    llamar(servidor, "list_courses", {}, cuenta=ada)
    llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)

    assert current_moodle_token() is None
    assert current_moodle_session() is None
    assert Settings.from_env().moodle_token is None
    for cliente in list(_POOLED_CLIENTS.values()):
        assert ada.token not in repr(dict(cliente.headers))
        assert ada.token not in repr(cliente.cookies)
