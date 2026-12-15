"""Private on-disk cache of what the Campus answered, so commands render instantly.

One JSON file per key (``pendientes``, ``horario/2026-11-16``…) inside the folder of **the
account that answered** (``<cache>/u<user_id>``), readable only by its owner. Writes are
atomic; a corrupt or foreign file reads as a miss. Nothing secret is stored: no cookies,
tokens or session keys.

Rules, and why each one exists:

* **No account, no private data.** Until the Campus has said *who* is answering
  (:func:`learn_identity`, right after an authenticated answer), nothing is read from or
  written to the private cache. Guessing would be enough to show yesterday's grades to the
  next person at this computer.
* **Files from before accounts were told apart are quarantined, never adopted.** An older
  version cached plain keys in the cache root with no owner. Those answers may belong to
  anybody, so :func:`quarantine_legacy` moves them out of the way (they are never read
  again) and ``campus limpiar`` deletes them.
* **A write belongs to the account that fetched it.** :func:`operation` captures the
  identity, the credential digest, a monotone identity counter and the session generation
  *before* the network call; :func:`publish` stores the answer only if all of them still
  hold when it arrives. A logout or an account switch in the middle (even from another
  process) makes the answer worthless: it is shown, never stored.
* **Machine state is not private data.** The last failed silent login and the identity
  counter live in ``_state.json`` (not inside any account's folder): they say something
  about this computer, not about a person's Campus.
* **One lock per cache root.** ``publish``, ``update``, ``learn_identity`` and
  ``forget_identity`` do their read-modify-write holding ``_store.lock`` in the cache root
  (:mod:`campus_usc_core.filelock`), and ``publish``/``update`` re-check the identity, the
  credential digest and the session generation *inside* it. Two live instances —Claude
  Desktop and ChatGPT Desktop both talking to the local MCP server— can no longer lose each
  other's snapshot, and a log-out cannot slip in between the last check and the write.
  What it does **not** cover, deliberately: reads (``os.replace`` already makes them
  consistent), the session generation itself (its own file, its own lock) and any writer that
  does not take this lock — an older version, a hand-edited file. Those are caught the way
  the identity always was: by revalidating inside the lock instead of trusting the check
  that happened before it. It is also a lock on **one** filesystem: two machines sharing the
  same cache over a network mount are out of scope, and the ``host`` the lock records is
  there to say so rather than to pretend otherwise.
"""

from __future__ import annotations

import contextlib
import hashlib
import json
import os
import re
import socket
import sys
import time
import uuid
from collections.abc import Callable, Iterator
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Any

from campus_usc_core import filelock, session_state

FORMAT = 3  # 3: entries live under the account's folder, locks record their owner
_SAFE = re.compile(r"[^0-9A-Za-z_.-]+")
_SCOPE = re.compile(r"u[0-9]{1,20}")
_TEMPORAL_PREFIXES = (".tmp-", ".stale-", ".credenciales-")
_TEMPORAL_SECONDS = 3600.0  # leftover temporaries of a crashed run are dropped after this
_IDENTITY = "_identity.json"
_STATE = "_state.json"
_STORE_LOCK = "_store.lock"
_LOCK_STALE_SECONDS = 30.0  # an owner that died is only taken over after this
_LOCK_TIMEOUT_SECONDS = 5.0  # ...and we give up (writing nothing) after waiting this long
_QUARANTINE = "_legacy-quarantine"
_OWNED: dict[str, str] = {}  # key -> token of the lock this process took
_SWEPT: set[str] = set()  # folders whose temporaries this process already dropped


@dataclass(frozen=True, slots=True)
class Operation:
    """Whose answers an in-flight fetch may store, frozen when it started."""

    scope: str
    credentials: str
    epoch: int
    session: session_state.Generation

    def as_dict(self) -> dict[str, Any]:
        return {
            "scope": self.scope,
            "credentials": self.credentials,
            "epoch": self.epoch,
            "session": self.session.as_dict(),
        }


