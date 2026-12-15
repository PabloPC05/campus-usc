"""The launcher both desktop packagings call, and the window module without Tk.

What is checked here is the packaging contract: ``--check`` answers in JSON without opening
anything, a machine with no graphics gets exit code 3 and a sentence, an explicit attempt
closed midway reports 2, the strict keyring policy is set by the launcher (unless somebody
wrote another value down), and importing the package never drags Tk in.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from campus_usc_core.onboarding import __main__ as launcher
from campus_usc_core.onboarding import window
from campus_usc_core.onboarding.controller import KEYRING_ENV

REPO_ROOT = Path(__file__).resolve().parents[1]


@pytest.fixture(autouse=True)
def _no_qt_by_default(monkeypatch):
    """These tests are about the launcher's decisions, not about opening a real window.

    Qt may well be installed in the venv that runs the tests; the launcher must be driven with
    explicit answers, so «no Qt» is the default here and the Qt path is tested on its own.
    """

    monkeypatch.setattr(launcher, "_qt_available", lambda: False)


@pytest.fixture(autouse=True)
def _no_keyring_env_leaks(monkeypatch):
    """The launcher writes the policy into os.environ: never let it reach another test."""

    yield
    monkeypatch.delenv(KEYRING_ENV, raising=False)


def test_the_check_report_is_json_a_secret_free_answer_and_says_writes_are_off():
    report = launcher.check_report()
    encoded = json.dumps(report, ensure_ascii=False)
    assert report["launcher"] == launcher.LAUNCHER
    assert report["writes_enabled"] is False
    assert report["keyring"] in {"required", "auto"}
    assert isinstance(report["display"], bool)
    assert "MoodleSession=" not in encoded
    assert "cookie" not in encoded.casefold()


def test_check_prints_the_report_and_never_opens_a_window(capsys, monkeypatch):
    def forbidden(*args: object, **kwargs: object) -> int:
        raise AssertionError("--check no puede abrir la ventana")

    monkeypatch.setattr(launcher, "run_tk", forbidden)
    monkeypatch.setattr(launcher, "tk_display_available", lambda: True)
    assert launcher.main(["--check"]) == launcher.EXIT_OK
    printed = json.loads(capsys.readouterr().out)
    assert printed["launcher"] == launcher.LAUNCHER


def test_check_does_not_impose_the_keyring_policy(capsys, monkeypatch):
    monkeypatch.delenv(KEYRING_ENV, raising=False)
    assert launcher.main(["--check"]) == launcher.EXIT_OK
    capsys.readouterr()
    assert KEYRING_ENV not in os.environ


def test_without_a_display_it_says_so_and_does_not_fall_back_to_a_terminal(monkeypatch, capsys):
    monkeypatch.setattr(launcher, "tk_display_available", lambda: False)
    monkeypatch.setattr(launcher, "run_tk", lambda *a, **k: pytest.fail("no hay ventana que abrir"))
    code = launcher.main([])
    assert code == launcher.EXIT_NO_WINDOW
    stderr = capsys.readouterr().err
    assert "ventana" in stderr.casefold()
    assert "Traceback" not in stderr


def test_a_normal_close_is_zero_and_the_window_is_the_one_it_asked_for(monkeypatch):
    seen: list[int] = []
    monkeypatch.setattr(launcher, "tk_display_available", lambda: True)

    def fake_run(onboarding: object, **kwargs: object) -> int:
        seen.append(onboarding._minutes)  # type: ignore[attr-defined]
        return launcher.EXIT_OK

    monkeypatch.setattr(launcher, "run_tk", fake_run)
    assert launcher.main(["--minutes", "25"]) == launcher.EXIT_OK
    assert seen == [25]


def test_closing_the_window_mid_attempt_reports_two(monkeypatch):
    monkeypatch.setattr(launcher, "tk_display_available", lambda: True)
    monkeypatch.setattr(launcher, "run_tk", lambda *a, **k: launcher.EXIT_CLOSED_DURING_ATTEMPT)
    assert launcher.main([]) == launcher.EXIT_CLOSED_DURING_ATTEMPT


def test_the_launcher_requires_the_keyring_unless_somebody_wrote_another_value(
    monkeypatch,
):
    monkeypatch.setattr(launcher, "tk_display_available", lambda: True)
    monkeypatch.setattr(launcher, "run_tk", lambda *a, **k: 0)
    monkeypatch.delenv(KEYRING_ENV, raising=False)
    launcher.main([])
    assert os.environ[KEYRING_ENV] == launcher.STRICT_KEYRING
    monkeypatch.setenv(KEYRING_ENV, "auto")
    launcher.main([])
    assert os.environ[KEYRING_ENV] == "auto"


def test_a_window_that_cannot_be_built_is_a_sentence_not_a_traceback(monkeypatch, capsys):
    monkeypatch.setattr(launcher, "tk_display_available", lambda: True)

    def explode(*args: object, **kwargs: object) -> int:
        raise RuntimeError("sin Tk")

    monkeypatch.setattr(launcher, "run_tk", explode)
    assert launcher.main([]) == launcher.EXIT_NO_WINDOW
    stderr = capsys.readouterr().err
    assert "RuntimeError" in stderr
    assert "Traceback" not in stderr


def test_a_linux_server_without_display_has_no_window(monkeypatch):
    monkeypatch.setattr(window.sys, "platform", "linux")
    monkeypatch.delenv("DISPLAY", raising=False)
    monkeypatch.delenv("WAYLAND_DISPLAY", raising=False)
    assert window.display_available() is False


def test_with_tk_blocked_the_package_still_imports_and_reports_no_window():
    script = """
