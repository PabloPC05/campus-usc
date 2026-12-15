"""One persistent state, with transactions and expiry, for everything remote.

The remote surface keeps four kinds of state that must not contradict each other: OAuth
grants, confirmation approvals, idempotency records and spent nonces. If each one invented
its own dictionary, "no multi-instance" would be a paragraph in a README instead of a
property of the code, and a revocation could land in one store while the other still
believed the write was approved.

So there is a single interface, :class:`StateStore`, with the two properties the rest of the
package relies on:

* **transactions** — a block either commits entirely or disappears entirely, and nothing
  outside the block observes a half-applied change. Reads and writes inside a block see the
  same consistent view, so a check-then-act sequence is one indivisible step (that is what
  closes the time-of-check/time-of-use hole in :mod:`campus_usc_remote.writes`);
* **expiration** — every row may carry an instant after which it is gone. Expiry is checked
  on read *and* swept on write, so a clock that jumps forward revokes rather than extends,
  and a store full of dead rows cannot answer instead of refusing.

Two implementations, and the honest difference between them:

* :class:`InMemoryStateStore` — one process, one lock. Fast, deterministic, and gone when
  the process exits. A second replica does not see revocations. This is the default.
* :class:`SqliteStateStore` — the same interface over a file, with `BEGIN IMMEDIATE` per
  transaction, so a restart keeps grants and revocations and two processes *on the same
  machine* cannot interleave a check with its action. It is still one node: no coordination
  across machines, no leader election, nothing that would justify calling this horizontally
  scalable. ``REMOTO.md`` says so in the same words.

Nothing here is a promise of multi-instance support: the interfaces are transactional so a
real backend can replace these classes without touching a caller, and the two classes that
exist today are single-process and single-node by construction.
"""

from __future__ import annotations

import json
import sqlite3
import threading
import time
from collections.abc import Callable, Iterator, Mapping
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Protocol, runtime_checkable

# A row is JSON-serialisable data. Storing models directly would tie the store to every
# caller's types and make an on-disk format that a schema change silently corrupts; the
# store owns bytes and the callers own their encoding.
Row = Mapping[str, Any]


class StateError(RuntimeError):
    """The state store cannot answer: unreadable, misused or closed."""


class TransactionConflict(StateError):
    """Another writer committed while this transaction was open. Retry, do not merge."""


@runtime_checkable
class Transaction(Protocol):
    """Everything one transaction may do. All methods see the block's own view.

    ``expires_at`` is an absolute instant on the injected clock; ``None`` means "until it is
    deleted". A read of an expired row returns ``None`` and the row is dropped, which is what
    makes expiration a security property instead of housekeeping.
    """

    def get(self, bucket: str, key: str) -> Row | None: ...

    def put(self, bucket: str, key: str, value: Row, *, expires_at: float | None = None) -> None:
        """Create or replace one row."""

    def delete(self, bucket: str, key: str) -> bool: ...

    def items(self, bucket: str) -> tuple[tuple[str, Row], ...]: ...

    def count(self, bucket: str) -> int: ...

    def clear(self, bucket: str) -> int: ...

    def bucket_names(self) -> tuple[str, ...]:
        """The buckets this transaction can see, so housekeeping needs no private access."""

    def sweep_expired(self) -> int:
        """Drop every expired row in this view; returns how many disappeared."""


@runtime_checkable
class StateStore(Protocol):
    """How a caller borrows a consistent view and commits one change."""

    def transaction(self) -> Any:
        """A context manager yielding a :class:`Transaction`; commits on clean exit."""

    def sweep(self) -> int:
        """Drop every expired row; returns how many disappeared."""

    def describe(self) -> Mapping[str, Any]:
        """What this store is, for a log or a health check: never a secret, never a row."""


# --------------------------------------------------------------------------------------------
# In memory
# --------------------------------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class _Row:
    value: dict[str, Any]
    expires_at: float | None


