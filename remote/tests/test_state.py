"""The shared state: transactions, expiry, and the honest limits of each backend.

Everything remote keeps here — grants, approvals, idempotency records, spent nonces, audit
rows. Two properties are load-bearing and are tested one by one:

* a block commits entirely or disappears entirely, and a nested block cannot commit half of
  its caller's work;
* an expired row is gone on read, not merely hidden, so a clock that jumps forward revokes
  rather than extends.

The third property is honesty: the SQLite backend survives a restart (grants included) and
serialises writers *on one node*; neither backend coordinates across machines, and ``describe``
says ``instancias: 1`` instead of implying otherwise.
"""

from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path

import pytest

from campus_usc_remote.state import (
    InMemoryStateStore,
    SqliteStateStore,
    StateError,
    open_state,
)


class Clock:
    def __init__(self, start: float = 1_800_000_000.0) -> None:
        self.now = start

    def __call__(self) -> float:
        return self.now

    def advance(self, seconds: float) -> None:
        self.now += seconds


def _memory(clock: Clock) -> InMemoryStateStore:
    return InMemoryStateStore(clock=clock)


def _sqlite(path: Path, clock: Clock) -> SqliteStateStore:
    return SqliteStateStore(path, clock=clock)


@pytest.fixture(params=["memoria", "sqlite"])
def backend(request, tmp_path: Path) -> Iterator[tuple[str, object, Clock]]:
    clock = Clock()
    if request.param == "memoria":
        yield "memoria", _memory(clock), clock
    else:
        path = tmp_path / "estado.db"
        store = _sqlite(path, clock)
        yield "sqlite", store, clock
        store.close()


def test_a_transaction_commits_together(backend) -> None:
    _, store, _ = backend
    with store.transaction() as transaction:
        transaction.put("bucket", "a", {"value": 1})
        transaction.put("bucket", "b", {"value": 2})
    with store.transaction() as transaction:
        assert transaction.get("bucket", "a") == {"value": 1}
        assert transaction.get("bucket", "b") == {"value": 2}
        assert transaction.count("bucket") == 2


def test_a_failed_transaction_leaves_nothing_behind(backend) -> None:
    _, store, _ = backend
    with pytest.raises(RuntimeError), store.transaction() as transaction:
        transaction.put("bucket", "a", {"value": 1})
        raise RuntimeError("el proveedor falló")
    with store.transaction() as transaction:
        assert transaction.get("bucket", "a") is None
        assert transaction.count("bucket") == 0


def test_a_nested_transaction_shares_its_caller_view(backend) -> None:
    _, store, _ = backend
    with store.transaction() as outer:
        outer.put("bucket", "a", {"value": 1})
        with store.transaction() as inner:
            inner.put("bucket", "b", {"value": 2})
        # The inner block did not commit on its own: its row is visible to the outer one and
        # disappears with it if the outer fails.
        assert outer.get("bucket", "b") == {"value": 2}
    with store.transaction() as transaction:
        assert transaction.count("bucket") == 2

    with pytest.raises(RuntimeError), store.transaction() as outer:
        outer.put("bucket", "c", {"value": 3})
        with store.transaction() as inner:
            inner.put("bucket", "d", {"value": 4})
        raise RuntimeError("después del anidado")
    with store.transaction() as transaction:
        assert transaction.get("bucket", "c") is None
        assert transaction.get("bucket", "d") is None


def test_expiry_is_checked_on_read(backend) -> None:
    _, store, clock = backend
    with store.transaction() as transaction:
        transaction.put("bucket", "corta", {"value": 1}, expires_at=clock.now + 10)
        transaction.put("bucket", "larga", {"value": 2}, expires_at=clock.now + 1_000)
        transaction.put("bucket", "eterna", {"value": 3})
    clock.advance(11)
    with store.transaction() as transaction:
        assert transaction.get("bucket", "corta") is None
        assert transaction.get("bucket", "larga") == {"value": 2}
        assert transaction.get("bucket", "eterna") == {"value": 3}
        assert transaction.count("bucket") == 2
    # And the dead row was dropped, not only hidden: a second read cannot resurrect it.
    with store.transaction() as transaction:
        assert transaction.get("bucket", "corta") is None


def test_the_sweep_removes_only_expired_rows(backend) -> None:
    _, store, clock = backend
    with store.transaction() as transaction:
        transaction.put("bucket", "vieja", {"value": 1}, expires_at=clock.now + 5)
        transaction.put("bucket", "viva", {"value": 2})
    assert store.sweep() == 0
    clock.advance(6)
    assert store.sweep() == 1
    with store.transaction() as transaction:
        assert transaction.bucket_names() == ("bucket",)
        assert tuple(key for key, _ in transaction.items("bucket")) == ("viva",)


def test_buckets_do_not_leak_into_each_other(backend) -> None:
    _, store, _ = backend
    with store.transaction() as transaction:
        transaction.put("uno", "k", {"value": 1})
        transaction.put("dos", "k", {"value": 2})
        assert transaction.get("uno", "k") == {"value": 1}
        assert transaction.get("dos", "k") == {"value": 2}
        assert transaction.clear("uno") == 1
        assert transaction.get("dos", "k") == {"value": 2}


def test_delete_reports_whether_there_was_something(backend) -> None:
    _, store, _ = backend
    with store.transaction() as transaction:
        transaction.put("bucket", "k", {"value": 1})
        assert transaction.delete("bucket", "k") is True
        assert transaction.delete("bucket", "k") is False


def test_a_closed_transaction_refuses_to_be_used(backend) -> None:
    _, store, _ = backend
    with store.transaction() as transaction:
        transaction.put("bucket", "k", {"value": 1})
    with pytest.raises(StateError):
        transaction.get("bucket", "k")


def test_sqlite_survives_a_restart_and_says_it_is_one_node(tmp_path: Path) -> None:
    clock = Clock()
    path = tmp_path / "estado.db"
    first = _sqlite(path, clock)
    with first.transaction() as transaction:
        transaction.put("oauth.access", "digest", {"subject": "simulado/prc_alfa"})
    first.close()

    second = _sqlite(path, clock)
    with second.transaction() as transaction:
        assert transaction.get("oauth.access", "digest") == {"subject": "simulado/prc_alfa"}
    described = second.describe()
    second.close()

    assert described["backend"] == "sqlite"
    assert described["instancias"] == 1
    assert described["buckets"]["oauth.access"] == 1


def test_the_memory_backend_says_it_is_one_process() -> None:
    clock = Clock()
    described = _memory(clock).describe()
    assert described["backend"] == "memoria"
    assert described["instancias"] == 1


def test_open_state_refuses_a_location_it_does_not_understand(tmp_path: Path) -> None:
    assert isinstance(open_state("memory://"), InMemoryStateStore)
    store = open_state(f"sqlite:///{tmp_path / 'x.db'}")
    assert isinstance(store, SqliteStateStore)
    store.close()
    with pytest.raises(StateError):
        open_state("postgres://otro/sitio")
    with pytest.raises(StateError):
        open_state("sqlite://")
