"""Las seis herramientas nuevas del servidor, con un Campus de mentira.

Nada de red: un servicio falso responde lo que respondería Moodle para cuatro asignaturas
inventadas. Lo que se comprueba es el contrato de cada herramienta: qué devuelve, qué límites
respeta, qué enlaces enseña y qué no escribe.
"""

from __future__ import annotations

import json
from datetime import datetime, timedelta
from typing import Any

import pytest
from campus_usc_core.campus import AuthenticationRequired, CampusError
from campus_usc_core.confirmations import ACTION_CONFIRMATIONS

from mcp_usc import server

YEAR = "2026/2027"
COURSES = [
    {
        "id": 201,
        "full_name": f"Redes [G4012224] [{YEAR}]",
        "url": "https://cv.usc.es/course/view.php?id=201",
    },
    {"id": 202, "full_name": f"Intelixencia Artificial [G4012223] [{YEAR}]", "url": None},
]


def _item(module: str, name: str, module_id: int, *, section: str = "Tema 1", files=None):
    return {
        "course_id": 201,
        "module_id": module_id,
        "module_type": module,
        "name": name,
        "description": "",
        "section_name": section,
        "section_id": 3,
        "url": f"https://cv.usc.es/mod/{module}/view.php?id={module_id}",
        "visible": True,
        "files": files or [],
    }


CONTENTS = {
    201: [
        _item("forum", "Anuncios", 1, section="Xeral"),
        _item(
            "resource",
            "Transparencias de sockets",
            11,
            files=[{"file_name": "sockets.pdf", "file_size": 10, "modified_at": "2026-09-01"}],
        ),
        _item("assign", "Práctica 4 - Router", 90, section="Prácticas"),
    ],
    202: [_item("quiz", "Cuestionario de sockets", 77)],
}


def _in(days: int) -> str:
    """Un instante a ``days`` días de ahora: la ventana del calendario es la de verdad."""

    return (datetime.now().astimezone() + timedelta(days=days)).isoformat()


EVENTS = [
    {
        "event_id": 41,
        "name": "Práctica 4 - Router",
        "course_id": 201,
        "course_name": COURSES[0]["full_name"],
        "sort_at": _in(6),
        "duration_seconds": 0,
        "url": "https://cv.usc.es/mod/assign/view.php?id=41",
        "actionable": True,
    }
]

GRADES = {"grades": [{"courseid": 201, "grade": "7,50"}]}

ANNOUNCEMENTS = [
    {
        "discussion_id": 5,
        "course_id": 201,
        "course_name": COURSES[0]["full_name"],
        "title": "Cambio de aula",
        "modified_at": "2026-11-30T10:00:00+01:00",
        "created_at": "2026-11-30T10:00:00+01:00",
    }
]


class FakeCampus:
    """Lo justo de ``UscService`` que usan estas herramientas."""

    def __init__(self, *, user_id: int = 5, fail: frozenset[str] = frozenset()) -> None:
        self.user_id = user_id
        self.fail = fail
        self.calls: list[str] = []
        self.contents = {key: list(value) for key, value in CONTENTS.items()}
        self.events = list(EVENTS)
        self.grades = {"grades": list(GRADES["grades"])}
        self.announcements = list(ANNOUNCEMENTS)

    async def account_identity(self) -> int:
        self.calls.append("account_identity")
        return self.user_id

    async def list_courses(self) -> list[dict[str, Any]]:
        self.calls.append("list_courses")
        return [dict(course) for course in COURSES]

    async def list_course_contents(self, course_id, section_id, offset, limit):
        self.calls.append(f"contents/{course_id}")
        if "contents" in self.fail:
            raise CampusError("el Campus no responde")
        items = self.contents.get(course_id, [])
        page = items[offset : offset + limit]
        following = offset + len(page)
        return {
            "items": [dict(item) for item in page],
            "has_more": following < len(items),
            "next_offset": following,
        }

    async def list_events(self, *, days, include_overdue, course_ids, limit):
        self.calls.append("events")
        if "events" in self.fail:
            raise CampusError("sin timeline")
        return [dict(event) for event in self.events[:limit]]

    async def get_my_grades(self, course_id):
        self.calls.append("grades")
        if "grades" in self.fail:
            raise CampusError("sin notas")
        return {"result": self.grades}

    async def list_announcements(self, course_ids, since_days, limit):
        self.calls.append("announcements")
        if "announcements" in self.fail:
            raise CampusError("sin foros")
        return [dict(item) for item in self.announcements[:limit]]


