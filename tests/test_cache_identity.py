"""The local cache belongs to an account, and its locks belong to a process.

Two students on one computer (or one student switching accounts) must never read each
other's grades; the lock that keeps two refreshes apart must be taken atomically, say who
owns it, and never be stolen from a live owner.
"""

from __future__ import annotations

import json
import os
import time
from pathlib import Path

import pytest

from campus_usc import store


def _files(folder: Path) -> list[str]:
    return sorted(item.name for item in folder.glob("*.json")) if folder.is_dir() else []


# --- whose answers are these? ---------------------------------------------------------


def test_answers_are_kept_inside_the_account_that_gave_them():
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    assert store.read("notas")[0] == {"total": "9,0"}
    assert store.account_dir().name == "u101"
    assert (store.cache_dir() / "u101").is_dir()


def test_another_account_never_reads_the_previous_one(monkeypatch):
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    # The same computer, later, another student: nothing of the first one is readable.
    store.learn_identity(202)
    assert store.read("notas") is None
    assert store.account_dir().name == "u202"
    assert not (store.cache_dir() / "u101").exists()  # gone, not merely hidden
    store.write("notas", {"total": "5,0"})
    assert store.read("notas")[0] == {"total": "5,0"}
    # ...and going back does not bring the first student's answers with it.
    store.learn_identity(101)
    assert store.read("notas") is None


def test_forgetting_the_account_makes_the_cache_unreadable():
    store.learn_identity(101)
    store.write("cursos", [{"id": 1}])
    assert store.forget_identity() is True
    assert store.current_scope() is None
    assert store.read("cursos") is None  # no account: no reading, rather than guessing
    assert store.forget_identity() is False  # nothing left to forget


def test_a_credential_swapped_in_the_environment_is_another_account(monkeypatch):
    """`USC_MOODLE_SESSION=… campus entregas` must not show the keyring account's data."""

    monkeypatch.delenv("USC_MOODLE_SESSION", raising=False)
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    monkeypatch.setenv("USC_MOODLE_SESSION", "another-session-cookie-value")
    assert store.current_scope() is None
    assert store.read("notas") is None
    store.learn_identity(202)  # first answer with the new credential
    assert store.account_dir().name == "u202"


def test_the_first_write_without_an_account_is_still_readable():
    """Before any authenticated answer there is nothing to mix up; behavior is unchanged."""

    assert store.current_scope() is None
    store.write("perfil", {"fullname": "Ana"})
    assert store.read("perfil")[0] == {"fullname": "Ana"}
    assert store.account_dir() == store.cache_dir()


def test_entries_cached_before_accounts_were_told_apart_are_adopted():
    """An upgrade must not look like a lost cache: the files move into the account."""

    legacy = json.dumps({"v": 2, "key": "notas", "saved_at": time.time(), "data": {"total": "7"}})
    (store.cache_dir()).mkdir(parents=True, exist_ok=True)
    (store.cache_dir() / "notas.json").write_text(legacy, encoding="utf-8")
    assert store.read("notas") is None  # v2 is not the current format
    store.learn_identity(303)
    assert store.read("notas") == ({"total": "7"}, pytest.approx(0, abs=5))
    assert not (store.cache_dir() / "notas.json").exists()


def test_entries_of_two_accounts_are_listed_from_the_current_one_only():
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    store.learn_identity(202)
    store.write("cursos", [{"id": 3}])
    keys = [key for key, _path in store.entries()]
    assert keys == ["cursos"]


def test_clearing_wipes_every_account():
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    leftover = store.cache_dir() / "u202"  # another student's folder, left on this computer
    leftover.mkdir(parents=True, exist_ok=True)
    (leftover / "cursos.json").write_text('{"v": 3, "data": []}', encoding="utf-8")
    assert store.clear() == 2
    assert store.read("notas") is None
    assert not (leftover / "cursos.json").exists()


# --- locks -------------------------------------------------------------------------


def test_a_lock_is_taken_once_and_says_who_owns_it():
    assert store.claim_refresh("pendientes") is True
    lock = store.account_dir() / "pendientes.lock"
    owner = json.loads(lock.read_text(encoding="utf-8"))
    assert owner["pid"] == os.getpid()
    assert owner["host"] and owner["token"]
    assert owner["key"] == "pendientes"
    # The same process, another claim: the file is there, so it is not taken again.
    assert store.claim_refresh("pendientes") is False


