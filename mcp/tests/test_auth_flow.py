"""One way in: what every front end is promised by `campus_usc_core.auth_flow`.

Nothing here opens a browser, reaches the Campus or touches the real keyring: the steps are
scripted and the credential store lives in a dictionary.
"""

from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Any

import pytest
from campus_usc_core import auth_flow
from campus_usc_core.settings import Settings


def _settings(tmp_path: Path) -> Settings:
    return Settings(
        moodle_url="https://cv.usc.es",
        moodle_token=None,
        browser_channel="auto",
        browser_profile_dir=tmp_path / "perfil",
        exam_sources=(),
    )


@pytest.fixture
def keyring_in_memory(monkeypatch, tmp_path):
    """A keyring that answers from a dict; the private file goes to a throwaway folder."""

    from campus_usc_core import credentials

    values: dict[tuple[str, str], str] = {}
    monkeypatch.setattr(credentials.keyring, "get_password", lambda s, n: values.get((s, n)))
    monkeypatch.setattr(
        credentials.keyring, "set_password", lambda s, n, v: values.__setitem__((s, n), v)
    )
    monkeypatch.setattr(
        credentials.keyring, "delete_password", lambda s, n: values.pop((s, n), None)
    )
    monkeypatch.setenv("USC_CREDENTIALS_FILE", str(tmp_path / "conf" / "credenciales.json"))
    return values


@pytest.fixture
def machine(monkeypatch):
    """What the machine has. Mutate the returned dict to describe another computer."""

    state: dict[str, Any] = {
        "system": "chrome",
        "bundled": False,
        "screen": True,
        "exporter": False,
        "blocked": False,
        "remembers": True,
    }
    monkeypatch.setattr(auth_flow, "system_browser_name", lambda: state["system"])
    monkeypatch.setattr(auth_flow, "bundled_browser", lambda: state["bundled"])
    monkeypatch.setattr(auth_flow, "has_screen", lambda: state["screen"])
    monkeypatch.setattr(
        auth_flow, "_safari_presence", lambda: (state["exporter"], state["blocked"])
    )
    monkeypatch.setattr(auth_flow, "remembers_someone", lambda settings=None: state["remembers"])
    return state


@pytest.fixture
def steps(monkeypatch):
    """The three steps, scripted. ``calls`` records which one ran, in order."""

    class Steps:
        def __init__(self) -> None:
            self.calls: list[str] = []
            self.silent = False
            self.window_error: BaseException | None = None
            self.safari_error: BaseException | None = None
            self.identity: dict[str, Any] | None = None
            self.window_options: dict[str, Any] = {}

    step = Steps()

    async def silent(settings, options):
        step.calls.append("silent")
        return step.silent

    async def safari(settings, options):
        step.calls.append("safari")
        if step.safari_error is not None:
            raise step.safari_error
        return True

    async def window(settings, options):
        step.calls.append("window")
        step.window_options = {"headless": options.headless, "minutes": options.minutes}
        if step.window_error is not None:
            raise step.window_error
        return None

    async def status(settings):
        step.calls.append("identity")
        return step.identity

    monkeypatch.setattr(auth_flow, "_renew_silently", silent)
    monkeypatch.setattr(auth_flow, "_renew_from_personal_browser", safari)
    monkeypatch.setattr(auth_flow, "_sign_in_window", window)
    monkeypatch.setattr(auth_flow, "_status", status)
    return step


# --- what this computer can do ---------------------------------------------------------------


def test_capabilities_answers_without_opening_anything(machine, keyring_in_memory, tmp_path):
    local = auth_flow.capabilities(_settings(tmp_path))

    assert local["window"] is True
    assert local["system_browser"] == "chrome"
    assert local["screen"] is True
    assert local["window_unavailable"] == ""
    assert local["methods"] == ["moodle_http_session", "browser_window", "silent_renewal"]


def test_without_a_browser_only_pasting_is_left(machine, keyring_in_memory, tmp_path):
    machine["system"] = None
    machine["bundled"] = False

    local = auth_flow.capabilities(_settings(tmp_path))

    assert local["window"] is False
    assert local["window_unavailable"] == "no_browser"
    assert local["methods"] == ["moodle_http_session"]  # nothing else can open


