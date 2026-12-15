"""Where the Campus credential is kept: the OS keyring, or a private file when there is none.

Two stores, one value, and a rule for when they disagree. ``moodle-session`` (the browser
cookie) is the credential that matters here: it is written by ``campus entrar``, on any OS,
with or without a keyring.

* With a usable keyring (macOS, Windows, a desktop Linux) the value goes there.
* Without one (a server, a VM reached by SSH, a locked GNOME keyring) it goes to a private
  file: 0600 inside a 0700 folder, under the user's config directory.

The interesting case is a computer that had no keyring and later has one: the file holds a
session obtained *after* the keyring's last write, and reading the keyring first would
answer with an expired cookie forever ("la sesión caducó" right after logging in). So the
fallback file records **when** each value was written, and a newer file value is used and
migrated into the keyring. A file from before this bookkeeping (no timestamp) never wins:
the keyring is the primary store, and an unknown age is not evidence of being newer.

Nothing about the value is ever logged, returned in an error, or written outside these two
places.
"""

from __future__ import annotations

import contextlib
import json
import os
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

import keyring
from keyring.errors import InitError, KeyringError, KeyringLocked, NoKeyringError
from platformdirs import user_config_path

from .request_credentials import current_moodle_session

SERVICE_NAME = "mcp-usc"
FORMAT = 2
_ENVIRONMENT_CREDENTIALS = {
    "moodle-session": "USC_MOODLE_SESSION",
}

# Where a credential came from, for a front end that says so without reading the value.
KEYRING = "keyring"
PRIVATE_FILE = "private_file"
ENVIRONMENT = "environment"
REQUEST = "request"
NONE = "none"


class CredentialStoreError(RuntimeError):
    pass


# No keyring at all, one that cannot start, or one locked with no screen to unlock it
# (Ubuntu Server with a leftover GNOME keyring): all mean «use the private file».
_UNUSABLE = (NoKeyringError, KeyringLocked, InitError)


def fallback_path() -> Path:
    """Where credentials go when the system has no keyring (a server, a VM over SSH)."""

    override = os.getenv("USC_CREDENTIALS_FILE", "").strip()
    if override:
        return Path(override).expanduser()
    return Path(user_config_path("mcp-usc", appauthor=False)) / "credenciales.json"


def state_path() -> Path:
    """When each value was last written to the keyring (timestamps only, no secrets)."""

    return fallback_path().with_name("credenciales-estado.json")


