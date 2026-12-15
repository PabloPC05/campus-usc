"""The horarios module's hooks for `campus calendario --ics`.

Synthetic timetable and exam sheets: the hook only reads what the sources already cached.
"""

from __future__ import annotations

from datetime import date, datetime

from campus_usc_core import calendar_ics as ics
from campus_usc_horarios import calendar_ics_events, calendar_ics_keys

from campus_usc import sources

START = date(2026, 11, 16)  # a Monday
END = date(2026, 11, 29)
MONDAY_1 = date(2026, 11, 16)
MONDAY_2 = date(2026, 11, 23)
REDES = "Redes [G4012224] [2026/2027]"
SISTEMAS = "Sistemas [G4012225] [2026/2027]"
COURSES = [
    {"subject_code": "G4012224", "course_id": 301, "course_name": REDES},
    {"subject_code": "G4012225", "course_id": 302, "course_name": SISTEMAS},
]


def _session(
    day: str, start: str, end: str, code: str, name: str, kind: str, group: str, room: str
) -> dict[str, str]:
    return {
        "date": day,
        "start_time": start,
        "end_time": end,
        "subject_code": code,
        "subject_name": name,
        "activity_type": kind,
        "group_code": group,
        "room": room,
    }


WEEK_1 = {
    "academic_year": "2026/2027",
    "matched_moodle_courses": COURSES,
    "subjects": [{"subject_code": "G4012224", "subject_name": REDES, "status": "included"}],
    "sessions": [
        _session(
            "2026-11-17", "09:00", "10:30", "G4012224", REDES, "expository", "CLE_01", "Aula 2"
        ),
        # The same class again: the timetable lists every group of the subject.
        _session(
            "2026-11-17", "09:00", "10:30", "G4012224", REDES, "expository", "CLE_02", "Aula 3"
        ),
        _session(
            "2026-11-18", "11:00", "13:00", "G4012225", SISTEMAS, "laboratory", "CLIL_01", "Lab 4"
        ),
    ],
}
WEEK_2 = {
    "academic_year": "2026/2027",
    "matched_moodle_courses": COURSES,
    "subjects": [],
    "sessions": [
        _session(
            "2026-11-25", "11:00", "12:00", "G4012224", REDES, "expository", "CLE_01", "Aula 2"
        ),
        # After the window: never exported.
        _session(
            "2026-12-01", "09:00", "10:00", "G4012224", REDES, "expository", "CLE_01", "Aula 2"
        ),
    ],
}
EXAMS = {
    "academic_year": "2026/2027",
    "matched_moodle_courses": COURSES,
    "subjects": [
        {
            "subject_code": "G4012224",
            "subject_name": REDES,
            "status": "included",
            "calls": [
                {
                    "starts_at": "2026-11-24T09:00:00+01:00",
                    "ends_at": "2026-11-24T11:00:00+01:00",
                    "rooms": ["Aula Magna"],
                    "groups": ["CLE_01"],
                },
                {  # a second call, outside the window
                    "starts_at": "2026-12-15T09:00:00+01:00",
                    "rooms": [],
                    "groups": [],
                },
            ],
        }
    ],
}


def _results() -> dict[str, sources.Result]:
    weeks = {MONDAY_1: WEEK_1, MONDAY_2: WEEK_2}
    found = {}
    for monday, data in weeks.items():
        key = sources.horario_key(monday)
        found[key] = sources.Result(key, data=data)
    exams = sources.examenes_key(sources.academic_year(START))
    found[exams] = sources.Result(exams, data=EXAMS)
    return found


def test_the_keys_are_each_week_and_the_exam_schedule() -> None:
    exams = sources.examenes_key(sources.academic_year(START))
    assert calendar_ics_keys(("horario", "examenes"), START, END) == [
        exams,
        sources.horario_key(MONDAY_1),
        sources.horario_key(MONDAY_2),
    ]
    assert calendar_ics_keys(("horario",), START, END) == [
        sources.horario_key(MONDAY_1),
        sources.horario_key(MONDAY_2),
    ]
    assert calendar_ics_keys(("examenes",), START, END) == [exams]


def test_classes_and_exams_become_events_inside_the_window() -> None:
    events = calendar_ics_events(_results(), ("horario", "examenes"), START, END)
    assert sorted(event.summary for event in events) == [
        "Clase: Redes",
        "Clase: Redes",
        "Clase: Redes",
        "Clase: Sistemas",
        "Examen: Redes",
    ]
    class_event = next(event for event in events if event.summary == "Clase: Sistemas")
    assert class_event.start == datetime(2026, 11, 18, 11, 0)
    assert class_event.end == datetime(2026, 11, 18, 13, 0)
    assert class_event.location == "Lab 4"
    assert "laboratorio" in class_event.description and "CLIL_01" in class_event.description
    exam = next(event for event in events if event.summary == "Examen: Redes")
    assert exam.start == datetime(2026, 11, 24, 9, 0)
    assert exam.end == datetime(2026, 11, 24, 11, 0)
    assert exam.location == "Aula Magna"
    assert exam.description == "G4012224 · CLE_01"


def test_the_same_class_for_two_groups_shares_one_uid() -> None:
    classes = [
        event
        for event in calendar_ics_events(_results(), ("horario",), START, END)
        if event.start.date() == date(2026, 11, 17)
    ]
    assert len(classes) == 2  # one per group in the timetable...
    assert len({event.uid for event in classes}) == 1  # ...and one event for the calendar
    merged = ics.dedupe(classes)
    assert len(merged) == 1
    assert merged[0].location == "Aula 2 · Aula 3"


def test_the_pieces_leave_out_what_is_not_asked_for() -> None:
    exams = calendar_ics_events(_results(), ("examenes",), START, END)
    assert [event.summary for event in exams] == ["Examen: Redes"]
    classes = calendar_ics_events(_results(), ("horario",), START, END)
    assert classes and all(event.summary.startswith("Clase: ") for event in classes)


def test_a_missing_source_yields_no_events_instead_of_failing() -> None:
    found = _results()
    broken = sources.horario_key(MONDAY_1)
    found[broken] = sources.Result(broken, error="sin red")
    events = calendar_ics_events(found, ("horario",), START, END)
    # The first week is gone, so only the second week's class is left.
    assert [event.summary for event in events] == ["Clase: Redes"]
    assert events[0].start == datetime(2026, 11, 25, 11, 0)
