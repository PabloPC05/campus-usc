"""The local cache belongs to an account, and its locks belong to a process.

Two students on one computer (or one student switching accounts) must never read each
other's grades; files cached before accounts existed are theirs to nobody, so they are
quarantined instead of adopted; and without an account nothing private is read or written
at all. The lock that keeps two refreshes apart is taken atomically, says who owns it, and
is never stolen from a live owner.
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


@pytest.fixture(autouse=True)
def _no_account() -> None:
    """Each test decides who is logged in: the shared fixture's account is forgotten first."""

    store.forget_identity()
    yield


# --- whose answers are these? ---------------------------------------------------------


def test_answers_are_kept_inside_the_account_that_gave_them():
    store.learn_identity(101)
    assert store.write("notas", {"total": "9,0"}) is True
    assert store.read("notas")[0] == {"total": "9,0"}
    assert store.account_dir().name == "u101"
    assert (store.cache_dir() / "u101").is_dir()


def test_without_an_account_nothing_private_is_read_or_written():
    """No account known: no guessing, no files, no answers. That is the point."""

    assert store.current_scope() is None
    assert store.account_dir() is None
    assert store.write("notas", {"total": "9,0"}) is False
    assert store.read("notas") is None
    assert store.entries() == []
    assert store.claim_refresh("cursos") is False
    assert not [path for path in store.cache_dir().glob("*.json") if not path.name.startswith("_")]
    assert not [item for item in store.cache_dir().iterdir() if item.name.startswith("u")]


def test_another_account_never_reads_the_previous_one():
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


def test_a_switched_account_moves_the_identity_counter():
    store.learn_identity(101)
    first = store.identity()["epoch"]
    store.learn_identity(202)
    second = store.identity()["epoch"]
    assert second > first


def test_logging_out_moves_the_counter_so_a_later_comeback_is_never_the_same():
    store.learn_identity(101)
    before = store.identity()["epoch"]
    assert store.forget_identity() is True
    store.learn_identity(101)  # same person, but a new identity turn
    assert store.identity()["epoch"] > before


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
    assert store.read("notas") is None  # and the old answer stayed with its account


def test_files_from_before_accounts_existed_are_quarantined_not_adopted():
    """Nobody can prove whose those answers were, so they are never served again."""

    legacy = json.dumps({"v": 2, "key": "notas", "saved_at": time.time(), "data": {"total": "7"}})
    store.cache_dir().mkdir(parents=True, exist_ok=True)
    (store.cache_dir() / "notas.json").write_text(legacy, encoding="utf-8")
    (store.cache_dir() / "pendientes.json").write_text(legacy, encoding="utf-8")

    store.learn_identity(303)

    # The first account to answer does NOT inherit them.
    assert store.read("notas") is None
    assert store.read("pendientes") is None
    quarantined = list((store.cache_dir() / "_legacy-quarantine").rglob("*.json"))
    assert {path.name for path in quarantined} == {"notas.json", "pendientes.json"}
    if os.name != "nt":
        assert all(path.stat().st_mode & 0o777 == 0o600 for path in quarantined)
    # ...and `campus limpiar` really deletes them.
    assert store.clear() >= 2
    assert not list((store.cache_dir() / "_legacy-quarantine").rglob("*.json"))


def test_the_login_wait_is_not_private_campus_data():
    """The last failed login says something about the computer, not about an account."""

    from campus_usc_core import auth_flow

    auth_flow._note_silent(ok=False)
    assert auth_flow.recently_failed() is True
    store.learn_identity(101)
    assert auth_flow.recently_failed() is True  # still there, and not an account's data
    assert store.entries() == []  # not inside any account's folder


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
    store.learn_identity(101)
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

    store.learn_identity(101)
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    assert store.claim_refresh("cursos") is True
    lock = folder / "cursos.lock"
    assert lock.read_text(encoding="utf-8").strip().startswith("{")
    assert not list(folder.glob(".tmp-*"))  # nothing half-written is left behind