def cache_dir() -> Path:
    override = os.environ.get("MCP_USC_CACHE_DIR")
    if override:
        return Path(override).expanduser()
    shared = os.environ.get("USC_CACHE_DIR", "").strip()  # the engine's disk caches' root
    if shared:
        return Path(shared).expanduser() / "campus"
    home = Path.home()
    if sys.platform == "darwin":
        base = home / "Library" / "Caches"
    elif os.name == "nt":
        base = Path(os.environ.get("LOCALAPPDATA") or home / "AppData" / "Local")
    else:
        base = Path(os.environ.get("XDG_CACHE_HOME") or home / ".cache")
    return base / "mcp-usc" / "campus"


def _credential_fingerprint() -> str:
    """Digest of the credential this run would use when the environment provides one.

    Reading the OS keyring on every command would cost more than the cache saves, so only
    credentials that are free to read are fingerprinted. Credentials kept in the keyring
    or in the private file only change through this program (``campus entrar``,
    ``campus salir``), and those paths call :func:`forget_identity`.
    """

    parts = []
    for name in ("USC_MOODLE_SESSION", "USC_MOODLE_TOKEN"):
        value = os.environ.get(name, "").strip()
        parts.append(value if value else "")
    token_file = os.environ.get("USC_MOODLE_TOKEN_FILE", "").strip()
    if token_file:
        try:
            parts.append(Path(token_file).expanduser().read_text(encoding="utf-8").strip())
        except OSError:
            parts.append(token_file)
    if not any(parts):
        return ""
    joined = "\0".join(parts).encode("utf-8", "replace")
    return hashlib.sha256(joined).hexdigest()[:16]


# --- whose cache is it ----------------------------------------------------------------


