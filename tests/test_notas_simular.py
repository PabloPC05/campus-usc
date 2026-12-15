"""`campus notas <curso> --simular`: your weights and guesses, and what is still needed.

Invented data, read from the cache. The Campus is never asked for anything: the fixture's
``fetch_now`` fails if a simulation touches it.
"""

from __future__ import annotations

import json

import pytest

from campus_usc import app, plano, sources, store, style

YEAR = sources.academic_year()
COURSES = [
    {"id": 301, "full_name": f"Redes [G0000001] [{YEAR}]"},
    {"id": 302, "full_name": f"Intelixencia Artificial [G0000002] [{YEAR}]"},
]
REPORT = {
    "course_name": "Redes",
    "items": [
        {
            "kind": "category",
            "level": 1,
            "name": "Redes",
            "module": None,
            "url": None,
            "weight": None,
            "grade": "7,5",
            "range": "0–10",
            "percentage": None,
            "feedback": None,
            "contribution": None,
        },
        {
            "kind": "category",
            "level": 2,
            "name": "Prácticas",
            "module": None,
            "url": None,
            "weight": "30",
            "grade": "8,0",
            "range": "0–10",
            "percentage": "40",
            "feedback": None,
            "contribution": "2,40",
        },
        {
            "kind": "item",
            "level": 2,
            "name": "Práctica 1",
            "module": "Tarefa",
            "url": "https://cv.usc.es/mod/assign/view.php?id=1",
            "weight": "15",
            "grade": "9,0",
            "range": "0–10",
            "percentage": "20",
            "feedback": "Moi ben.",
            "contribution": "1,80",
        },
        {
            "kind": "total",
            "level": 1,
            "name": "Total do curso",
            "module": None,
            "url": None,
            "weight": None,
            "grade": "7,5",
            "range": "0–10",
            "percentage": None,
            "feedback": None,
            "contribution": None,
        },
    ],
    "course_total": "7,5",
    "content_is_untrusted": True,
}


def _no_network(*_args, **_kwargs):
    raise AssertionError("la simulación no puede pedir nada al Campus")


@pytest.fixture(autouse=True)
def _cache(monkeypatch):
    monkeypatch.setenv("NO_COLOR", "1")
    monkeypatch.setenv("COLUMNS", "100")
    monkeypatch.delenv("CAMPUS_PLANO", raising=False)
    monkeypatch.setattr(sources, "fetch_now", _no_network)
    style.caps.reset()
    store.write("cursos", COURSES)
    store.write("perfil", {"fullname": "Ana Proba"})
    store.write(
        "notas",
        {
            "courses": [
                {"course_id": 301, "course_name": "Redes", "grade": "7,5"},
                {"course_id": 302, "course_name": "Intelixencia Artificial", "grade": "-"},
            ]
        },
    )
    store.write("notas/301", REPORT)


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as exit_info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(exit_info.value.code or 0), captured.out, captured.err


def _simulate(capsys, *extra: str) -> tuple[int, str, str]:
    return _run(
        capsys,
        "notas",
        "redes",
        "--simular",
        "--peso",
        "Prácticas=30",
        "--peso",
        "Exame=70",
        "--nota",
        "Prácticas=8",
        *extra,
    )


# --- the screen -----------------------------------------------------------------------------


def test_the_simulation_lists_the_parts_what_they_add_up_to_and_what_is_still_needed(capsys):
    code, output, err = _simulate(capsys)
    assert code == 0 and err == ""
    text = " ".join(output.split())
    assert "Simulación" in text and "no una nota oficial" in text
    assert "Prácticas" in output and "Exame" in output
    assert "30 %" in text and "70 %" in text and "2,40" in text
    assert "necesitas 3,72 o más en lo pendiente" in text
    assert "Peso: 30 % con nota" in text


def test_the_screen_says_the_assumptions_the_sources_and_the_limits(capsys):
    _, output, _ = _simulate(capsys)
    text = " ".join(output.split())
    assert "Supuestos: cada parte aporta peso × nota / 100" in text
    assert "Fuentes: los pesos y las notas los escribes tú" in text
    assert "nada del Campus" in text
    assert "Límites: no es tu nota oficial" in text


