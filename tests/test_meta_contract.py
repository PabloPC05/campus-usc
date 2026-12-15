"""The `--meta` header is one contract, and every JSON answer carries it — errors included.

A program (or an agent) that reads ``campus … --json --meta`` must not have to know which
command it called: the answer is always ``{"meta": …, "datos": …}``, ``meta`` always has the
same five keys, and a command that fails still answers with ``ok: false`` and the reason
instead of an empty stdout. Without ``--meta`` nothing changes: the payload keeps the shape
it always had.
"""

from __future__ import annotations

import inspect
import json

import pytest

from campus_usc import app, plano, sources, store, views
from campus_usc.style import caps

META_KEYS = sorted(["ok", "strict", "generated_at", "error", "identity_error", "sources"])

COURSE = {"id": 301, "full_name": "Redes [G0000001]", "short_name": "Redes"}

# Synthetic answers for every screen: invented ids, invented names, no real account.
FIXTURES = {
    "perfil": {"fullname": "Ana Proba", "user_id": 4242},
    "cursos": [COURSE],
    "pendientes": [
        {
            "event_id": 6001,
            "name": "Práctica 1 pendente de entrega",
            "event_type": "due",
            "module": "assign",
            "course_id": 301,
            "course_name": "Redes [G0000001]",
            "sort_at": "2026-12-01T01:59:00+01:00",
            "url": "https://cv.usc.es/mod/assign/view.php?id=1001",
            "actionable": True,
        }
    ],
    "notificaciones": {
        "unread": 1,
        "items": [
            {
                "id": 501,
                "subject": "Nova cualificación en Redes",
                "component": "mod_assign",
                "timecreated": 1_790_000_000,
                "read": False,
                "text": "Tes unha nova cualificación.",
            }
        ],
    },
    "notas": {"courses": [{"id": 301, "full_name": "Redes", "grades": []}]},
    "mensajes": [{"id": 11, "name": "Berta Proba", "last_message": "Ola"}],
    "cuestionarios": [{"id": 21, "name": "Test 1", "course_name": "Redes"}],
    "contenidos/301": {"sections": [{"name": "Tema 1", "items": []}]},
    "avisos": [{"id": 31, "subject": "Aviso", "course_name": "Redes"}],
}

# Every command that answers in JSON, with the smallest arguments it needs. Installed
# modules (`horario`, `hoy`…) have their own tests and are not loaded here.
CASES = [
    ["inicio"],
    ["entregas"],
    ["pendientes"],
    ["notas"],
    ["expediente"],
    ["avisos"],
    ["foros", "301"],
    ["mensajes"],
    ["cuestionarios"],
    ["notificaciones"],
    ["cursos"],
    ["curso", "301"],
    ["calendario"],
    ["materiales", "301"],
    ["buscar", "sockets"],
    ["abrir", "1"],
    ["debate", "301"],
    ["entregar"],
]

# Commands whose answer depends on what earlier runs left behind. `cambios` writes a snapshot,
# so two runs in a row do not see the same state and cannot be compared here; its envelope is
# checked in `tests/test_cambios.py`, where a first run serves as the baseline.
STATEFUL = {"cambios"}


@pytest.fixture(autouse=True)
def _offline(monkeypatch):
    """No network: the answers come from the cached synthetic fixtures."""

    monkeypatch.setenv("COLUMNS", "100")
    monkeypatch.delenv("CAMPUS_PLANO", raising=False)
    monkeypatch.delenv(plano.META_ENV, raising=False)
    monkeypatch.setattr(
        sources,
        "fetch_now",
        lambda keys, quiet=False: {key: sources.Result(key, error="sin red") for key in keys},
    )
    for key, value in FIXTURES.items():
        store.write(key, value)
    caps.reset()
    yield
    caps.reset()


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as exit_info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(exit_info.value.code or 0), captured.out, captured.err


def _without_seconds(text: str) -> str:
    """The footer says how long it took: that is the only part two runs may disagree on."""

    return "\n".join(line.split(" · ")[0] if " s" in line else line for line in text.splitlines())


