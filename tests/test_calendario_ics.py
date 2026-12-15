"""`campus calendario --ics`: what the export includes, and when it refuses to write.

Invented data only, no session and no network: the sources and the optional module are
stand-ins, so these tests describe the export's decisions, not the Campus.
"""

from __future__ import annotations

import os
import re
from datetime import date, datetime, timedelta
from types import SimpleNamespace
from typing import Any

import pytest
from campus_usc_core import calendar_ics as ics

from campus_usc import app, modulos, sources, style

CRLF = "\r\n"
_UNFOLD = re.compile(r"\r\n[ \t]")
TODAY = date.today()
REDES = "Redes [G0000001] [2026/2027]"
EXAM_KEY = "examenes/2026-2027"
HORARIO_KEY = "horario/2026-11-16"


def unfold(text: str) -> str:
    return _UNFOLD.sub("", text)


def _at(days: int, *, hour: int = 12, minute: int = 30) -> datetime:
    return datetime.combine(TODAY + timedelta(days=days), datetime.min.time()) + timedelta(
        hours=hour, minutes=minute
    )


def _delivery(
    name: str,
    days: int,
    *,
    module: str = "assign",
    course: int = 301,
    cmid: int = 1000,
    when: datetime | None = None,
) -> dict[str, Any]:
    moment = when or _at(days)
    return {
        "event_id": cmid + 5000,
        "name": f"{name} pendente de entrega",
        "module": module,
        "course_id": course,
        "course_name": REDES,
        "sort_at": moment.isoformat(),
        "duration_seconds": 0,
        "url": f"https://cv.usc.es/mod/{module}/view.php?id={cmid}",
        "actionable": True,
    }


DELIVERIES = [
    _delivery("Práctica 3", 2),
    _delivery("Cuestionario 1", 5, module="quiz", cmid=3001),
    # Due at midnight: a day, not an hour, so the calendar shows it all-day.
    _delivery("Práctica do día", 1, when=_at(1, hour=0, minute=0)),
    _delivery("Lejos", 120, cmid=4001),
]


@pytest.fixture(autouse=True)
def _terminal() -> Any:
    style.caps.reset()
    modulos.reset()
    yield
    style.caps.reset()
    modulos.reset()


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(info.value.code or 0), captured.out, captured.err


def _patch_sources(
    monkeypatch,
    *,
    data: dict[str, Any] | None = None,
    errors: dict[str, str] | None = None,
    expired: tuple[str, ...] = (),
    asked: list[str] | None = None,
) -> None:
    """A stand-in for the cache/network layer: fixed answers, per source name."""

    data, errors = data or {}, errors or {}
    labels = {"pendientes": "Cronograma", "examenes": "Exames", "horario": "Horario"}

    def load(keys: list[str], **_options: Any) -> dict[str, sources.Result]:
        found = {}
        for key in keys:
            name = key.partition("/")[0]
            if asked is not None:
                asked.append(key)
            if name in errors:
                found[key] = sources.Result(key, error=errors[name])
            elif name in expired:
                found[key] = sources.Result(
                    key, error="La sesión del Campus Virtual caducó.", login_needed=True
                )
            else:
                found[key] = sources.Result(key, data=data.get(name, {}), age=0.0)
        return found

    monkeypatch.setattr(sources, "load", load)
    monkeypatch.setattr(
        sources, "source", lambda key: SimpleNamespace(label=labels.get(key.partition("/")[0], key))
    )


def _install_module(monkeypatch, *, classes=(), exams=()) -> None:
    """A synthetic `horarios` module: only the two ICS hooks (no scraping, no network)."""

    def keys(pieces, _start, _end):
        found = []
        if "examenes" in pieces:
            found.append(EXAM_KEY)
        if "horario" in pieces:
            found.append(HORARIO_KEY)
        return found

    def events(_results, pieces, _start, _end):
        found = []
        if "horario" in pieces:
            found += list(classes)
        if "examenes" in pieces:
            found += list(exams)
        return found

    fake = SimpleNamespace(calendar_ics_keys=keys, calendar_ics_events=events)
    monkeypatch.setattr(modulos, "loaded", lambda: [(SimpleNamespace(name="horarios"), fake)])


CLASS = ics.Event(
    uid="clase-1",
    start=_at(1, hour=9, minute=0),
    end=_at(1, hour=10, minute=30),
    summary="Clase: Redes",
    location="Aula 2",
)
EXAM = ics.Event(
    uid="examen-1",
    start=_at(3, hour=9, minute=0),
    end=_at(3, hour=11, minute=0),
    summary="Examen: Redes",
    location="Aula Magna",
)


# --- what goes in -----------------------------------------------------------------------


