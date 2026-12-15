"""An answer is stored only for the account and session that asked for it.

The dangerous window is between the request and the answer: a logout, another login or a
credential swap can happen *while* the Campus is replying. Everything here interleaves
those events deterministically (no threads, no sleeps): the fetch performs the other
process's change at the exact point where the old code would have written the file.
"""

from __future__ import annotations

import asyncio
import json
from pathlib import Path
from typing import Any

import pytest

from campus_usc import sources, store


class FakeService:
    """The engine calls `sources._fetch_all` makes, with a hook to change the world midway."""

    def __init__(self, *, user_id: int = 101, identity_error: Exception | None = None) -> None:
        self.user_id = user_id
        self.identity_error = identity_error
        self.interleave: Any = None

    async def account_identity(self) -> int:
        if self.identity_error is not None:
            raise self.identity_error
        return self.user_id

    def _campus(self) -> Any:
        return object()  # no session warm-up in these tests


def _fetch(monkeypatch, service: FakeService, *, key: str, payload: Any) -> dict[str, Any]:
    """Fetch one key, running ``service.interleave`` while the answer is "in flight"."""

    async def fetch(_service: Any, _param: str) -> Any:
        if service.interleave is not None:
            service.interleave()  # another process changes the world *now*
        return payload

    monkeypatch.setitem(sources.SOURCES, "_test", sources.Source("Prueba", 60, 600, fetch))
    return asyncio.run(sources._fetch_all([f"_test/{key}"], service=service))


@pytest.fixture(autouse=True)
def _fresh_cache_dir(tmp_path, monkeypatch):
    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(tmp_path / "session-state.json"))
    from campus_usc_core import session_state

    session_state.reset_cache()
    store.forget_identity()
    yield
    session_state.reset_cache()


def _account_files() -> list[Path]:
    return sorted(path for path in store.cache_dir().rglob("*.json") if path.is_file())


def test_a_normal_answer_lands_in_the_account_that_asked(monkeypatch):
    store.learn_identity(101)
    result = _fetch(monkeypatch, FakeService(), key="x", payload={"ok": 1})["_test/x"]
    assert result.ok and result.persisted is True and result.identity is None
    assert store.read("_test/x")[0] == {"ok": 1}
    assert store.account_dir().name == "u101"


def test_a_logout_while_the_answer_is_in_flight_stores_nothing(monkeypatch):
    from campus_usc_core import session_state

    store.learn_identity(101)

    def logout() -> None:
        session_state.bump("session_ended")  # `campus salir` in another window
        store.forget_identity()

    service = FakeService()
    service.interleave = logout
    result = _fetch(monkeypatch, service, key="notas", payload={"total": "9,0"})["_test/notas"]

    assert result.ok is True  # the screen still shows what the Campus said
    assert result.persisted is False  # ...but it is not kept for whoever comes next
    assert not [path for path in _account_files() if "notas" in path.name]


def test_another_login_while_the_answer_is_in_flight_stores_nothing(monkeypatch):
    store.learn_identity(101)

    def switch_account() -> None:
        store.learn_identity(202)  # somebody else logged in on this computer

    service = FakeService()
    service.interleave = switch_account
    result = _fetch(monkeypatch, service, key="notas", payload={"total": "9,0"})["_test/notas"]

    assert result.persisted is False
    assert store.read("_test/notas") is None  # not in u202's folder either
    assert not (store.cache_dir() / "u202" / "_test_notas.json").exists()


def test_a_credential_swapped_midway_stores_nothing(monkeypatch):
    store.learn_identity(101)

    def swap_credential() -> None:
        monkeypatch.setenv("USC_MOODLE_SESSION", "a-different-session-cookie")

    service = FakeService()
    service.interleave = swap_credential
    result = _fetch(monkeypatch, service, key="notas", payload={"total": "9,0"})["_test/notas"]

    assert result.persisted is False
    assert store.read("_test/notas") is None


def test_an_unknown_account_shows_the_answer_and_stores_nothing(monkeypatch):
    class Broken(FakeService):
        async def account_identity(self) -> int:
            raise RuntimeError("el Campus no respondió")

    result = _fetch(monkeypatch, Broken(), key="notas", payload={"total": "9,0"})["_test/notas"]

    assert result.ok is True and result.persisted is False
    assert result.identity and "RuntimeError" in result.identity  # said, not swallowed
    assert not [path for path in _account_files() if "notas" in path.name]
    assert sources.identity_note({"_test/notas": result}) is not None


