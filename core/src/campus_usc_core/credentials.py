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

Two writers, one file. Reading and rewriting the file (and ``credenciales-estado.json``, which
only holds timestamps) happens holding a lock file in the same folder
(:mod:`campus_usc_core.filelock`), so two ``campus entrar`` running at the same time cannot lose
the second write. The lock is **not** held across a keyring call: unlocking the keyring can wait
for a person, and blocking the other window for that long would be worse than the race. What the
lock does not cover, said plainly: the keyring itself (it has no portable compare-and-swap here,
and there is one entry —the session— so the window is between two log-ins) and, if the lock
cannot be taken in five seconds, the write happens anyway: failing to save a session you just
obtained is worse than a lost update, and today's behaviour is exactly that.

Nothing about the value is ever logged, returned in an error, or written outside these two
places.
"""

from __future__ import annotations

import contextlib
import json
import os
import tempfile
import time
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

import keyring
from keyring.errors import InitError, KeyringError, KeyringLocked, NoKeyringError
from platformdirs import user_config_path

from .filelock import exclusive as _exclusive
from .request_credentials import current_moodle_session

SERVICE_NAME = "mcp-usc"
FORMAT = 2
_ENVIRONMENT_CREDENTIALS = {
    "moodle-session": "USC_MOODLE_SESSION",
}
# "required" turns the strict policy on for the desktop distribution; anything else (unset,
# "no", a typo) leaves the behaviour of every other install exactly as it was.
_KEYRING_ENVIRONMENT = "USC_CREDENTIALS_KEYRING"
_LOCK_STALE_SECONDS = 30.0
_LOCK_TIMEOUT_SECONDS = 5.0

# Where a credential came from, for a front end that says so without reading the value.
KEYRING = "keyring"
PRIVATE_FILE = "private_file"
ENVIRONMENT = "environment"
REQUEST = "request"
NONE = "none"


class CredentialStoreError(RuntimeError):
    pass


class KeyringUnavailable(CredentialStoreError):
    """El llavero del sistema hace falta y no se puede usar: no se ha leído ni guardado nada.

    Es la política de la distribución de escritorio: la sesión del Campus va al llavero del
    sistema o no va a ningún sitio, y el archivo en claro ni se lee ni se escribe. El mensaje
    dice qué hacer y no lleva el valor de la credencial (ni un trozo, ni su longitud).
    """

    code = "keyring_unavailable"

    def as_dict(self) -> dict[str, str]:
        return {"code": self.code, "message": str(self)}


# No keyring at all, one that cannot start, or one locked with no screen to unlock it
# (Ubuntu Server with a leftover GNOME keyring): all mean «use the private file».
_UNUSABLE = (NoKeyringError, KeyringLocked, InitError)

# What to do when the desktop policy cannot be honoured. No value, no length, no fragment:
# these strings end up in a terminal, a log and a report.
_NO_KEYRING_MESSAGE = (
    "Esta instalación guarda la sesión del Campus solo en el llavero del sistema y el llavero "
    "no se puede usar en este equipo: no se ha leído nada y no se ha guardado nada. Desbloquea "
    "el llavero del sistema (en Linux, entra en el escritorio con el llavero abierto) y vuelve "
    "a entrar con «campus entrar»."
)
_ONLY_IN_FILE_MESSAGE = (
    "La sesión del Campus está en el archivo privado de credenciales y esta instalación solo lee "
    "el llavero del sistema: no se ha usado esa copia y no se ha guardado nada. Bórrala con "
    "«campus salir» y vuelve a entrar con «campus entrar» y el llavero disponible."
)


def fallback_path() -> Path:
    """Where credentials go when the system has no keyring (a server, a VM over SSH)."""

    override = os.getenv("USC_CREDENTIALS_FILE", "").strip()
    if override:
        return Path(override).expanduser()
    return Path(user_config_path("mcp-usc", appauthor=False)) / "credenciales.json"


def state_path() -> Path:
    """When each value was last written to the keyring (timestamps only, no secrets)."""

    return fallback_path().with_name("credenciales-estado.json")


def lock_path() -> Path:
    """The lock of that folder, next to the private file and the timestamps file."""

    path = fallback_path()
    return path.with_name(f"{path.name}.lock")


@contextlib.contextmanager
def _locked() -> Iterator[bool]:
    """Serialises the read-modify-write of the private file and of the timestamps file.

    One lock for both: they are two read-modify-writes that never nest, so a single one is
    enough and two could cross. Yields whether it was taken, and the callers write **anyway**
    when it was not: not being able to save a session you just obtained is worse than the lost
    update this replaces, and it is exactly what happened before there was a lock.
    """

    with _exclusive(
        lock_path(), stale_seconds=_LOCK_STALE_SECONDS, timeout_seconds=_LOCK_TIMEOUT_SECONDS
    ) as acquired:
        yield acquired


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


def _fallback_names() -> set[str]:
    """Which names the private file holds. Only the names: no value leaves this function."""

    return set(_read_fallback())


def _write_fallback(values: dict[str, tuple[str, float]]) -> None:
    """Atomic 0600 rewrite of the private file. Presupposes the folder lock is held."""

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


def _store_fallback(name: str, value: str) -> None:
    """Save one value in the private file: read, change and write under the folder lock."""

    with _locked() as _acquired:
        values = _read_fallback()
        values[name] = (value, time.time())
        _write_fallback(values)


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
    """When the keyring was last written for ``name``: read, change and write under the lock."""

    with _locked() as _acquired:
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

    ``require_keyring`` is the desktop distribution's policy: ``True`` means the OS keyring or
    nothing — the plaintext file is neither read nor written, and an unusable keyring raises
    :class:`KeyringUnavailable` instead of falling back to it. ``None`` (the default) reads
    ``USC_CREDENTIALS_KEYRING``: ``required`` turns it on, anything else —including unset—
    leaves every other install exactly as it was.
    """

    service_name: str = SERVICE_NAME
    require_keyring: bool | None = None

    def __post_init__(self) -> None:
        if self.require_keyring is None:
            required = os.getenv(_KEYRING_ENVIRONMENT, "").strip().casefold() == "required"
            self.require_keyring = required
        else:
            self.require_keyring = bool(self.require_keyring)

    def get(self, name: str) -> str | None:
        if name == "moodle-session" and (request_value := current_moodle_session()):
            return request_value
        environment_name = _ENVIRONMENT_CREDENTIALS.get(name)
        if environment_name:
            environment_value = os.getenv(environment_name, "").strip()
            if environment_value:
                return environment_value
        if self.require_keyring:
            return self._keyring_only(name)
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

        With ``require_keyring`` it never raises for a keyring that does not work: it says
        where the value really is. A private file this distribution refuses to read is
        reported as such, not dressed up as a keyring.
        """

        if name == "moodle-session" and current_moodle_session():
            return REQUEST
        environment_name = _ENVIRONMENT_CREDENTIALS.get(name)
        if environment_name and os.getenv(environment_name, "").strip():
            return ENVIRONMENT
        if self.require_keyring:
            try:
                if keyring.get_password(self.service_name, name) is not None:
                    return KEYRING
            except KeyringError:
                pass
            return PRIVATE_FILE if name in _fallback_names() else NONE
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
        if self.require_keyring:
            self._write_keyring_only(name, value)
            return
        try:
            keyring.set_password(self.service_name, name, value)
        except _UNUSABLE:
            try:
                _store_fallback(name, value)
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
        """Remove the value from both stores.

        It removes the plaintext copy even with ``require_keyring``: taking plaintext away is
        always safe, and it is what ``campus salir`` has to do to leave nothing behind.
        """

        self._drop_fallback(name)
        try:
            keyring.delete_password(self.service_name, name)
        except (keyring.errors.PasswordDeleteError, *_UNUSABLE):
            return
        except KeyringError:
            raise CredentialStoreError(
                "No se pudo borrar la credencial del almacén seguro del sistema."
            ) from None

    # --- the strict policy: the OS keyring, or nothing ---------------------------------

    def _keyring_only(self, name: str) -> str | None:
        """The value from the OS keyring; the plaintext file is never read for its value."""

        try:
            value = keyring.get_password(self.service_name, name)
        except KeyringError:
            raise KeyringUnavailable(_NO_KEYRING_MESSAGE) from None
        if value is not None:
            return value
        if name in _fallback_names():  # it exists, but only where this build does not look
            raise KeyringUnavailable(_ONLY_IN_FILE_MESSAGE)
        return None

    def _write_keyring_only(self, name: str, value: str) -> None:
        """Store the value in the OS keyring and nowhere else; raise if that is impossible."""

        try:
            keyring.set_password(self.service_name, name, value)
        except KeyringError:
            raise KeyringUnavailable(_NO_KEYRING_MESSAGE) from None
        # The timestamps file holds no secret and keeps «which copy is newer» coherent.
        _write_state(name, time.time())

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
        """Remove one name from the private file, under the folder lock."""

        with _locked() as _acquired:
            values = _read_fallback()
            if name not in values:
                return
            values.pop(name)
            with contextlib.suppress(OSError):
                _write_fallback(values)
