"""Expired or missing sessions: silent renewal first, the window only with someone there.

The order of attempts lives in :mod:`campus_usc_core.auth_flow` (shared with `mcp-usc login`
and the graphical installer); these tests are about the terminal's wording on top of it.
"""

from __future__ import annotations

import pytest
from campus_usc_core import auth_flow

from campus_usc import auth, sources


class _Engine:
    """What the login browser would do, scripted: no window, no network, no keyring."""

    def __init__(self) -> None:
        self.calls: list[str] = []
        self.renews = False
        self.window_error: BaseException | None = None

    async def renew(self, settings, timeout=45, *, cancel=None):
        self.calls.append("silent")
        return self.renews

    async def window(self, settings, timeout, *, cancel=None, headless=False):
        self.calls.append("window")
        if self.window_error is not None:
            raise self.window_error
        return {"authenticated": True}


async def _unknown_identity(settings):
    """The identity probe after a login: one request, and it never fails the login."""

    return None


@pytest.fixture(autouse=True)
def _scripted_engine_only(monkeypatch) -> None:
    """Every attempt below is a fake: nothing real can open, hence the login is allowed."""

    monkeypatch.delenv("CAMPUS_NO_LOGIN", raising=False)


@pytest.fixture
def machine(monkeypatch) -> dict:
    """What this computer can do. Mutate the dict to test another machine."""

    local: dict = {
        "window": True,
        "system_browser": "chrome",
        "bundled_browser": False,
        "screen": True,
        "headless": True,
        "safari_exporter": False,
        "safari_allowed": False,
        "profile_remembers": True,
        "silent_retry_pending": False,
        "window_unavailable": "",
        "methods": [],
        "session": {"present": False, "credential": "none", "generation": {}},
    }
    monkeypatch.setattr(auth_flow, "capabilities", lambda settings=None: dict(local))
    monkeypatch.setattr(auth_flow, "_credential_location", lambda: "none")
    monkeypatch.setattr(auth_flow, "_status", _unknown_identity)
    monkeypatch.setattr(auth, "_settings", lambda: object())
    return local


@pytest.fixture
def engine(monkeypatch):
    fake = _Engine()
    monkeypatch.setattr("campus_usc_core.campus.renew_session_silently", fake.renew)
    monkeypatch.setattr("campus_usc_core.campus.interactive_login", fake.window)
    return fake


def test_the_first_time_the_window_opens_without_waiting(machine, engine):
    """No profile yet: nothing to renew silently, so no 20 s wait before the window."""

    machine["profile_remembers"] = False
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["window"]


def test_a_profile_folder_means_someone_was_remembered(tmp_path):
    class Settings:
        browser_profile_dir = str(tmp_path / "perfil")

    assert auth.remembers_someone(Settings()) is False
    (tmp_path / "perfil" / "sistema-helium").mkdir(parents=True)
    assert auth.remembers_someone(Settings()) is True


def test_silent_renewal_needs_no_window(machine, engine):
    engine.renews = True
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent"]


def test_background_never_opens_a_window_and_waits_before_retrying(machine, engine):
    assert auth.ensure(interactive=False) is False
    assert auth.ensure(interactive=False) is False
    assert engine.calls == ["silent"]  # the second time it does not even try (10 min)
    assert auth_flow.recently_failed() is True


def test_with_someone_there_the_window_follows(machine, engine, capsys):
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "window"]
    assert "Mantener la sesión iniciada" in capsys.readouterr().err
    # A good login clears the wait: the next expiry tries the silent way first again.
    assert auth_flow.recently_failed() is False


def test_the_environment_can_forbid_any_login(machine, engine, monkeypatch):
    """CAMPUS_NO_LOGIN=1: a script that must never be interrupted by a browser."""

    monkeypatch.setenv("CAMPUS_NO_LOGIN", "1")
    assert auth.ensure(interactive=True) is False
    assert engine.calls == []


def test_a_closed_window_says_so_instead_of_a_traceback(machine, engine, capsys):
    engine.window_error = TimeoutError("Se acabó el tiempo para entrar.")
    assert auth.ensure(interactive=True) is False
    assert "Se acabó el tiempo" in capsys.readouterr().err


def test_expired_session_is_renewed_and_the_screen_asked_again(monkeypatch):
    answers = iter(
        [
            {"cursos": sources.Result("cursos", error="caducó", login_needed=True)},
            {"cursos": sources.Result("cursos", [{"id": 1}], 0.0)},
        ]
    )

    async def fake_fetch_all(keys):
        return next(answers)

    renewals: list[bool] = []
    monkeypatch.setattr(sources, "_fetch_all", fake_fetch_all)
    monkeypatch.setattr(auth, "ensure", lambda interactive: renewals.append(interactive) or True)
    result = sources.fetch_now(["cursos"], quiet=True)["cursos"]
    assert result.ok and result.data == [{"id": 1}]
    assert renewals == [False]  # quiet (background): silent only


def test_no_login_when_disabled(monkeypatch):
    monkeypatch.setenv("CAMPUS_NO_LOGIN", "1")  # its subject: the switch itself

    async def fake_fetch_all(keys):
        return {"cursos": sources.Result("cursos", error="caducó", login_needed=True)}

    monkeypatch.setattr(sources, "_fetch_all", fake_fetch_all)
    monkeypatch.setattr(auth, "ensure", lambda interactive: pytest.fail("no debía entrar"))
    assert sources.fetch_now(["cursos"], quiet=True)["cursos"].login_needed


def test_without_a_screen_only_the_silent_way_is_tried(machine, engine, capsys):
    machine["screen"] = False
    machine["window_unavailable"] = "no_screen"
    assert auth.ensure(interactive=True) is False
    assert engine.calls == ["silent"]  # no window could ever open
    assert "campus entrar" in capsys.readouterr().err