def _json_capable_commands() -> set[str]:
    """Commands whose view prints JSON (it calls ``show`` or ``emit_json``)."""

    from campus_usc import modulos

    names: set[str] = set()
    for command in app._commands():  # noqa: SLF001 - the CLI's own registry
        module = inspect.getmodule(command.run)
        if module is None:
            continue
        if any(item.name == command.name for item in modulos.commands()):  # its own tests
            continue
        try:
            text = inspect.getsource(command.run)  # the screen itself, not its neighbours
        except (OSError, TypeError):
            continue
        if "emit_json(" in text or "show(" in text:
            names.add(command.name)
    return names


def test_the_table_covers_every_json_command():
    """A new JSON screen has to be registered here, or the contract is not checked for it."""

    covered = {case[0] for case in CASES} | STATEFUL
    assert _json_capable_commands() - covered == set()


@pytest.mark.parametrize("argv", CASES, ids=lambda case: "_".join(case))
def test_without_meta_the_payload_keeps_its_shape(capsys, argv):
    _code, output, _error = _run(capsys, *argv, "--json")
    if not output.strip():
        pytest.skip("este comando no responde con JSON propio (solo escribe en stderr)")
    payload = json.loads(output)
    assert not isinstance(payload, dict) or "meta" not in payload  # nunca el sobre por sorpresa


@pytest.mark.parametrize("argv", CASES, ids=lambda case: "_".join(case))
def test_meta_wraps_the_same_payload_in_one_envelope(capsys, argv):
    code_plain, plain, _e = _run(capsys, *argv, "--json")
    code_meta, wrapped, _e = _run(capsys, *argv, "--json", "--meta")

    assert code_meta == code_plain  # the header does not change the outcome
    answer = json.loads(wrapped)
    assert sorted(answer) == ["datos", "meta"]
    assert sorted(answer["meta"]) == META_KEYS
    assert answer["meta"]["strict"] is False
    assert answer["meta"]["generated_at"]
    if plain.strip():  # the same data, only re-wrapped: no field lost or renamed
        assert answer["datos"] == json.loads(plain)
    else:  # nothing to say: the failure is the answer, and it says why
        assert answer["meta"]["ok"] is False
        assert answer["meta"]["error"]
        assert answer["datos"] is None


def test_a_command_that_only_explains_itself_still_answers_in_json(capsys):
    """A screen that cannot even start says why on stderr *and* in the envelope."""

    code, output, error = _run(capsys, "notificaciones", "--marcar-leida", "--json", "--meta")
    assert code == 1 and error.strip()  # the person reads it on stderr
    answer = json.loads(output)
    assert answer["meta"]["ok"] is False
    assert answer["meta"]["error"]  # a program reads the same reason here
    assert answer["datos"] is None


def test_fresco_implies_meta_and_strict(capsys):
    _code, output, _e = _run(capsys, "entregas", "--json", "--fresco")
    answer = json.loads(output)
    assert sorted(answer) == ["datos", "meta"]
    assert answer["meta"]["strict"] is True
    assert answer["meta"]["ok"] is False  # offline and strict: it must say so
    assert answer["meta"]["sources"]["pendientes"]["error"] == "sin red"


def test_the_environment_turns_the_header_on_for_programs(capsys, monkeypatch):
    monkeypatch.setenv(plano.META_ENV, "1")
    _code, output, _e = _run(capsys, "entregas", "--json")
    assert sorted(json.loads(output)) == ["datos", "meta"]


def test_meta_never_changes_the_text_output(capsys):
    """`--meta` is a JSON option: the text screens are byte for byte the same."""

    _code, without, _e = _run(capsys, "entregas", "--sin-color")
    _code, with_meta, _e = _run(capsys, "entregas", "--sin-color", "--meta")
    assert _without_seconds(without) == _without_seconds(with_meta)  # only the clock differs
    assert without.strip()


def test_a_write_command_answers_with_the_same_envelope(capsys):
    """The write screens (`entregar`, `retirar`) use `write_metadata`: same keys, no sources."""

    class Args:
        json = True
        meta = True
        fresco = False

    views.emit_json(Args(), {"ok": True, "submitted": 3}, ok=True)
    answer = json.loads(capsys.readouterr().out)
    assert sorted(answer) == ["datos", "meta"]
    assert sorted(answer["meta"]) == META_KEYS
    assert answer["meta"]["ok"] is True
    assert answer["meta"]["sources"] == {}
    assert answer["datos"] == {"ok": True, "submitted": 3}
