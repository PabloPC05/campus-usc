"""Fictional fixtures. Every course, name and date here is invented.

The prototype must be testable without the Campus, so this file is the whole data set: two
synthetic students, three invented subjects, fixed timestamps. Nothing is copied from a real
student, a real course or a real enrolment, and the URLs point at ``.invalid`` on purpose so
that a copy of this data can never resolve to anything.

The shapes are the ones the engine already normalises (``campus_usc_core.domain``), so the
simulated provider is a data source for the real shapes instead of a parallel model.
"""

from __future__ import annotations

from typing import Any

# Fixed instants, so a test can assert on them and two runs agree.
TERM_START = 1_767_225_600  # 2026-01-01T00:00:00Z
TERM_END = 1_780_000_000  # 2026-05-28, the end of the invented term
FIRST_EVENT = 1_770_000_000
SECOND_EVENT = 1_771_000_000

ALFA = "prc_alfa"
BETA = "prc_beta"

PRINCIPALS: dict[str, str] = {
    ALFA: "Estudiante Ficticio Alfa",
    BETA: "Estudiante Ficticio Beta",
}

# Two students with *disjoint* subjects, and one subject id that is deliberately close to
# the other student's (9102 vs 9202) so that an isolation test fails loudly if a course id
# leaks across principals.
_DATASETS: dict[str, dict[str, Any]] = {
    ALFA: {
        "courses": [
            {
                "id": 9101,
                "shortname": "FIC-A1",
                "fullname": "Asignatura Ficticia Alfa 1",
                "viewurl": "https://campus.invalid/curso/9101",
                "startdate": TERM_START,
                "enddate": TERM_END,
                "visible": True,
            },
            {
                "id": 9102,
                "shortname": "FIC-A2",
                "fullname": "Asignatura Ficticia Alfa 2",
                "viewurl": "https://campus.invalid/curso/9102",
                "startdate": TERM_START,
                "enddate": TERM_END,
                "visible": True,
            },
        ],
        "contents": {
            9101: {
                "sections": [
                    {
                        "id": 1,
                        "name": "Tema ficticio 1",
                        "modules": [
                            {
                                "id": 910_101,
                                "name": "Apunte ficticio alfa",
                                "modname": "resource",
                                "url": "https://campus.invalid/mod/resource/910101",
                            }
                        ],
                    }
                ]
            },
            9102: {
                "sections": [
                    {
                        "id": 1,
                        "name": "Tema ficticio 2",
                        "modules": [
                            {
                                "id": 910_201,
                                "name": "Tarea ficticia alfa",
                                "modname": "assign",
                                "url": "https://campus.invalid/mod/assign/910201",
                            }
                        ],
                    }
                ]
            },
        },
        "events": [
            {
                "id": 501,
                "name": "Entrega ficticia alfa",
                "description": "Enunciado inventado",
                "eventtype": "due",
                "modulename": "assign",
                "courseid": 9102,
                "timestart": SECOND_EVENT,
                "url": "https://campus.invalid/mod/assign/910201",
            },
            {
                "id": 500,
                "name": "Clase ficticia alfa",
                "description": "",
                "eventtype": "course",
                "modulename": "course",
                "courseid": 9101,
                "timestart": FIRST_EVENT,
                "url": "https://campus.invalid/curso/9101",
            },
        ],
    },
    BETA: {
        "courses": [
            {
                "id": 9201,
                "shortname": "FIC-B1",
                "fullname": "Asignatura Ficticia Beta 1",
                "viewurl": "https://campus.invalid/curso/9201",
                "startdate": TERM_START,
                "enddate": TERM_END,
                "visible": True,
            }
        ],
        "contents": {
            9201: {
                "sections": [
                    {
                        "id": 1,
                        "name": "Tema ficticio beta",
                        "modules": [
                            {
                                "id": 920_101,
                                "name": "Apunte ficticio beta",
                                "modname": "resource",
                                "url": "https://campus.invalid/mod/resource/920101",
                            }
                        ],
                    }
                ]
            }
        },
        "events": [
            {
                "id": 601,
                "name": "Entrega ficticia beta",
                "description": "Enunciado inventado",
                "eventtype": "due",
                "modulename": "assign",
                "courseid": 9201,
                "timestart": SECOND_EVENT,
                "url": "https://campus.invalid/mod/assign/920101",
            }
        ],
    },
}


def dataset(principal_id: str) -> dict[str, Any]:
    """The fixture set for one principal, or a ``KeyError`` — never somebody else's."""

    return _DATASETS[principal_id]


def known_principal_ids() -> tuple[str, ...]:
    return tuple(_DATASETS)
