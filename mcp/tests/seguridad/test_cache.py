"""Caches: per credential in memory, nothing personal on disk, references not shared.

The engine keeps three kinds of state alive between tool calls: the identity of a
credential, the pooled HTTP client and (for the public USC catalogue) a disk cache. In a
remote deployment all three are shared by every student the deployment serves, so each
one has to be keyed by something a student cannot inherit from another one.
"""

from __future__ import annotations

import os
from pathlib import Path

import pytest
from arnes import llamar, todo_el_texto
from campus_usc_core import resource_references
from moodle_sintetico import Cuenta, MoodleSintetico


def _ficheros_cache() -> list[Path]:
    raiz = Path(os.environ["USC_CACHE_DIR"])
    return [ruta for ruta in raiz.rglob("*") if ruta.is_file()] if raiz.exists() else []


def test_a_listing_is_asked_again_for_each_credential(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    primero = llamar(servidor, "list_courses", {}, cuenta=ada).payload
    llamadas_ada = len(
        moodle.funciones_de(ada, "core_course_get_enrolled_courses_by_timeline_classification")
    )

    segundo = llamar(servidor, "list_courses", {}, cuenta=bruno).payload
    llamadas_bruno = len(
        moodle.funciones_de(bruno, "core_course_get_enrolled_courses_by_timeline_classification")
    )

    assert llamadas_ada == 1
    assert llamadas_bruno == 1, "la respuesta de Ada no puede reutilizarse para Bruno"
    assert primero != segundo


def test_identity_is_cached_for_a_credential_and_never_for_the_server(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    for _ in range(3):
        llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)
    assert len(moodle.funciones_de(ada, "core_webservice_get_site_info")) == 1

    llamar(servidor, "get_my_grades", {"course_id": bruno.cursos[0]}, cuenta=bruno)
    assert len(moodle.funciones_de(bruno, "core_webservice_get_site_info")) == 1


def test_auth_status_never_answers_from_the_identity_cache(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    llamar(servidor, "auth_status", {}, cuenta=ada)
    llamar(servidor, "auth_status", {}, cuenta=ada)

    assert len(moodle.funciones_de(ada, "core_webservice_get_site_info")) == 2


def test_nothing_a_student_reads_is_written_to_the_cache_folder(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    llamar(servidor, "list_courses", {}, cuenta=ada)
    llamar(servidor, "get_my_grades", {"course_id": ada.cursos[0]}, cuenta=ada)
    resources = llamar(servidor, "list_course_resources", {"course_id": ada.cursos[0]}, cuenta=ada)
    assert not resources.is_error

    buscados = [ada.token, ada.fullname, "ANA-SINT", "Examen ficticio"]
    for ruta in _ficheros_cache():
        contenido = ruta.read_bytes()
        for buscado in buscados:
            assert buscado.encode() not in contenido, f"{ruta} contiene datos de un alumno"


def test_a_reference_issued_by_another_instance_is_refused(
    servidor, moodle: MoodleSintetico, ada: Cuenta, monkeypatch: pytest.MonkeyPatch
) -> None:
    """Without ``MCP_USC_STATE_SECRET`` each process signs with its own key: the test
    shows what a second serverless instance sees — a token it cannot verify."""

    listado = llamar(servidor, "list_course_resources", {"course_id": ada.cursos[0]}, cuenta=ada)
    token = listado.payload["items"][0]["resource_token"]

    monkeypatch.setattr(resource_references, "_PROCESS_KEY", b"\x00" * 32)
    respuesta = llamar(servidor, "read_course_resource", {"resource_token": token}, cuenta=ada)

    assert respuesta.is_error is True
    assert "caducado" in respuesta.texto or "no procede" in respuesta.texto
    assert not [peticion for peticion in moodle.peticiones if peticion.funcion == "pluginfile"]


def test_a_shared_state_secret_makes_references_verifiable_across_instances(
    servidor, moodle: MoodleSintetico, ada: Cuenta, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv(resource_references.STATE_SECRET_ENV, "s" * 40)
    listado = llamar(servidor, "list_course_resources", {"course_id": ada.cursos[0]}, cuenta=ada)
    token = listado.payload["items"][0]["resource_token"]

    monkeypatch.setattr(resource_references, "_PROCESS_KEY", b"\x00" * 32)
    leido = llamar(servidor, "read_course_resource", {"resource_token": token}, cuenta=ada)

    assert not leido.is_error, leido.texto
    assert "Unidad 1" in todo_el_texto(leido.payload)