def test_a_lock_is_created_atomically():
    """Created with O_EXCL: no window in which two processes could both claim it."""

    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    assert store.claim_refresh("cursos") is True
    lock = folder / "cursos.lock"
    assert lock.read_text(encoding="utf-8").strip().startswith("{")
    assert not list(folder.glob(".tmp-*"))  # nothing half-written is left behind


def test_releasing_a_lock_keeps_someone_elses():
    assert store.claim_refresh("notas") is True
    lock = store.account_dir() / "notas.lock"
    # Another process took it over (the first one died and its lock was abandoned).
    foreign = {"key": "notas", "token": "someone-else", "pid": 1, "created_at": time.time()}
    lock.write_text(json.dumps(foreign), encoding="utf-8")
    store.release_refresh("notas")
    assert lock.exists()  # not ours: it is not deleted


def test_releasing_our_own_lock_deletes_it():
    assert store.claim_refresh("foro/11") is True
    store.release_refresh("foro/11")
    assert not (store.account_dir() / "foro_11.lock").exists()


def test_an_abandoned_lock_is_taken_over():
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    lock = folder / "catedra.lock"
    old = {"key": "catedra", "token": "dead-process", "pid": 9, "created_at": time.time() - 600}
    lock.write_text(json.dumps(old), encoding="utf-8")
    assert store.claim_refresh("catedra") is True  # 600 s ago: its owner is gone
    owner = json.loads(lock.read_text(encoding="utf-8"))
    assert owner["token"] != "dead-process" and owner["pid"] == os.getpid()
    assert store.claim_refresh("catedra") is False  # now it is ours and fresh


def test_a_recent_lock_is_respected():
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    lock = folder / "recente.lock"
    live = {"key": "recente", "token": "alive", "pid": 7, "created_at": time.time()}
    lock.write_text(json.dumps(live), encoding="utf-8")
    assert store.claim_refresh("recente") is False
    assert json.loads(lock.read_text(encoding="utf-8"))["token"] == "alive"


def test_taking_over_an_unreadable_lock_is_best_effort_and_background():
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "roto.lock").write_text("not json", encoding="utf-8")
    assert store.claim_refresh("roto") is True
    assert json.loads((folder / "roto.lock").read_text(encoding="utf-8"))["key"] == "roto"


# --- temporaries -------------------------------------------------------------------


def test_temporaries_left_by_a_crash_are_dropped():
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    old = folder / ".tmp-abandoned.json"
    old.write_text("{}", encoding="utf-8")
    os.utime(old, (time.time() - 7200, time.time() - 7200))
    fresh = folder / ".tmp-in-flight.json"
    fresh.write_text("{}", encoding="utf-8")
    assert store.sweep_temporaries() == 1
    assert not old.exists() and fresh.exists()


def test_writing_never_leaves_a_temporary_behind():
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    assert store.sweep_temporaries() == 0
    assert [name for name in _files(store.account_dir()) if name != "_identity.json"] == [
        "notas.json"
    ]


# --- nothing secret is written anywhere ----------------------------------------------


def test_no_secret_reaches_the_files_this_program_writes(monkeypatch):
    """Identity, locks and the session counter hold no credential, not even a digest."""

    secret = "MoodleSession-cookie-value-0123456789"
    monkeypatch.setenv("USC_MOODLE_SESSION", secret)
    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(store.cache_dir() / "session-state.json"))
    from campus_usc_core import session_state

    session_state.reset_cache()
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    assert store.claim_refresh("cursos") is True
    session_state.bump("session_started")
    session_state.bump("session_ended")

    written = [path for path in store.cache_dir().rglob("*") if path.is_file()]
    written += [path for path in store.cache_dir().rglob(".*") if path.is_file()]
    assert written, "no se escribió nada: la prueba no probaría nada"
    for path in written:
        text = path.read_text(encoding="utf-8", errors="ignore")
        assert secret not in text, path
        assert "cookie" not in text.casefold(), path
    session_state.reset_cache()