def test_a_server_over_ssh_can_still_renew_but_never_opens_a_window(
    machine, keyring_in_memory, tmp_path
):
    machine["screen"] = False

    local = auth_flow.capabilities(_settings(tmp_path))

    assert local["window"] is True and local["screen"] is False
    assert local["window_unavailable"] == "no_screen"
    assert "silent_renewal" in local["methods"]


def test_the_kill_switch_wins_over_the_personal_browser(machine, keyring_in_memory, tmp_path):
    machine["exporter"] = True
    assert auth_flow.capabilities(_settings(tmp_path))["safari_allowed"] is True

    machine["blocked"] = True  # CAMPUS_SIN_SAFARI=1

    local = auth_flow.capabilities(_settings(tmp_path))
    assert local["safari_allowed"] is False
    assert "safari_session" not in local["methods"]


def test_capabilities_says_where_the_session_is_without_showing_it(
    machine, keyring_in_memory, tmp_path
):
    from campus_usc_core.session_auth import start_session

    start_session("cookie0123456789abcdef", credential_store=_MemoryStore(keyring_in_memory))

    local = auth_flow.capabilities(_settings(tmp_path))

    assert local["session"]["present"] is True
    assert local["session"]["credential"] == "keyring"
    assert local["session"]["generation"]["epoch"] >= 1
    assert "cookie0123456789abcdef" not in json.dumps(local)


class _MemoryStore:
    """The engine's credential store, over the fixture's dictionary."""

    def __init__(self, values: dict[tuple[str, str], str]) -> None:
        self.values = values

    def set(self, name: str, value: str) -> None:
        self.values[("mcp-usc", name)] = value

    def get(self, name: str) -> str | None:
        return self.values.get(("mcp-usc", name))

    def delete(self, name: str) -> None:
        self.values.pop(("mcp-usc", name), None)


# --- the ladder -------------------------------------------------------------------------------


async def test_the_silent_way_ends_the_ladder(machine, keyring_in_memory, steps, tmp_path):
    steps.silent = True

    result = await auth_flow.log_in(_settings(tmp_path))

    assert steps.calls == ["silent"]
    assert result.method == auth_flow.SILENT_METHOD and result.renewed is True
    assert set(result.generation) == {"epoch", "local"}  # a generation is always reported


async def test_the_window_reports_who_is_in(machine, keyring_in_memory, steps, tmp_path):
    steps.identity = {"user_id": 42, "user_name": "Ana Proba", "site_name": "Campus"}

    result = await auth_flow.log_in(_settings(tmp_path))

    assert steps.calls == ["silent", "window", "identity"]
    assert result.method == auth_flow.WINDOW_METHOD
    assert (result.user_id, result.user_name, result.site_name) == (42, "Ana Proba", "Campus")
    assert result.identity_known is True


async def test_an_unknown_identity_never_fails_the_login(
    machine, keyring_in_memory, steps, tmp_path
):
    steps.identity = None  # the probe could not answer

    result = await auth_flow.log_in(_settings(tmp_path))

    assert result.authenticated is True
    assert result.identity_known is False and result.user_name == ""


async def test_nothing_is_stored_when_nobody_is_there(machine, keyring_in_memory, steps, tmp_path):
    with pytest.raises(auth_flow.LoginUnavailable) as raised:
        await auth_flow.log_in(_settings(tmp_path), auth_flow.LoginOptions(interactive=False))
    assert raised.value.code == "needs_person"
    assert steps.calls == ["silent"]  # no window, no alert, no personal browser
    assert auth_flow.recently_failed() is True  # and not retried for ten minutes


async def test_the_first_time_needs_no_silent_wait(machine, keyring_in_memory, steps, tmp_path):
    machine["remembers"] = False

    await auth_flow.log_in(_settings(tmp_path))

    assert steps.calls == ["window", "identity"]


