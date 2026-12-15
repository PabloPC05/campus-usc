"""Which copy of the session wins when the keyring and the private file disagree.

A computer that had no keyring (a server, a VM over SSH) and later has one ends up with two
copies: the keyring's old cookie and a file written after it. Reading the keyring first would
answer with an expired session forever — «la sesión caducó» right after logging in — so the
private file records *when* each value was written and a newer one wins and is migrated.

The precedence, from the strongest to the weakest, is documented in ``README.md`` and pinned
here: the credential bound to the request, the environment, a private file **newer** than the
keyring's last write, the OS keyring, and the private file when there is no keyring at all. An
undated file (the format before timestamps) never wins: unknown age is not evidence of being
newer.
"""

from __future__ import annotations

import json
import os
import stat
from pathlib import Path

import pytest
from campus_usc_core import credentials
from campus_usc_core.credentials import CredentialStore, CredentialStoreError
from campus_usc_core.request_credentials import bind_request_credentials
from campus_usc_core.session_auth import SESSION_CREDENTIAL_NAME
from keyring.errors import KeyringError, NoKeyringError


class FakeKeyring:
    """The OS keyring, in a dict: no real secret ever leaves the test."""

    def __init__(self, values: dict[str, str] | None = None) -> None:
        self.values = dict(values or {})
        self.writes: list[tuple[str, str]] = []
        self.deletes: list[str] = []

    def get(self, service: str, name: str) -> str | None:
        return self.values.get(name)

    def set(self, service: str, name: str, value: str) -> None:
        self.values[name] = value
        self.writes.append((name, value))

    def delete(self, service: str, name: str) -> None:
        self.deletes.append(name)
        if name not in self.values:
            raise credentials.keyring.errors.PasswordDeleteError(name)
        self.values.pop(name)


@pytest.fixture
def keyring(monkeypatch, tmp_path):
    fake = FakeKeyring()
    monkeypatch.setattr(credentials.keyring, "get_password", fake.get)
    monkeypatch.setattr(credentials.keyring, "set_password", fake.set)
    monkeypatch.setattr(credentials.keyring, "delete_password", fake.delete)
    monkeypatch.setenv("USC_CREDENTIALS_FILE", str(tmp_path / "conf" / "credenciales.json"))
    monkeypatch.delenv("USC_MOODLE_SESSION", raising=False)
    return fake


@pytest.fixture
def file_path(keyring) -> Path:
    return Path(credentials.fallback_path())


def _write_file(path: Path, value: str, saved_at: float | None) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if saved_at is None:  # the format before timestamps existed
        path.write_text(json.dumps({SESSION_CREDENTIAL_NAME: value}), encoding="utf-8")
        return
    document = {
        "v": credentials.FORMAT,
        "items": {SESSION_CREDENTIAL_NAME: {"value": value, "saved_at": saved_at}},
    }
    path.write_text(json.dumps(document), encoding="utf-8")


# --- the disagreement ----------------------------------------------------------------


def test_a_newer_private_value_wins_and_is_migrated_into_the_keyring(keyring, file_path):
    keyring.values[SESSION_CREDENTIAL_NAME] = "vieja"
    _write_file(file_path, "nueva", saved_at=2_000.0)  # written while the keyring was down

    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "nueva"
    assert keyring.values[SESSION_CREDENTIAL_NAME] == "nueva"  # migrated, not merely read
    assert not file_path.exists()  # the obsolete copy does not linger


def test_an_older_private_value_loses_to_the_keyring(keyring, file_path):
    keyring.values[SESSION_CREDENTIAL_NAME] = "nueva"
    _write_file(file_path, "vieja", saved_at=1_000.0)
    # The keyring's write is newer than the file's timestamp.
    credentials._write_state(SESSION_CREDENTIAL_NAME, 1_500.0)  # noqa: SLF001

    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "nueva"
    assert not file_path.exists()  # the stale private copy is cleaned up
    assert keyring.writes == []  # and nothing was migrated over the good value


def test_an_undated_private_value_never_wins(keyring, file_path):
    """The format before timestamps: readable, but of unknown age. The keyring wins."""

    keyring.values[SESSION_CREDENTIAL_NAME] = "del-llavero"
    _write_file(file_path, "sin-fecha", saved_at=None)

    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "del-llavero"
    assert not file_path.exists()
    assert keyring.writes == []


