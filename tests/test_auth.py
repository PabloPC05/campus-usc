"""Expired or missing sessions: silent renewal first, the window only with someone there."""

from __future__ import annotations

import sys

import pytest

from campus_usc import auth, sources, store


class _Engine:
    def __init__(self) -> None:
        self.calls: list[str] = []
        self.renews = False


@pytest.fixture
def engine(monkeypatch):
    fake = _Engine()

    async def renew(settings, timeout=45):
        fake.calls.append("silent")
        return fake.renews

    async def window(settings, timeout):
        fake.calls.append("window")
        return {"authenticated": True}

    monkeypatch.setattr("campus_usc_core.campus.renew_session_silently", renew)
    monkeypatch.setattr("campus_usc_core.campus.interactive_login", window)
    monkeypatch.setattr(auth, "available", lambda: True)
    monkeypatch.setattr(auth, "has_screen", lambda: True)  # CI runners have no display
    monkeypatch.setattr(auth, "_settings", lambda: object())
    monkeypatch.setattr(auth, "remembers_someone", lambda settings=None: True)
    return fake


def test_the_first_time_the_window_opens_without_waiting(engine, monkeypatch):
    """No profile yet: nothing to renew silently, so no 20 s wait before the window."""

    monkeypatch.setattr(auth, "remembers_someone", lambda settings=None: False)
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["window"]


def test_a_profile_folder_means_someone_was_remembered(tmp_path):
    class Settings:
        browser_profile_dir = str(tmp_path / "perfil")

    assert auth.remembers_someone(Settings()) is False
    (tmp_path / "perfil" / "sistema-helium").mkdir(parents=True)
    assert auth.remembers_someone(Settings()) is True


def test_silent_renewal_needs_no_window(engine):
    engine.renews = True
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent"]


def test_background_never_opens_a_window_and_waits_before_retrying(engine):
    assert auth.ensure(interactive=False) is False
    assert auth.ensure(interactive=False) is False
    assert engine.calls == ["silent"]  # the second time it does not even try (10 min)


def test_with_someone_there_the_window_follows(engine, capsys):
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "window"]
    assert "Mantener la sesión iniciada" in capsys.readouterr().err
    # A good login clears the wait: the next expiry tries the silent way first again.
    assert store.read_state("login") == {}  # computer state, outside the account folder


def test_expired_session_is_renewed_and_the_screen_asked_again(monkeypatch):
    monkeypatch.delenv("CAMPUS_NO_LOGIN", raising=False)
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
    async def fake_fetch_all(keys):
        return {"cursos": sources.Result("cursos", error="caducó", login_needed=True)}

    monkeypatch.setattr(sources, "_fetch_all", fake_fetch_all)
    monkeypatch.setattr(auth, "ensure", lambda interactive: pytest.fail("no debía entrar"))
    assert sources.fetch_now(["cursos"], quiet=True)["cursos"].login_needed


def test_without_a_screen_only_the_silent_way_is_tried(engine, capsys, monkeypatch):
    monkeypatch.setattr(auth, "has_screen", lambda: False)
    assert auth.ensure(interactive=True) is False
    assert engine.calls == ["silent"]  # no window could ever open
    assert "campus entrar" in capsys.readouterr().err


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
def safari(engine, monkeypatch):
    """The exporter is there; its answer is scripted. Records the order of the attempts."""

    from campus_usc_core.safari_cookies import SafariCookiesError

    state = {"error": None, "renews": True}

    async def renew(settings, timeout=45, *, path=None):
        engine.calls.append("safari")
        if state["error"]:
            raise state["error"]
        return state["renews"]

    monkeypatch.setattr(auth, "safari_present", lambda: True)
    monkeypatch.setattr("campus_usc_core.safari_session.renew_session_from_safari", renew)
    state["Error"] = SafariCookiesError
    return state


def test_safari_comes_after_the_silent_way_and_before_the_window(safari, engine, capsys):
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "safari"]  # no window was needed
    err = capsys.readouterr().err
    assert "Pidiendo tu sesión de Microsoft a Safari: pulsa Permitir" in err
    assert "Sesión renovada con la de Safari" in err
    assert store.read_state("login") == {}  # a good login clears the wait


def test_the_silent_way_that_works_never_bothers_safari(safari, engine):
    engine.renews = True
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent"]


def test_background_never_asks_safari(safari, engine):
    assert auth.ensure(interactive=False) is False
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
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "safari", "window"]
    err = capsys.readouterr().err
    assert text in err and "CAMPUS_SIN_SAFARI=1" in err
    assert "Mantener la sesión iniciada" in err  # the usual window intro


def test_a_broken_renewal_is_not_fatal_either(safari, engine, capsys):
    safari["error"] = OSError("boom")
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "safari", "window"]
    assert "No pude entrar con la sesión de Safari" in capsys.readouterr().err


def test_without_a_window_browser_safari_can_still_try(safari, engine, monkeypatch):
    monkeypatch.setattr(auth, "available", lambda: False)
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["safari"]
    safari["error"] = safari["Error"]("denied_by_user", "no")
    engine.calls.clear()
    assert auth.ensure(interactive=True) is False  # no window to fall back to
    assert engine.calls == ["safari"]


def test_no_exporter_means_the_usual_flow_and_not_a_word(engine, monkeypatch, capsys):
    monkeypatch.setattr(auth, "safari_present", lambda: False)
    assert auth.ensure(interactive=True) is True
    assert engine.calls == ["silent", "window"]
    assert "Safari" not in capsys.readouterr().err


@pytest.mark.skipif(sys.platform == "win32", reason="the exporter is a Unix socket")
def test_the_environment_turns_safari_off(monkeypatch):
    import shutil
    import socket
    import tempfile
    from pathlib import Path

    folder = Path(tempfile.mkdtemp(prefix="su", dir="/tmp"))  # short: AF_UNIX paths are
    try:
        path = folder / "e.sock"
        server = socket.socket(socket.AF_UNIX)
        server.bind(str(path))
        monkeypatch.setenv("CAMPUS_SAFARI_SOCKET", str(path))
        monkeypatch.delenv("CAMPUS_SIN_SAFARI", raising=False)
        assert auth.safari_present() is True
        monkeypatch.setenv("CAMPUS_SIN_SAFARI", "1")
        assert auth.safari_present() is False
        server.close()
    finally:
        shutil.rmtree(folder, ignore_errors=True)