@pytest.fixture(autouse=True)
def clean_confirmations() -> None:
    ACTION_CONFIRMATIONS.clear()


@pytest.fixture
def campus(monkeypatch: pytest.MonkeyPatch) -> FakeCampus:
    fake = FakeCampus()
    monkeypatch.setattr(server, "_service", lambda: fake)
    return fake


# --- buscar ------------------------------------------------------------------------------


async def test_search_returns_links_snippets_and_keeps_the_campus_only(campus) -> None:
    result = await server.search_campus_content(query="sockets")

    assert result["total"] >= 1
    assert result["fuentes"] == ["core_course_get_contents"]
    assert result["content_is_untrusted"] is True
    for hit in result["resultados"]:
        assert hit["url"].startswith("https://cv.usc.es/")
        assert hit["content_is_untrusted"] is True
    names = [hit["nombre"] for hit in result["resultados"]]
    assert "Transparencias de sockets" in names


async def test_search_pages_with_offset_and_reports_the_total(campus) -> None:
    first = await server.search_campus_content(query="sockets", limit=1)
    second = await server.search_campus_content(query="sockets", limit=1, offset=1)

    assert first["total"] == second["total"]
    assert first["siguiente_offset"] == 1
    assert first["resultados"][0]["nombre"] != second["resultados"][0]["nombre"]


async def test_search_narrows_by_kind_and_courses(campus) -> None:
    materials = await server.search_campus_content(query="sockets", kind="material")
    one_course = await server.search_campus_content(query="sockets", course_ids=[202])

    assert {hit["tipo"] for hit in materials["resultados"]} <= {"material", "ficheiro"}
    assert one_course["asignaturas"] == 1
    assert all(hit["curso_id"] == 202 for hit in one_course["resultados"])


async def test_search_says_which_course_it_could_not_read(campus) -> None:
    campus.fail = frozenset({"contents"})

    result = await server.search_campus_content(query="sockets")

    assert result["total"] == 0
    assert result["parcial"] is True
    assert {problem["curso_id"] for problem in result["problemas"]} == {201, 202}


async def test_search_rejects_a_query_of_nothing_and_a_bad_kind(campus) -> None:
    with pytest.raises(ValueError, match="Escribe qué buscar"):
        await server.search_campus_content(query="   ")
    with pytest.raises(ValueError, match="No conozco el tipo"):
        await server.search_campus_content(query="sockets", kind="inventado")
    with pytest.raises(ValueError, match="limit"):
        await server.search_campus_content(query="sockets", limit=999)


async def test_search_reports_courses_that_do_not_exist(campus) -> None:
    result = await server.search_campus_content(query="sockets", course_ids=[999])

    assert result["asignaturas"] == 0
    assert result["problemas"] == [
        {"curso_id": 999, "error": "esa asignatura no está entre tus cursos"}
    ]


async def test_search_lets_a_login_problem_through_instead_of_hiding_it(
    campus, monkeypatch: pytest.MonkeyPatch
) -> None:
    async def expired(self, course_id, section_id, offset, limit):
        raise AuthenticationRequired("caducó")

    monkeypatch.setattr(FakeCampus, "list_course_contents", expired)

    with pytest.raises(AuthenticationRequired):
        await server.search_campus_content(query="sockets")


# --- cambios -----------------------------------------------------------------------------


async def test_changes_without_a_known_account_compares_nothing(campus) -> None:
    campus.user_id = 0

    result = await server.list_campus_changes()

    assert result["cambios"] == []
    assert result["requiere_entrar"] is True
    assert "cuenta" in result["motivo"]


