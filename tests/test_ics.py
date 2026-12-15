"""The iCalendar helper: escaping, folding, Europe/Madrid's two offsets and stable UIDs.

Invented data only: nothing here talks to the Campus, and every instant is fixed.
"""

from __future__ import annotations

import re
from datetime import UTC, datetime

import pytest
from campus_usc_core import calendar_ics as ics

CRLF = "\r\n"
_UNFOLD = re.compile(r"\r\n[ \t]")
_LONE_LF = re.compile(r"(?<!\r)\n")
NOW = datetime(2026, 11, 1, 12, 0)


def unfold(text: str) -> str:
    return _UNFOLD.sub("", text)


def content_lines(text: str) -> list[str]:
    """The file's lines, checking on the way that it is CRLF everywhere and nothing else."""

    assert text.endswith(CRLF), "el fichero no termina en CRLF"
    assert not _LONE_LF.search(text), "hay un salto de línea suelto"
    return text.split(CRLF)[:-1]


def sample(summary: str = "Práctica 3", **extra: object) -> ics.Event:
    return ics.Event(
        uid=ics.uid("entrega", "2026-11-10T09:30:00", 301, summary),
        start=datetime(2026, 11, 10, 9, 30),
        summary=summary,
        **extra,
    )


# --- text -------------------------------------------------------------------------------


def test_text_values_escape_what_the_rfc_reserves() -> None:
    assert ics.escape_text("Práctica 1, grupo 2; aula 3") == "Práctica 1\\, grupo 2\\; aula 3"
    assert ics.escape_text("C:\\temp\\x") == "C:\\\\temp\\\\x"
    assert ics.escape_text("uno\r\ndos\ntres") == "uno\\ndos\\ntres"


def test_control_characters_never_reach_the_file() -> None:
    assert ics.escape_text("a\x00b\x1bc\x7fd") == "abcd"


def test_a_very_long_text_is_cut_with_an_ellipsis() -> None:
    escaped = ics.escape_text("x" * 5000)
    assert escaped.endswith("…") and len(escaped) == ics.MAX_TEXT + 1


def test_only_http_links_are_exported() -> None:
    assert ics.safe_url("https://cv.usc.es/mod/assign/view.php?id=1").startswith("https://")
    # Un enlace cacheado a otro sitio no se exporta: el calendario se lo pasa a otro programa.
    assert ics.safe_url("http://example.org/a") == ""
    assert ics.safe_url("https://cv.usc.es.evil.example/mod/assign/view.php?id=1") == ""
    assert ics.safe_url("javascript:alert(1)") == ""
    assert ics.safe_url("  ") == ""
    assert ics.safe_url(None) == ""


# --- folding ----------------------------------------------------------------------------


def test_lines_never_exceed_75_octets_and_utf8_survives() -> None:
    summary = "Programación, ¿qué tal? " + "ñandú 🎓 " * 20
    event = sample(summary, location="Aula de Informática I6, 3ª planta del bloque A")
    text = ics.calendar([event], now=NOW)
    for line in content_lines(text):
        assert len(line.encode("utf-8")) <= ics.MAX_LINE, line
        line.encode("utf-8").decode("utf-8")  # never a broken sequence
    # Every continuation begins with a space, and unfolding gives the value back exactly.
    assert unfold(text).count("SUMMARY:") == 1
    assert ics.escape_text(summary) in unfold(text)


def test_a_folded_value_keeps_its_accents() -> None:
    names = "Añil, Begoña, Çedilla, Ñandú, Peña, Raúl, Šimek, Žofie, 日本語, 🎓🎓🎓"
    text = ics.calendar([sample(names)], now=NOW)
    assert f"SUMMARY:{ics.escape_text(names)}" in unfold(text)


def test_a_raw_line_break_is_refused_by_the_folder() -> None:
    with pytest.raises(ValueError):
        ics.fold_line("SUMMARY:uno\ndos")
    with pytest.raises(ValueError):
        ics.fold_line("SUMMARY:uno\rdos")


def test_a_title_cannot_inject_components() -> None:
    event = sample("Práctica\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nATTENDEE:mailto:x@y")
    text = ics.calendar([event], now=NOW)
    body = content_lines(text)
    assert body.count("BEGIN:VEVENT") == 1
    assert body.count("END:VEVENT") == 1
    # The attempt stays inside the summary's text: no property and no component is added.
    summary = next(line for line in body if line.startswith("SUMMARY:"))
    assert "\\nEND:VEVENT\\nBEGIN:VEVENT\\nATTENDEE:mailto:x@y" in summary


# --- Europe/Madrid ----------------------------------------------------------------------


def test_winter_and_summer_wall_clocks_become_utc() -> None:
    assert ics.to_utc(datetime(2026, 1, 15, 9, 0)) == datetime(2026, 1, 15, 8, 0)
    assert ics.to_utc(datetime(2026, 7, 15, 9, 0)) == datetime(2026, 7, 15, 7, 0)
    assert ics.offset_hours(datetime(2026, 2, 1)) == 1
    assert ics.offset_hours(datetime(2026, 8, 1)) == 2


def test_the_two_changeover_nights() -> None:
    # March: 02:30 does not exist; it is read with the offset in force before the change.
    assert ics.to_utc(datetime(2026, 3, 29, 1, 30)) == datetime(2026, 3, 29, 0, 30)
    assert ics.to_utc(datetime(2026, 3, 29, 3, 30)) == datetime(2026, 3, 29, 1, 30)
    # October: 02:30 happens twice; the first one (still summer time) wins.
    assert ics.to_utc(datetime(2026, 10, 25, 2, 30)) == datetime(2026, 10, 25, 0, 30)
    assert ics.to_utc(datetime(2026, 10, 25, 3, 0)) == datetime(2026, 10, 25, 2, 0)