def test_solo_entregas_exports_the_campus_events(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    assert code == 0, err
    assert out.startswith("BEGIN:VCALENDAR" + CRLF)
    assert out.rstrip().endswith("END:VCALENDAR")
    assert out.count("BEGIN:VEVENT") == 3  # the one 120 days away is outside the window
    assert "SUMMARY:Entrega: Práctica 3" in out
    assert "SUMMARY:Entrega: Cuestionario 1" in out
    assert "Entrega: Lejos" not in out


def test_a_due_date_at_midnight_is_all_day(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    _, out, _ = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    day = (TODAY + timedelta(days=1)).strftime("%Y%m%d")
    assert f"DTSTART;VALUE=DATE:{day}" in out
    # ...and the 12:30 one is a moment, in UTC (winter or summer, never local).
    assert re.search(r"DTSTART:\d{8}T\d{6}Z", out)


def test_the_window_limits_what_is_exported(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, _ = _run(
        capsys,
        "calendario",
        "--ics",
        "--solo",
        "entregas",
        "--desde",
        TODAY.isoformat(),
        "--hasta",
        (TODAY + timedelta(days=1)).isoformat(),
    )
    assert code == 0
    assert out.count("BEGIN:VEVENT") == 1  # only tomorrow's all-day delivery


def test_the_module_adds_classes_and_exams(capsys, monkeypatch) -> None:
    _install_module(monkeypatch, classes=[CLASS], exams=[EXAM])
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--ics")
    assert code == 0, err
    assert "SUMMARY:Clase: Redes" in out
    assert "LOCATION:Aula 2" in out
    assert "SUMMARY:Examen: Redes" in out
    assert "LOCATION:Aula Magna" in out
    assert "SUMMARY:Entrega: Práctica 3" in out


def test_solo_chooses_one_part(capsys, monkeypatch) -> None:
    _install_module(monkeypatch, classes=[CLASS], exams=[EXAM])
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, _ = _run(capsys, "calendario", "--ics", "--solo", "examenes")
    assert code == 0
    assert "Examen: Redes" in out
    assert "Clase: Redes" not in out and "Entrega:" not in out


def test_solo_horario_asks_only_for_the_timetable(capsys, monkeypatch) -> None:
    asked: list[str] = []
    _install_module(monkeypatch, classes=[CLASS], exams=[EXAM])
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES}, asked=asked)
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "horario")
    assert code == 0, err
    assert asked == [HORARIO_KEY]
    assert "Clase: Redes" in out and "Examen: Redes" not in out


def test_duplicates_are_written_once(capsys, monkeypatch) -> None:
    _install_module(monkeypatch, exams=[EXAM, EXAM])
    _patch_sources(monkeypatch, data={"pendientes": []})
    code, out, _ = _run(capsys, "calendario", "--ics", "--solo", "examenes")
    assert code == 0
    assert out.count("BEGIN:VEVENT") == 1


def test_a_moved_deadline_updates_instead_of_duplicating(capsys, monkeypatch) -> None:
    """One Moodle event, a new due date: same UID, so importing again moves it."""
    moved = dict(_delivery("Práctica 3", 4, cmid=1001), sort_at=_at(4).isoformat())
    _patch_sources(monkeypatch, data={"pendientes": [_delivery("Práctica 3", 2, cmid=1001), moved]})
    code, out, _ = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    assert code == 0
    assert out.count("BEGIN:VEVENT") == 1
    assert out.count("UID:") == 1


def test_accents_survive_the_folding(capsys, monkeypatch) -> None:
    name = "Programación, ¿qué tal? — Práctica 3: señales y ruído"
    _patch_sources(monkeypatch, data={"pendientes": [_delivery(name, 2)]})
    code, out, _ = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    assert code == 0
    assert f"SUMMARY:Entrega: {ics.escape_text(name)}" in unfold(out)


def test_the_month_screen_still_works(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    monkeypatch.setattr("campus_usc.views.calendario.term_width", lambda: 100)
    code, out, _ = _run(capsys, "calendario")
    assert code == 0
    assert "Calendario" in out and "BEGIN:VCALENDAR" not in out


# --- refusals ---------------------------------------------------------------------------


def test_without_the_module_nothing_is_exported(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--ics")
    assert code == 1
    assert out == ""  # a calendar without classes would be a lie on stdout
    assert "módulo horarios" in err and "--solo entregas" in err


def test_a_broken_source_refuses_to_export(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, errors={"pendientes": "sin red"})
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    assert code == 1 and out == ""
    assert "Cronograma: sin red" in err


def test_an_expired_session_says_how_to_enter(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, expired=("pendientes",))
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    assert code == 1 and out == ""
    assert "campus entrar" in err


def test_a_failing_module_source_is_not_swallowed(capsys, monkeypatch) -> None:
    _install_module(monkeypatch, exams=[EXAM])
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES}, errors={"examenes": "sin red"})
    code, out, err = _run(capsys, "calendario", "--ics")
    assert code == 1 and out == ""
    assert "Exames: sin red" in err


