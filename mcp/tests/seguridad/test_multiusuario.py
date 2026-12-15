"""Two invented students, one server, one process: nothing crosses between them.

The remote deployment authenticates *the deployment* with one bearer token and each
request's Moodle credential with ``x-usc-moodle-token``. That means the isolation of two
students is entirely the engine's job: the process-wide identity cache, the connection
pool, and every mutable cache must be keyed by credential, never by "the current user of
the server". These tests drive the real ASGI app with two credentials and check both the
answers and the requests the fake Campus saw.
"""

from __future__ import annotations

import json
from concurrent.futures import ThreadPoolExecutor

from arnes import llamar, todo_el_texto
from moodle_sintetico import Cuenta, MoodleSintetico


def test_one_student_never_sees_the_other_students_courses(servidor, ada, bruno):
    de_ada = llamar(servidor, "list_courses", {}, cuenta=ada).payload
    de_bruno = llamar(servidor, "list_courses", {}, cuenta=bruno).payload

    assert [curso["id"] for curso in de_ada] == [101, 102]
    assert [curso["id"] for curso in de_bruno] == [201]

    texto_ada = todo_el_texto(de_ada)
    texto_bruno = todo_el_texto(de_bruno)
    assert "Anatomía Sintética" in texto_ada
    assert "Enfermería Sintética" not in texto_ada
    assert "Enfermería Sintética" in texto_bruno
    assert "Anatomía Sintética" not in texto_bruno
    assert bruno.fullname not in texto_ada
    assert ada.fullname not in texto_bruno


def test_grades_are_the_credential_owners_grades(servidor, ada, bruno):
    for _ in range(3):  # alternate: a per-process cache keyed by "the user" would slip here
        de_ada = llamar(servidor, "get_my_grades", {}, cuenta=ada).payload
        de_bruno = llamar(servidor, "get_my_grades", {}, cuenta=bruno).payload
        assert de_ada["result"]["grades"][0]["courseidnumber"] == "ANA-SINT"
        assert de_bruno["result"]["grades"][0]["courseidnumber"] == "ENF-SINT"

    nombres = {texto for texto in todo_el_texto(de_ada).splitlines()}
    assert bruno.fullname not in nombres


def test_a_course_of_another_student_is_refused_and_the_refusal_is_auditable(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    assert (
        llamar(servidor, "list_course_resources", {"course_id": 101}, cuenta=ada).is_error is False
    )

    ajeno = llamar(servidor, "list_course_resources", {"course_id": 101}, cuenta=bruno)
    assert ajeno.is_error is True
    assert "permi" in ajeno.texto.casefold()

    # The refusal is a real call with bruno's credential: no cached copy of Ada's answer
    # was handed over, and Ada's own listing was fetched with Ada's token only.
    intentos = moodle.funciones_de(bruno, "core_course_get_contents")
    exitos = moodle.funciones_de(ada, "core_course_get_contents")
    assert len(intentos) == 1
    assert len(exitos) == 1


def test_interleaved_requests_keep_their_own_credential(servidor, ada, bruno):
    """Concurrent callers must not borrow each other's request-scoped credential."""

    def pedir(quien: Cuenta) -> tuple[str, str]:
        curso = quien.cursos[0]
        respuesta = llamar(servidor, "get_my_grades", {"course_id": curso}, cuenta=quien)
        return quien.short, todo_el_texto(respuesta.payload)

    with ThreadPoolExecutor(max_workers=8) as pool:
        resultado = list(pool.map(pedir, [ada, bruno] * 6))

    esperado = {ada.short: ada.fullname, bruno.short: bruno.fullname}
    contrario = {ada.short: bruno.fullname, bruno.short: ada.fullname}
    for quien, texto in resultado:
        assert esperado[quien] in texto, (quien, texto[:200])
        assert contrario[quien] not in texto, (quien, texto[:200])


def test_identity_is_cached_per_credential_and_not_per_process(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    llamar(servidor, "auth_status", {}, cuenta=ada)
    llamar(servidor, "auth_status", {}, cuenta=bruno)
    llamar(servidor, "auth_status", {}, cuenta=ada)

    assert len(moodle.funciones_de(ada, "core_webservice_get_site_info")) >= 1
    assert len(moodle.funciones_de(bruno, "core_webservice_get_site_info")) >= 1
    # auth_status must prove the credential works: never answered from a cache.
    sin_credencial = llamar(servidor, "auth_status", {}, cuenta=None)
    assert sin_credencial.is_error is True


def test_a_request_without_a_usc_credential_fails_closed(servidor):
    for herramienta in ("list_courses", "get_my_grades"):
        respuesta = llamar(servidor, herramienta, {}, cuenta=None)
        assert respuesta.is_error is True
        assert json.dumps(respuesta.body, ensure_ascii=False).strip() != ""


def test_a_student_credential_cannot_be_replayed_by_a_second_call_with_another_token(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    """A forged ``x-usc-moodle-token`` is not a privilege escalation: Moodle decides."""

    falsa = Cuenta(
        token="tok-inventado-que-no-existe-000",
        userid=ada.userid,
        username=ada.username,
        fullname=ada.fullname,
        cursos=ada.cursos,
    )
    respuesta = llamar(servidor, "get_my_grades", {}, cuenta=falsa)
    assert respuesta.is_error is True
    assert ada.token not in respuesta.texto
    assert bruno.token not in respuesta.texto

    peticiones = [p for p in moodle.peticiones if p.cuenta is None]
    assert peticiones, "la petición llegó al Campus falso sin cuenta válida"
