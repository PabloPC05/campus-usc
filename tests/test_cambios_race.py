"""«Cambios»: a snapshot is kept for the account that read it, or it is not kept at all.

The dangerous window is not the fetch: it is between deciding *whose* answers these are,
reading the kept history and writing the new one. A logout, another login on the same
computer or a swapped credential can land in the middle — in this process (a Tab, a
refresher) or in another one (the MCP server, `campus` in another window), because the
identity is a file, not an object.

Everything here interleaves those events at the exact point where a late freeze would have
written one account's snapshot into the next account's folder. The first tests move the
world from inside the history read (no threads, no sleeps); the last one uses two real
processes and a file barrier, because an identity read in this process cannot prove
anything about another one.

The world is moved by writing the store's files directly, the way a **different** writer does
—an older version, or the session bar, which has its own lock— because `remember` now holds
the store lock across read, append and write: another *current* process has to wait for it
instead of landing in the middle, which is the point of the lock. What a writer that ignores
the lock still cannot do is sneak a switch past the revalidation inside it.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

from campus_usc import changes, store


@pytest.fixture(autouse=True)
def _own_session_state(tmp_path, monkeypatch) -> None:
    """The session generation lives in a file shared with the MCP server: never the real one."""

    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(tmp_path / "session-state.json"))
    from campus_usc_core import session_state

    session_state.reset_cache()
    yield
    session_state.reset_cache()


def _snapshot(stamp: float, name: str = "Tema 1") -> dict[str, Any]:
    """A snapshot of one folder's contents, invented: enough to be compared and re-read."""

    return {
        "tomado_en": float(stamp),
        "fuentes": ["contenidos/301"],
        "fallidas": [],
        "registros": {"contenidos/301": {"7001": [name, 1, "1234abcd", True]}},
    }


def _history_in(scope: str) -> Path:
    """The file the history of that account lives in, whether it exists or not."""

    return store.cache_dir() / scope / "cambios_historial.json"


def _as_another_process_switches_to(user_id: int) -> None:
    """Rewrite the identity record directly: that is what a writer without the lock leaves.

    A current `campus`/MCP process now takes the store lock to switch accounts, so it would wait
    for `remember` to finish instead of landing in the middle. An older version, or anything
    that edits the file by hand, does not wait — and has to be caught by revalidating.
    """

    path = store.cache_dir() / "_identity.json"
    record = json.loads(path.read_text(encoding="utf-8"))
    record.update({"scope": f"u{user_id}", "user_id": int(user_id)})
    record["epoch"] = int(record["epoch"]) + 1
    temporary = path.with_name("_identity.tmp")
    temporary.write_text(json.dumps(record), encoding="utf-8")
    os.replace(temporary, path)  # atomic: the reader never sees half of it


def _as_another_process_logs_out() -> None:
    """The file half of `campus salir`: the identity goes, and the session generation moves."""

    from campus_usc_core import session_state

    session_state.bump("session_ended")  # its own lock: it cannot wait for the store's
    (store.cache_dir() / "_identity.json").unlink(missing_ok=True)


def _after_the_history(monkeypatch, action: Callable[[], None]) -> None:
    """Run ``action`` at the exact point between reading the kept history and writing it.

    ``remember`` reads the history inside the store lock through ``store.read_for`` (the account
    the operation was frozen for); ``store.read`` is wrapped too so a read outside the lock is
    still interleaved instead of silently skipped.
    """

    for name in ("read", "read_for"):
        original = getattr(store, name, None)
        if original is None:
            continue

        def wrapper(*args: Any, _original: Any = original, **kwargs: Any) -> Any:
            value = _original(*args, **kwargs)
            action()
            return value

        monkeypatch.setattr(store, name, wrapper)


# --- this process --------------------------------------------------------------------


def test_a_switch_after_the_history_is_read_writes_nothing_into_the_next_account(monkeypatch):
    """Otro alumno entra justo después de leer el historial: no puede recibir este."""

    store.learn_identity(1)
    assert changes.remember(_snapshot(1_700_000_000), "u1") == 1

    _after_the_history(monkeypatch, lambda: _as_another_process_switches_to(2))

    assert changes.remember(_snapshot(1_700_000_100, "Tema 2"), "u1") == 0
    assert not _history_in("u2").exists()  # nothing of u1's in the folder of u2
    assert changes.history("u2") == []


