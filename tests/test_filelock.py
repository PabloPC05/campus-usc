"""The shared cross-process lock: one owner, a dead owner taken over, and never an exception.

Everything here is one process pretending to be two (or a second real process where only a real
one proves the point), so the rules that matter are pinned without a sleep deciding anything:
the file is created with ``O_EXCL``, a fresh lock is never stolen, an abandoned one is moved
aside atomically, and the lock is only released by whoever still owns it.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from pathlib import Path

from campus_usc_core import filelock

SHORT = 0.05  # how long a losing attempt waits before saying no
STALE = 30.0


def _lock(tmp_path: Path) -> Path:
    return tmp_path / "nested" / "cuenta.lock"


def _forged(path: Path, *, token: str = "otro-proceso", age: float = 0.0) -> None:
    """Leave a lock behind as another process would have left it."""

    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        json.dumps(
            {
                "lock": path.name,
                "token": token,
                "pid": 999_999,
                "host": "otro-equipo",
                "created_at": time.time() - age,
            }
        ),
        encoding="utf-8",
    )


def test_one_owner_at_a_time_and_the_file_is_gone_afterwards(tmp_path):
    lock = _lock(tmp_path)
    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired is True
        assert lock.exists()  # the parent folder too: creating it is allowed
        with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as again:
            assert again is False  # not reentrant: the same file cannot have two owners
    assert not lock.exists()


def test_the_lock_says_who_holds_it(tmp_path):
    lock = _lock(tmp_path)
    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired
        holder = json.loads(lock.read_text(encoding="utf-8"))
    assert holder["pid"] == os.getpid()
    assert holder["host"] and holder["token"] and holder["lock"] == lock.name
    assert time.time() - holder["created_at"] < 60


def test_a_fresh_lock_from_another_process_is_respected(tmp_path):
    lock = _lock(tmp_path)
    _forged(lock, age=1.0)  # one second old: somebody is working

    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired is False

    # Not stolen, not deleted, not edited: what somebody else took is theirs.
    assert json.loads(lock.read_text(encoding="utf-8"))["token"] == "otro-proceso"


def test_an_abandoned_lock_is_taken_over(tmp_path):
    lock = _lock(tmp_path)
    _forged(lock, age=600.0)  # ten minutes: whoever took it is gone

    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired is True
        holder = json.loads(lock.read_text(encoding="utf-8"))
        # The moved-aside file is not left behind: the folder holds the lock and nothing else.
        assert sorted(item.name for item in lock.parent.iterdir()) == [lock.name]

    assert holder["token"] != "otro-proceso" and holder["pid"] == os.getpid()
    assert not lock.exists()  # released by its owner


def test_a_file_that_is_not_a_lock_is_only_abandoned_when_it_is_old(tmp_path):
    """A half-written or foreign file cannot be respected, so only its age can condemn it."""

    lock = _lock(tmp_path)
    lock.parent.mkdir(parents=True, exist_ok=True)
    lock.write_text("{ esto no es un cerrojo", encoding="utf-8")

    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired is False  # young: somebody may be in the middle of writing it

    old = time.time() - 600.0
    os.utime(lock, (old, old))
    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired is True
        assert json.loads(lock.read_text(encoding="utf-8"))["pid"] == os.getpid()


def test_releasing_does_not_delete_a_lock_someone_else_took_over(tmp_path):
    lock = _lock(tmp_path)
    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired
        # Somebody took it over while we were inside (we were presumed dead and woke up).
        _forged(lock, token="nuevo-dueno", age=0.0)

    assert json.loads(lock.read_text(encoding="utf-8"))["token"] == "nuevo-dueno"


def test_a_folder_that_cannot_be_created_fails_closed_instead_of_raising(tmp_path):
    blocker = tmp_path / "no-es-una-carpeta"
    blocker.write_text("x", encoding="utf-8")

    with filelock.exclusive(
        blocker / "cuenta.lock", stale_seconds=STALE, timeout_seconds=SHORT
    ) as acquired:
        assert acquired is False  # not an OSError out of a `with` that is guarding a write
    with filelock.exclusive(
        blocker / "cuenta.lock", stale_seconds=STALE, timeout_seconds=SHORT
    ) as acquired:
        assert acquired is False


def test_only_one_of_two_processes_gets_it(tmp_path):
    """A real second process: the file decides the winner, not a guess in this one."""

    lock = _lock(tmp_path)
    script = (
        "import sys\n"
        "from pathlib import Path\n"
        "from campus_usc_core import filelock\n"
        "with filelock.exclusive(Path(sys.argv[1]), timeout_seconds=0.05) as acquired:\n"
        "    print('dentro' if acquired else 'fuera', flush=True)\n"
        "    sys.exit(0 if acquired else 3)\n"
    )
    with filelock.exclusive(lock, stale_seconds=STALE, timeout_seconds=SHORT) as acquired:
        assert acquired
        other = subprocess.run(
            [sys.executable, "-c", script, str(lock)],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
    assert other.returncode == 3 and other.stdout.strip() == "fuera"
    assert other.stderr.strip() == ""  # not an exception: a decision
