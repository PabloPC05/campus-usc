"""`--fresco` is strict, and every `--json` answer can say how old it is.

``--fresco`` means "ask the Campus now": a screen either shows what it just answered or
explains why it could not, and never quietly falls back to yesterday's file. Programs
read the same ``meta`` header from every command, so age, staleness and errors do not
have to be guessed from the payload.
"""

from __future__ import annotations

import json
import time
from datetime import datetime, timedelta

import pytest

from campus_usc import app, plano, sources, store, style

NOW = datetime.now()


def _event(name: str, days: float, cmid: int) -> dict:
    when = (NOW + timedelta(days=days)).astimezone().isoformat()
    return {
        "event_id": cmid + 5000,
        "name": f"{name} pendente de entrega",
        "description": "Entrega o informe.",
        "event_type": "due",
        "module": "assign",
        "course_id": 301,
        "course_name": "Redes [G0000001]",
        "starts_at": when,
        "sort_at": when,
        "url": f"https://cv.usc.es/mod/assign/view.php?id={cmid}",
        "action_name": "Engadir entrega",
        "actionable": True,
        "content_is_untrusted": True,
    }


EVENTS = [_event("Práctica 1", 3, 1001), _event("Práctica 2", 7, 1002)]


def _age(key: str, seconds: float) -> None:
    """Make the cached answer look as if it had been fetched ``seconds`` ago."""

    folder = store.account_dir()
    assert folder is not None  # the fixture logged in as an invented account
    path = folder / f"{key}.json"
    entry = json.loads(path.read_text(encoding="utf-8"))
    entry["saved_at"] = time.time() - seconds
    path.write_text(json.dumps(entry), encoding="utf-8")


@pytest.fixture(autouse=True)
def _cache(monkeypatch):
    monkeypatch.setenv("COLUMNS", "100")
    monkeypatch.delenv("CAMPUS_PLANO", raising=False)
    monkeypatch.setattr(
        sources,
        "fetch_now",
        lambda keys, quiet=False: {key: sources.Result(key, error="sin red") for key in keys},
    )
    style.caps.reset()
    store.write("pendientes", EVENTS)
    store.write("perfil", {"fullname": "Ana Proba"})
    yield
    style.caps.reset()


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as exit_info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(exit_info.value.code or 0), captured.out, captured.err


def test_without_fresco_old_data_is_shown_with_its_warning(capsys):
    """Offline or logged out: what is on disk beats an empty screen (unchanged)."""

    _age("pendientes", sources.SOURCES["pendientes"].max_stale + 60)
    code, output, _error = _run(capsys, "entregas")
    assert code == 0
    assert "Práctica 1" in output and "sin red" in output  # the footer says what failed


def test_fresco_never_serves_what_is_on_disk(capsys):
    """`--fresco` is strict: no data, the error, and a failing exit code."""

    _age("pendientes", sources.SOURCES["pendientes"].max_stale + 60)
    code, output, _error = _run(capsys, "entregas", "--fresco")
    assert code == 1
    assert "Práctica 1" not in output
    assert "sin red" in output


def test_fresco_ignores_even_a_fresh_cache(capsys):
    """A hit in the cache is not an answer when freshness was demanded."""

    called: list[list[str]] = []

    def fetch(keys, quiet=False):  # noqa: ARG001 - the fake engine only records
        called.append(list(keys))
        return {key: sources.Result(key, [EVENTS[0]], 0.0) for key in keys}

    from campus_usc import sources as real  # the same module, patched below

    real.fetch_now = fetch  # type: ignore[assignment]
    try:
        code, output, _ = _run(capsys, "entregas", "--fresco", "--plano")
    finally:
        real.fetch_now = lambda keys, quiet=False: {
            key: sources.Result(key, error="sin red") for key in keys
        }
    assert code == 0 and called == [["pendientes"]]
    assert "Práctica 1" in output


def test_json_without_meta_keeps_the_shape_it_always_had(capsys):
    code, output, _ = _run(capsys, "entregas", "--json")
    assert code == 0
    payload = json.loads(output)
    assert isinstance(payload, list) and payload[0]["name"].startswith("Práctica 1")


