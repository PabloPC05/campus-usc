"""Closing the session and renewing it must not overlap in silence.

A background refresh, a slow page or a silent renewal can be in flight while the session
is closed (or swapped for another account's). The answer of that old session must not be
used and, above all, must not write its rotated cookie back: that is how a session someone
just closed comes back to life on the computer.

The session **generation** is what tells them apart: it is bumped by every log in, import
or log out, and lives in a file so the CLI, the MCP server and the background refresher
(separate processes) all see it.
"""

from __future__ import annotations

import asyncio
import contextlib
import json
import os
import threading
import time
from pathlib import Path

import httpx
import pytest
import respx
from campus_usc_core import session_state
from campus_usc_core.campus import (
    SESSION_CREDENTIAL_NAME,
    AuthenticationRequired,
    HttpSessionMoodleGateway,
)
from campus_usc_core.session_auth import end_campus_session, forget_session_cookie
from campus_usc_core.settings import Settings


class MemoryCredentialStore:
    def __init__(self, value: str | None) -> None:
        self.value = value
        self.set_calls: list[tuple[str, str]] = []
        self.deleted: list[str] = []

    def get(self, name: str) -> str | None:
        return self.value

    def set(self, name: str, value: str) -> None:
        self.set_calls.append((name, value))
        self.value = value

    def delete(self, name: str) -> None:
        self.deleted.append(name)
        self.value = None


def _settings() -> Settings:
    return Settings(
        moodle_url="https://cv.usc.es",
        moodle_token=None,
        browser_channel="chromium",
        browser_profile_dir=Path("unused"),
        exam_sources=(),
    )


def _html() -> str:
    return (
        "<html><head><title>Campus USC</title></head><body>"
        '<div class="usermenu"><span class="usertext">Ada</span></div>'
        '<script>window.M = {"sesskey":"abc123","userid":5};</script>'
        "</body></html>"
    )


@pytest.fixture(autouse=True)
def _state(tmp_path, monkeypatch):
    """Each test gets its own generation file: nothing leaks between them."""

    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(tmp_path / "session-state.json"))
    session_state.reset_cache()
    yield
    session_state.reset_cache()


# --- the counter ----------------------------------------------------------------------


def test_the_generation_moves_forward_and_is_seen_by_another_process(tmp_path):
    first = session_state.bump("session_started")
    assert session_state.generation() == first
    assert session_state.changed_since(first) is False
    # Another process writes the file (the counter lives outside this process on purpose).
    path = Path(session_state.state_path())
    record = json.loads(path.read_text(encoding="utf-8"))
    record["epoch"] = record["epoch"] + 1
    path.write_text(json.dumps(record), encoding="utf-8")
    assert session_state.changed_since(first) is True


def test_a_missing_or_broken_file_reads_as_generation_zero(tmp_path):
    assert session_state.generation() == session_state.Generation()
    Path(session_state.state_path()).write_text("not json", encoding="utf-8")
    session_state.reset_cache()
    assert session_state.generation() == session_state.Generation()


def test_every_bump_moves_the_in_process_counter_too(monkeypatch):
    """Without a writable disk the check must still work inside one process."""

    monkeypatch.setattr(session_state, "state_path", lambda: Path("/proc/definitely/not/here"))
    session_state.reset_cache()
    before = session_state.generation()
    after = session_state.bump("session_ended")
    assert after != before
    assert session_state.changed_since(before) is True


# --- the race -------------------------------------------------------------------------


@respx.mock
async def test_an_answer_from_a_session_that_was_closed_is_discarded() -> None:
    """Log out while a page is in flight: no data, and the cookie is not written back."""

    store = MemoryCredentialStore("old-session")
    started = asyncio.Event()
    release = asyncio.Event()

    async def slow(request: httpx.Request) -> httpx.Response:
        started.set()
        await release.wait()
        return httpx.Response(
            200,
            text=_html(),
            headers={"set-cookie": "MoodleSession=rotated; Secure; HttpOnly; Path=/"},
        )

    respx.get("https://cv.usc.es/user/preferences.php").mock(side_effect=slow)
    gateway = HttpSessionMoodleGateway(_settings(), store)  # type: ignore[arg-type]
    request = asyncio.create_task(gateway.status())
    await started.wait()

    # `campus salir` in another window: the generation moves and the cookie is deleted.
    session_state.bump("session_ended")
    store.delete(SESSION_CREDENTIAL_NAME)
    release.set()

    with pytest.raises(AuthenticationRequired) as error:
        await request
    assert error.value.code == "session_replaced"
    assert store.set_calls == []  # the rotated cookie of a closed session is not stored