def _clone(buckets: Mapping[str, dict[str, _Row]]) -> dict[str, dict[str, _Row]]:
    return {bucket: dict(rows) for bucket, rows in buckets.items()}


class _MemoryTransaction:
    """A transaction over a private copy; the commit swaps it in under the lock."""

    def __init__(
        self,
        store: InMemoryStateStore,
        buckets: dict[str, dict[str, _Row]],
        depth: int,
    ) -> None:
        self._store = store
        self._buckets = buckets
        self._depth = depth
        self._open = True

    def _rows(self, bucket: str) -> dict[str, _Row]:
        if not self._open:
            raise StateError("la transacción ya está cerrada")
        return self._buckets.setdefault(bucket, {})

    def _live(self, bucket: str, key: str) -> _Row | None:
        row = self._rows(bucket).get(key)
        if row is None:
            return None
        if row.expires_at is not None and row.expires_at <= self._store.now():
            # Read-through expiry: a caller cannot observe a dead row even if the sweep has
            # not reached it yet.
            del self._buckets[bucket][key]
            return None
        return row

    def get(self, bucket: str, key: str) -> Row | None:
        row = self._live(bucket, key)
        return None if row is None else dict(row.value)

    def put(self, bucket: str, key: str, value: Row, *, expires_at: float | None = None) -> None:
        self._rows(bucket)[key] = _Row(value=dict(value), expires_at=expires_at)

    def delete(self, bucket: str, key: str) -> bool:
        if self._live(bucket, key) is None:
            return False
        del self._rows(bucket)[key]
        return True

    def items(self, bucket: str) -> tuple[tuple[str, Row], ...]:
        now = self._store.now()
        rows = self._rows(bucket)
        alive = [
            (key, dict(row.value))
            for key, row in rows.items()
            if row.expires_at is None or row.expires_at > now
        ]
        for key in [key for key, row in rows.items() if row.expires_at and row.expires_at <= now]:
            del self._buckets[bucket][key]
        return tuple(alive)

    def count(self, bucket: str) -> int:
        return len(self.items(bucket))

    def clear(self, bucket: str) -> int:
        removed = len(self.items(bucket))
        self._buckets.pop(bucket, None)
        return removed

    def bucket_names(self) -> tuple[str, ...]:
        if not self._open:
            raise StateError("la transacción ya está cerrada")
        return tuple(self._buckets)

    def sweep_expired(self) -> int:
        now = self._store.now()
        removed = 0
        for bucket in self.bucket_names():
            rows = self._buckets[bucket]
            for key in [
                key
                for key, row in rows.items()
                if row.expires_at is not None and row.expires_at <= now
            ]:
                del rows[key]
                removed += 1
        return removed

    def close(self) -> None:
        self._open = False


class InMemoryStateStore:
    """One process's state. Deterministic, injectable clock, and gone on exit.

    Nested transactions in the same thread share the outer view and only the outermost
    commits, so a helper that borrows a transaction cannot commit half of its caller's work.
    A second thread waits for the lock: this is a lock, not optimistic concurrency.
    """

    def __init__(self, *, clock: Callable[[], float] = time.time) -> None:
        self._clock = clock
        self._lock = threading.RLock()
        self._buckets: dict[str, dict[str, _Row]] = {}
        self._depth = 0
        # The working copy of the current transaction, so a nested block reads and writes the
        # same view as its caller instead of the committed one.
        self._working: dict[str, dict[str, _Row]] | None = None

    def now(self) -> float:
        return self._clock()

    @contextmanager
    def transaction(self) -> Iterator[_MemoryTransaction]:
        with self._lock:
            outermost = self._depth == 0
            # The outermost transaction works on a copy: rollback is "drop the copy", and no
            # reader sees a partially applied change. A nested block shares the copy.
            if outermost:
                self._working = _clone(self._buckets)
            working = self._working if self._working is not None else _clone(self._buckets)
            self._depth += 1
            transaction = _MemoryTransaction(self, working, self._depth)
            try:
                yield transaction
            except BaseException:
                if outermost:
                    # Drop the copy: the committed state is untouched, and a nested block's
                    # writes go with it.
                    self._working = None
                    self._buckets = _clone(self._buckets)
                raise
            else:
                if outermost:
                    self._buckets = working
                    self._working = None
            finally:
                self._depth -= 1
                transaction.close()

    def sweep(self) -> int:
        with self.transaction() as transaction:
            return transaction.sweep_expired()

    def describe(self) -> Mapping[str, Any]:
        with self._lock:
            breakdown = {bucket: len(rows) for bucket, rows in self._buckets.items()}
        return {"backend": "memoria", "instancias": 1, "buckets": breakdown}