def test_json_with_meta_carries_age_and_staleness(capsys):
    _age("pendientes", sources.SOURCES["pendientes"].ttl + 100)
    code, output, _ = _run(capsys, "entregas", "--json", "--meta")
    assert code == 0
    answer = json.loads(output)
    assert set(answer) == {"meta", "datos"}
    meta = answer["meta"]
    assert meta["ok"] is True and meta["strict"] is False
    assert meta["generated_at"]
    entry = meta["sources"]["pendientes"]
    assert entry["ok"] is True and entry["stale"] is True  # past its TTL, still shown
    assert entry["age_seconds"] >= sources.SOURCES["pendientes"].ttl
    assert entry["error"] is None and entry["refreshing"] is False
    assert answer["datos"][0]["name"].startswith("Práctica 1")


def test_json_with_meta_reports_a_failure_instead_of_hiding_it(capsys):
    _age("pendientes", sources.SOURCES["pendientes"].max_stale + 60)
    code, output, _ = _run(capsys, "entregas", "--json", "--fresco")
    assert code == 1
    answer = json.loads(output)
    assert answer["meta"]["ok"] is False and answer["meta"]["strict"] is True
    assert answer["meta"]["sources"]["pendientes"]["ok"] is False
    assert answer["meta"]["sources"]["pendientes"]["error"] == "sin red"
    assert answer["datos"] == []  # nothing from disk: strict mode has no data to show


def test_fresco_json_always_has_meta(capsys):
    """Strict freshness is useless without saying how old (or how failed) the answer is."""

    code, output, _ = _run(capsys, "entregas", "--fresco", "--json")
    assert code in {0, 1}
    assert set(json.loads(output)) == {"meta", "datos"}


def test_the_meta_header_is_the_same_object_for_every_command(capsys):
    shapes = []
    for argv in (["entregas", "--json", "--meta"], ["notificaciones", "--json", "--meta"]):
        _code, output, _e = _run(capsys, *argv)
        meta = json.loads(output)["meta"]
        shapes.append(sorted(meta))
    assert (
        shapes[0]
        == shapes[1]
        == sorted(["ok", "strict", "generated_at", "error", "identity_error", "sources"])
    )


def test_a_truncated_list_says_so(capsys):
    """200 events is Moodle's ceiling: the screen warns instead of pretending."""

    store.write("pendientes", [_event(f"Tarea {n}", 1, 1000 + n) for n in range(200)])
    code, output, _ = _run(capsys, "entregas")
    assert code == 0
    assert str(sources.EVENT_LIMIT) in output

    code, output, error = _run(capsys, "entregas", "--plano")
    assert code == 0
    assert "hay más" in error


def test_meta_flags_a_truncated_list(capsys):
    store.write("pendientes", [_event(f"Tarea {n}", 1, 1000 + n) for n in range(200)])
    _code, output, _ = _run(capsys, "entregas", "--json", "--meta")
    assert json.loads(output)["meta"]["sources"]["pendientes"]["truncated"] is True


def test_plano_and_json_agree_on_the_number_of_items(capsys):
    """No silent truncation: both shapes carry everything the cache holds."""

    _code, output, _ = _run(capsys, "entregas", "--json")
    as_json = len(json.loads(output))
    _code, output, _ = _run(capsys, "entregas", "--plano")
    rows = [line for line in output.splitlines() if line and not line.startswith("#")]
    assert as_json == len(rows) == len(EVENTS)


def test_wants_meta_reads_the_flag_the_environment_and_strict_mode(monkeypatch):
    monkeypatch.delenv(plano.META_ENV, raising=False)

    class Args:
        def __init__(self, **values: bool) -> None:
            self.__dict__.update(values)

    assert plano.wants_meta(Args(meta=True)) is True
    assert plano.wants_meta(Args(fresco=True)) is True
    assert plano.wants_meta(Args()) is False
    monkeypatch.setenv(plano.META_ENV, "1")
    assert plano.wants_meta(Args()) is True