async def test_headless_is_only_used_when_asked(machine, keyring_in_memory, steps, tmp_path):
    await auth_flow.log_in(_settings(tmp_path))
    assert steps.window_options["headless"] is False

    steps.calls.clear()
    result = await auth_flow.log_in(
        _settings(tmp_path), auth_flow.LoginOptions(headless=True, minutes=2)
    )
    assert steps.window_options == {"headless": True, "minutes": 2}
    assert result.headless is True


async def test_the_personal_browser_needs_the_opt_in(machine, keyring_in_memory, steps, tmp_path):
    machine["exporter"] = True
    machine["system"] = None  # no window to fall back to

    with pytest.raises(auth_flow.LoginUnavailable) as raised:
        await auth_flow.log_in(_settings(tmp_path))
    assert raised.value.code == "no_browser"
    assert steps.calls == []

    steps.calls.clear()
    result = await auth_flow.log_in(_settings(tmp_path), auth_flow.LoginOptions(safari=True))
    assert steps.calls == ["safari", "identity"]
    assert result.method == auth_flow.SAFARI_METHOD


async def test_the_personal_browser_saying_no_opens_the_window_with_the_reason(
    machine, keyring_in_memory, steps, tmp_path
):
    machine["exporter"] = True
    steps.safari_error = auth_flow.LoginUnavailable("safari_denied_by_user", "Dijiste que no")

    result = await auth_flow.log_in(_settings(tmp_path), auth_flow.LoginOptions(safari=True))

    assert steps.calls == ["silent", "safari", "window", "identity"]
    assert result.method == auth_flow.WINDOW_METHOD


async def test_nothing_at_all_is_reported_as_one_code(machine, keyring_in_memory, steps, tmp_path):
    machine["system"] = None
    machine["bundled"] = False

    with pytest.raises(auth_flow.LoginUnavailable) as raised:
        await auth_flow.log_in(_settings(tmp_path))
    assert raised.value.code == "no_browser"
    assert raised.value.as_dict()["message"]
    assert steps.calls == []


async def test_cancelling_before_anything_opens(machine, keyring_in_memory, steps, tmp_path):
    options = auth_flow.LoginOptions(cancel=lambda: True)

    with pytest.raises(auth_flow.LoginCancelled):
        await auth_flow.log_in(_settings(tmp_path), options)
    assert steps.calls == []
    assert auth_flow.recently_failed() is False  # a cancel is not a failed attempt


async def test_cancelling_during_the_window_is_not_an_error(
    machine, keyring_in_memory, monkeypatch, tmp_path
):
    """«Cancelar» while the browser is open: nobody finished, and that is not a failure."""

    cancelled = {"now": False}

    async def nobody_finished(settings, timeout, *, cancel=None, headless=False):
        cancelled["now"] = True  # the person pressed «Cancelar» and closed the window
        raise TimeoutError("Se acabó el tiempo.")

    async def silent(settings, options):
        return False

    monkeypatch.setattr(auth_flow, "_renew_silently", silent)
    monkeypatch.setattr("campus_usc_core.campus.interactive_login", nobody_finished)

    with pytest.raises(auth_flow.LoginCancelled):
        await auth_flow.log_in(
            _settings(tmp_path), auth_flow.LoginOptions(cancel=lambda: cancelled["now"])
        )


async def test_a_window_that_closed_is_reported_with_its_reason(
    machine, keyring_in_memory, steps, tmp_path
):
    steps.window_error = auth_flow.LoginUnavailable("window_failed", "Cerraste la ventana.")

    with pytest.raises(auth_flow.LoginUnavailable) as raised:
        await auth_flow.log_in(_settings(tmp_path))
    assert raised.value.code == "window_failed"


async def test_the_silent_step_alone_never_opens_anything(
    machine, keyring_in_memory, steps, tmp_path
):
    steps.silent = True
    result = await auth_flow.renew(_settings(tmp_path))
    assert result is not None and result.renewed is True
    assert steps.calls == ["silent"]

    steps.silent = False
    assert await auth_flow.renew(_settings(tmp_path)) is None


