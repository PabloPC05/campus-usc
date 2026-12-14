"""Session generation: tells the Campus session a request started with from the one now.

Closing a session (``campus salir``, ``mcp-usc logout``) and renewing it can overlap: a
background refresh, a silent renewal or a slow page load may still be in flight while the
cookie is being deleted, replaced, or swapped for another account's. Without a way to tell
them apart, the answer of the old session lands *after* the change and, worse, its rotated
cookie is written back — reviving locally a session that was just closed.

Every change of session (log in, import a session, log out) bumps a small integer: the
**generation**. A request captures the generation it started with and, when the answer
arrives, checks it again; if it changed, the answer belongs to a session that no longer
exists and is discarded instead of being used or stored. The counter lives in a file, so
the check holds across processes too (the CLI, the MCP server and the background refresher
are separate processes).

The file holds no secret: an integer and when it changed.
"""

from __future__ import annotations

import contextlib
import json
import os
import tempfile
import time
from pathlib import Path

from platformdirs import user_config_path

FORMAT = 1
_FILE = "session-state.json"
_LOCK = "session-state.lock"
_LOCK_TRIES = 50
_LOCK_SLEEP = 0.01

_local_generation = 0
_cached: tuple[float, int, int] | None = None  # (mtime, size, epoch) of the last read


def state_path() -> Path:
    """Where the generation lives (``USC_SESSION_STATE_FILE`` overrides the location)."""

    override = os.getenv("USC_SESSION_STATE_FILE", "").strip()
    if override:
        return Path(override).expanduser()
    return Path(user_config_path("mcp-usc", appauthor=False)) / _FILE


def generation() -> tuple[int, int]:
    """The current generation: ``(durable counter, in-process counter)``."""

    return (_read_epoch(), _local_generation)


def changed_since(generation: tuple[int, int]) -> bool:
    """Whether the session generation moved after ``generation`` was captured."""

    return generation != _generation_now()


def _generation_now() -> tuple[int, int]:
    return (_read_epoch(), _local_generation)


def bump(reason: str = "") -> tuple[int, int]:
    """Start a new session generation; every answer from the old one is discarded."""

    global _local_generation
    _local_generation += 1
    epoch = _write_epoch(_read_epoch() + 1, reason)
    return (epoch, _local_generation)


def reset_cache() -> None:
    """Forget the cached read of the file and the in-process counter (tests only)."""

    global _cached, _local_generation
    _cached = None
    _local_generation = 0


def _read_epoch() -> int:
    """The durable counter, re-read only when the file changed (a ``stat`` per call)."""

    global _cached
    path = state_path()
    try:
        info = path.stat()
    except OSError:
        _cached = None
        return 0
    stamp = (info.st_mtime, info.st_size)
    if _cached is not None and _cached[:2] == stamp:
        return _cached[2]
    try:
        record = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return 0
    if not isinstance(record, dict) or record.get("v") != FORMAT:
        return 0
    value = record.get("epoch")
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        return 0
    _cached = (info.st_mtime, info.st_size, value)
    return value


def _write_epoch(epoch: int, reason: str) -> int:
    """Best-effort atomic write; the in-process counter keeps working without a disk."""

    global _cached
    path = state_path()
    payload = json.dumps(
        {"v": FORMAT, "epoch": epoch, "changed_at": time.time(), "reason": reason},
        ensure_ascii=False,
        separators=(",", ":"),
    )
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(path.parent, 0o700)
        with _exclusive(path.parent / _LOCK):
            descriptor, temporary = tempfile.mkstemp(
                dir=path.parent, prefix=".session-", suffix=".json"
            )
            try:
                with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
                    handle.write(payload)
                with contextlib.suppress(OSError):
                    os.chmod(temporary, 0o600)
                os.replace(temporary, path)
            except BaseException:
                with contextlib.suppress(OSError):
                    os.unlink(temporary)
                raise
    except OSError:
        pass
    _cached = None
    return epoch


@contextlib.contextmanager
def _exclusive(lock: Path):
    """Short mutual exclusion for the read-modify-write of the counter."""

    handle = None
    try:
        for _ in range(_LOCK_TRIES):
            try:
                handle = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
                break
            except FileExistsError:
                try:  # a crashed writer's lock must not block the counter forever
                    if time.time() - lock.stat().st_mtime > 5:
                        lock.unlink()
                        continue
                except OSError:
                    pass
                time.sleep(_LOCK_SLEEP)
            except OSError:
                break
        yield
    finally:
        if handle is not None:
            with contextlib.suppress(OSError):
                os.close(handle)
            with contextlib.suppress(OSError):
                lock.unlink()


__all__ = ["bump", "changed_since", "generation", "reset_cache", "state_path"]