def _read_fallback() -> dict[str, tuple[str, float]]:
    """``name -> (value, saved_at)``; a file from the old format reads as ``saved_at = 0``."""

    try:
        document = json.loads(fallback_path().read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(document, dict):
        return {}
    if document.get("v") == FORMAT and isinstance(document.get("items"), dict):
        entries = {}
        for name, entry in document["items"].items():
            if isinstance(entry, dict) and isinstance(entry.get("value"), str):
                saved_at = entry.get("saved_at")
                if isinstance(saved_at, bool) or not isinstance(saved_at, (int, float)):
                    saved_at = 0.0
                entries[str(name)] = (entry["value"], float(saved_at))
        return entries
    # The format before timestamps existed: readable, but of unknown age.
    return {
        str(name): (str(value), 0.0)
        for name, value in document.items()
        if isinstance(value, str) and name not in {"v", "items"}
    }


def _write_fallback(values: dict[str, tuple[str, float]]) -> None:
    path = fallback_path()
    if not values:
        with contextlib.suppress(FileNotFoundError):
            path.unlink()
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    with contextlib.suppress(OSError):
        path.parent.chmod(0o700)
    document = {
        "v": FORMAT,
        "items": {
            name: {"value": value, "saved_at": saved_at}
            for name, (value, saved_at) in values.items()
        },
    }
    handle, temporary = tempfile.mkstemp(dir=path.parent, prefix=".credenciales-")
    try:
        if hasattr(os, "fchmod"):
            os.fchmod(handle, 0o600)  # only you can read your Campus session
        with os.fdopen(handle, "w", encoding="utf-8") as stream:
            json.dump(document, stream)
        os.replace(temporary, path)
    except BaseException:
        with contextlib.suppress(OSError):
            os.unlink(temporary)
        raise


def _read_state() -> dict[str, float]:
    try:
        document = json.loads(state_path().read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    keyring_written = document.get("keyring") if isinstance(document, dict) else None
    if not isinstance(keyring_written, dict):
        return {}
    return {
        str(name): float(value)
        for name, value in keyring_written.items()
        if isinstance(value, (int, float)) and not isinstance(value, bool)
    }


def _write_state(name: str, saved_at: float | None) -> None:
    values = _read_state()
    if saved_at is None:
        values.pop(name, None)
    else:
        values[name] = saved_at
    if not values:
        with contextlib.suppress(FileNotFoundError):
            state_path().unlink()
        return
    path = state_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".credenciales-estado-{os.getpid()}")
    try:
        temporary.write_text(json.dumps({"v": FORMAT, "keyring": values}), encoding="utf-8")
        os.replace(temporary, path)
    except OSError:
        with contextlib.suppress(OSError):
            temporary.unlink()


@dataclass(slots=True)
class CredentialStore:
    """Small adapter over request, environment and OS credential stores.

    Without a usable OS keyring (headless Linux, a VM reached by SSH) values live in a
    private file (0600, folder 0700) under the user's config directory instead.
    """

    service_name: str = SERVICE_NAME

    def get(self, name: str) -> str | None:
        if name == "moodle-session" and (request_value := current_moodle_session()):
            return request_value
        environment_name = _ENVIRONMENT_CREDENTIALS.get(name)
        if environment_name:
            environment_value = os.getenv(environment_name, "").strip()
            if environment_value:
                return environment_value
        fallback = _read_fallback().get(name)
        try:
            value = keyring.get_password(self.service_name, name)
        except _UNUSABLE:
            return fallback[0] if fallback else None
        except KeyringError:
            # The original message is not chained: a keyring error can quote the value.
            raise CredentialStoreError(
                "No se pudo leer el almacén seguro de credenciales del sistema."
            ) from None
        if fallback is None:
            return value
        if value is None:
            self._adopt(name, fallback)
            return fallback[0]
        if value != fallback[0] and self._file_is_newer(name, fallback):
            self._adopt(name, fallback)  # a session obtained while the keyring was down
            return fallback[0]
        if fallback[0] == value:
            self._drop_fallback(name)  # the same secret in two places is one too many
            return value
        # An older or undated copy in the file: the keyring is the primary store.
        self._drop_fallback(name)
        return value

    def where(self, name: str) -> str:
        """Which store :meth:`get` would answer from, without returning the value.

        Read-only and secret-free: it is what a front end shows as «guardada en el
        llavero» (or «en un archivo privado», or «en el entorno») so a person knows what
        `campus salir` will remove and what it will not.
        """

        if name == "moodle-session" and current_moodle_session():
            return REQUEST
        environment_name = _ENVIRONMENT_CREDENTIALS.get(name)
        if environment_name and os.getenv(environment_name, "").strip():
            return ENVIRONMENT
        try:
            stored = keyring.get_password(self.service_name, name)
        except _UNUSABLE:
            return PRIVATE_FILE if name in _read_fallback() else NONE
        except KeyringError:
            raise CredentialStoreError(
                "No se pudo leer el almacén seguro de credenciales del sistema."
            ) from None
        if stored is not None:
            return KEYRING
        return PRIVATE_FILE if name in _read_fallback() else NONE

    def set(self, name: str, value: str) -> None:
        if not value:
            raise ValueError("No se puede guardar una credencial vacía")
        try:
            keyring.set_password(self.service_name, name, value)
        except _UNUSABLE:
            values = _read_fallback()
            values[name] = (value, time.time())
            try:
                _write_fallback(values)
            except OSError as exc:
                raise CredentialStoreError(
                    "No hay llavero del sistema y no se pudo guardar el archivo privado."
                ) from exc
        except KeyringError:
            raise CredentialStoreError(
                "No se pudo escribir en el almacén seguro de credenciales del sistema."
            ) from None
        else:
            # Saved in the keyring: the private copy (if any) is obsolete, and its timestamp
            # must not make it look newer on the next read.
            self._drop_fallback(name)
            _write_state(name, time.time())

    def delete(self, name: str) -> None:
        self._drop_fallback(name)
        try:
            keyring.delete_password(self.service_name, name)
        except (keyring.errors.PasswordDeleteError, *_UNUSABLE):
            return
        except KeyringError:
            raise CredentialStoreError(
                "No se pudo borrar la credencial del almacén seguro del sistema."
            ) from None

    def _file_is_newer(self, name: str, fallback: tuple[str, float]) -> bool:
        saved_at = fallback[1]
        if saved_at <= 0:  # from the old format: unknown age is not evidence of being newer
            return False
        return saved_at > _read_state().get(name, 0.0)

    def _adopt(self, name: str, fallback: tuple[str, float]) -> None:
        """Bring a newer private value into the keyring, then drop the private copy."""

        try:
            keyring.set_password(self.service_name, name, fallback[0])
        except (KeyringError, *_UNUSABLE):
            return  # it stays readable where it is
        _write_state(name, time.time())
        self._drop_fallback(name)

    def _drop_fallback(self, name: str) -> None:
        values = _read_fallback()
        if name not in values:
            return
        values.pop(name)
        with contextlib.suppress(OSError):
            _write_fallback(values)