import sys

class Blocker:
    def find_spec(self, name, path=None, target=None):
        if name == "tkinter" or name.startswith("tkinter."):
            raise ImportError("sin Tk")
        return None

sys.meta_path.insert(0, Blocker())
from campus_usc_core.onboarding import Onboarding, display_available
from campus_usc_core.onboarding.controller import keyring_required
assert keyring_required() in (True, False)
assert display_available() is False, display_available()
print("sin-tk")
"""
    completed = subprocess.run(
        [sys.executable, "-c", script],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert completed.returncode == 0, completed.stderr
    assert completed.stdout.strip() == "sin-tk"


@pytest.mark.parametrize(
    ("session", "expected"),
    [
        ({"present": False, "credential": "none"}, "sin guardar"),
        ({"present": True, "credential": "keyring"}, "llavero del sistema"),
        ({"present": True, "credential": "private_file"}, "archivo privado"),
        ({"present": True, "credential": "environment"}, "variable de entorno"),
        ({"present": True, "credential": "inventado"}, "sin guardar"),
    ],
)
def test_the_session_line_says_where_the_session_lives(session, expected: str):
    assert expected in window._session_line(session)


def test_qt_is_preferred_when_it_is_installed(monkeypatch):
    monkeypatch.setattr(launcher, "_qt_available", lambda: True)
    from campus_usc_core.onboarding import qt_window

    calls: list[list[str]] = []
    monkeypatch.setattr(qt_window, "display_available", lambda: True)
    monkeypatch.setattr(qt_window, "main", lambda argv: calls.append(argv) or 0)
    monkeypatch.setattr(launcher, "run_tk", lambda *a, **k: pytest.fail("Qt está disponible"))
    assert launcher.main(["--minutes", "30"]) == launcher.EXIT_OK
    assert calls == [["--minutes", "30"]]
    assert launcher.check_report()["window"] == "qt"


def test_without_qt_the_fallback_is_tk_and_the_report_says_so(monkeypatch):
    monkeypatch.setattr(launcher, "tk_display_available", lambda: True)
    monkeypatch.setattr(launcher, "run_tk", lambda *a, **k: 0)
    assert launcher.check_report()["window"] == "tk"
    assert launcher.main([]) == launcher.EXIT_OK