def test_an_expired_session_is_reported_by_the_fetch_itself(monkeypatch):
    from campus_usc_core.campus import AuthenticationRequired

    class Expired(FakeService):
        async def account_identity(self) -> int:
            raise AuthenticationRequired("caducó")

    async def refuse(_service, _param):
        raise AuthenticationRequired("caducó")

    monkeypatch.setitem(sources.SOURCES, "_test", sources.Source("Prueba", 60, 600, refuse))
    result = asyncio.run(sources._fetch_all(["_test/notas"], service=Expired()))["_test/notas"]
    assert result.login_needed is True  # the per-source error path, not a guess
    assert result.persisted is False

    class NoCredential(FakeService):
        async def account_identity(self) -> int:
            return 0

    result = _fetch(monkeypatch, NoCredential(), key="notas", payload={"total": "9,0"})[
        "_test/notas"
    ]
    assert result.persisted is False and result.identity is not None


def test_publish_refuses_a_stale_operation():
    """Whatever the caller passes, a guard that no longer matches writes nothing."""

    store.learn_identity(101)
    operation = store.operation()
    assert operation is not None
    assert store.publish(operation, "notas", {"total": "9,0"}) is True

    store.learn_identity(202)  # the account changed
    assert store.publish(operation, "notas", {"total": "8,0"}) is False
    assert store.read("notas") is None

    fresh = store.operation()
    store.forget_identity()  # nobody is logged in any more
    assert store.publish(fresh, "notas", {"total": "7,0"}) is False
    assert store.publish(None, "notas", {"total": "7,0"}) is False


def test_publish_refuses_when_the_credential_changes(monkeypatch):
    monkeypatch.delenv("USC_MOODLE_SESSION", raising=False)
    store.learn_identity(101)
    operation = store.operation()
    monkeypatch.setenv("USC_MOODLE_SESSION", "another-account-cookie")
    assert store.publish(operation, "notas", {"total": "9,0"}) is False


def test_publish_refuses_after_the_session_moves():
    from campus_usc_core import session_state

    store.learn_identity(101)
    operation = store.operation()
    session_state.bump("session_ended")
    assert store.publish(operation, "notas", {"total": "9,0"}) is False
    assert store.read("notas") is None


def test_the_other_process_moving_the_counter_is_seen(tmp_path):
    """Cross-process: somebody else edits the files, not the objects in memory."""

    from campus_usc_core import session_state

    store.learn_identity(101)
    session_state.bump("session_started")  # there is a state file to begin with
    operation = store.operation()
    assert operation is not None
    # Another process (the background refresher) logs out: it only touches the files.
    record = json.loads(Path(session_state.state_path()).read_text(encoding="utf-8"))
    record["epoch"] = int(record["epoch"]) + 1
    record["nonce"] = "another-process"
    Path(session_state.state_path()).write_text(json.dumps(record), encoding="utf-8")
    assert store.publish(operation, "notas", {"total": "9,0"}) is False


def test_the_other_process_switching_account_is_seen():
    store.learn_identity(101)
    operation = store.operation()
    assert operation is not None
    # Another process logs in as somebody else: it rewrites the identity record.
    record = json.loads((store.cache_dir() / "_identity.json").read_text(encoding="utf-8"))
    record.update({"scope": "u202", "user_id": 202, "epoch": int(record["epoch"]) + 1})
    (store.cache_dir() / "_identity.json").write_text(json.dumps(record), encoding="utf-8")
    assert store.publish(operation, "notas", {"total": "9,0"}) is False
    assert store.read("notas") is None


def test_metadata_says_whether_the_answer_was_kept():
    store.learn_identity(101)
    kept = sources.Result("pendientes", [], 1.0, persisted=True)
    dropped = sources.Result("pendientes", [], 1.0, persisted=False)
    assert sources.metadata({"pendientes": kept})["sources"]["pendientes"]["persisted"] is True
    assert sources.metadata({"pendientes": dropped})["sources"]["pendientes"]["persisted"] is False
    assert sources.metadata({"pendientes": dropped})["identity_error"] is None
    unexplainable = sources.Result("pendientes", [], 1.0, identity="sin cuenta")
    assert sources.metadata({"pendientes": unexplainable})["identity_error"] == "sin cuenta"