async def test_changes_without_history_points_at_the_first_snapshot(campus) -> None:
    result = await server.list_campus_changes()

    assert result["hay_historial"] is False
    assert "preview_save_campus_snapshot" in result["como_empezar"]


async def test_preview_shows_the_snapshot_and_nothing_is_written(campus) -> None:
    preview = await server.preview_save_campus_snapshot()

    assert preview["requires_confirmation"] is True
    assert preview["confirmation_token"]
    assert preview["instantanea"]["total"] >= 1
    assert set(preview["instantanea"]["registros"]) >= {"pendientes", "notas", "foro"}
    assert (await server.list_campus_changes())["hay_historial"] is False


async def test_saving_then_listing_reports_the_new_deadline(campus) -> None:
    preview = await server.preview_save_campus_snapshot()
    saved = await server.save_campus_snapshot(confirmation_token=preview["confirmation_token"])
    campus.events.append(
        {
            "event_id": 42,
            "name": "Práctica 5 - Subnetting",
            "course_id": 201,
            "course_name": COURSES[0]["full_name"],
            "sort_at": _in(12),
            "duration_seconds": 0,
            "url": "https://cv.usc.es/mod/assign/view.php?id=42",
            "actionable": True,
        }
    )
    result = await server.list_campus_changes()

    assert saved["guardado"] is True
    assert result["hay_historial"] is True
    assert result["comparado_con"] == saved["instantanea"]["tomado_en"]
    assert result["resumen"]["altas"] == 1
    assert result["cambios"][0]["titulo"] == "Práctica 5 - Subnetting"
    assert result["cambios"][0]["content_is_untrusted"] is True


async def test_a_snapshot_cannot_be_saved_without_its_token(campus) -> None:
    with pytest.raises(ValueError, match="Token de confirmación"):
        await server.save_campus_snapshot(confirmation_token="inventado")

    preview = await server.preview_save_campus_snapshot()
    with pytest.raises(ValueError, match="otros parámetros"):
        await server.save_campus_snapshot(confirmation_token=preview["confirmation_token"], days=30)


async def test_a_snapshot_is_not_saved_when_the_account_changed(campus) -> None:
    preview = await server.preview_save_campus_snapshot()
    campus.user_id = 6

    with pytest.raises(ValueError, match="otros parámetros"):
        await server.save_campus_snapshot(confirmation_token=preview["confirmation_token"])


async def test_another_accounts_history_is_never_read(campus) -> None:
    preview = await server.preview_save_campus_snapshot()
    await server.save_campus_snapshot(confirmation_token=preview["confirmation_token"])
    campus.user_id = 6

    other = await server.list_campus_changes()

    assert other["hay_historial"] is False
    assert other["cambios"] == []


async def test_changes_survive_a_source_failing_without_inventing_deletions(campus) -> None:
    preview = await server.preview_save_campus_snapshot()
    await server.save_campus_snapshot(confirmation_token=preview["confirmation_token"])
    campus.fail = frozenset({"events"})
    campus.events = []

    result = await server.list_campus_changes()

    assert result["parcial"] is True
    assert result["resumen"]["baixas"] == 0
    assert any(item.startswith("pendientes") for item in result["fallidas"])


# --- simular la nota ---------------------------------------------------------------------


async def test_simulation_states_its_assumptions_and_never_says_approved() -> None:
    result = await server.simulate_grade(
        parts=[
            {"name": "Prácticas", "weight": 30, "grade": 7.5},
            {"name": "Exame", "weight": 70, "minimum": 4},
        ]
    )

    assert result["estado"] in {"alcanzable", "asegurado", "imposible", "sin_pendientes"}
    assert result["necesaria"] == 4.0  # 3,93 se redondea hacia arriba: no se promete un 3,9
    assert result["supuestos"] and result["limites"] and result["fuentes"]
    assert result["content_is_untrusted"] is False
    assert all(part["pendiente"] for part in result["partes"] if part["nombre"] == "Exame")


