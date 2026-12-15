"""One cache root, one lock: two processes appending cannot lose each other's update.

The residual risk this closes (``docs/CONSOLIDACION-LOCAL.md``, «Riesgo residual» 1) was a lost
update, not corruption: two live instances —Claude Desktop and ChatGPT Desktop talking to the
same local server— read the same history and the second write erased the first. Every test here
uses real processes (``sys.executable``) and a file barrier, never a sleep as synchronisation, so
the interleaving is decided by the files instead of by luck.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from pathlib import Path

import pytest

from campus_usc import store

WORKERS = 4
PER_WORKER = 5


# --- the child processes ---------------------------------------------------------------


def _script(tmp_path: Path, body: str) -> Path:
    path = tmp_path / "child.py"
    path.write_text(body, encoding="utf-8")
    return path


def _run(script: Path, **env: str) -> subprocess.Popen:
    return subprocess.Popen(
        [sys.executable, str(script)],
        env={**os.environ, **env},
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


def _wait_for(paths: list[Path], children: list[subprocess.Popen], seconds: float = 60.0) -> None:
    """Wait until every child reached the barrier, saying so if one never does."""

    deadline = time.monotonic() + seconds
    while not all(path.exists() for path in paths):
        for child in children:
            if child.poll() is not None:
                _, error = child.communicate()
                pytest.fail(f"a worker stopped before the barrier:\n{error}")
        if time.monotonic() > deadline:
            for child in children:
                child.kill()
            pytest.fail("a worker never reached the barrier")
        time.sleep(0.02)


_APPEND = """
import os
import sys

from campus_usc import store

operation = store.operation()
if operation is None:
    print("no-operation", flush=True)
    sys.exit(4)

name = os.environ["WORKER"]
count = int(os.environ["COUNT"])


def mutate(current):
    entries = list(current or [])
    entries.append(name)
    return entries


print(sum(1 for _ in range(count) if store.update(operation, "historial", mutate)), flush=True)
"""

_APPEND_OLD_WAY = """
import os
import sys
import time
from pathlib import Path

from campus_usc import store

operation = store.operation()
if operation is None:
    print("no-operation", flush=True)
    sys.exit(4)

ready = Path(os.environ["WORKER_READY"])
go = Path(os.environ["WORKER_GO"])

cached = store.read_for(operation, "historial")
entries = list(cached[0] or []) if cached is not None else []
entries.append(os.environ["WORKER"])

ready.write_text("read", encoding="utf-8")
deadline = time.monotonic() + 60
while not go.exists():
    if time.monotonic() > deadline:
        raise SystemExit("the barrier never opened")
    time.sleep(0.02)

print(1 if store.publish(operation, "historial", entries) else 0, flush=True)
"""

_PUBLISH = """
import os
import sys
import time
from pathlib import Path

from campus_usc import store

ready = Path(os.environ["WORKER_READY"])
go = Path(os.environ["WORKER_GO"])

operation = store.operation()
if operation is None:
    print("no-operation", flush=True)
    sys.exit(4)

original = store._operation_holds


def paused(op):
    # Inside the store lock, before the identity is read again: the barrier is here, so the
    # other process changes the world while this one *holds* the lock and has not checked yet.
    ready.write_text("locked", encoding="utf-8")
    deadline = time.monotonic() + 60
    while not go.exists():
        if time.monotonic() > deadline:
            raise SystemExit("the barrier never opened")
        time.sleep(0.02)
    return original(op)


store._operation_holds = paused
print(store.publish(operation, "notas", {"total": "9,0"}), flush=True)
"""

_HOLD_LOCK = """
import os
import sys
import time
from pathlib import Path

from campus_usc_core import filelock
from campus_usc import store

ready = Path(os.environ["WORKER_READY"])
go = Path(os.environ["WORKER_GO"])

with filelock.exclusive(
    store.cache_dir() / "_store.lock", stale_seconds=60.0, timeout_seconds=10.0
) as acquired:
    ready.write_text("held" if acquired else "not-acquired", encoding="utf-8")
    deadline = time.monotonic() + 60
    while not go.exists():
        if time.monotonic() > deadline:
            raise SystemExit("the barrier never opened")
        time.sleep(0.02)
    print("held" if acquired else "not-acquired", flush=True)