@pytest.mark.parametrize(
    ("given", "expected"),
    [
        (("--desde", "2026-13-01"), "--desde no es una fecha"),
        (("--hasta", "mañana"), "--hasta no es una fecha"),
        (("--desde", "2026-05-02", "--hasta", "2026-05-01"), "al revés"),
        (("--desde", "2026-01-01", "--hasta", "2027-06-01"), "demasiado largo"),
    ],
)
def test_a_bad_window_is_explained(capsys, monkeypatch, given, expected) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "entregas", *given)
    assert code == 1 and out == ""
    assert expected in err


def test_the_timetable_window_is_capped_by_weeks(capsys, monkeypatch) -> None:
    _install_module(monkeypatch, classes=[CLASS])
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(
        capsys,
        "calendario",
        "--ics",
        "--solo",
        "horario",
        "--desde",
        "2026-01-05",
        "--hasta",
        "2026-12-01",
    )
    assert code == 1 and out == ""
    assert "semana a semana" in err


def test_a_month_makes_no_sense_with_ics(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--ics", "12")
    assert code == 1 and out == ""
    assert "no se usa un mes" in err


@pytest.mark.parametrize("flag", ["--json", "--plano"])
def test_ics_is_alone_on_stdout(capsys, monkeypatch, flag) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "entregas", flag)
    assert code == 1 and out == ""
    assert flag in err


def test_the_export_flags_need_ics(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(capsys, "calendario", "--solo", "entregas")
    assert code == 1 and out == ""
    assert "--ics" in err


# --- files ------------------------------------------------------------------------------


def test_salida_writes_the_file_and_keeps_stdout_empty(tmp_path, capsys, monkeypatch) -> None:
    target = tmp_path / "campus.ics"
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(
        capsys, "calendario", "--ics", "--solo", "entregas", "--salida", str(target)
    )
    assert code == 0, err
    assert out == ""
    data = target.read_bytes()
    assert data.startswith(b"BEGIN:VCALENDAR\r\n") and data.endswith(b"END:VCALENDAR\r\n")
    assert b"\n" not in data.replace(b"\r\n", b"")  # CRLF on every system
    assert data.decode("utf-8").count("BEGIN:VEVENT") == 3
    if os.name != "nt":
        assert target.stat().st_mode & 0o777 == 0o600  # a student's timetable is private


def test_salida_dash_is_stdout(tmp_path, capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, _ = _run(capsys, "calendario", "--ics", "--solo", "entregas", "--salida", "-")
    assert code == 0
    assert out.startswith("BEGIN:VCALENDAR" + CRLF)


def test_an_existing_file_is_not_overwritten(tmp_path, capsys, monkeypatch) -> None:
    target = tmp_path / "campus.ics"
    target.write_text("lo mío", encoding="utf-8")
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(
        capsys, "calendario", "--ics", "--solo", "entregas", "--salida", str(target)
    )
    assert code == 1 and out == ""
    assert "--forzar" in err
    assert target.read_text(encoding="utf-8") == "lo mío"
    code, _, err = _run(
        capsys,
        "calendario",
        "--ics",
        "--solo",
        "entregas",
        "--salida",
        str(target),
        "--forzar",
    )
    assert code == 0, err
    assert target.read_bytes().startswith(b"BEGIN:VCALENDAR")


def test_a_missing_folder_is_said(tmp_path, capsys, monkeypatch) -> None:
    target = tmp_path / "no" / "hay" / "campus.ics"
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(
        capsys, "calendario", "--ics", "--solo", "entregas", "--salida", str(target)
    )
    assert code == 1 and out == ""
    assert "no existe" in err
    assert not target.exists()


def test_a_folder_as_salida_is_said(tmp_path, capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(
        capsys, "calendario", "--ics", "--solo", "entregas", "--salida", str(tmp_path)
    )
    assert code == 1 and out == ""
    assert "es una carpeta" in err


# --- what the calendar cannot say ---------------------------------------------------------


def test_a_long_window_warns_about_the_deliveries_horizon(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": DELIVERIES})
    code, out, err = _run(
        capsys,
        "calendario",
        "--ics",
        "--solo",
        "entregas",
        "--desde",
        TODAY.isoformat(),
        "--hasta",
        (TODAY + timedelta(days=90)).isoformat(),
    )
    assert code == 0
    assert out.startswith("BEGIN:VCALENDAR")  # still a calendar, just a shorter one
    assert "60 días" in err


def test_an_empty_window_still_gives_a_valid_calendar(capsys, monkeypatch) -> None:
    _patch_sources(monkeypatch, data={"pendientes": []})
    code, out, err = _run(capsys, "calendario", "--ics", "--solo", "entregas")
    assert code == 0
    assert out.startswith("BEGIN:VCALENDAR" + CRLF) and "VEVENT" not in out
    assert "va vacío" in err
