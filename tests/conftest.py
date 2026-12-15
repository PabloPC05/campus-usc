from __future__ import annotations

import pytest
from campus_usc_core import academic_profile


@pytest.fixture(autouse=True)
def _isolate_caches(tmp_path_factory: pytest.TempPathFactory, monkeypatch) -> None:
    """Every cache (this CLI's and the engine's) lives in a throwaway folder."""

    root = tmp_path_factory.mktemp("cache")
    monkeypatch.setenv("USC_CACHE_DIR", str(root))
    monkeypatch.setenv("MCP_USC_CACHE_DIR", str(root / "campus"))
    monkeypatch.setenv("MCP_USC_CLI_CONFIG", str(tmp_path_factory.mktemp("config") / "campus.json"))
    monkeypatch.setenv("MCP_USC_NO_BACKGROUND", "1")
    monkeypatch.setenv("CAMPUS_NO_LOGIN", "1")  # tests never open a login browser
    # The session generation (and when the silent way last failed) is machine state: keep it
    # out of the developer's real config directory.
    monkeypatch.setenv("USC_SESSION_STATE_FILE", str(root / "session-state.json"))
    # ...nor ask a developer's Safari for cookies (the exporter would show its alert).
    monkeypatch.setenv("CAMPUS_SIN_SAFARI", "1")
    monkeypatch.delenv("CAMPUS_PLANO", raising=False)
    monkeypatch.delenv("USC_LOCATION_CACHE", raising=False)


@pytest.fixture(autouse=True)
def _account(_isolate_caches) -> None:
    """The tests run as one invented account, like a real run after `campus entrar`.

    Without an account the cache refuses to read or write private data on purpose, so the
    fixture has to say whose answers these are (the id is invented, never a real one).
    """

    from campus_usc import store

    store.learn_identity(4242)
    yield


@pytest.fixture(autouse=True)
def _no_personal_profile(tmp_path_factory: pytest.TempPathFactory, monkeypatch) -> None:
    """Never let a developer's own `mcp-usc setup` profile leak into the tests."""

    missing = tmp_path_factory.mktemp("profile") / "perfil.json"
    monkeypatch.setattr(academic_profile, "default_profile_path", lambda: missing)


@pytest.fixture(autouse=True)
def _never_a_real_browser(monkeypatch) -> None:
    """`campus abrir` (and `entrar pegar`) hand an address to the system browser.

    In a test that is never the real browser: a URL invented in a fixture, opened on
    cv.usc.es, is a request against the Campus with the person's own session. Tests that
    need the address set `webbrowser.open` themselves; that patch is applied after this
    fixture, so it wins.
    """

    def refused(*args: object, **kwargs: object) -> bool:
        raise AssertionError("un test no puede abrir el navegador de verdad: simúlalo")

    monkeypatch.setattr("webbrowser.open", refused)
    monkeypatch.setattr("webbrowser.open_new_tab", refused)


@pytest.fixture(autouse=True)
def _core_alone(monkeypatch):
    """The core's tests see no installed module (modulos/horarios has its own tests)."""

    from campus_usc import modulos

    monkeypatch.setattr(modulos, "KNOWN", ())
    modulos.reset()
    yield
    modulos.reset()
