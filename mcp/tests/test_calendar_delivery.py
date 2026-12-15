"""Las entregas del Campus como eventos del calendario, y el instante que las sitúa.

Fechas inventadas. Nada de red: se construyen los eventos y se escribe el .ics que saldría.
"""

from __future__ import annotations

from datetime import date, datetime

from campus_usc_core import calendar_ics

FIRST = date(2026, 11, 1)
LAST = date(2026, 12, 31)


def _event(**extra: object) -> dict:
    base = {
        "event_id": 41,
        "name": "Práctica 4 - Funcionamiento de un router",
        "course_id": 201,
        "course_name": "Redes [G4012224] [2026/2027]",
        "sort_at": "2026-12-01T01:59:00+01:00",
        "duration_seconds": 0,
        "url": "https://cv.usc.es/mod/assign/view.php?id=41",
    }
    base.update(extra)
    return base


def test_a_moment_with_offset_is_read_as_madrid_wall_clock() -> None:
    assert calendar_ics.moment("2026-12-01T01:59:00+01:00") == datetime(2026, 12, 1, 1, 59)
    # 23:30 UTC del 30 de noviembre es la 00:30 del 1 de diciembre en Madrid (CET, +1).
    assert calendar_ics.moment("2026-11-30T23:30:00+00:00") == datetime(2026, 12, 1, 0, 30)


def test_a_naive_moment_is_already_a_wall_clock_and_is_left_alone() -> None:
    assert calendar_ics.moment("2026-12-01T01:59:00") == datetime(2026, 12, 1, 1, 59)


def test_an_unreadable_moment_is_no_event_rather_than_an_invented_date() -> None:
    assert calendar_ics.moment("") is None
    assert calendar_ics.moment(None) is None
    assert calendar_ics.moment("mañana") is None


def test_a_deadline_at_midnight_is_a_whole_day() -> None:
    (event,) = calendar_ics.delivery_events(
        [_event(sort_at="2026-12-01T00:00:00+01:00")], FIRST, LAST
    )

    assert event.all_day is True
    assert event.end is None


def test_a_deadline_with_duration_keeps_its_hour() -> None:
    (event,) = calendar_ics.delivery_events([_event(duration_seconds=3600)], FIRST, LAST)

    assert event.all_day is False
    assert event.end == datetime(2026, 12, 1, 2, 59)


def test_the_event_is_named_and_labelled_with_the_course_title() -> None:
    (event,) = calendar_ics.delivery_events([_event()], FIRST, LAST)

    assert event.summary == "Entrega: Práctica 4 - Funcionamiento de un router"
    assert event.categories == "Redes"
    assert event.description == "Redes"


def test_events_outside_the_window_are_left_out() -> None:
    events = [
        _event(event_id=1, sort_at="2026-10-01T10:00:00+01:00"),
        _event(event_id=2, sort_at="2026-12-01T10:00:00+01:00"),
    ]

    found = calendar_ics.delivery_events(events, FIRST, LAST)

    assert [event.summary for event in found] == [
        "Entrega: Práctica 4 - Funcionamiento de un router"
    ]


def test_the_uid_follows_moodles_id_and_survives_a_new_export() -> None:
    first = calendar_ics.delivery_events([_event()], FIRST, LAST)
    again = calendar_ics.delivery_events([_event()], FIRST, LAST)
    moved = calendar_ics.delivery_events([_event(sort_at="2026-12-05T01:59:00+01:00")], FIRST, LAST)

    assert first[0].uid == again[0].uid  # el mismo evento, el mismo uid
    assert first[0].uid == moved[0].uid  # mover la fecha no duplica el evento
    assert first[0].uid.startswith("entrega-") and first[0].uid.endswith("@campus-usc")


def test_the_limit_stops_a_runaway_list() -> None:
    events = [_event(event_id=number) for number in range(10)]

    assert len(calendar_ics.delivery_events(events, FIRST, LAST, limit=3)) == 3


def test_a_hostile_link_is_dropped_and_never_written() -> None:
    (event,) = calendar_ics.delivery_events(
        [_event(url="file:///Users/alguien/apuntes.pdf")], FIRST, LAST
    )
    text = calendar_ics.calendar([event], now=datetime(2026, 11, 1, 12, 0))

    assert event.url.startswith("file://")  # el evento conserva lo que le dieron
    assert "file://" not in text  # el archivo no
    assert "URL:" not in text


def test_the_calendar_is_a_valid_stream_with_crlf_and_one_event() -> None:
    events = calendar_ics.delivery_events([_event()], FIRST, LAST)
    text = calendar_ics.calendar(events, now=datetime(2026, 11, 1, 12, 0))

    assert text.startswith("BEGIN:VCALENDAR\r\n")
    assert text.endswith("END:VCALENDAR\r\n")
    assert text.count("BEGIN:VEVENT") == 1
    assert "\n" not in text.replace("\r\n", "")