def identity() -> dict[str, Any] | None:
    """The remembered account (``scope``, ``user_id``, ``epoch``), or None."""

    try:
        record = json.loads((cache_dir() / _IDENTITY).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(record, dict) or record.get("v") != FORMAT:
        return None
    scope = record.get("scope")
    if not isinstance(scope, str) or not _SCOPE.fullmatch(scope):
        return None
    epoch = record.get("epoch")
    if isinstance(epoch, bool) or not isinstance(epoch, int) or epoch <= 0:
        return None
    return record


def current_scope() -> str | None:
    """Folder of the account in use, or None while no account has answered (or changed).

    A credential that the environment swapped behind our back makes the remembered folder
    unusable: another account's answers must not be read as this one's.
    """

    record = identity()
    if record is None:
        return None
    if record.get("credentials", "") != _credential_fingerprint():
        return None
    return str(record["scope"])


def account_dir() -> Path | None:
    """Folder of the account in use, or None when there is no account to speak of."""

    scope = current_scope()
    return cache_dir() / scope if scope else None


def operation() -> Operation | None:
    """Freeze whose answers may be stored from now on, or None when nobody is known.

    **One** read of the identity record, and one only: the folder, the credential digest and
    the counter have to describe the same moment. Taking the scope from :func:`current_scope`
    and the rest from a second read leaves an operation half in one account and half in
    another, and a check-then-write built on it can be satisfied by the wrong account.
    """

    record = identity()
    if record is None:
        return None
    credentials = str(record.get("credentials", ""))
    if credentials != _credential_fingerprint():
        return None  # the credential was swapped behind us: the folder is not ours
    return Operation(
        scope=str(record["scope"]),
        credentials=credentials,
        epoch=int(record.get("epoch") or 0),
        session=session_state.generation(),
    )


def learn_identity(user_id: int, *, site: str = "") -> bool:
    """Record that ``user_id`` is the account answering; returns whether it changed.

    It does not touch what earlier versions left in the cache root: those answers may be
    anybody's, so they are quarantined instead of being handed to whoever is here now.

    The whole read-modify-write —the identity record, the counter in ``_state.json``, the
    quarantine and dropping the other accounts' folders— happens holding the store lock, so
    two processes logging in at once cannot leave a record that names one account with the
    counter of the other. The helpers below stay lock-free on purpose: they are only ever
    called from inside the holder, and a nested acquisition here would deadlock or time out.
    """

    if user_id <= 0:
        return False
    scope = f"u{int(user_id)}"
    credentials = _credential_fingerprint()
    root = cache_dir()
    try:
        root.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(root, 0o700)
    except OSError:
        return False
    with _locked() as acquired:
        if not acquired:
            return False  # somebody else is writing the identity: no guessing whose it is
        record = identity()
        if (
            record is not None
            and record.get("scope") == scope
            and record.get("credentials", "") == credentials
        ):
            return False
        quarantine_legacy()  # never guess whose the pre-account files were
        _drop_other_scopes(scope)
        payload = {
            "v": FORMAT,
            "scope": scope,
            "user_id": int(user_id),
            "site": site,
            "credentials": credentials,
            "epoch": _bump_identity_epoch(),
            "learned_at": time.time(),
        }
        _atomic_write(root / _IDENTITY, json.dumps(payload, ensure_ascii=False))
    return True


def forget_identity() -> bool:
    """Forget which account answered; returns whether there was one to forget.

    Held under the same lock as :func:`learn_identity`: a log-out and a log-in crossing each
    other must not leave the record of one with the counter of the other. If the lock cannot
    be taken, nothing is deleted and ``False`` is returned: a log-out that did not happen is
    said out loud, not pretended.
    """

    path = cache_dir() / _IDENTITY
    with _locked() as acquired:
        if not acquired:
            return False
        existed = path.exists()
        with contextlib.suppress(OSError):
            path.unlink(missing_ok=True)
        if existed:
            _bump_identity_epoch()  # a later log-in gets a higher number than any in-flight one
    return existed


@contextlib.contextmanager
def _locked() -> Iterator[bool]:
    """The store lock: one per cache root, taken around a whole read-modify-write.

    Never take it inside another acquisition of itself (:func:`_bump_identity_epoch` and the
    other helpers are lock-free for exactly that reason) and never hold it across a network
    call: it is there to keep two processes' *writes* apart, not to make them wait for the
    Campus.
    """

    with filelock.exclusive(
        cache_dir() / _STORE_LOCK,
        stale_seconds=_LOCK_STALE_SECONDS,
        timeout_seconds=_LOCK_TIMEOUT_SECONDS,
    ) as acquired:
        yield acquired


def _operation_holds(operation: Operation) -> bool:
    """Whether ``operation`` still describes the account, the credential and the session now.

    Everything is re-read from disk: the identity is a file and another process may have
    rewritten it while this one was deciding.
    """

    record = identity()
    if record is None:
        return False
    if record.get("scope") != operation.scope:
        return False
    if record.get("credentials", "") != operation.credentials:
        return False
    if int(record.get("epoch") or 0) != operation.epoch:
        return False
    if _credential_fingerprint() != operation.credentials:
        return False
    return not session_state.changed_since(operation.session)


def _read_state() -> dict[str, Any]:
    try:
        value = json.loads((cache_dir() / _STATE).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return value if isinstance(value, dict) else {}


def _write_state(values: dict[str, Any]) -> bool:
    root = cache_dir()
    try:
        root.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(root, 0o700)
        _atomic_write(root / _STATE, json.dumps(values, ensure_ascii=False))
    except OSError:
        return False
    return True


def _bump_identity_epoch() -> int:
    """A monotone counter, kept outside the account folder so logging out keeps counting."""

    values = _read_state()
    previous = values.get("identity_epoch")
    if isinstance(previous, bool) or not isinstance(previous, int):
        previous = 0
    epoch = int(previous) + 1
    values["identity_epoch"] = epoch
    _write_state(values)
    return epoch


def quarantine_legacy() -> int:
    """Move files cached before accounts existed out of reach; returns how many.

    They are **not** adopted by the account in use: nobody can prove whose answers they
    are, and a cache is not worth showing another person's grades. They stay in
    ``_legacy-quarantine/<when>`` (still private, still 0600) until ``campus limpiar``.
    """

    root = cache_dir()
    if not root.is_dir():
        return 0
    pending = [
        path
        for path in root.glob("*.json")
        if path.name not in {_IDENTITY, _STATE, _STORE_LOCK} and not path.is_symlink()
    ]
    if not pending:
        return 0
    folder = root / _QUARANTINE / datetime.now().strftime("%Y%m%dT%H%M%S")
    moved = 0
    with contextlib.suppress(OSError):
        folder.mkdir(parents=True, exist_ok=True)
        os.chmod(folder, 0o700)
    for path in pending:
        with contextlib.suppress(OSError):
            target = folder / path.name
            os.replace(path, target)
            with contextlib.suppress(OSError):
                os.chmod(target, 0o600)
            moved += 1
    return moved


def _drop_other_scopes(keep: str) -> None:
    """Delete every account folder that is not ``keep`` (folders included)."""

    root = cache_dir()
    for folder in root.iterdir() if root.is_dir() else ():
        if folder.is_dir() and folder.name != keep and folder.name.startswith("u"):
            for item in folder.iterdir():
                with contextlib.suppress(OSError):
                    item.unlink()
            with contextlib.suppress(OSError):
                folder.rmdir()


# --- the cache itself -----------------------------------------------------------------


def _path_in(folder: Path, key: str) -> Path:
    return folder / f"{_SAFE.sub('_', key)}.json"


def read(key: str) -> tuple[Any, float] | None:
    """``(data, age_seconds)`` for ``key``, or None when missing (or no account known)."""

    folder = account_dir()
    if folder is None:
        return None
    return _read_in(folder, key)


def read_for(operation: Operation | None, key: str) -> tuple[Any, float] | None:
    """``read``, for the account an operation was frozen for; None without an operation.

    Whoever freezes the operation *before* reading and writing has to read with the same
    decision it will later write with. Reading with :func:`read` —the account in use *now*—
    and writing for the account frozen a moment earlier is how one student's history ends up
    appended to the next one's.
    """

    if operation is None:
        return None
    return _read_in(cache_dir() / operation.scope, key)


def _read_in(folder: Path, key: str) -> tuple[Any, float] | None:
    try:
        raw = _path_in(folder, key).read_bytes()
        entry = json.loads(raw)
    except (OSError, ValueError):
        return None
    if not isinstance(entry, dict) or entry.get("v") != FORMAT or "data" not in entry:
        return None
    saved_at = entry.get("saved_at")
    if not isinstance(saved_at, (int, float)):
        return None
    return entry["data"], max(0.0, time.time() - saved_at)


def write(key: str, data: Any) -> bool:
    """Store an answer for the account in use now; False without an account."""

    operation_now = operation()
    return publish(operation_now, key, data) if operation_now is not None else False


def publish(operation: Operation | None, key: str, data: Any) -> bool:
    """Store ``data`` only if ``operation`` still describes the account and session.

    This is what keeps a slow answer from landing in the next person's cache: while the
    request was in flight the account may have changed (another login on this computer or
    another process), the credential may have been swapped, or the session may have been
    closed. Any of those makes the answer useless for the cache — it is shown, not stored.

    The check happens **inside the store lock**, and so does the write: checking first and
    locking later leaves the very window this closes — a log-out between the last check and
    the ``os.replace`` that recreates a folder for an account that is gone. If the lock
    cannot be taken, nothing is written: a silent bypass would be the bug back.
    """

    if operation is None:
        return False
    with _locked() as acquired:
        if not acquired:
            return False
        if not _operation_holds(operation):
            return False
        return _store_under(cache_dir() / operation.scope, key, data)


def update(operation: Operation | None, key: str, mutate: Callable[[Any], Any]) -> bool:
    """Change ``key`` of ``operation``'s account in one lock: read, mutate, write.

    It exists because two instances talking to the same local server —Claude Desktop and
    ChatGPT Desktop, or a background refresher and the terminal— append to the same history,
    and a read followed by a separate write loses whichever update landed in between. Here
    the read, the ``mutate(data)`` call (``data`` is ``None`` when the key is missing) and
    the write are one critical section, so an update cannot be lost and the file cannot be
    left half-written by two writers.

    ``False`` —and no write at all— when there is no operation, when the lock cannot be
    taken, or when the account, the credential digest or the session generation no longer
    match, both before mutating and after it: a switch or a log-out in the middle is caught
    by revalidating, never assumed away.
    """

    if operation is None or not callable(mutate):
        return False
    with _locked() as acquired:
        if not acquired:
            return False
        if not _operation_holds(operation):
            return False
        cached = read_for(operation, key)
        fresh = mutate(cached[0] if cached is not None else None)
        if not _operation_holds(operation):
            return False
        return _store_under(cache_dir() / operation.scope, key, fresh)


def _store_under(folder: Path, key: str, data: Any) -> bool:
    """Write one entry inside ``folder``; False when the disk refused it.

    Presupposes the store lock is held: it does not validate anything, it only stores.
    """

    try:
        folder.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(folder, 0o700)
        payload = json.dumps(
            {"v": FORMAT, "key": key, "saved_at": time.time(), "data": data},
            ensure_ascii=False,
            separators=(",", ":"),
            default=str,
        )
        _atomic_write(_path_in(folder, key), payload)
    except (OSError, ValueError, TypeError):
        return False
    if str(folder) not in _SWEPT:
        _SWEPT.add(str(folder))
        sweep_temporaries(folder)
    return True


def _atomic_write(path: Path, payload: str) -> None:
    import tempfile

    folder = path.parent
    descriptor, temporary = tempfile.mkstemp(dir=folder, prefix=".tmp-", suffix=".json")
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


def entries() -> list[tuple[str, Path]]:
    """Every cached key of the current account, sorted (for ``campus estado``)."""

    folder = account_dir()
    if folder is None or not folder.is_dir():
        return []
    return sorted((path.stem, path) for path in folder.glob("*.json") if path.name != _IDENTITY)


def _scopes() -> list[Path]:
    root = cache_dir()
    if not root.is_dir():
        return []
    return [item for item in root.iterdir() if item.is_dir()]


def sweep_temporaries(folder: Path | None = None, *, seconds: float = _TEMPORAL_SECONDS) -> int:
    """Delete temporaries a crashed run left behind; returns how many went.

    A ``tempfile`` created for an atomic write is removed by its writer, but a machine
    losing power mid-write leaves it. They are never read, so dropping old ones is safe.
    Scanning is not free, so each folder is swept once per process (and by ``campus
    limpiar``, which passes no folder on purpose).
    """

    folders = [folder] if folder is not None else [cache_dir(), *_scopes()]
    removed = 0
    now = time.time()
    for current in folders:
        if not current.is_dir():
            continue
        for item in current.iterdir():
            if not item.name.startswith(_TEMPORAL_PREFIXES) or not item.is_file():
                continue
            with contextlib.suppress(OSError):
                if now - item.stat().st_mtime >= seconds:
                    item.unlink()
                    removed += 1
    return removed


def clear() -> int:
    """Delete every cached answer (of every account, quarantine included); returns the count.

    The identity, the machine state and the store lock stay: the first two are not answers,
    and deleting the lock under another process's feet would give two owners at once.
    """

    root = cache_dir()
    if not root.is_dir():
        return 0
    keep = {root / _IDENTITY, root / _STATE, root / _STORE_LOCK}
    removed = 0
    for item in sorted(root.iterdir()):
        if item in keep:
            continue
        if item.is_dir():
            removed += _remove_tree(item)
            continue
        if item.suffix in {".json", ".lock"}:
            with contextlib.suppress(OSError):
                item.unlink()
                removed += 1
    return removed


def _remove_tree(folder: Path) -> int:
    """Delete a folder and everything inside it, counting the files (idempotent)."""

    removed = 0
    for item in sorted(folder.iterdir()) if folder.is_dir() else ():
        if item.is_dir():
            removed += _remove_tree(item)
            continue
        with contextlib.suppress(OSError):
            item.unlink()
            removed += 1
    with contextlib.suppress(OSError):
        folder.rmdir()
    return removed


# --- refresh locks --------------------------------------------------------------------


def claim_refresh(key: str, seconds: float = 120.0) -> bool:
    """True if this process now owns refreshing ``key`` (no other one did recently).

    The lock file is created with ``O_EXCL``, so two processes can never both believe they
    claimed it, and it records who owns it. An owner that died is taken over only after
    ``seconds``, and only if the file is still the one that looked abandoned. Without an
    account there is nothing to refresh: no lock, no claim.
    """

    folder = account_dir()
    if folder is None:
        return False
    try:
        folder.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(folder, 0o700)
        lock = folder / f"{_SAFE.sub('_', key)}.lock"
        token = f"{os.getpid()}-{uuid.uuid4().hex}"
        now = time.time()
        claimed = _create_lock(lock, key, token, now)
        if not claimed:
            abandoned = _read_lock(lock)
            if abandoned is None:
                # Half-written or from another program: it cannot be respected, so it is
                # dropped and the claim retried once (``O_EXCL`` still decides the winner).
                with contextlib.suppress(OSError):
                    lock.unlink()
                claimed = _create_lock(lock, key, token, now)
            elif now - float(abandoned.get("created_at") or 0) < seconds:
                return False
            else:
                claimed = _take_over(lock, abandoned, key, token, now)
        if claimed:
            _OWNED[key] = token
        return claimed
    except OSError:
        return False


def _lock_document(key: str, token: str, created_at: float) -> bytes:
    return json.dumps(
        {
            "key": key,
            "token": token,
            "pid": os.getpid(),
            "host": socket.gethostname(),
            "created_at": created_at,
        },
        ensure_ascii=False,
        separators=(",", ":"),
    ).encode("utf-8")


def _create_lock(lock: Path, key: str, token: str, created_at: float) -> bool:
    """Atomically create ``lock``; False when another process already holds it."""

    try:
        descriptor = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError:
        return False
    try:
        with os.fdopen(descriptor, "wb") as handle:
            handle.write(_lock_document(key, token, created_at))
    except OSError:
        with contextlib.suppress(OSError):
            lock.unlink()
        return False
    return True


def _read_lock(lock: Path) -> dict[str, Any] | None:
    try:
        value = json.loads(lock.read_bytes())
    except (OSError, ValueError):
        return None
    return value if isinstance(value, dict) else None


def _take_over(
    lock: Path, abandoned: dict[str, Any], key: str, token: str, created_at: float
) -> bool:
    """Take an abandoned lock, without ever stealing one a live owner just took."""

    try:
        if _read_lock(lock) != abandoned:  # somebody else already replaced it
            return False
        spare = lock.with_name(f".stale-{token}")
        os.rename(lock, spare)  # atomic: only one process can do this
    except (OSError, ValueError):
        return False
    with contextlib.suppress(OSError):
        spare.unlink()
    return _create_lock(lock, key, token, created_at)


def release_refresh(key: str) -> None:
    """Drop the lock of ``key`` only if this process still owns it."""

    token = _OWNED.pop(key, None)
    folder = account_dir()
    if folder is None:
        return
    lock = folder / f"{_SAFE.sub('_', key)}.lock"
    if token is not None:
        current = _read_lock(lock)
        if current is not None and current.get("token") != token:
            return  # someone took it over: it is theirs now
    with contextlib.suppress(OSError):
        lock.unlink()
