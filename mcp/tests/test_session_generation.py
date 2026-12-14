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
import json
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
    assert session_state.generation() == (0, 0)
    Path(session_state.state_path()).write_text("not json", encoding="utf-8")
    session_state.reset_cache()
    assert session_state.generation() == (0, 0)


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
        closed.append(session_state.bump("session_forgotten")[0])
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
    seen: list[tuple[str, str | None]] = []

    class Store(MemoryCredentialStore):
        def delete(self, name: str) -> None:
            # By the time the cookie goes, the generation has already moved.
            seen.append(("delete", session_state.generation()[0]))
            super().delete(name)

    store = Store("session-secret")
    before = session_state.generation()[0] or 1
    forget_session_cookie(credential_store=store)  # type: ignore[arg-type]
    assert seen and seen[0][1] > before - 1
    assert store.deleted == [SESSION_CREDENTIAL_NAME]


def test_ending_a_session_without_a_cookie_still_moves_on(monkeypatch):
    store = MemoryCredentialStore(None)
    before = session_state.generation()
    assert asyncio.run(end_campus_session(_settings(), credential_store=store))[  # type: ignore[arg-type]
        "local_session_removed"
    ]
    assert session_state.changed_since(before) is True