def test_releasing_a_lock_keeps_someone_elses():
    store.learn_identity(101)
    assert store.claim_refresh("notas") is True
    lock = store.account_dir() / "notas.lock"
    # Another process took it over (the first one died and its lock was abandoned).
    foreign = {"key": "notas", "token": "someone-else", "pid": 1, "created_at": time.time()}
    lock.write_text(json.dumps(foreign), encoding="utf-8")
    store.release_refresh("notas")
    assert lock.exists()  # not ours: it is not deleted


def test_releasing_our_own_lock_deletes_it():
    store.learn_identity(101)
    assert store.claim_refresh("foro/11") is True
    store.release_refresh("foro/11")
    assert not (store.account_dir() / "foro_11.lock").exists()


def test_an_abandoned_lock_is_taken_over():
    store.learn_identity(101)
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
    store.learn_identity(101)
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    lock = folder / "recente.lock"
    live = {"key": "recente", "token": "alive", "pid": 7, "created_at": time.time()}
    lock.write_text(json.dumps(live), encoding="utf-8")
    assert store.claim_refresh("recente") is False
    assert json.loads(lock.read_text(encoding="utf-8"))["token"] == "alive"


def test_taking_over_an_unreadable_lock_is_best_effort():
    store.learn_identity(101)
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "roto.lock").write_text("not json", encoding="utf-8")
    assert store.claim_refresh("roto") is True
    assert json.loads((folder / "roto.lock").read_text(encoding="utf-8"))["key"] == "roto"


# --- temporaries -------------------------------------------------------------------


def test_temporaries_left_by_a_crash_are_dropped():
    store.learn_identity(101)
    folder = store.account_dir()
    folder.mkdir(parents=True, exist_ok=True)
    old = folder / ".tmp-abandoned.json"
    old.write_text("{}", encoding="utf-8")
    os.utime(old, (time.time() - 7200, time.time() - 7200))
    fresh = folder / ".tmp-in-flight.json"
    fresh.write_text("{}", encoding="utf-8")
    assert store.sweep_temporaries() >= 1
    assert not old.exists() and fresh.exists()


def test_writing_never_leaves_a_temporary_behind():
    store.learn_identity(101)
    store.write("notas", {"total": "9,0"})
    assert store.sweep_temporaries() == 0
    assert _files(store.account_dir()) == ["notas.json"]


# --- nothing secret is written anywhere ----------------------------------------------


def test_every_folder_and_file_of_the_cache_belongs_to_its_owner():
    """Lo que se guarda es de quien lo pidió: 0700 las carpetas, 0600 los ficheros.

    Se comprueba la carpeta raíz, la de la cuenta y todo lo que hay dentro (respuestas, el
    registro de identidad, el contador de identidad de ``_state.json`` y el cerrojo de
    refresco), porque un 0644 en cualquiera de ellos deja las notas del siguiente que use el
    ordenador a la vista. La espera del login ya no vive en esta caché: desde #20 es estado de
    la máquina, junto a la generación de sesión.
    """

    if os.name == "nt":  # there are no POSIX modes to check
        pytest.skip("Windows no tiene permisos POSIX")
    store.learn_identity(101)  # also leaves the identity counter in _state.json
    assert store.write("notas", {"total": "9,0"}) is True
    assert store.claim_refresh("cursos") is True

    assert store.cache_dir().stat().st_mode & 0o777 == 0o700
    assert store.account_dir().stat().st_mode & 0o777 == 0o700
    written = [path for path in store.cache_dir().rglob("*") if not path.is_dir()]
    assert written, "no se escribió nada: la prueba no probaría nada"
    for path in written:
        assert path.stat().st_mode & 0o777 == 0o600, path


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
    assert written, "no se escribió nada: la prueba no probaría nada"
    for path in written:
        text = path.read_text(encoding="utf-8", errors="ignore")
        assert secret not in text, path
        assert "cookie" not in text.casefold(), path
    session_state.reset_cache()
