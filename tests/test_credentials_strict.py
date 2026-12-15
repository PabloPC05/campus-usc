"""The desktop policy: the session lives in the OS keyring, or it is not stored at all.

``USC_CREDENTIALS_KEYRING=required`` (or ``CredentialStore(require_keyring=True)``) is what the
new desktop distribution ships. It must never read the value from the plaintext file, never write
it there, and never pretend: an unusable keyring —or a session that only exists in the file— is a
:class:`~campus_usc_core.credentials.KeyringUnavailable` that says what to do and carries no
fragment of the value. Everything else —``require_keyring=False``, the default when the variable
is absent— keeps the fallback of every other install exactly as it was.

Synthetic only: the keyring is a dict in the test and the files live in ``tmp_path``. No real
keyring entry and no real config directory are touched.
"""

from __future__ import annotations

import json
import os
from pathlib import Path

import pytest
from campus_usc_core import credentials
from campus_usc_core.credentials import CredentialStore, CredentialStoreError, KeyringUnavailable
from campus_usc_core.session_auth import SESSION_CREDENTIAL_NAME
from keyring.errors import KeyringError, NoKeyringError

SECRET = "a-synthetic-session-value"


class FakeKeyring:
    """The OS keyring, in a dict: no real secret ever leaves the test."""

    def __init__(self, values: dict[str, str] | None = None) -> None:
        self.values = dict(values or {})
        self.writes: list[tuple[str, str]] = []

    def get(self, service: str, name: str) -> str | None:
        return self.values.get(name)

    def set(self, service: str, name: str, value: str) -> None:
        self.values[name] = value
        self.writes.append((name, value))

    def delete(self, service: str, name: str) -> None:
        self.values.pop(name, None)


@pytest.fixture
def private_file(tmp_path, monkeypatch) -> Path:
    """A private credentials file inside the test, never the person's own."""

    monkeypatch.setenv("USC_CREDENTIALS_FILE", str(tmp_path / "conf" / "credenciales.json"))
    monkeypatch.delenv("USC_CREDENTIALS_KEYRING", raising=False)
    monkeypatch.delenv("USC_MOODLE_SESSION", raising=False)
    return Path(credentials.fallback_path())


@pytest.fixture
def keyring(monkeypatch) -> FakeKeyring:
    fake = FakeKeyring()
    monkeypatch.setattr(credentials.keyring, "get_password", fake.get)
    monkeypatch.setattr(credentials.keyring, "set_password", fake.set)
    monkeypatch.setattr(credentials.keyring, "delete_password", fake.delete)
    return fake


@pytest.fixture
def no_keyring(monkeypatch) -> None:
    def fail(*args, **kwargs):
        raise NoKeyringError("sin llavero del sistema")

    monkeypatch.setattr(credentials.keyring, "get_password", fail)
    monkeypatch.setattr(credentials.keyring, "set_password", fail)
    monkeypatch.setattr(credentials.keyring, "delete_password", fail)


def _plaintext(path: Path, value: str = SECRET) -> None:
    """A file left by an older install, with the format that had timestamps."""

    path.parent.mkdir(parents=True, exist_ok=True)
    document = {"v": credentials.FORMAT, "items": {SESSION_CREDENTIAL_NAME: {"value": value}}}
    document["items"][SESSION_CREDENTIAL_NAME]["saved_at"] = 1_000.0
    path.write_text(json.dumps(document), encoding="utf-8")


# --- writing -------------------------------------------------------------------------


def test_strict_set_without_a_keyring_raises_and_creates_no_file(private_file, no_keyring):
    store = CredentialStore(require_keyring=True)

    with pytest.raises(KeyringUnavailable) as error:
        store.set(SESSION_CREDENTIAL_NAME, SECRET)

    assert error.value.code == "keyring_unavailable"
    assert isinstance(error.value, CredentialStoreError)  # callers that already catch this one
    message = str(error.value)
    assert "no se ha guardado nada" in message  # says what happened...
    assert "llavero" in message  # ...and what to do
    assert SECRET not in message  # never the value
    assert error.value.__cause__ is None  # nor the backend's message, which may quote it
    assert not private_file.exists() and not private_file.parent.exists()


def test_strict_set_never_falls_back_to_the_plaintext_file(private_file, keyring, monkeypatch):
    def fail(*args, **kwargs):
        raise KeyringError("el llavero dijo que no")

    monkeypatch.setattr(credentials.keyring, "set_password", fail)

    with pytest.raises(KeyringUnavailable):
        CredentialStore(require_keyring=True).set(SESSION_CREDENTIAL_NAME, SECRET)

    assert not private_file.exists()