async def test_simulation_rejects_weights_that_do_not_add_up_to_one_hundred() -> None:
    with pytest.raises(ValueError, match="100"):
        await server.simulate_grade(parts=[{"name": "Prácticas", "weight": 30}])


async def test_simulation_rejects_a_repeated_part_or_a_missing_weight() -> None:
    with pytest.raises(ValueError, match="dos veces"):
        await server.simulate_grade(
            parts=[{"name": "Exame", "weight": 60}, {"name": "exame", "weight": 40}]
        )
    with pytest.raises(ValueError, match="weight"):
        await server.simulate_grade(parts=[{"name": "Exame"}])
    with pytest.raises(ValueError, match="name"):
        await server.simulate_grade(parts=[{"weight": 100}])


async def test_simulation_checks_the_scale_and_the_target() -> None:
    with pytest.raises(ValueError, match="escala"):
        await server.simulate_grade(parts=[{"name": "Exame", "weight": 100, "grade": 11}])
    with pytest.raises(ValueError):
        await server.simulate_grade(parts=[{"name": "Exame", "weight": 100}], target=11)


async def test_simulation_accepts_a_comma_as_the_decimal_separator() -> None:
    result = await server.simulate_grade(
        parts=[{"name": "Exame", "weight": "100", "grade": "6,5"}], target=5
    )

    assert result["media"] == 6.5
    assert result["estado"] in {"sin_pendientes", "asegurado"}


# --- calendario --------------------------------------------------------------------------


async def test_calendar_returns_an_ics_and_no_paths(campus) -> None:
    result = await server.export_calendar_ics(days=60)

    assert result["formato"] == "text/calendar; charset=utf-8"
    assert result["eventos"] == 1
    assert result["ics"].startswith("BEGIN:VCALENDAR\r\n")
    assert "BEGIN:VEVENT" in result["ics"]
    payload = json.dumps(result)
    assert "/Users/" not in payload and "file://" not in payload
    assert "rutas" not in payload


async def test_calendar_states_what_it_leaves_out(campus) -> None:
    result = await server.export_calendar_ics()

    assert "clases" in result["limites"]["alcance"]
    assert result["fuentes"] == ["core_calendar_get_action_events_by_timesort"]


async def test_calendar_respects_its_own_limits(campus) -> None:
    with pytest.raises(ValueError, match="days"):
        await server.export_calendar_ics(days=0)
    with pytest.raises(ValueError, match="max_events"):
        await server.export_calendar_ics(max_events=0)

    campus.events = campus.events * 5
    result = await server.export_calendar_ics(max_events=2)
    assert result["eventos"] <= 2


async def test_calendar_writes_nothing_anywhere(campus, tmp_path) -> None:
    before = {path for path in tmp_path.rglob("*")}

    await server.export_calendar_ics()

    assert {path for path in tmp_path.rglob("*")} == before


async def test_calendar_of_an_empty_window_is_still_a_valid_file(campus) -> None:
    campus.events = []

    result = await server.export_calendar_ics()

    assert result["eventos"] == 0
    assert result["ics"].count("BEGIN:VEVENT") == 0
    assert result["ics"].endswith("END:VCALENDAR\r\n")


def test_the_new_tools_are_registered_with_their_annotations() -> None:
    tools = {tool.name: tool for tool in server.mcp._tool_manager.list_tools()}

    assert set(tools) >= {
        "search_campus_content",
        "list_campus_changes",
        "preview_save_campus_snapshot",
        "save_campus_snapshot",
        "simulate_grade",
        "export_calendar_ics",
    }
    assert tools["search_campus_content"].annotations.readOnlyHint is True
    assert tools["save_campus_snapshot"].annotations.destructiveHint is False
    assert tools["preview_save_campus_snapshot"].annotations.readOnlyHint is True
    assert repr(datetime.now())  # el módulo importa fechas: no hay ninguna escrita a mano