def test_a_logout_after_the_history_is_read_recreates_nothing(monkeypatch):
    """La sesión se cierra en medio: lo que había sigue igual y no se escribe nada nuevo."""

    store.learn_identity(1)
    assert changes.remember(_snapshot(1_700_000_000), "u1") == 1
    kept = _history_in("u1").read_bytes()

    _after_the_history(monkeypatch, _as_another_process_logs_out)

    assert changes.remember(_snapshot(1_700_000_100, "Tema 2"), "u1") == 0
    assert _history_in("u1").read_bytes() == kept  # the old baseline, untouched


def test_a_credential_swapped_after_the_history_is_read_writes_nothing(monkeypatch):
    """La credencial cambia por debajo (otra cuenta puesta en el entorno): nada que guardar."""

    store.learn_identity(1)
    assert changes.remember(_snapshot(1_700_000_000), "u1") == 1
    kept = _history_in("u1").read_bytes()

    def swap_credential() -> None:
        monkeypatch.setenv("USC_MOODLE_SESSION", "a-different-session-cookie")

    _after_the_history(monkeypatch, swap_credential)

    assert changes.remember(_snapshot(1_700_000_100, "Tema 2"), "u1") == 0
    assert _history_in("u1").read_bytes() == kept  # not even the old baseline moved


def test_the_operation_is_frozen_from_one_read_of_the_identity(monkeypatch):
    """Una sola lectura: dos lecturas dejan una operación a medias entre dos cuentas."""

    store.learn_identity(1)
    reads: list[int] = []
    original = store.identity

    def counting() -> Any:
        reads.append(1)
        return original()

    monkeypatch.setattr(store, "identity", counting)

    operation = store.operation()

    assert operation is not None and operation.scope == "u1"
    assert len(reads) == 1


# --- two processes -------------------------------------------------------------------

# The child reads the kept history, says so in a file, waits for the other process to move
# the world, and only then writes. Nothing is timed: the barrier decides.
_CHILD = """
import os
import time
from pathlib import Path

from campus_usc import changes, store

ready = Path(os.environ["RACE_READY"])
go = Path(os.environ["RACE_GO"])


def held(read):
    def wrapper(*args, **kwargs):
        value = read(*args, **kwargs)
        ready.write_text("read", encoding="utf-8")
        deadline = time.monotonic() + 60
        while not go.exists():
            if time.monotonic() > deadline:
                raise SystemExit("the other process never moved")
            time.sleep(0.02)
        return value

    return wrapper


store.read = held(store.read)
if hasattr(store, "read_for"):
    store.read_for = held(store.read_for)

snapshot = {
    "tomado_en": 1700000100.0,
    "fuentes": ["contenidos/301"],
    "fallidas": [],
    "registros": {"contenidos/301": {"7001": ["Tema da outra ventá", 1, "1234abcd", True]}},
}
print(changes.remember(snapshot, "u1"), flush=True)
"""


def _wait_for(path: Path, child: subprocess.Popen, seconds: float = 30.0) -> None:
    """Wait for the other process to reach the barrier, saying so if it never does."""

    deadline = time.monotonic() + seconds
    while not path.exists():
        if child.poll() is not None:
            _, error = child.communicate()
            pytest.fail(f"the other process stopped before the barrier:\n{error}")
        if time.monotonic() > deadline:
            child.kill()
            pytest.fail("the other process never reached the barrier")
        time.sleep(0.02)


def test_another_process_switching_accounts_while_the_history_is_written(tmp_path):
    """Cross-process: the identity is a file, so another process can change it mid-write."""

    script = tmp_path / "writes_a_snapshot.py"
    script.write_text(_CHILD, encoding="utf-8")
    ready = tmp_path / "ready"
    go = tmp_path / "go"

    store.learn_identity(1)
    assert changes.remember(_snapshot(1_700_000_000), "u1") == 1

    child = subprocess.Popen(
        [sys.executable, str(script)],
        env={**os.environ, "RACE_READY": str(ready), "RACE_GO": str(go)},
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        _wait_for(ready, child)  # read the history, waiting to write, holding the store lock
        # Another process (an older version, or the session bar) rewrites the identity without
        # taking the lock: it cannot wait for the child, and the child has to notice it.
        _as_another_process_switches_to(2)
        go.write_text("go", encoding="utf-8")
        output, error = child.communicate(timeout=60)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()

    assert child.returncode == 0, error
    assert output.strip() == "0"  # nothing was kept
    assert not _history_in("u2").exists()
    assert changes.history("u2") == []