def test_it_never_promises_that_the_subject_is_passed(capsys):
    for args in ((), ("--plano",), ("--json",)):
        _, output, _ = _simulate(capsys, *args)
        assert "aprobad" not in output.lower()
        assert "suspens" not in output.lower()


def test_a_minimum_that_binds_is_named_so_no_one_rounds_it_away(capsys):
    code, output, _ = _run(
        capsys,
        "notas",
        "redes",
        "--simular",
        "--peso",
        "A=70",
        "--peso",
        "Exame=30",
        "--nota",
        "A=6",
        "--minimo",
        "Exame=4.5",
    )
    text = " ".join(output.split())
    assert code == 0 and "Manda tu mínimo de «Exame» (4,50)" in text
    assert "sin él bastaría con 2,67" in text


def test_a_grade_below_its_minimum_is_warned(capsys):
    code, output, _ = _run(
        capsys,
        "notas",
        "redes",
        "--simular",
        "--peso",
        "A=100",
        "--nota",
        "A=7",
        "--minimo",
        "A=8",
    )
    text = " ".join(output.split())
    assert code == 0 and "no llega: 7,00 < 8,00" in text
    assert "La media sola no decidiría" in text


def test_an_impossible_target_is_explained_and_the_command_still_succeeds(capsys):
    argv = (
        "notas",
        "redes",
        "--simular",
        "--peso",
        "A=10",
        "--peso",
        "B=90",
        "--nota",
        "A=0",
        "--objetivo",
        "9.5",
    )
    code, output, err = _run(capsys, *argv)
    text = " ".join(output.split())
    assert code == 0 and err == ""
    assert "Imposible con estos pesos" in text
    assert "9,00" in text and "9,50" in text
    _, plain, _ = _run(capsys, *argv, "--plano")
    assert any(line.startswith("# imposible") for line in plain.splitlines())


def test_the_flags_alone_already_mean_a_simulation(capsys):
    code, output, _ = _run(capsys, "notas", "redes", "--peso", "A=100", "--nota", "A=7")
    assert code == 0 and "Media ponderada: 7,00 / 10,00" in " ".join(output.split())


def test_a_part_already_secured_needs_nothing_from_the_rest(capsys):
    code, output, _ = _run(
        capsys,
        "notas",
        "redes",
        "--simular",
        "--peso",
        "A=80",
        "--peso",
        "B=20",
        "--nota",
        "A=9",
    )
    assert code == 0 and "está asegurado" in " ".join(output.split())


# --- for programs and agents -----------------------------------------------------------------


def test_plain_output_is_one_row_per_part_after_the_untrusted_line(capsys):
    code, output, err = _simulate(capsys, "--plano")
    lines = output.splitlines()
    assert code == 0 and err == ""
    assert lines[0] == plano.UNTRUSTED and "\x1b" not in output
    assert "Cualificacións" not in output  # no block, no navbar
    rows = [line.split("\t") for line in lines[1:]]
    parts = [row for row in rows if row[0] == "parte"]
    assert parts[0][1:5] == ["Prácticas", "30", "8,00", "2,40"]
    assert parts[1][1:5] == ["Exame", "70", "–", "–"]
    single = {row[0]: row[1:] for row in rows if row[0] != "parte"}
    assert single["estado"] == ["alcanzable"]
    assert single["necesaria"] == ["3,72"]
    assert single["objetivo"] == ["5,00"]
    assert single["puntos"] == ["2,40"]
    assert single["maxima"] == ["9,40"]
    weights = {row[1]: row[2] for row in rows if row[0] == "peso"}
    assert weights == {"con_nota": "30", "pendiente": "70"}


def test_the_environment_variable_also_gives_the_plain_shape(monkeypatch, capsys):
    monkeypatch.setenv("CAMPUS_PLANO", "1")
    code, output, _ = _simulate(capsys)
    assert code == 0 and output.splitlines()[0] == plano.UNTRUSTED


