"""Instantáneas de cambios: qué se compara, qué no, y de quién es cada archivo.

Datos sintéticos: asignaturas, entregas, notas y avisos inventados. El almacén se escribe en la
carpeta temporal que prepara ``conftest``, nunca en la caché de quien ejecute las pruebas.
"""

from __future__ import annotations

import json
import os
import time

import pytest
from campus_usc_core import campus_changes, change_history

NOW = 1_800_000_000.0


def _event(event_id: int, name: str, *, course: str = "Redes", actionable: bool = True) -> dict:
    return {
        "event_id": event_id,
        "name": name,
        "course_name": course,
        "sort_at": "2026-12-01T01:59:00+01:00",
        "actionable": actionable,
    }


def _contents(module_id: int, name: str, *, files: int = 0, visible: bool = True) -> dict:
    return {
        "module_id": module_id,
        "name": name,
        "visible": visible,
        "files": [
            {"file_name": f"f{index}.pdf", "file_size": 10 + index, "modified_at": "2026-09-01"}
            for index in range(files)
        ],
    }


def _answer(data: object, *, ok: bool = True, truncated: bool = False) -> campus_changes.Answer:
    return campus_changes.Answer(data=data, ok=ok, truncated=truncated)


def _snapshot(**sources: object) -> dict:
    return campus_changes.build(sources, now=NOW)


def test_a_snapshot_keeps_only_ids_titles_dates_and_grades() -> None:
    snapshot = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))

    record = snapshot["registros"]["pendientes"]["9"]
    assert record[1] == "Práctica 4"
    assert "descripción" not in json.dumps(snapshot)


def test_nothing_is_compared_against_a_missing_baseline() -> None:
    current = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))

    assert campus_changes.difference(None, current) == []


def test_a_failed_or_short_source_is_never_a_deletion() -> None:
    before = _snapshot(pendientes=_answer([_event(9, "Práctica 4"), _event(10, "Práctica 5")]))
    after = _snapshot(pendientes=_answer([], ok=False))

    assert campus_changes.difference(before, after) == []


def test_additions_changes_and_removals_are_told_apart() -> None:
    before = _snapshot(
        pendientes=_answer([_event(9, "Práctica 4"), _event(10, "Práctica 5")]),
        contenidos=_answer({"items": [_contents(31, "Transparencias", files=2)]}),
    )
    after = _snapshot(
        pendientes=_answer([_event(9, "Práctica 4 (revisada)")]),
        contenidos=_answer({"items": [_contents(31, "Transparencias", files=3)]}),
    )

    found = campus_changes.difference(before, after)
    kinds = {(change["tipo"], change["seccion"], change["id"]) for change in found}

    assert ("cambio", "entregas", "9") in kinds
    assert ("baixa", "entregas", "10") in kinds
    assert ("cambio", "contenidos", "31") in kinds
    assert campus_changes.summary(found) == {"altas": 0, "cambios": 2, "baixas": 1}


def test_a_new_announcement_is_an_addition_with_its_own_data() -> None:
    before = _snapshot(foro=_answer(campus_changes.announcements_page([])))
    after = _snapshot(
        foro=_answer(
            campus_changes.announcements_page(
                [{"discussion_id": 5, "title": "Cambio de aula", "modified_at": "2026-11-30"}]
            )
        )
    )

    found = campus_changes.difference(before, after)

    assert [change["tipo"] for change in found] == ["alta"]
    assert found[0]["titulo"] == "Cambio de aula"
    assert found[0]["datos"]["respostas"] == 0


def test_renaming_a_course_is_not_a_change_of_every_announcement() -> None:
    before = _snapshot(foro=_answer({"discussions": [_discussion(5, "Aviso", "Redes")]}))
    after = _snapshot(foro=_answer({"discussions": [_discussion(5, "Aviso", "Redes II")]}))

    assert campus_changes.difference(before, after) == []


def _discussion(number: int, subject: str, course: str) -> dict:
    return {
        "discussion_id": number,
        "subject": subject,
        "last_post_at": "2026-11-30T10:00:00+01:00",
        "replies": 0,
        "_course": course,
    }


def test_grades_page_maps_the_rest_overview_and_keeps_the_names() -> None:
    page = campus_changes.grades_page(
        {"grades": [{"courseid": 201, "grade": "7,50"}, {"courseid": 202, "rawgrade": 5}]},
        {201: "Redes", 202: "IA"},
    )

    assert page == {
        "courses": [
            {"course_id": 201, "course_name": "Redes", "grade": "7,50"},
            {"course_id": 202, "course_name": "IA", "grade": 5},
        ]
    }


def test_grades_page_ignores_rows_without_a_course() -> None:
    assert campus_changes.grades_page({"grades": [{"grade": "7"}]}) == {"courses": []}