def test_without_any_browser_nothing_is_tried(machine, engine, capsys):
    machine["window"] = False
    machine["window_unavailable"] = "no_browser"
    assert auth.ensure(interactive=True) is False
    assert engine.calls == []
    assert capsys.readouterr().err == ""  # `campus entrar` explains it before getting here


def test_the_message_says_whether_you_never_logged_in_and_how(monkeypatch):
    from campus_usc import ui

    expired = {"cursos": sources.Result("cursos", error="x", login_needed=True)}
    monkeypatch.setattr(auth, "session_saved", lambda: False)
    monkeypatch.setattr(auth, "has_screen", lambda: False)
    text = ui.status_line(expired)
    # one command for everyone: `campus entrar` itself knows when there is no window
    assert "No has entrado en el Campus" in text and "campus entrar" in text
    assert "--pegar" not in text
    monkeypatch.setattr(auth, "session_saved", lambda: True)
    monkeypatch.setattr(auth, "has_screen", lambda: True)
    text = ui.status_line(expired)
    assert "La sesión del Campus caducó" in text and "campus entrar" in text


# --- Safari's Microsoft session (the safari-use exporter) -------------------------------------


@pytest.fixture
def safari(machine, engine, monkeypatch):
    """The exporter is there, and answering is scripted. It is never asked by default."""

    from campus_usc_core.safari_cookies import SafariCookiesError

    machine["safari_exporter"] = True
    machine["safari_allowed"] = True
    state: dict = {"error": None, "renews": True, "Error": SafariCookiesError}

    async def renew(settings, timeout=45, *, path=None):
        engine.calls.append("safari")
        if state["error"]:
            raise state["error"]
        return state["renews"]

    monkeypatch.setattr("campus_usc_core.safari_session.renew_session_from_safari", renew)
    return state


def test_safari_is_never_asked_unless_the_person_asks(safari, engine, capsys):
    """Reading another program's cookies is their decision, never this program's default."""

    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "window"]
    assert "Safari" not in capsys.readouterr().err


def test_the_environment_can_give_the_opt_in_once(safari, engine, monkeypatch):
    monkeypatch.setenv("CAMPUS_SESION_SAFARI", "1")
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "safari"]


def test_safari_comes_after_the_silent_way_and_before_the_window(safari, engine, capsys):
    assert auth.ensure(interactive=True, safari=True) is True
    assert engine.calls == ["silent", "safari"]  # no window was needed
    err = capsys.readouterr().err
    assert "Pidiendo tu sesión de Microsoft a Safari: pulsa Permitir" in err
    assert "Sesión renovada con la de Safari" in err
    assert auth_flow.recently_failed() is False  # a good login clears the wait


def test_the_silent_way_that_works_never_bothers_safari(safari, engine):
    engine.renews = True
    assert auth.ensure(interactive=True, safari=True) is True
    assert engine.calls == ["silent"]


def test_background_never_asks_safari(safari, engine):
    assert auth.ensure(interactive=False, safari=True) is False
    assert engine.calls == ["silent"]  # an alert nobody asked for would be rude


@pytest.mark.parametrize(
    ("code", "text"),
    [
        ("denied_by_user", "Dijiste que no"),
        ("cannot_read", "no pudo leer"),
        ("sso_incomplete", "Microsoft aún pide algo"),
        ("no_cookies", "Safari no tiene guardada"),
        ("no_browser", "navegador"),
        ("unavailable", "no está en marcha"),
    ],
)
def test_when_safari_cannot_the_window_follows_with_a_reason(safari, engine, capsys, code, text):
    safari["error"] = safari["Error"](code, f"Mensaje: {text}")
    assert auth.ensure(interactive=True, safari=True) is True
    assert engine.calls == ["silent", "safari", "window"]
    err = capsys.readouterr().err
    assert text in err and "CAMPUS_SIN_SAFARI=1" in err
    assert "Mantener la sesión iniciada" in err  # the usual window intro


def test_a_broken_renewal_is_not_fatal_either(safari, engine, capsys):
    safari["error"] = OSError("boom")
    assert auth.ensure(interactive=True, safari=True) is True
    assert engine.calls == ["silent", "safari", "window"]
    err = capsys.readouterr().err
    assert "boom" in err and "CAMPUS_SIN_SAFARI=1" in err


def test_without_a_window_browser_safari_can_still_try(safari, engine, machine):
    machine["window"] = False
    machine["window_unavailable"] = "no_browser"
    assert auth.ensure(interactive=True, safari=True) is True
    assert engine.calls == ["safari"]
    safari["error"] = safari["Error"]("denied_by_user", "no")
    engine.calls.clear()
    assert auth.ensure(interactive=True, safari=True) is False  # no window to fall back to
    assert engine.calls == ["safari"]


def test_safari_present_needs_the_exporter_and_no_kill_switch(monkeypatch):
    from campus_usc_core import safari_cookies

    monkeypatch.setattr(safari_cookies, "available", lambda: True)
    monkeypatch.setattr(safari_cookies, "disabled", lambda: False)
    assert auth.safari_present() is True
    monkeypatch.setattr(safari_cookies, "disabled", lambda: True)
    assert auth.safari_present() is False  # CAMPUS_SIN_SAFARI=1 wins over the opt-in


def test_no_exporter_means_the_usual_flow_and_not_a_word(engine, capsys, machine):
    machine["safari_exporter"] = False
    assert auth.ensure(interactive=True, safari=True) is True
    assert engine.calls == ["silent", "window"]
    assert "Safari" not in capsys.readouterr().err