def test_an_undated_private_value_is_still_used_without_a_keyring(keyring, file_path, monkeypatch):
    """An unknown age is not evidence of being newer, but it is still the only copy."""

    _write_file(file_path, "unica", saved_at=None)

    def no_keyring(*args, **kwargs):
        raise NoKeyringError("sin llavero")

    monkeypatch.setattr(credentials.keyring, "get_password", no_keyring)
    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "unica"


def test_a_keyring_without_the_value_adopts_the_private_one(keyring, file_path):
    _write_file(file_path, "del-archivo", saved_at=None)
    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "del-archivo"
    assert keyring.values[SESSION_CREDENTIAL_NAME] == "del-archivo"
    assert not file_path.exists()


def test_equal_copies_are_one_copy(keyring, file_path):
    keyring.values[SESSION_CREDENTIAL_NAME] = "igual"
    _write_file(file_path, "igual", saved_at=2_000.0)
    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "igual"
    assert not file_path.exists()


# --- writing and deleting ------------------------------------------------------------


def test_writing_to_the_keyring_drops_the_private_copy_and_stamps_it(keyring, file_path):
    _write_file(file_path, "vieja", saved_at=1_000.0)
    CredentialStore().set(SESSION_CREDENTIAL_NAME, "recien-entrada")
    assert keyring.values[SESSION_CREDENTIAL_NAME] == "recien-entrada"
    assert not file_path.exists()
    # The stamp is what keeps a leftover private copy from looking newer next time.
    assert SESSION_CREDENTIAL_NAME in credentials._read_state()  # noqa: SLF001


def test_deleting_removes_both_copies(keyring, file_path):
    keyring.values[SESSION_CREDENTIAL_NAME] = "del-llavero"
    _write_file(file_path, "del-archivo", saved_at=2_000.0)
    CredentialStore().delete(SESSION_CREDENTIAL_NAME)
    assert SESSION_CREDENTIAL_NAME not in keyring.values
    assert not file_path.exists()
    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) is None


def test_deleting_a_missing_keyring_cookie_is_not_an_error(keyring, file_path):
    CredentialStore().delete(SESSION_CREDENTIAL_NAME)  # nothing anywhere: no exception
    assert keyring.deletes == [SESSION_CREDENTIAL_NAME]


# --- precedence, and no secrets in errors --------------------------------------------


def test_the_request_credential_beats_everything_else(keyring, file_path):
    keyring.values[SESSION_CREDENTIAL_NAME] = "del-llavero"
    _write_file(file_path, "del-archivo", saved_at=2_000.0)
    os.environ["USC_MOODLE_SESSION"] = "del-entorno"
    try:
        with bind_request_credentials(moodle_token=None, moodle_session="de-la-peticion"):
            assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "de-la-peticion"
        # Without a request value the environment is next, above both stores.
        assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "del-entorno"
    finally:
        os.environ.pop("USC_MOODLE_SESSION", None)
    assert CredentialStore().get(SESSION_CREDENTIAL_NAME) == "del-archivo"


@pytest.mark.parametrize("operation", ["get", "set", "delete"])
def test_a_keyring_error_never_carries_the_value(keyring, monkeypatch, operation):
    def fail(*args, **kwargs):
        raise KeyringError("no se pudo guardar valorexacto: secreto")

    monkeypatch.setattr(credentials.keyring, f"{operation}_password", fail)
    store = CredentialStore()
    with pytest.raises(CredentialStoreError) as error:
        getattr(store, operation)(SESSION_CREDENTIAL_NAME, *([] if operation != "set" else ["x"]))
    assert "secreto" not in str(error.value)
    assert error.value.__cause__ is None  # the keyring's own message is not chained


def test_the_private_file_is_private(keyring, file_path, monkeypatch):
    def no_keyring(*args, **kwargs):
        raise NoKeyringError("sin llavero")

    monkeypatch.setattr(credentials.keyring, "set_password", no_keyring)
    CredentialStore().set(SESSION_CREDENTIAL_NAME, "secreto-de-sesion")
    assert file_path.exists()
    if os.name != "nt":
        assert stat.S_IMODE(file_path.stat().st_mode) == 0o600
        assert stat.S_IMODE(file_path.parent.stat().st_mode) == 0o700