# --------------------------------------------------------------------------------------------
# SQLite
# --------------------------------------------------------------------------------------------


_SCHEMA = """
CREATE TABLE IF NOT EXISTS state (
    bucket TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    expires_at REAL,
    PRIMARY KEY (bucket, key)
);
CREATE INDEX IF NOT EXISTS state_expiry ON state (expires_at) WHERE expires_at IS NOT NULL;
"""


class _SqliteTransaction:
    def __init__(self, store: SqliteStateStore, connection: sqlite3.Connection) -> None:
        self._store = store
        self._connection = connection
        self._open = True

    def _execute(self, *args: Any) -> sqlite3.Cursor:
        if not self._open:
            raise StateError("la transacción ya está cerrada")
        try:
            return self._connection.execute(*args)
        except sqlite3.Error as exc:  # an unreadable row is an error, never an empty answer
            raise StateError("el almacén no puede leer su estado") from exc

    def get(self, bucket: str, key: str) -> Row | None:
        cursor = self._execute(
            "SELECT value, expires_at FROM state WHERE bucket = ? AND key = ?", (bucket, key)
        )
        found = cursor.fetchone()
        if found is None:
            return None
        value, expires_at = found
        if expires_at is not None and expires_at <= self._store.now():
            self._execute("DELETE FROM state WHERE bucket = ? AND key = ?", (bucket, key))
            return None
        try:
            decoded = json.loads(value)
        except ValueError as exc:
            raise StateError("el almacén guarda un valor ilegible") from exc
        if not isinstance(decoded, dict):
            raise StateError("el almacén guarda un valor que no es un objeto")
        return decoded

    def put(self, bucket: str, key: str, value: Row, *, expires_at: float | None = None) -> None:
        self._execute(
            "INSERT INTO state (bucket, key, value, expires_at) VALUES (?, ?, ?, ?) "
            "ON CONFLICT(bucket, key) DO UPDATE SET value = excluded.value, "
            "expires_at = excluded.expires_at",
            (bucket, key, json.dumps(dict(value), sort_keys=True), expires_at),
        )

    def delete(self, bucket: str, key: str) -> bool:
        if self.get(bucket, key) is None:
            return False
        self._execute("DELETE FROM state WHERE bucket = ? AND key = ?", (bucket, key))
        return True

    def items(self, bucket: str) -> tuple[tuple[str, Row], ...]:
        now = self._store.now()
        self._execute(
            "DELETE FROM state WHERE bucket = ? AND expires_at IS NOT NULL AND expires_at <= ?",
            (bucket, now),
        )
        cursor = self._execute("SELECT key, value FROM state WHERE bucket = ?", (bucket,))
        rows: list[tuple[str, Row]] = []
        for key, value in cursor.fetchall():
            try:
                decoded = json.loads(value)
            except ValueError as exc:
                raise StateError("el almacén guarda un valor ilegible") from exc
            if isinstance(decoded, dict):
                rows.append((key, decoded))
        return tuple(rows)

    def count(self, bucket: str) -> int:
        return len(self.items(bucket))

    def clear(self, bucket: str) -> int:
        removed = self.count(bucket)
        self._execute("DELETE FROM state WHERE bucket = ?", (bucket,))
        return removed

    def bucket_names(self) -> tuple[str, ...]:
        cursor = self._execute("SELECT DISTINCT bucket FROM state")
        return tuple(row[0] for row in cursor.fetchall())

    def sweep_expired(self) -> int:
        cursor = self._execute(
            "DELETE FROM state WHERE expires_at IS NOT NULL AND expires_at <= ?",
            (self._store.now(),),
        )
        return max(cursor.rowcount, 0)

    def close(self) -> None:
        self._open = False


