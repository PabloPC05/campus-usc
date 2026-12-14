"""Private on-disk cache of what the Campus answered, so commands render instantly.

One JSON file per key (``pendientes``, ``horario/2026-11-16``…) in the user's cache
folder, readable only by them. Writes are atomic; a corrupt or foreign file reads as a
miss. Nothing secret is stored: no cookies, tokens or session keys.

Everything lives inside a folder named after **the account that answered**, so two
students sharing a computer (or one student changing accounts) never read each other's
grades. The account is learned from the Campus itself (``learn_identity``, called after
any authenticated answer) and remembered in ``_identity.json``; before it is known there
is no folder yet, so nothing can be read from another account by mistake. Credentials
that can change behind our back (``USC_MOODLE_SESSION``, ``USC_MOODLE_TOKEN``) are
fingerprinted in that record too: swapping them reads as a different account.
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
from pathlib import Path
from typing import Any

FORMAT = 3  # 3: entries live under the account's folder, locks record their owner
_SAFE = re.compile(r"[^0-9A-Za-z_.-]+")
_SCOPE = re.compile(r"u[0-9]{1,20}")
_TEMPORAL_PREFIXES = (".tmp-", ".stale-", ".credenciales-")
_TEMPORAL_SECONDS = 3600.0  # leftover temporaries of a crashed run are dropped after this
_IDENTITY = "_identity.json"
_OWNED: dict[str, str] = {}  # key -> token of the lock this process took
_SWEPT: set[str] = set()  # folders whose temporaries this process already dropped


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

    Reading the OS keyring on every command would cost more than the cache saves, so
    only credentials that are free to read are fingerprinted. Credentials kept in the
    keyring or the private file only change through this program (``campus entrar``,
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


def identity() -> dict[str, Any] | None:
    """The remembered account (``scope``, ``user_id``, ``credentials``), or None."""

    try:
        record = json.loads((cache_dir() / _IDENTITY).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(record, dict) or record.get("v") != FORMAT:
        return None
    scope = record.get("scope")
    if not isinstance(scope, str) or not _SCOPE.fullmatch(scope):
        return None
    return record


def current_scope() -> str | None:
    """Folder of the account in use, or None while no account has answered yet.

    A credential that the environment swapped behind our back makes the remembered
    folder unusable: another account's answers must not be read as this one's.
    """

    record = identity()
    if record is None:
        return None
    if record.get("credentials", "") != _credential_fingerprint():
        return None
    return str(record["scope"])


def account_dir() -> Path:
    scope = current_scope()
    base = cache_dir()
    return base / scope if scope else base


def learn_identity(user_id: int, *, site: str = "") -> bool:
    """Record that ``user_id`` is the account answering; returns whether it changed.

    The first time, whatever a previous version of `campus` cached (files directly in
    the cache folder, with no account) is adopted by this account: the person using it
    now is the one those answers came from. Any other account's folder is dropped.
    """

    if user_id <= 0:
        return False
    scope = f"u{int(user_id)}"
    credentials = _credential_fingerprint()
    record = identity()
    root = cache_dir()
    root.mkdir(parents=True, exist_ok=True)
    with contextlib.suppress(OSError):
        os.chmod(root, 0o700)
    if (
        record is not None
        and record.get("scope") == scope
        and record.get("credentials", "") == credentials
    ):
        return False
    _adopt_legacy(root / scope)  # what this version's predecessor left behind
    _drop_other_scopes(scope)
    payload = {
        "v": FORMAT,
        "scope": scope,
        "user_id": int(user_id),
        "site": site,
        "credentials": credentials,
        "learned_at": time.time(),
    }
    _atomic_write(root / _IDENTITY, json.dumps(payload, ensure_ascii=False))
    return True


def forget_identity() -> bool:
    """Forget which account answered; returns whether there was one to forget."""

    path = cache_dir() / _IDENTITY
    existed = path.exists()
    with contextlib.suppress(OSError):
        path.unlink(missing_ok=True)
    return existed


def _adopt_legacy(folder: Path) -> int:
    """Move entries cached before accounts were told apart into ``folder``.

    Their envelope is rewritten to the current format, so they keep working after the
    upgrade instead of starting from an empty cache.
    """

    root = cache_dir()
    adopted = 0
    for path in root.glob("*.json"):
        if path.is_symlink() or path.name == _IDENTITY:
            continue
        try:
            entry = json.loads(path.read_bytes())
        except (OSError, ValueError):
            continue
        if not isinstance(entry, dict) or entry.get("v") != FORMAT - 1:
            continue
        folder.mkdir(parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(folder, 0o700)
        with contextlib.suppress(OSError):
            _atomic_write(
                folder / path.name,
                json.dumps({**entry, "v": FORMAT}, ensure_ascii=False, separators=(",", ":")),
            )
            path.unlink()
            adopted += 1
    return adopted


def _drop_other_scopes(keep: str) -> None:
    """Delete every account folder that is not ``keep`` (folders included)."""

    for folder in cache_dir().iterdir() if cache_dir().is_dir() else ():
        if folder.is_dir() and folder.name != keep and folder.name.startswith("u"):
            for item in folder.iterdir():
                with contextlib.suppress(OSError):
                    item.unlink()
            with contextlib.suppress(OSError):
                folder.rmdir()


def _path(key: str) -> Path:
    return account_dir() / f"{_SAFE.sub('_', key)}.json"


def entries() -> list[tuple[str, Path]]:
    """Every cached key of the current account, sorted (for ``campus estado``)."""

    folder = account_dir()
    if not folder.is_dir():
        return []
    return sorted((path.stem, path) for path in folder.glob("*.json") if path.name != _IDENTITY)


def read(key: str) -> tuple[Any, float] | None:
    """``(data, age_seconds)`` for ``key``, or None when missing or unreadable."""

    try:
        raw = _path(key).read_bytes()
        entry = json.loads(raw)
    except (OSError, ValueError):
        return None
    if not isinstance(entry, dict) or entry.get("v") != FORMAT or "data" not in entry:
        return None
    saved_at = entry.get("saved_at")
    if not isinstance(saved_at, (int, float)):
        return None
    return entry["data"], max(0.0, time.time() - saved_at)


def write(key: str, data: Any) -> None:
    folder = account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    with contextlib.suppress(OSError):
        os.chmod(folder, 0o700)
    payload = json.dumps(
        {"v": FORMAT, "key": key, "saved_at": time.time(), "data": data},
        ensure_ascii=False,
        separators=(",", ":"),
        default=str,
    )
    _atomic_write(folder / f"{_SAFE.sub('_', key)}.json", payload)
    if str(folder) not in _SWEPT:
        _SWEPT.add(str(folder))
        sweep_temporaries(folder)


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


def sweep_temporaries(folder: Path | None = None, *, seconds: float = _TEMPORAL_SECONDS) -> int:
    """Delete temporaries a crashed run left behind; returns how many went.

    A ``tempfile`` created for an atomic write is removed by its writer, but a machine
    losing power mid-write leaves it. They are never read, so dropping old ones is safe.
    Scanning is not free, so each folder is swept once per process (and by `campus
    limpiar`, which passes no folder on purpose).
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


def _scopes() -> list[Path]:
    root = cache_dir()
    if not root.is_dir():
        return []
    return [item for item in root.iterdir() if item.is_dir()]


def clear() -> int:
    """Delete every cached answer (of every account); returns how many files went."""

    removed = 0
    root = cache_dir()
    if not root.is_dir():
        return 0
    for folder in [root, *_scopes()]:
        for item in folder.iterdir():
            if item == root / _IDENTITY:
                continue
            if item.is_dir() or item.suffix not in {".json", ".lock"}:
                continue
            try:
                item.unlink()
                removed += 1
            except OSError:
                pass
    return removed


def claim_refresh(key: str, seconds: float = 120.0) -> bool:
    """True if this process now owns refreshing ``key`` (no other one did recently).

    The lock file is created with ``O_EXCL``, so two processes can never both believe
    they claimed it, and it records who owns it. An owner that died is taken over only
    after ``seconds``, and only if the file is still the one that looked abandoned.
    """

    folder = account_dir()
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
    lock = account_dir() / f"{_SAFE.sub('_', key)}.lock"
    if token is not None:
        current = _read_lock(lock)
        if current is not None and current.get("token") != token:
            return  # someone took it over: it is theirs now
    with contextlib.suppress(OSError):
        lock.unlink()