def test_the_history_replaces_an_unchanged_snapshot_and_keeps_the_last_ones() -> None:
    first = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))
    same = dict(first, tomado_en=first["tomado_en"] + 3600)
    other = _snapshot(pendientes=_answer([_event(10, "Práctica 5")]))

    kept = campus_changes.remembered([first], same, keep=5)
    assert len(kept) == 1  # una pasada que no cambió nada no amontona una copia
    assert kept[0]["tomado_en"] == same["tomado_en"]

    kept = campus_changes.remembered(kept, other, keep=5)
    assert [item["registros"] for item in kept] == [first["registros"], other["registros"]]
    assert len(campus_changes.remembered(kept, other, keep=1)) == 1
    assert campus_changes.remembered(kept, other, keep=0) == []


def test_since_understands_dates_spans_and_words() -> None:
    older = {"tomado_en": NOW - 40 * 86400, "registros": {}, "fuentes": []}
    newer = {"tomado_en": NOW - 86400, "registros": {}, "fuentes": []}

    assert campus_changes.parse_since(None, [older, newer])[0] is newer
    assert campus_changes.parse_since("todas", [older, newer])[0] is older
    with pytest.raises(ValueError, match="No entendo"):
        campus_changes.parse_since("queda", [older, newer])
    with pytest.raises(ValueError):
        campus_changes.check_since("queda")


def test_the_store_keeps_one_file_per_account_and_never_mixes_them() -> None:
    snapshot = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))

    assert change_history.save("u123", snapshot) == 1
    assert change_history.load("u123")[0]["registros"] == snapshot["registros"]
    assert change_history.load("u456") == []
    assert change_history.path_for("u123").name == "u123.json"


def test_the_store_refuses_a_scope_that_is_not_an_account() -> None:
    snapshot = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))

    assert change_history.scope_for(0) == ""
    assert change_history.scope_for(-3) == ""
    assert change_history.save("", snapshot) == 0
    assert change_history.save("../../etc/passwd", snapshot) == 0
    assert change_history.load("") == []
    with pytest.raises(ValueError):
        change_history.path_for("../otra")


def test_a_renamed_or_foreign_file_is_read_as_no_history() -> None:
    snapshot = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))
    change_history.save("u123", snapshot)
    path = change_history.path_for("u123")
    payload = json.loads(path.read_text())
    payload["cuenta"] = "u999"  # el archivo dice otra cuenta
    path.write_text(json.dumps(payload))

    assert change_history.load("u123") == []


def test_the_store_keeps_the_last_five_and_replaces_an_identical_run() -> None:
    for day in range(7):
        change_history.save("u123", _snapshot(pendientes=_answer([_event(day, f"T{day}")])))
    assert len(change_history.load("u123")) == campus_changes.RETENCION

    same = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))
    change_history.save("u123", same)
    change_history.save("u123", same)

    kept = change_history.load("u123")
    assert sum(1 for item in kept if item["registros"] == same["registros"]) == 1


def test_the_file_is_readable_only_by_its_owner() -> None:
    """0700 la carpeta y 0600 el archivo donde eso significa algo; en Windows, lo comprobable.

    CI lo dijo en windows-latest: ``os.chmod`` allí solo mueve el bit de solo lectura y ``stat``
    devuelve 0o666, así que exigir 0o600 es exigir una propiedad que la plataforma no tiene (el
    resto lo decide la ACL de NTFS). En POSIX se exige exacto; en Windows se exige lo que el
    código sí puede garantizar: que el archivo quede escribible por su dueño —el motor tiene que
    poder reescribir el historial— y que la carpeta sea la de su espacio de nombres.
    """

    change_history.save("u123", _snapshot(pendientes=_answer([_event(9, "Práctica 4")])))
    path = change_history.path_for("u123")
    mode = path.stat().st_mode & 0o777

    if os.name == "nt":
        assert mode & 0o200, "un archivo de solo lectura no se podría reescribir"
        assert path.parent.name == change_history.NAMESPACE
    else:
        assert mode == 0o600
        assert path.parent.stat().st_mode & 0o777 == 0o700


def test_garbage_on_disk_is_no_history_instead_of_an_error() -> None:
    path = change_history.path_for("u123")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("{ esto no es json")

    assert change_history.load("u123") == []


def test_a_snapshot_taken_now_sorts_after_the_one_from_yesterday() -> None:
    yesterday = _snapshot(pendientes=_answer([_event(9, "Práctica 4")]))
    today = {**yesterday, "tomado_en": time.time()}

    assert campus_changes.moment_text(today) != ""
    assert campus_changes.usable(today)
    assert not campus_changes.usable({"registros": {}})