class SqliteStateStore:
    """The same state, on disk, one node.

    ``BEGIN IMMEDIATE`` takes the write lock when the transaction opens, so two processes
    cannot both read a version and then both write it: the second waits and then reads the
    committed value. That is real serialisation *on one machine*, and nothing more: a second
    machine with the same file on a network share is not supported and is refused by the
    documentation rather than discovered in production.
    """

    def __init__(
        self,
        path: str | Path,
        *,
        clock: Callable[[], float] = time.time,
        timeout: float = 5.0,
    ) -> None:
        self._clock = clock
        self._path = str(path)
        self._lock = threading.RLock()
        self._depth = 0
        self._connection = sqlite3.connect(
            self._path, timeout=timeout, isolation_level=None, check_same_thread=False
        )
        try:
            self._connection.execute("PRAGMA journal_mode=WAL")
            self._connection.execute("PRAGMA foreign_keys=ON")
            self._connection.executescript(_SCHEMA)
        except sqlite3.Error as exc:
            self._connection.close()
            raise StateError("no se pudo abrir el almacén en disco") from exc

    def now(self) -> float:
        return self._clock()

    @contextmanager
    def transaction(self) -> Iterator[_SqliteTransaction]:
        with self._lock:
            outermost = self._depth == 0
            if outermost:
                try:
                    self._connection.execute("BEGIN IMMEDIATE")
                except sqlite3.Error as exc:
                    raise TransactionConflict("otra escritura tiene el almacén ocupado") from exc
            self._depth += 1
            transaction = _SqliteTransaction(self, self._connection)
            try:
                yield transaction
            except BaseException:
                if outermost:
                    self._connection.execute("ROLLBACK")
                raise
            else:
                if outermost:
                    self._connection.execute("COMMIT")
            finally:
                self._depth -= 1
                transaction.close()

    def sweep(self) -> int:
        with self.transaction() as transaction:
            return transaction.sweep_expired()

    def describe(self) -> Mapping[str, Any]:
        with self._lock:
            buckets = {
                bucket: count
                for bucket, count in self._connection.execute(
                    "SELECT bucket, COUNT(*) FROM state GROUP BY bucket"
                )
            }
        return {"backend": "sqlite", "instancias": 1, "buckets": buckets}

    def close(self) -> None:
        with self._lock:
            self._connection.close()


def open_state(location: str, *, clock: Callable[[], float] = time.time) -> StateStore:
    """Build the store a location names, refusing anything it does not understand.

    ``memory://`` is the default and the only one the tests use; ``sqlite:///ruta`` is for a
    deployment that wants its grants to survive a restart. A typo is an error, not a silent
    fall back to memory: a server that thinks it is persistent and is not would lose every
    grant on the first deploy.
    """

    if location in {"memory://", "memoria://", ""}:
        return InMemoryStateStore(clock=clock)
    if location.startswith("sqlite://"):
        rest = location[len("sqlite://") :]
        if rest.startswith("//"):
            # `sqlite:////ruta/absoluta`: the fourth slash is the root, not padding.
            path = rest[1:]
        elif rest.startswith("/"):
            path = rest[1:]
        else:
            raise StateError("sqlite:// exige sqlite:///ruta")
        if not path or path == ":memory:":
            raise StateError("sqlite:/// exige una ruta de fichero")
        return SqliteStateStore(path, clock=clock)
    raise StateError(f"almacén desconocido: {location!r}")


__all__ = [
    "InMemoryStateStore",
    "Row",
    "SqliteStateStore",
    "StateError",
    "StateStore",
    "Transaction",
    "TransactionConflict",
    "open_state",
]