@respx.mock
async def test_a_closed_session_does_not_come_back_when_a_refresh_lands_late() -> None:
    """The background refresher's answer arrives after the logout: nothing is revived."""

    store = MemoryCredentialStore("old-session")
    closed: list[int] = []

    async def logout_meanwhile(request: httpx.Request) -> httpx.Response:
        # The logout happens while Moodle is answering this very request.
        closed.append(session_state.bump("session_forgotten").epoch)
        store.delete(SESSION_CREDENTIAL_NAME)
        return httpx.Response(
            200,
            text=_html(),
            headers={"set-cookie": "MoodleSession=rotated; Secure; HttpOnly; Path=/"},
        )

    respx.get("https://cv.usc.es/user/preferences.php").mock(side_effect=logout_meanwhile)
    gateway = HttpSessionMoodleGateway(_settings(), store)  # type: ignore[arg-type]

    with pytest.raises(AuthenticationRequired) as error:
        await gateway.status()
    assert closed  # the generation did move mid-request
    assert error.value.code == "session_replaced"
    assert store.set_calls == []  # the session stays closed
    assert store.value is None


@respx.mock
async def test_a_login_between_two_requests_invalidates_the_old_answer() -> None:
    store = MemoryCredentialStore("first-account")
    respx.get("https://cv.usc.es/user/preferences.php").mock(
        return_value=httpx.Response(200, text=_html())
    )
    gateway = HttpSessionMoodleGateway(_settings(), store)  # type: ignore[arg-type]
    context = await gateway._session_context()  # noqa: SLF001
    assert context.user_id == 5

    session_state.bump("session_started")  # another account logged in
    gateway.invalidate()
    assert gateway._cookie_value is None  # noqa: SLF001
    assert gateway._context is None  # noqa: SLF001


@respx.mock
async def test_the_generation_is_not_moved_by_a_plain_read() -> None:
    """Reading must not bump anything: otherwise every screen would cancel the next one."""

    store = MemoryCredentialStore("session-secret")
    respx.get("https://cv.usc.es/user/preferences.php").mock(
        return_value=httpx.Response(200, text=_html())
    )
    before = session_state.generation()
    gateway = HttpSessionMoodleGateway(_settings(), store)  # type: ignore[arg-type]
    await gateway.status()
    await gateway.status()  # cached in process: still no change
    assert session_state.generation() == before


# --- log out and import, through the public functions ---------------------------------


def test_logging_out_moves_the_generation_before_deleting_the_cookie(monkeypatch):
    seen: list[int] = []

    class Store(MemoryCredentialStore):
        def delete(self, name: str) -> None:
            # By the time the cookie goes, the generation has already moved.
            seen.append(session_state.generation().epoch)
            super().delete(name)

    store = Store("session-secret")
    before = session_state.generation()
    forget_session_cookie(credential_store=store)  # type: ignore[arg-type]
    assert seen and seen[0] >= 1  # recorded before the cookie went away
    assert session_state.changed_since(before) is True
    assert store.deleted == [SESSION_CREDENTIAL_NAME]


def test_ending_a_session_without_a_cookie_still_moves_on(monkeypatch):
    store = MemoryCredentialStore(None)
    before = session_state.generation()
    assert asyncio.run(end_campus_session(_settings(), credential_store=store))[  # type: ignore[arg-type]
        "local_session_removed"
    ]
    assert session_state.changed_since(before) is True


def test_a_change_with_the_same_size_and_second_is_never_missed():
    """El caso que rompía una caché por (mtime, tamaño): subir 11 a 12 en el mismo segundo.

    En un sistema de ficheros con marcas de un segundo, el siguiente bump puede dejar el mismo
    tamaño y la misma marca; si eso se tomara por «no ha cambiado» se aceptaría una sesión
    vieja. La generación se lee del fichero, sin caché.
    """

    first = session_state.bump("session_started")
    path = Path(session_state.state_path())
    before = path.stat()
    payload = json.loads(path.read_text(encoding="utf-8"))
    payload["epoch"] = first.epoch + 1
    payload["nonce"] = "f" * len(first.nonce)
    path.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns))  # mismo tamaño, mismo mtime

    assert path.stat().st_size == before.st_size
    assert session_state.generation().epoch == first.epoch + 1
    assert session_state.changed_since(first) is True


# --- read-modify-write, nonce and failing closed ---------------------------------------