def test_the_rule_agrees_with_the_zone_database() -> None:
    zoneinfo = pytest.importorskip("zoneinfo")
    try:
        madrid = zoneinfo.ZoneInfo(ics.ZONE)
    except Exception:  # noqa: BLE001 - Windows without tzdata: the rule is the fallback
        pytest.skip("este equipo no tiene la base de datos de zonas horarias")
    moments = [
        datetime(2026, 1, 1, 0, 0),
        datetime(2026, 3, 29, 1, 59),
        datetime(2026, 3, 29, 3, 0),
        datetime(2026, 6, 1, 12, 0),
        datetime(2026, 10, 25, 1, 59),
        datetime(2026, 10, 25, 2, 0),
        datetime(2026, 10, 25, 2, 59),
        datetime(2026, 10, 25, 3, 0),
        datetime(2026, 12, 31, 23, 59),
        datetime(2027, 3, 28, 12, 0),
    ]
    for moment in moments:
        expected = moment.replace(tzinfo=madrid).astimezone(UTC).replace(tzinfo=None)
        assert ics.to_utc(moment) == expected, moment


def test_a_dst_boundary_event_is_written_in_utc() -> None:
    # The night summer time starts: 03:00 Madrid is 01:00 UTC.
    event = ics.Event(
        uid="x",
        start=datetime(2026, 3, 29, 3, 0),
        end=datetime(2026, 3, 29, 4, 0),
        summary="Clase: Redes",
    )
    text = ics.calendar([event], now=NOW)
    assert "DTSTART:20260329T010000Z" in text
    assert "DTEND:20260329T020000Z" in text


# --- identity ---------------------------------------------------------------------------


def test_uids_are_stable_and_different_per_event() -> None:
    first = ics.uid("entrega", "2026-11-10T09:30:00", 301, "practica 3")
    assert first == ics.uid("entrega", "2026-11-10T09:30:00", 301, "practica 3")
    assert first.startswith("entrega-") and first.endswith("@campus-usc")
    assert first != ics.uid("entrega", "2026-11-10T09:30:00", 301, "practica 4")
    assert first != ics.uid("entrega", "2026-11-10T09:30:00", 302, "practica 3")
    assert first != ics.uid("examen", "2026-11-10T09:30:00", 301, "practica 3")


def test_the_same_data_gives_the_same_file() -> None:
    events = [sample("Práctica 3"), sample("Cuestionario 1")]
    assert ics.calendar(events, now=NOW) == ics.calendar(list(reversed(events)), now=NOW)
    assert ics.calendar(events, now=NOW).count("DTSTAMP:20261101T120000Z") == 2


def test_duplicates_collapse_and_keep_every_room() -> None:
    first = ics.Event(
        uid="clase-1",
        start=datetime(2026, 11, 17, 9, 0),
        end=datetime(2026, 11, 17, 10, 30),
        summary="Clase: Redes",
        location="Aula 2",
    )
    second = ics.Event(
        uid="clase-1",
        start=datetime(2026, 11, 17, 9, 0),
        end=datetime(2026, 11, 17, 10, 30),
        summary="Clase: Redes",
        location="Aula 3",
        description="lab · CLE_02",
    )
    text = ics.calendar([first, second], now=NOW)
    assert text.count("BEGIN:VEVENT") == 1
    assert "LOCATION:Aula 2 · Aula 3" in unfold(text)
    assert "DESCRIPTION:lab · CLE_02" in unfold(text)


# --- shapes -----------------------------------------------------------------------------


def test_an_all_day_event_is_a_date_and_a_timed_one_a_moment() -> None:
    all_day = ics.Event(
        uid="a", start=datetime(2026, 12, 1), summary="Entrega: Práctica 4", all_day=True
    )
    timed = ics.Event(
        uid="b",
        start=datetime(2026, 12, 1, 12, 30),
        end=datetime(2026, 12, 1, 14, 0),
        summary="Clase: Redes",
    )
    text = ics.calendar([all_day, timed], now=NOW)
    assert "DTSTART;VALUE=DATE:20261201" in text
    assert "DTEND;VALUE=DATE:20261202" in text  # exclusive, as the RFC wants
    assert "DTSTART:20261201T113000Z" in text  # 12:30 Madrid in winter
    assert "DTEND:20261201T130000Z" in text


def test_an_event_without_end_has_no_end() -> None:
    # A due hour without a duration: zero-length, so no DTEND is invented.
    text = ics.calendar([sample("Práctica 3")], now=NOW)
    assert "DTSTART:20261110T083000Z" in text
    assert "DTEND" not in text


def test_the_envelope_is_a_published_calendar() -> None:
    body = content_lines(ics.calendar([sample()], now=NOW))
    assert body[0] == "BEGIN:VCALENDAR"
    assert body[-1] == "END:VCALENDAR"
    assert "VERSION:2.0" in body
    assert f"PRODID:{ics.PRODID}" in body
    assert "CALSCALE:GREGORIAN" in body
    assert "METHOD:PUBLISH" in body
    assert f"X-WR-TIMEZONE:{ics.ZONE}" in body
    assert "X-WR-CALNAME:Campus USC" in body
    assert body.count("BEGIN:VEVENT") == body.count("END:VEVENT") == 1


def test_an_empty_calendar_is_still_valid() -> None:
    text = ics.calendar([], now=NOW)
    body = content_lines(text)
    assert body[0] == "BEGIN:VCALENDAR" and body[-1] == "END:VCALENDAR"
    assert "VEVENT" not in text