def test_strict_set_stores_in_the_keyring_and_elsewhere_nothing(private_file, keyring):
    CredentialStore(require_keyring=True).set(SESSION_CREDENTIAL_NAME, SECRET)

    assert keyring.values[SESSION_CREDENTIAL_NAME] == SECRET
    assert not private_file.exists()  # no plaintext copy is made to fall back to


# --- reading -------------------------------------------------------------------------


def test_a_value_that_only_exists_in_the_plaintext_file_is_refused(private_file, keyring):
    _plaintext(private_file)

    with pytest.raises(KeyringUnavailable) as error:
        CredentialStore(require_keyring=True).get(SESSION_CREDENTIAL_NAME)

    assert error.value.code == "keyring_unavailable"
    assert SECRET not in str(error.value)
    assert "archivo privado" in str(error.value)  # honest about where it is
    assert private_file.exists()  # read-only: it is refused, not migrated or deleted


def test_a_value_that_only_exists_in_the_plaintext_file_is_refused_without_a_keyring(
    private_file, no_keyring
):
    _plaintext(private_file)

    with pytest.raises(KeyringUnavailable):
        CredentialStore(require_keyring=True).get(SESSION_CREDENTIAL_NAME)


def test_strict_get_answers_from_the_keyring(private_file, keyring):
    keyring.values[SESSION_CREDENTIAL_NAME] = SECRET
    assert CredentialStore(require_keyring=True).get(SESSION_CREDENTIAL_NAME) == SECRET


def test_strict_get_says_nobody_has_logged_in_when_both_places_are_empty(private_file, keyring):
    assert CredentialStore(require_keyring=True).get(SESSION_CREDENTIAL_NAME) is None


def test_the_environment_still_wins_under_the_strict_policy(private_file, no_keyring, monkeypatch):
    monkeypatch.setenv("USC_MOODLE_SESSION", SECRET)
    assert CredentialStore(require_keyring=True).get(SESSION_CREDENTIAL_NAME) == SECRET


# --- saying where it is --------------------------------------------------------------


@pytest.mark.parametrize("unusable", [True, False])
def test_where_reports_the_private_file_and_never_raises(
    private_file, keyring, monkeypatch, unusable
):
    _plaintext(private_file)
    if unusable:

        def fail(*args, **kwargs):
            raise NoKeyringError("sin llavero")

        monkeypatch.setattr(credentials.keyring, "get_password", fail)
    else:

        def broken(*args, **kwargs):
            raise KeyringError("el backend falló con un detalle que no debe escapar")

        monkeypatch.setattr(credentials.keyring, "get_password", broken)

    assert CredentialStore(require_keyring=True).where(SESSION_CREDENTIAL_NAME) == (
        credentials.PRIVATE_FILE
    )


def test_where_says_none_when_there_is_nothing(private_file, no_keyring):
    assert CredentialStore(require_keyring=True).where(SESSION_CREDENTIAL_NAME) == (
        credentials.NONE
    )


def test_where_says_keyring_when_the_value_is_there(private_file, keyring):
    keyring.values[SESSION_CREDENTIAL_NAME] = SECRET
    assert CredentialStore(require_keyring=True).where(SESSION_CREDENTIAL_NAME) == (
        credentials.KEYRING
    )


# --- deleting ------------------------------------------------------------------------


def test_strict_delete_may_remove_a_stale_plaintext_copy(private_file, no_keyring):
    _plaintext(private_file)

    CredentialStore(require_keyring=True).delete(SESSION_CREDENTIAL_NAME)

    assert not private_file.exists()  # taking plaintext away is always safe
    assert SESSION_CREDENTIAL_NAME not in credentials._fallback_names()  # noqa: SLF001


# --- the switch itself ----------------------------------------------------------------


@pytest.mark.parametrize(
    ("value", "expected"),
    [("required", True), ("REQUIRED", True), ("required ", True), ("1", False), ("", False)],
)
def test_the_environment_variable_turns_the_policy_on(monkeypatch, value, expected):
    monkeypatch.setenv("USC_CREDENTIALS_KEYRING", value)
    assert CredentialStore().require_keyring is expected


def test_without_the_policy_the_private_file_still_works(private_file, no_keyring):
    """The default, and every other install: nothing changed for a server or a VM over SSH."""

    store = CredentialStore(require_keyring=False)
    assert store.get(SESSION_CREDENTIAL_NAME) is None
    store.set(SESSION_CREDENTIAL_NAME, SECRET)

    assert private_file.exists()
    assert store.get(SESSION_CREDENTIAL_NAME) == SECRET
    assert store.where(SESSION_CREDENTIAL_NAME) == credentials.PRIVATE_FILE
    if os.name != "nt":
        assert private_file.stat().st_mode & 0o777 == 0o600
