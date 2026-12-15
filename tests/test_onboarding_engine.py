"""The JSON line protocol a native window speaks: one command, one answer, no daemon.

These tests drive the engine in-process with fake capabilities (no window, no keyring, no
Campus) and, once, as a real subprocess, because a shell that gets the framing wrong is a shell
that hangs. Nothing here opens a browser or asks for a credential.
"""

from __future__ import annotations

import io
import json
import subprocess
import sys
from pathlib import Path

import pytest
from campus_usc_core.onboarding import engine
from campus_usc_core.onboarding.controller import Onboarding

REPO_ROOT = Path(__file__).resolve().parents[1]


def _capabilities(**overrides: object) -> dict[str, object]:
    base: dict[str, object] = {
        "window": True,
        "screen": True,
        "safari_exporter": False,
        "safari_allowed": False,
        "profile_remembers": False,
        "silent_retry_pending": False,
        "window_unavailable": "",
        "methods": ["browser_window", "silent_renewal"],
        "session": {"present": False, "credential": "none", "generation": {}},
    }
    base.update(overrides)
    return base


def _onboarding() -> Onboarding:
    return Onboarding(capabilities=_capabilities, require_keyring=False)


def test_a_state_command_answers_with_the_protocol_and_the_screen():
    lines = engine.handle(_onboarding(), {"command": "state"})
    assert len(lines) == 1
    payload = lines[0]
    assert payload["type"] == "state"
    assert payload["protocol"] == engine.PROTOCOL
    assert payload["state"]["campus_state"] == "disconnected"
    assert [row["id"] for row in payload["state"]["connections"]] == ["campus", "email"]
    assert payload["state"]["writes"]["enabled"] is False


@pytest.mark.parametrize(
    ("document", "code"),
    [
        ("no es un objeto", "not_an_object"),
        ({"command": "inventada"}, "unknown_command"),
        ({"command": ""}, "unknown_command"),
        ({}, "unknown_command"),
    ],
)
def test_a_bad_command_is_an_error_line_and_never_an_exception(document, code: str):
    lines = engine.handle(_onboarding(), document)
    assert lines == [
        {"type": "error", "code": code, "message": lines[0]["message"]},
    ]
    assert lines[0]["message"]  # a sentence, never a traceback


def test_quit_produces_no_line():
    assert engine.handle(_onboarding(), {"command": "quit"}) == []


def test_the_stream_writes_one_state_per_command_and_stops_at_quit():
    out = io.StringIO()
    code = engine.serve(
        _onboarding(),
        lines=['{"command": "state"}', "", "no-json", '{"command": "quit"}'],
        out=out,
        cancel_on_sigint=False,
    )
    assert code == 0
    payloads = [json.loads(line) for line in out.getvalue().splitlines()]
    assert [payload["type"] for payload in payloads] == ["state", "error"]
    assert payloads[0]["state"]["campus_state"] == "disconnected"
    assert payloads[1]["code"] == "invalid_json"


def test_the_stream_answers_a_second_command_after_the_first(monkeypatch):
    onboarding = _onboarding()
    out = io.StringIO()
    engine.serve(
        onboarding,
        lines=['{"command": "state"}', '{"command": "state"}', '{"command": "quit"}'],
        out=out,
        cancel_on_sigint=False,
    )
    assert len([line for line in out.getvalue().splitlines() if '"state"' in line]) == 2


def test_a_status_line_is_emitted_while_a_command_runs(monkeypatch):
    onboarding = _onboarding()

    async def fake_probe(settings: object) -> dict[str, str]:
        onboarding.set_status_sink(onboarding._on_status)  # what the engine wires
        onboarding._progress("Probando la cuenta recordada, sin abrir ventana…")
        return {"state": "connected", "identity": "Ada"}

    monkeypatch.setattr(onboarding, "_probe", fake_probe)
    monkeypatch.setattr(
        onboarding,
        "capabilities",
        lambda: _capabilities(session={"present": True, "credential": "keyring"}),
    )
    out = io.StringIO()
    engine.serve(
        onboarding,
        lines=['{"command": "check_session"}', '{"command": "quit"}'],
        out=out,
        cancel_on_sigint=False,
    )
    payloads = [json.loads(line) for line in out.getvalue().splitlines()]
    assert payloads[0]["type"] == "status"
    assert "Probando la cuenta" in payloads[0]["text"]
    assert payloads[-1]["type"] == "state"
    assert payloads[-1]["state"]["campus_state"] == "connected"


def test_a_second_command_while_one_runs_is_busy_and_not_a_second_ladder(monkeypatch):
    import queue
    import threading
    import time

    onboarding = _onboarding()
    started = threading.Event()
    release = threading.Event()
    calls: list[str] = []

    def blocking(name: str, **kwargs: object) -> dict[str, object]:
        calls.append(name)
        started.set()
        release.wait(5)
        return onboarding.state()

    monkeypatch.setattr(onboarding, "command", blocking)
    lines: queue.Queue[str] = queue.Queue()

    def producer() -> None:
        lines.put('{"command": "state"}')
        assert started.wait(5), "la primera orden no llegó a empezar"
        lines.put('{"command": "state"}')  # the one that must be refused
        time.sleep(0.05)
        release.set()
        lines.put('{"command": "quit"}')

    threading.Thread(target=producer, daemon=True).start()

    def reader():
        while True:
            item = lines.get()
            if item is None:
                return
            yield item
            if item == '{"command": "quit"}':
                return

    out = io.StringIO()
    engine.serve(onboarding, lines=reader(), out=out, cancel_on_sigint=False)
    payloads = [json.loads(line) for line in out.getvalue().splitlines()]
    assert calls == ["state"], calls
    assert [payload["type"] for payload in payloads] == ["error", "state"]
    assert payloads[0]["code"] == "busy"


def test_the_engine_runs_as_a_subprocess_and_exits_by_itself():
    completed = subprocess.run(
        [sys.executable, "-m", "campus_usc_core.onboarding.engine", "--once", "state"],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert completed.returncode == 0, completed.stderr
    payload = json.loads(completed.stdout.strip())
    assert payload["type"] == "state"
    assert payload["state"]["writes"]["enabled"] is False
    assert "MoodleSession=" not in completed.stdout


def test_an_unknown_command_on_a_real_pipe_is_one_json_line():
    completed = subprocess.run(
        [sys.executable, "-m", "campus_usc_core.onboarding.engine"],
        cwd=REPO_ROOT,
        input='{"command": "inventada"}\n{"command": "quit"}\n',
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert completed.returncode == 0, completed.stderr
    payloads = [json.loads(line) for line in completed.stdout.splitlines()]
    assert payloads == [
        {
            "type": "error",
            "code": "unknown_command",
            "message": "orden desconocida: inventada",
        }
    ]
