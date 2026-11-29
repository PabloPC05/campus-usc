"""Renewing the Campus session from Safari's Microsoft cookies (the safari-use exporter).

No real exporter, browser or network: a mock exporter listens on a Unix socket, and
Playwright is a fake that records how it was used.
"""

from __future__ import annotations

import asyncio
import json
import shutil
import sys
import tempfile
import time
from collections.abc import AsyncIterator, Callable
from pathlib import Path
from types import ModuleType
from typing import Any

import pytest
from campus_usc_core import campus, safari_cookies, safari_session
from campus_usc_core.safari_cookies import SafariCookiesError
from campus_usc_core.settings import Settings

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="the exporter is a Unix socket")

SECRET = "SUPER-SECRET-COOKIE-VALUE"
FUTURE = time.time() + 86_400


def _cookie(name: str, domain: str, **extra: Any) -> dict[str, Any]:
    return {
        "name": name,
        "value": SECRET,
        "domain": domain,
        "path": "/",
        "expires": FUTURE,
        "httpOnly": True,
        "secure": True,
        "sameSite": "None",
        **extra,
    }


GOOD_ANSWER = {
    "ok": True,
    "storageState": {
        "cookies": [
            _cookie("ESTSAUTHPERSISTENT", ".login.microsoftonline.com"),
            _cookie("ESTSAUTH", "login.microsoftonline.com", expires=-1),
            _cookie("buid", ".microsoftonline.com", sameSite="lax"),
            _cookie("evil", ".example.com"),  # never asked for: must not get through
            _cookie("old", ".microsoftonline.com", expires=time.time() - 10),
        ],
        "origins": [],
    },
    "stats": {"microsoftonline.com": 5},
    "source": "default",
}