# --- closing and pasting ----------------------------------------------------------------------


async def test_logging_out_closes_and_forgets(machine, keyring_in_memory, monkeypatch, tmp_path):
    from campus_usc_core import session_auth

    profile = tmp_path / "perfil" / "sistema-chrome"
    profile.mkdir(parents=True)

    async def remote(settings, **_options):
        return {"authenticated": False, "remote_logout": True, "local_session_removed": True}

    monkeypatch.setattr(session_auth, "end_campus_session", remote)

    result = await auth_flow.log_out(_settings(tmp_path))

    assert result["remote_logout"] is True
    assert result["browser_profile_forgotten"] is True
    assert not (tmp_path / "perfil").exists()  # Microsoft's «keep me signed in» goes with it


async def test_logging_out_here_only_keeps_the_campus_session(
    machine, keyring_in_memory, monkeypatch, tmp_path
):
    from campus_usc_core import session_auth

    monkeypatch.setattr(
        session_auth,
        "forget_session_cookie",
        lambda **_options: {"authenticated": False, "local_session_removed": True},
    )

    result = await auth_flow.log_out(
        _settings(tmp_path), remote=False, forget_browser_profile=False
    )

    assert result["local_session_removed"] is True
    assert "remote_logout" not in result
    assert result["browser_profile_forgotten"] is False


async def test_importing_a_cookie_answers_in_the_same_shape(
    machine, keyring_in_memory, monkeypatch, tmp_path
):
    from campus_usc_core import session_auth

    async def imported(settings, cookie):
        return {"authenticated": True, "user_id": 7, "user_name": "Ana", "site_name": "Campus"}

    monkeypatch.setattr(session_auth, "import_session_cookie", imported)

    result = await auth_flow.import_cookie(_settings(tmp_path), "cookie0123456789")

    assert result.method == auth_flow.COOKIE_METHOD
    assert (result.user_id, result.user_name) == (7, "Ana")
    assert set(result.as_dict()) >= {"authenticated", "generation", "credential"}


# --- the wait between silent attempts ---------------------------------------------------------


def test_a_failed_silent_attempt_is_not_retried_for_ten_minutes(monkeypatch, tmp_path):
    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(tmp_path / "session-state.json"))
    assert auth_flow.recently_failed() is False

    auth_flow._note_silent(ok=False)
    assert auth_flow.recently_failed() is True
    assert auth_flow.recently_failed(now=time.time() + 10_000) is False

    auth_flow._note_silent(ok=True)
    assert auth_flow.recently_failed() is False


def test_a_broken_wait_file_is_ignored(monkeypatch, tmp_path):
    state = tmp_path / "session-state.json"
    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(state))
    (tmp_path / "auth-flow.json").write_text("not json", encoding="utf-8")

    assert auth_flow.recently_failed() is False  # an unreadable wait is no reason to skip


def test_the_result_is_json_ready_and_carries_no_secret():
    result = auth_flow.LoginResult(
        method=auth_flow.WINDOW_METHOD,
        user_id=1,
        user_name="Ana",
        identity_known=True,
        credential="keyring",
        generation={"epoch": 2, "local": 0},
    )
    payload = json.dumps(result.as_dict(), ensure_ascii=False)
    assert '"authenticated": true' in payload
    assert result.as_dict()["authenticated"] is True


async def test_the_options_are_validated(machine, keyring_in_memory, steps, tmp_path):
    for minutes in (0, 10_000):
        with pytest.raises(ValueError):
            await auth_flow.log_in(_settings(tmp_path), auth_flow.LoginOptions(minutes=minutes))
    assert steps.calls == []  # nothing was opened for an impossible request


def test_the_personal_browser_is_never_a_default(monkeypatch):
    monkeypatch.delenv(auth_flow.SAFARI_ENV, raising=False)
    assert auth_flow.safari_requested() is False
    assert auth_flow.safari_requested(True) is True
    monkeypatch.setenv(auth_flow.SAFARI_ENV, "1")
    assert auth_flow.safari_requested() is True