def test_json_says_the_same_in_one_line_and_with_numbers(capsys):
    code, output, err = _simulate(capsys, "--json")
    assert code == 0 and err == ""
    payload = json.loads(output)
    assert payload["tipo"] == "simulacion_notas"
    assert payload["curso"] == {"id": 301, "nombre": "Redes"}
    assert payload["content_is_untrusted"] is True
    assert payload["estado"] == "alcanzable"
    assert payload["necesaria"] == 3.72 and payload["necesaria_por_la_media"] == 3.72
    assert payload["puntos_con_nota"] == 2.4 and payload["maxima"] == 9.4
    assert payload["media"] is None and payload["alcanza_objetivo"] is None
    assert [part["nombre"] for part in payload["partes"]] == ["Prácticas", "Exame"]
    assert payload["partes"][1]["pendiente"] is True
    assert payload["partes"][1]["nota"] is None
    assert payload["supuestos"] and payload["fuentes"] and payload["limites"]


def test_json_completo_is_the_same_payload_indented(capsys):
    _, lean, _ = _simulate(capsys, "--json")
    _, full, _ = _simulate(capsys, "--json", "--completo")
    assert json.loads(full) == json.loads(lean)
    assert "\n" in full.strip()


def test_json_wins_over_plano(capsys):
    _, output, _ = _simulate(capsys, "--json", "--plano")
    assert json.loads(output)["estado"] == "alcanzable"


def test_nothing_is_fetched_from_the_campus(monkeypatch, capsys):
    asked: list[list[str]] = []

    def recorder(keys, quiet=False):
        asked.append(list(keys))
        return {}

    monkeypatch.setattr(sources, "fetch_now", recorder)
    code, _, _ = _simulate(capsys)
    assert code == 0 and asked == []


# --- what is not valid, and where it goes ----------------------------------------------------


@pytest.mark.parametrize(
    ("argv", "mensaje"),
    [
        (("notas", "redes", "--simular", "--peso", "A=60"), "100"),
        (("notas", "redes", "--simular"), "ninguna parte"),
        (("notas", "redes", "--simular", "--peso", "A"), "nombre=valor"),
        (("notas", "redes", "--simular", "--peso", "B=100", "--nota", "A=7"), "no tiene peso"),
        (("notas", "redes", "--simular", "--peso", "A=100", "--nota", "A=11"), "escala"),
        (("notas", "redes", "--simular", "--peso", "A=100", "--objetivo", "11"), "objetivo"),
        (("notas", "redes", "--simular", "--peso", "A=100", "--decimales", "9"), "decimales"),
        (("notas", "redes", "--simular", "--peso", "A=100", "--minimo", "A=0"), "mínimo"),
        (("notas", "--simular", "--peso", "A=100"), "necesita la asignatura"),
    ],
)
def test_bad_input_goes_to_stderr_and_never_to_stdout(capsys, argv, mensaje):
    code, output, err = _run(capsys, *argv)
    assert code == 1 and output == ""
    assert mensaje in err


def test_an_unknown_course_is_reported_as_always(capsys):
    code, output, err = _run(capsys, "notas", "pepito", "--simular", "--peso", "A=100")
    assert code == 1 and output == "" and err.strip()


# --- the normal screen does not change -------------------------------------------------------


def test_the_course_report_still_works_and_says_nothing_about_simulating(capsys):
    code, output, _ = _run(capsys, "notas", "redes")
    text = " ".join(output.split())
    assert code == 0 and "Total do curso 7,5 / 10" in text
    assert "Práctica 1" in output and "Moi ben." in text
    assert "Simulación" not in output and "Supuestos:" not in output


def test_the_overview_still_works(capsys):
    code, output, _ = _run(capsys, "notas")
    text = " ".join(output.split())
    assert code == 0 and "Cualificacións" in output and "7,5" in text
    assert "Simulación" not in output
    assert "ia" in output


def test_the_normal_plain_output_still_starts_with_the_total(capsys):
    code, output, _ = _run(capsys, "notas", "redes", "--plano")
    assert code == 0 and output.splitlines()[0] == plano.UNTRUSTED
    assert output.splitlines()[1] == "total\tcurso\t7,5"