def test_the_counter_is_read_inside_the_lock_not_before_it(monkeypatch):
    """The bug this pins: reading the counter *before* the lock loses increments.

    Another writer holds the lock and lands epoch 41 while this process is still retrying
    for it, exactly as a ``campus salir`` in another process would. Reading inside the lock
    yields 42; reading before it yields 2 and duplicates a generation.
    """

    monkeypatch.setattr(session_state, "_LOCK_SLEEP", 0.001)
    monkeypatch.setattr(session_state, "_LOCK_TRIES", 3000)
    first = session_state.bump("session_started")
    assert first.epoch == 1
    path = Path(session_state.state_path())
    lock = path.parent / session_state._LOCK  # noqa: SLF001
    order: list[str] = []
    real_exclusive = session_state._exclusive
    real_read = session_state._read_state

    @contextlib.contextmanager
    def watched_exclusive(where):
        with real_exclusive(where) as acquired:
            order.append("lock" if acquired else "no-lock")
            yield acquired

    def watched_read(*, force=False):
        if force:
            order.append("read")
        return real_read(force=force)

    holding = threading.Event()

    def other_process() -> None:
        # This writer has to win the race for the lock, but the process doing the bump
        # may reach it first: then the file already exists and we keep retrying until it
        # lets go, instead of dying with FileExistsError and leaving the test without a
        # competing writer (which is how this test used to fail at random).
        while True:
            try:
                handle = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
                break
            except FileExistsError:
                time.sleep(0.001)
        try:
            holding.set()
            time.sleep(0.05)  # holds it while this process keeps retrying
            payload = json.loads(path.read_text(encoding="utf-8"))
            payload["epoch"] = 41
            payload["nonce"] = "otro-proceso"
            replacement = path.with_suffix(".other")
            replacement.write_text(json.dumps(payload), encoding="utf-8")
            os.replace(replacement, path)
        finally:
            os.close(handle)
            lock.unlink()

    monkeypatch.setattr(session_state, "_exclusive", watched_exclusive)
    monkeypatch.setattr(session_state, "_read_state", watched_read)
    session_state.reset_cache()
    writer = threading.Thread(target=other_process)
    writer.start()
    # No bump until the other writer really holds the lock: the ordering this test is
    # about is then the only possible one, not a race against the scheduler.
    assert holding.wait(5), "the competing writer never took the lock"
    updated = session_state.bump("session_ended")
    writer.join(5)

    assert order[:2] == ["lock", "read"]  # acquired first, read after: no lost increment
    assert updated.epoch == 42


def test_the_nonce_is_new_on_every_bump():
    first = session_state.bump("session_started")
    second = session_state.bump("session_started")
    assert first.epoch + 1 == second.epoch
    assert first.nonce != second.nonce
    assert first != second


def test_a_lost_increment_cannot_make_an_old_answer_look_current():
    """A racing writer may repeat the counter; the nonce is what keeps the check honest."""

    captured = session_state.bump("session_started")
    path = Path(session_state.state_path())
    record = json.loads(path.read_text(encoding="utf-8"))
    record["epoch"] = captured.epoch  # the increment was lost...
    record["nonce"] = "otro-proceso"  # ...but the generation is not the same one
    session_state.reset_cache()
    path.write_text(json.dumps(record), encoding="utf-8")
    assert session_state.changed_since(captured) is True


def test_a_generation_that_cannot_be_recorded_is_never_trusted(monkeypatch):
    """Fail closed: no state file means "unknown", and unknown never equals captured."""

    captured = session_state.bump("session_started")
    assert Path(session_state.state_path()).exists()
    monkeypatch.setattr(session_state, "_write_state", lambda *a, **k: False)
    session_state.bump("session_ended")
    assert session_state.changed_since(captured) is True
    assert not Path(session_state.state_path()).exists()  # removed, not left stale


def test_a_read_only_state_file_fails_closed_too(tmp_path, monkeypatch):
    captured = session_state.bump("session_started")
    target = Path(session_state.state_path())

    def refuse(*_args, **_kwargs):
        raise PermissionError("read-only")

    session_state.reset_cache()
    monkeypatch.setattr(session_state.tempfile, "mkstemp", refuse)
    session_state.bump("session_ended")
    assert session_state.changed_since(captured) is True
    assert not target.exists()


def test_captured_and_current_compare_on_the_durable_counter():
    captured = session_state.generation()
    written = session_state.bump("session_started")
    assert captured != written
    assert session_state.generation() == written
    assert session_state.generation().as_dict().keys() == {"epoch", "local"}