"""


def _finish(children: list[subprocess.Popen]) -> list[str]:
    outputs = []
    for child in children:
        try:
            output, error = child.communicate(timeout=120)
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
        assert child.returncode == 0, error
        outputs.append(output.strip())
    return outputs


# --- the lost update ------------------------------------------------------------------


def test_updates_from_several_processes_are_not_lost(tmp_path):
    """N processes appending M entries each end up as N*M entries, not as the last one's M.

    On the old code —``store.read_for`` and then ``store.publish``, two separate steps— this test
    fails: the workers read the same history and the last write keeps only its own appends. The
    control test right below runs that same pattern and shows it deterministically, so this one
    cannot pass by accident.
    """

    store.learn_identity(101)
    script = _script(tmp_path, _APPEND)

    children = [_run(script, WORKER=f"w{index}", COUNT=str(PER_WORKER)) for index in range(WORKERS)]
    outputs = _finish(children)

    assert outputs == [str(PER_WORKER)] * WORKERS  # every update said it was stored
    operation = store.operation()
    cached = store.read_for(operation, "historial")
    assert cached is not None
    assert sorted(cached[0]) == sorted(
        f"w{index}" for index in range(WORKERS) for _ in range(PER_WORKER)
    )
    assert len(cached[0]) == WORKERS * PER_WORKER
    # ...and the file is valid JSON of one account, not a half-written mixture.
    path = store.account_dir() / "historial.json"
    assert json.loads(path.read_text(encoding="utf-8"))["v"] == store.FORMAT


def test_the_old_read_then_publish_pattern_loses_updates(tmp_path):
    """The control: the same harness, the old two-step pattern, and only one append survives.

    This is the failure the lock exists for, made deterministic: every worker reads the empty
    history and only then writes, so the last write wins and the rest disappear. If this test ever
    stopped losing entries, the lost-update test above would be measuring nothing.
    """

    store.learn_identity(101)
    script = _script(tmp_path, _APPEND_OLD_WAY)
    ready = [tmp_path / f"ready-{index}" for index in range(WORKERS)]
    go = tmp_path / "go"

    children = [
        _run(script, WORKER=f"w{index}", WORKER_READY=str(ready[index]), WORKER_GO=str(go))
        for index in range(WORKERS)
    ]
    _wait_for(ready, children)  # every worker has read the empty history
    go.write_text("go", encoding="utf-8")
    outputs = _finish(children)

    assert outputs == ["1"] * WORKERS  # each one believed it stored its entry
    cached = store.read_for(store.operation(), "historial")
    assert cached is not None
    assert len(cached[0]) == 1  # ...and all but one of them lost the update


# --- a log-out that lands inside the lock -----------------------------------------------


def test_publish_after_a_logout_in_another_process_writes_nothing_and_creates_no_folder(
    tmp_path, monkeypatch
):
    """The logout lands while the writer holds the lock: revalidating inside it is what saves it.

    ``store._LOCK_TIMEOUT_SECONDS`` is shortened here so the parent can also prove the writer
    really is inside the lock: its own write has to give up instead of waiting.
    """

    from campus_usc_core import session_state

    monkeypatch.setattr(store, "_LOCK_TIMEOUT_SECONDS", 0.1)
    store.learn_identity(101)
    operation = store.operation()
    assert operation is not None
    account = store.cache_dir() / operation.scope
    assert not account.exists()  # nothing has been written for this account yet

    script = _script(tmp_path, _PUBLISH)
    ready = tmp_path / "ready"
    go = tmp_path / "go"
    child = _run(script, WORKER_READY=str(ready), WORKER_GO=str(go))
    try:
        _wait_for([ready], [child])
        # The other process is inside the lock: ours cannot get in and writes nothing.
        assert store.publish(operation, "notas", {"total": "3,0"}) is False
        assert store.update(operation, "notas", lambda current: current) is False
        # ...and now the log-out of `campus salir` lands in another process's world.
        session_state.bump("session_ended")
        (store.cache_dir() / "_identity.json").unlink(missing_ok=True)
        go.write_text("go", encoding="utf-8")
        output, error = child.communicate(timeout=120)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()

    assert child.returncode == 0, error
    assert output.strip() == "False"  # the answer arrives, the cache is not written
    assert not account.exists()  # not even an empty folder for an account that is gone
    assert store.read("notas") is None


# --- the lock cannot be taken -----------------------------------------------------------


def test_nothing_is_written_when_another_process_holds_the_lock(tmp_path, monkeypatch):
    """Lock unavailable means no write at all: a silent bypass would be the bug back."""

    monkeypatch.setattr(store, "_LOCK_TIMEOUT_SECONDS", 0.1)
    store.learn_identity(101)
    operation = store.operation()
    assert operation is not None
    account = store.cache_dir() / operation.scope

    script = _script(tmp_path, _HOLD_LOCK)
    ready = tmp_path / "ready"
    go = tmp_path / "go"
    child = _run(script, WORKER_READY=str(ready), WORKER_GO=str(go))
    try:
        _wait_for([ready], [child])
        assert ready.read_text(encoding="utf-8") == "held"
        assert store.publish(operation, "notas", {"total": "9,0"}) is False
        assert store.update(operation, "historial", lambda current: ["algo"]) is False
        assert store.learn_identity(202) is False  # the identity write waits for the same lock
        assert store.forget_identity() is False  # ...and a log-out that did not happen says so
        assert not account.exists()
        assert store.identity()["scope"] == "u101"  # nothing was moved behind the holder's back
    finally:
        go.write_text("go", encoding="utf-8")  # let the child out even if a check failed
        child.communicate(timeout=120)
        if child.poll() is None:
            child.kill()
            child.wait()

    # Released: the very same write now lands, which is what makes the failures above the lock.
    assert store.publish(operation, "notas", {"total": "9,0"}) is True
    assert store.read("notas")[0] == {"total": "9,0"}


def test_clear_keeps_the_lock_the_identity_and_the_state():
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    root = store.cache_dir()
    (root / "_store.lock").write_text("{}", encoding="utf-8")  # as if another process had it

    assert store.clear() >= 1

    assert (root / "_store.lock").exists()
    assert (root / "_identity.json").exists()
    assert not (root / "u101" / "notas.json").exists()


def test_quarantine_never_treats_the_lock_as_an_answer():
    root = store.cache_dir()
    store.forget_identity()
    root.mkdir(parents=True, exist_ok=True)
    (root / "_store.lock").write_text("{}", encoding="utf-8")

    store.learn_identity(101)

    assert (root / "_store.lock").exists()  # not quarantined: it is not somebody's answer
    assert not (root / "_legacy-quarantine").exists()