class MockExporter:
    """A tiny stand-in for the exporter: one JSON line in, one JSON line out."""

    def __init__(self, path: Path) -> None:
        self.path = path
        self.requests: list[dict[str, Any]] = []
        self.answer: bytes | Callable[[], Any] = json.dumps(GOOD_ANSWER).encode()
        self.hold = 0.0  # seconds to sit on the alert before answering

    async def _handle(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        line = await reader.readline()
        self.requests.append(json.loads(line))
        if self.hold:
            await asyncio.sleep(self.hold)
        answer = self.answer() if callable(self.answer) else self.answer
        if isinstance(answer, dict):
            answer = json.dumps(answer).encode()
        writer.write(answer + b"\n")
        await writer.drain()
        writer.close()


@pytest.fixture
def sockets():
    # AF_UNIX paths are short (104 bytes on macOS): not pytest's long tmp_path.
    folder = Path(tempfile.mkdtemp(prefix="su", dir="/tmp"))
    yield folder
    shutil.rmtree(folder, ignore_errors=True)


@pytest.fixture
async def exporter(sockets, monkeypatch) -> AsyncIterator[MockExporter]:
    mock = MockExporter(sockets / "e.sock")
    server = await asyncio.start_unix_server(mock._handle, path=str(mock.path))
    monkeypatch.setenv(safari_cookies.SOCKET_ENV, str(mock.path))
    monkeypatch.delenv(safari_cookies.DISABLE_ENV, raising=False)
    try:
        yield mock
    finally:
        server.close()
        await server.wait_closed()


def _settings(tmp_path: Path) -> Settings:
    return Settings(
        moodle_url="https://cv.usc.es",
        moodle_token=None,
        browser_channel="auto",
        browser_profile_dir=tmp_path / "profile",
        exam_sources=(),
    )


# --- asking the exporter --------------------------------------------------------------------


async def test_asks_for_microsoft_and_returns_a_storage_state(exporter):
    state = await safari_cookies.request_microsoft_state()
    assert exporter.requests == [
        {"v": 1, "domains": ["microsoftonline.com"], "purpose": safari_cookies.PURPOSE}
    ]
    names = [cookie["name"] for cookie in state["cookies"]]
    assert names == ["ESTSAUTHPERSISTENT", "ESTSAUTH", "buid"]  # not "evil", not the expired
    assert state["origins"] == []
    by_name = {cookie["name"]: cookie for cookie in state["cookies"]}
    assert by_name["ESTSAUTH"]["expires"] == -1  # a session cookie
    assert by_name["buid"]["sameSite"] == "Lax"
    assert all(
        {"name", "value", "domain", "path", "expires", "httpOnly", "secure", "sameSite"}
        == set(cookie)
        for cookie in state["cookies"]
    )


@pytest.mark.parametrize(
    ("answer", "code"),
    [
        ({"ok": False, "error": "denied_by_user", "detail": "x"}, "denied_by_user"),
        ({"ok": False, "error": "cannot_read", "detail": SECRET}, "cannot_read"),
        ({"ok": False, "error": "domain_not_allowed"}, "domain_not_allowed"),
        ({"ok": False, "error": "allowlist_invalid"}, "allowlist_invalid"),
        ({"ok": False, "error": "something_new"}, "bad_response"),
        ({"ok": True, "storageState": {"cookies": [], "origins": []}}, "no_cookies"),
        ({"ok": True, "storageState": {"cookies": [_cookie("x", ".example.com")]}}, "no_cookies"),
        ({"ok": True}, "no_cookies"),
        (b"this is not json", "bad_response"),
        (b'["a list"]', "bad_response"),
        (b"", "unavailable"),
    ],
)
async def test_every_exporter_error_has_a_code_and_a_spanish_message(exporter, answer, code):
    exporter.answer = answer
    with pytest.raises(SafariCookiesError) as caught:
        await safari_cookies.request_microsoft_state()
    assert caught.value.code == code
    assert isinstance(caught.value, campus.CampusError)
    assert SECRET not in str(caught.value)  # nor the exporter's free text
    assert str(caught.value)


async def test_a_big_cookie_jar_fits_in_one_line(exporter):
    cookies = [_cookie(f"c{n}", ".microsoftonline.com") for n in range(2_000)]
    exporter.answer = {"ok": True, "storageState": {"cookies": cookies, "origins": []}}
    state = await safari_cookies.request_microsoft_state()
    assert len(state["cookies"]) == 2_000


async def test_not_answering_the_alert_in_time_counts_as_no(exporter):
    exporter.hold = 5
    with pytest.raises(SafariCookiesError) as caught:
        await safari_cookies.request_microsoft_state(timeout=0.2)
    assert caught.value.code == "denied_by_user"


async def test_no_exporter_listening_is_unavailable(sockets):
    with pytest.raises(SafariCookiesError) as caught:
        await safari_cookies.request_microsoft_state(sockets / "nobody.sock")
    assert caught.value.code == "unavailable"


# --- is it there? --------------------------------------------------------------------------


async def test_available_needs_a_socket_and_not_being_disabled(exporter, monkeypatch, sockets):
    assert safari_cookies.available() is True
    for value in ("1", "true", "SI", "sí"):
        monkeypatch.setenv(safari_cookies.DISABLE_ENV, value)
        assert safari_cookies.disabled() and safari_cookies.available() is False
    monkeypatch.setenv(safari_cookies.DISABLE_ENV, "0")
    assert safari_cookies.available() is True
    monkeypatch.delenv(safari_cookies.DISABLE_ENV)
    monkeypatch.setenv(safari_cookies.SOCKET_ENV, str(sockets / "missing.sock"))
    assert safari_cookies.available() is False
    plain_file = sockets / "file"
    plain_file.write_text("not a socket")
    monkeypatch.setenv(safari_cookies.SOCKET_ENV, str(plain_file))
    assert safari_cookies.available() is False


def test_the_default_socket_is_where_the_exporter_puts_it(monkeypatch):
    monkeypatch.delenv(safari_cookies.SOCKET_ENV, raising=False)
    path = safari_cookies.socket_path()
    assert path.name == "exporter.sock" and path.parent.name == "safari-use"
    assert path.parent.parent.name == "Application Support"


# --- signing in with them ------------------------------------------------------------------


class _Context:
    def __init__(self, log: list[str]) -> None:
        self.log = log

    async def close(self) -> None:
        self.log.append("context.close")


class _Browser:
    def __init__(self, log: list[str], states: list[Any]) -> None:
        self.log, self.states = log, states

    async def new_context(self, **options: Any) -> _Context:
        self.states.append(options)
        self.log.append("new_context")
        return _Context(self.log)

    async def close(self) -> None:
        self.log.append("browser.close")


class _WebKit:
    def __init__(self, log: list[str], states: list[Any], launch_error: bool) -> None:
        self.log, self.states, self.launch_error = log, states, launch_error
        self.options: list[dict[str, Any]] = []

    async def launch(self, **options: Any) -> _Browser:
        self.options.append(options)
        if self.launch_error:
            raise RuntimeError("Executable doesn't exist")
        self.log.append("launch")
        return _Browser(self.log, self.states)

    async def launch_persistent_context(self, *args: Any, **options: Any) -> Any:
        raise AssertionError("the persistent profile must never get Safari's cookies")


class _Playwright:
    def __init__(self, webkit: _WebKit) -> None:
        self.webkit = webkit
        self.chromium = webkit


class _Manager:
    def __init__(self, webkit: _WebKit) -> None:
        self.playwright = _Playwright(webkit)

    async def __aenter__(self) -> _Playwright:
        return self.playwright

    async def __aexit__(self, *exc: Any) -> None:
        return None


@pytest.fixture
def fake_playwright(monkeypatch):
    class Fake:
        def __init__(self) -> None:
            self.log: list[str] = []
            self.states: list[Any] = []
            self.launch_error = False
            self.webkit = _WebKit(self.log, self.states, False)

    fake = Fake()

    def build() -> _Manager:
        fake.webkit.launch_error = fake.launch_error
        return _Manager(fake.webkit)

    module = ModuleType("playwright.async_api")
    module.async_playwright = build  # type: ignore[attr-defined]
    package = ModuleType("playwright")
    package.async_api = module  # type: ignore[attr-defined]
    monkeypatch.setitem(sys.modules, "playwright", package)
    monkeypatch.setitem(sys.modules, "playwright.async_api", module)
    return fake


@pytest.fixture
def stored(monkeypatch) -> list[tuple[str, str]]:
    saved: list[tuple[str, str]] = []

    class _Store:
        def set(self, name: str, value: str) -> None:
            saved.append((name, value))

    monkeypatch.setattr(safari_session, "CredentialStore", _Store)
    return saved


def _harvest_returns(monkeypatch, value: str, seen: list[dict[str, Any]] | None = None) -> None:
    async def harvest(context: Any, settings: Any, **options: Any) -> str:
        if seen is not None:
            seen.append(options)
        return value

    monkeypatch.setattr(safari_session, "_harvest_moodle_session", harvest)


async def test_renewal_signs_in_in_memory_and_stores_the_session(
    exporter, fake_playwright, stored, monkeypatch, tmp_path, capsys, caplog
):
    seen: list[dict[str, Any]] = []
    _harvest_returns(monkeypatch, "fresh-moodle-session", seen)
    caplog.set_level("DEBUG")

    assert await safari_session.renew_session_from_safari(_settings(tmp_path)) is True

    assert stored == [(campus.SESSION_CREDENTIAL_NAME, "fresh-moodle-session")]
    assert fake_playwright.webkit.options == [{"headless": True}]
    [options] = fake_playwright.states  # a throwaway context carrying Safari's cookies
    assert [c["name"] for c in options["storage_state"]["cookies"]][:1] == ["ESTSAUTHPERSISTENT"]
    assert fake_playwright.log == ["launch", "new_context", "context.close", "browser.close"]
    assert seen[0]["give_up_when_asked"] is True  # never waits for a person
    assert not (tmp_path / "profile").exists()  # nothing went into the browser profile
    shown = capsys.readouterr()
    assert SECRET not in shown.out + shown.err + caplog.text


async def test_cookies_that_do_not_finish_the_sso_store_nothing(
    exporter, fake_playwright, stored, monkeypatch, tmp_path
):
    _harvest_returns(monkeypatch, "")
    with pytest.raises(SafariCookiesError) as caught:
        await safari_session.renew_session_from_safari(_settings(tmp_path))
    assert caught.value.code == "sso_incomplete"
    assert stored == []
    assert fake_playwright.log[-2:] == ["context.close", "browser.close"]  # still cleaned up


async def test_a_denied_alert_never_starts_a_browser(
    exporter, fake_playwright, stored, monkeypatch, tmp_path
):
    exporter.answer = {"ok": False, "error": "denied_by_user"}
    _harvest_returns(monkeypatch, "should-not-be-used")
    with pytest.raises(SafariCookiesError) as caught:
        await safari_session.renew_session_from_safari(_settings(tmp_path))
    assert caught.value.code == "denied_by_user"
    assert fake_playwright.log == [] and stored == []


async def test_without_playwright_or_its_webkit_it_says_what_is_missing(
    exporter, stored, monkeypatch, tmp_path, fake_playwright
):
    fake_playwright.launch_error = True
    with pytest.raises(SafariCookiesError) as caught:
        await safari_session.renew_session_from_safari(_settings(tmp_path))
    assert caught.value.code == "no_browser" and "webkit" in str(caught.value)

    monkeypatch.setitem(sys.modules, "playwright", None)
    monkeypatch.setitem(sys.modules, "playwright.async_api", None)
    with pytest.raises(SafariCookiesError) as caught:
        await safari_session.renew_session_from_safari(_settings(tmp_path))
    assert caught.value.code == "no_browser" and "campus-usc[navegador]" in str(caught.value)
    assert stored == []


# --- the shared harvesting loop (also what the other logins use) -----------------------------


class _Page:
    def __init__(self, url: str, visible: set[str] | None = None) -> None:
        self.url = url
        self.visible = visible or set()
        self.visited: list[str] = []

    async def goto(self, url: str, **options: Any) -> None:
        self.visited.append(url)

    def locator(self, selector: str) -> Any:
        page = self

        class _L:
            @property
            def first(self) -> Any:
                return self

            async def is_visible(self, timeout: int = 0) -> bool:
                return selector in page.visible

        return _L()


class _HarvestContext:
    def __init__(self, page: _Page, cookies: list[dict[str, Any]]) -> None:
        self.pages = [page]
        self._cookies = cookies

    async def cookies(self, urls: list[str]) -> list[dict[str, Any]]:
        return self._cookies


@pytest.fixture
def instant(monkeypatch):
    async def no_sleep(_: float) -> None:
        return None

    monkeypatch.setattr(campus.asyncio, "sleep", no_sleep)


async def test_harvest_returns_the_session_moodle_accepts(monkeypatch, tmp_path, instant):
    page = _Page("https://cv.usc.es/my/")
    context = _HarvestContext(
        page,
        [
            {"name": "MoodleSession", "value": "guest"},
            {"name": "MoodleSession", "value": "logged-in"},
            {"name": "Other", "value": "x"},
        ],
    )

    async def accepts(settings: Any, cookie: str) -> bool:
        return cookie == "logged-in"

    monkeypatch.setattr(campus, "_cookie_is_authenticated", accepts)
    found = await campus._harvest_moodle_session(
        context, _settings(tmp_path), deadline=time.monotonic() + 30, timeout=30,
        give_up_when_asked=True,
    )  # fmt: skip
    assert found == "logged-in"
    assert page.visited == ["https://cv.usc.es/auth/oidc/?source=loginpage"]


async def test_harvest_gives_up_when_microsoft_wants_a_person(tmp_path, instant):
    page = _Page("https://login.microsoftonline.com/x", {"input[name='loginfmt']"})
    context = _HarvestContext(page, [])
    found = await campus._harvest_moodle_session(
        context, _settings(tmp_path), deadline=time.monotonic() + 30, timeout=30,
        give_up_when_asked=True,
    )  # fmt: skip
    assert found == ""


async def test_harvest_stops_at_the_deadline(tmp_path):
    page = _Page("https://login.microsoftonline.com/x")
    found = await campus._harvest_moodle_session(
        _HarvestContext(page, []), _settings(tmp_path), deadline=time.monotonic() - 1, timeout=1,
        give_up_when_asked=False,
    )  # fmt: skip
    assert found == ""
