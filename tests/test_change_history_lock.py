"""Two MCP instances saving snapshots for the same account: both survive.

``change_history.save`` now does load-remembered-write inside one per-account lock, so the second
snapshot of a session is not lost when another instance of the local server saves at the same
moment. Both children here are real processes started at the same time behind a file barrier, and
the barrier sits *outside* the lock on purpose: a barrier inside it would only measure the lock.
"""

from __future__ import annotations

import json
import os
import stat
import subprocess
import sys
import time
from pathlib import Path

import pytest
from campus_usc_core import change_history

SCOPE = "u123"

_SAVE = """
import os
import sys
import time
from pathlib import Path

from campus_usc_core import change_history

go = Path(os.environ["SAVE_GO"])
stamp = float(os.environ["SAVE_STAMP"])
name = os.environ["SAVE_NAME"]

snapshot = {
    "tomado_en": stamp,
    "fuentes": ["contenidos/301"],
    "fallidas": [],
    "registros": {"contenidos/301": {"7001": [name, 1, "1234abcd", True]}},
}

deadline = time.monotonic() + 60
while not go.exists():  # both processes save at the same time, decided by a file
    if time.monotonic() > deadline:
        raise SystemExit("the barrier never opened")
    time.sleep(0.02)

print(change_history.save(os.environ["SAVE_SCOPE"], snapshot), flush=True)
"""

_HOLD = """
import os
import sys
import time
from pathlib import Path

from campus_usc_core import change_history, filelock

ready = Path(os.environ["SAVE_READY"])
go = Path(os.environ["SAVE_GO"])

with filelock.exclusive(change_history.lock_for(os.environ["SAVE_SCOPE"])) as acquired:
    ready.write_text("held" if acquired else "not-acquired", encoding="utf-8")
    deadline = time.monotonic() + 60
    while not go.exists():
        if time.monotonic() > deadline:
            raise SystemExit("the barrier never opened")
        time.sleep(0.02)
    print("held" if acquired else "not-acquired", flush=True)
"""


def _run(tmp_path: Path, name: str, body: str, **env: str) -> subprocess.Popen:
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    return subprocess.Popen(
        [sys.executable, str(script)],
        env={**os.environ, **env},
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


def _wait_for(path: Path, child: subprocess.Popen, seconds: float = 60.0) -> None:
    deadline = time.monotonic() + seconds
    while not path.exists():
        if child.poll() is not None:
            _, error = child.communicate()
            pytest.fail(f"the child stopped before the barrier:\n{error}")
        if time.monotonic() > deadline:
            child.kill()
            pytest.fail("the child never reached the barrier")
        time.sleep(0.02)


def test_two_processes_saving_at_once_both_survive(tmp_path):
    go = tmp_path / "go"
    children = [
        _run(
            tmp_path,
            f"child{index}",
            _SAVE,
            SAVE_GO=str(go),
            SAVE_STAMP=str(1_700_000_000 + index),
            SAVE_NAME=f"Tema {index}",
            SAVE_SCOPE=SCOPE,
        )
        for index in range(2)
    ]
    go.write_text("go", encoding="utf-8")
    outputs = []
    try:
        for child in children:
            output, error = child.communicate(timeout=120)
            assert child.returncode == 0, error
            outputs.append(output.strip())
    finally:
        for child in children:
            if child.poll() is None:
                child.kill()
                child.wait()

    # Whoever went first kept one snapshot, the other kept two: neither write was lost.
    assert sorted(outputs) == ["1", "2"]
    kept = change_history.load(SCOPE)
    assert len(kept) == 2  # neither write was lost
    names = sorted(
        item["registros"]["contenidos/301"]["7001"][0]  # the title, invented
        for item in kept
    )
    assert names == ["Tema 0", "Tema 1"]

    path = change_history.path_for(SCOPE)
    payload = json.loads(path.read_text(encoding="utf-8"))
    assert payload["v"] == change_history.FORMAT and payload["cuenta"] == SCOPE
    assert len(payload["instantaneas"]) == 2  # valid JSON, not two writers' half-files
    if os.name != "nt":  # on Windows chmod only moves the read-only bit (see docs)
        assert stat.S_IMODE(path.stat().st_mode) == 0o600
        assert stat.S_IMODE(path.parent.stat().st_mode) == 0o700


def test_save_writes_nothing_when_another_process_holds_the_account_lock(tmp_path, monkeypatch):
    monkeypatch.setattr(change_history, "_LOCK_TIMEOUT_SECONDS", 0.1)
    ready = tmp_path / "ready"
    go = tmp_path / "go"
    path = change_history.path_for(SCOPE)

    child = _run(
        tmp_path, "holder", _HOLD, SAVE_READY=str(ready), SAVE_GO=str(go), SAVE_SCOPE=SCOPE
    )
    try:
        _wait_for(ready, child)
        assert ready.read_text(encoding="utf-8") == "held"
        snapshot = {
            "tomado_en": 1_700_000_000.0,
            "fuentes": ["contenidos/301"],
            "fallidas": [],
            "registros": {"contenidos/301": {"7001": ["Tema 1", 1, "1234abcd", True]}},
        }
        assert change_history.save(SCOPE, snapshot) == 0  # fail closed: nothing written
        assert not path.exists()
    finally:
        go.write_text("go", encoding="utf-8")
        child.communicate(timeout=120)
        if child.poll() is None:
            child.kill()
            child.wait()

    # Released: the same save now lands, which is what makes the zero above the lock.
    assert change_history.save(SCOPE, snapshot) == 1
    assert len(change_history.load(SCOPE)) == 1
