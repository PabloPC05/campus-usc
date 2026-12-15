"""Attachments: a token is a signed reference, not a way to reach anywhere.

``read_course_resource`` takes an opaque ``resource_token`` so the model never sends an
arbitrary URL. The tests below check the four properties that make that worth something:
the signature cannot be edited, the reference expires, the byte limit is enforced, and
even a *correctly signed* reference cannot move the request to another host.
"""

from __future__ import annotations

import pytest
from arnes import llamar, todo_el_texto
from campus_usc_core import resource_references
from moodle_sintetico import Cuenta, MoodleSintetico


def _token(servidor, cuenta: Cuenta, nombre: str = "apuntes.md") -> str:
    listado = llamar(
        servidor, "list_course_resources", {"course_id": cuenta.cursos[0]}, cuenta=cuenta
    )
    assert not listado.is_error, listado.texto
    for item in listado.payload["items"]:
        if item["file_name"] == nombre:
            return str(item["resource_token"])
    raise AssertionError(f"{nombre} no aparece en el listado sintético")


def test_a_tampered_signature_is_refused(servidor, ada: Cuenta) -> None:
    token = _token(servidor, ada)
    cuerpo, firma = token.split(".")
    manipulado = f"{cuerpo}.{firma[:-2]}{'aa' if firma[-2:] != 'aa' else 'bb'}"

    respuesta = llamar(servidor, "read_course_resource", {"resource_token": manipulado}, cuenta=ada)

    assert respuesta.is_error is True
    assert "no procede" in respuesta.texto or "caducado" in respuesta.texto


def test_a_tampered_payload_is_refused(servidor, ada: Cuenta) -> None:
    token = _token(servidor, ada)
    cuerpo, firma = token.split(".")
    falso = resource_references._encode(b'{"v":1,"exp":9999999999,"url":"https://cv.usc.es/x"}')

    respuesta = llamar(
        servidor, "read_course_resource", {"resource_token": f"{falso}.{firma}"}, cuenta=ada
    )

    assert respuesta.is_error is True


def test_a_reference_expires(servidor, ada: Cuenta, monkeypatch: pytest.MonkeyPatch) -> None:
    token = _token(servidor, ada)

    real = resource_references.time.time
    monkeypatch.setattr(
        resource_references.time,
        "time",
        lambda: real() + resource_references.RESOURCE_REFERENCE_TTL_SECONDS + 1,
    )
    respuesta = llamar(servidor, "read_course_resource", {"resource_token": token}, cuenta=ada)

    assert respuesta.is_error is True
    assert "caducado" in respuesta.texto or "no procede" in respuesta.texto


def test_the_byte_limit_is_enforced_before_the_file_is_read(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    token = _token(servidor, ada, "apuntes-grande.txt")

    respuesta = llamar(
        servidor, "read_course_resource", {"resource_token": token, "max_bytes": 1_000}, cuenta=ada
    )

    assert respuesta.is_error is True
    assert "límite" in respuesta.texto.casefold()
    assert len(moodle.archivos_pedidos) == 1


def test_the_character_limit_is_enforced(servidor, ada: Cuenta) -> None:
    token = _token(servidor, ada)

    respuesta = llamar(
        servidor, "read_course_resource", {"resource_token": token, "max_chars": 10}, cuenta=ada
    )

    assert not respuesta.is_error, respuesta.texto
    assert len(todo_el_texto(respuesta.payload)) < 500


def test_a_signed_reference_cannot_move_the_download_to_another_host(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    """A confused deputy would be a signed token naming an address of the attacker's
    choosing. The download policy refuses any host but the configured Campus, even when
    the signature is genuine."""

    ajeno = resource_references.issue_resource_reference(
        {
            "url": "https://attacker.example/pluginfile.php/101/mod_resource/content/1/apuntes.md",
            "filename": "apuntes.md",
            "media_type": "text/markdown",
            "declared_size": 10,
        }
    )
    respuesta = llamar(servidor, "read_course_resource", {"resource_token": ajeno}, cuenta=ada)

    assert respuesta.is_error is True
    assert "pertenece" in respuesta.texto or "Campus" in respuesta.texto
    assert moodle.archivos_pedidos == []


def test_a_path_that_climbs_out_of_the_campus_file_area_is_refused(
    servidor, moodle: MoodleSintetico, ada: Cuenta
) -> None:
    for url in (
        "https://cv.usc.es/pluginfile.php/101/../../etc/passwd",
        "https://cv.usc.es/pluginfile.php/101/%2e%2e/%2e%2e/etc/passwd",
        "https://cv.usc.es/user/preferences.php",
    ):
        token = resource_references.issue_resource_reference(
            {"url": url, "filename": "x", "media_type": "text/plain", "declared_size": 1}
        )
        respuesta = llamar(servidor, "read_course_resource", {"resource_token": token}, cuenta=ada)
        assert respuesta.is_error is True, url
    assert moodle.archivos_pedidos == []


def test_a_reference_to_another_students_course_is_fetched_with_the_callers_credential(
    servidor, moodle: MoodleSintetico, ada: Cuenta, bruno: Cuenta
) -> None:
    """A resource token is a capability for a *file*, not for an account: whoever holds
    it and a credential for that course can read it. Isolation is Moodle's, and this
    test records that, because it is the reason a token must never be logged or shared."""

    listado = llamar(servidor, "list_course_resources", {"course_id": ada.cursos[0]}, cuenta=ada)
    ajeno = next(item for item in listado.payload["items"] if item["file_name"] == "ajeno.md")

    de_bruno = llamar(
        servidor, "read_course_resource", {"resource_token": ajeno["resource_token"]}, cuenta=bruno
    )

    assert not de_bruno.is_error, de_bruno.texto
    pedidos = [quien for _, quien in moodle.archivos_pedidos]
    assert pedidos == [bruno.short], "el archivo se descargó con la credencial de quien llamó"
    assert ada.token not in str(moodle.archivos_pedidos)
