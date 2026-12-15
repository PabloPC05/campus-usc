"""Session generation: tells the Campus session a request started with from the one now.

Closing a session (``campus salir``, ``mcp-usc logout``) and renewing it can overlap: a
background refresh, a silent renewal or a slow page load may still be in flight while the
cookie is being deleted, replaced, or swapped for another account's. Without a way to tell
them apart, the answer of the old session lands *after* the change and, worse, its rotated
cookie is written back — reviving locally a session that was just closed.

Every change of session (log in, import a session, log out) writes a new **generation**. A
request captures the generation it started with and, when the answer arrives, checks it
again; if it changed, the answer belongs to a session that no longer exists and is
discarded instead of being used or stored. The generation lives in a file, so the check
holds across processes too (the CLI, the MCP server and the background refresher are
separate processes).

A generation is a counter **and** a random ``nonce``:

* the counter is read and incremented inside an exclusive lock, so it never goes backwards
  while the disk cooperates (it is what a person reads in a log);
* the nonce is new on every bump. Two bumps racing (a lock that timed out, a file replaced
  twice) can lose a counter increment, but they can never produce the same generation
  twice, so a captured generation never compares equal by accident. That is what makes the
  check fail closed instead of silently trusting a stale answer.

If the counter cannot be written at all (read-only disk, no space), the state file is
removed: an unknown generation never equals a captured one, so every answer in flight is
discarded instead of being accepted on trust.

The file holds no secret: an integer, a random token and when it changed.
"""

from __future__ import annotations

import contextlib
import json
import os
import tempfile
import time
import uuid
from dataclasses import dataclass
from pathlib import Path

from platformdirs import user_config_path

FORMAT = 2
_FILE = "session-state.json"
_LOCK = "session-state.lock"
_LOCK_TRIES = 100
_LOCK_SLEEP = 0.01
_LOCK_STALE_SECONDS = 5.0

_local_generation = 0
_cached: tuple[float, int, int, str] | None = None  # (mtime, size, epoch, nonce)


@dataclass(frozen=True, slots=True)
class Generation:
    """What a request captured: compare it with :func:`generation` before trusting an answer."""

    epoch: int = 0  # durable counter, monotone while the disk cooperates
    nonce: str = ""  # new on every bump: a lost increment can never look unchanged
    local: int = 0  # in-process counter, so even a broken disk changes something

    def as_dict(self) -> dict[str, object]:
        return {"epoch": self.epoch, "local": self.local}


def state_path() -> Path:
    """Where the generation lives (``USC_SESSION_STATE_FILE`` overrides the location)."""

    override = os.getenv("USC_SESSION_STATE_FILE", "").strip()
    if override:
        return Path(override).expanduser()
    return Path(user_config_path("mcp-usc", appauthor=False)) / _FILE


def generation() -> Generation:
    """The current generation, as a request would capture it now."""

    epoch, nonce = _read_state()
    return Generation(epoch, nonce, _local_generation)


def changed_since(captured: Generation) -> bool:
    """Whether the session moved after ``captured`` was taken."""

    return captured != generation()


def bump(reason: str = "") -> Generation:
    """Start a new session generation; every answer from the old one is discarded."""

    global _local_generation
    _local_generation += 1
    nonce = uuid.uuid4().hex
    with _exclusive(state_path().parent / _LOCK) as _acquired:
        # The read-modify-write happens *inside* the exclusive section: reading the counter
        # before taking the lock is how two processes end up writing the same number. If the
        # lock could not be taken (another process is bumping right now) the counter may
        # repeat, but the fresh nonce still makes every captured generation stale: nothing
        # can be trusted by accident, and that is what has to hold.
        epoch, _previous = _read_state(force=True)
        if not _write_state(epoch + 1, nonce, reason):
            # Could not record it: nobody may trust the generation it left behind.
            _unlink_state()
    epoch, nonce = _read_state()
    return Generation(epoch, nonce, _local_generation)


def reset_cache() -> None:
    """Forget the cached read of the file and the in-process counter (tests only)."""

    global _cached, _local_generation
    _cached = None
    _local_generation = 0


def _read_state(*, force: bool = False) -> tuple[int, str]:
    """``(epoch, nonce)``; ``(0, "")`` when there is no readable state."""

    global _cached
    path = state_path()
    try:
        info = path.stat()
    except OSError:
        _cached = None
        return (0, "")
    stamp = (info.st_mtime, info.st_size)
    if not force and _cached is not None and _cached[:2] == stamp:
        return (_cached[2], _cached[3])
    try:
        record = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return (0, "")
    if not isinstance(record, dict) or record.get("v") != FORMAT:
        return (0, "")
    value = record.get("epoch")
    nonce = record.get("nonce")
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        return (0, "")
    if not isinstance(nonce, str) or not nonce:
        return (0, "")
    _cached = (info.st_mtime, info.st_size, value, nonce)
    return (value, nonce)


def _write_state(epoch: int, nonce: str, reason: str) -> bool:
    """Atomic write of the counter; False when it could not be recorded."""

    global _cached
    path = state_path()
    payload = json.dumps(
        {
            "v": FORMAT,
            "epoch": epoch,
            "nonce": nonce,
            "changed_at": time.time(),
            "reason": reason,
        },
        ensure_ascii=False,
        separators=(",", ":"),
    )
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(path.parent, 0o700)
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
        return False
    _cached = None
    return True


def _unlink_state() -> None:
    global _cached
    _cached = None
    with contextlib.suppress(OSError):
        state_path().unlink(missing_ok=True)


@contextlib.contextmanager
def _exclusive(lock: Path):
    """Mutual exclusion for the read-modify-write; yields whether it was acquired.

    Yielding ``False`` does **not** mean "carry on anyway": the caller decides, and what it
    decides must not depend on the counter being correct (the nonce makes it safe either
    way).
    """

    handle = None
    acquired = False
    try:
        for _ in range(_LOCK_TRIES):
            try:
                handle = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
                acquired = True
                break
            except FileExistsError:
                try:  # a crashed writer's lock must not block the generation forever
                    if time.time() - lock.stat().st_mtime > _LOCK_STALE_SECONDS:
                        lock.unlink()
                        continue
                except OSError:
                    pass
                time.sleep(_LOCK_SLEEP)
            except OSError:
                break
        yield acquired
    finally:
        if handle is not None:
            with contextlib.suppress(OSError):
                os.close(handle)
            with contextlib.suppress(OSError):
                lock.unlink()


__all__ = ["Generation", "bump", "changed_since", "generation", "reset_cache", "state_path"]
