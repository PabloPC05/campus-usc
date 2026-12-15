"""No engine: this surface has nothing real to reach, and that is checked, not promised.

PR #26 shipped a ``--mode engine`` that copied the real ``READ_ONLY`` tools into an OAuth server
whose identity was one hard-coded synthetic subject. Since no credential was bound to the
request, the engine resolved credentials through its global ladder — environment, keyring,
``credenciales.json`` — so *any* bearer token was answered with the host's Moodle session. That
is the failure this file exists to make impossible, in four independent layers:

1. **configuration** refuses the flags that would wire an engine, and refuses to start on a host
   that already holds a Campus credential;
2. **code** cannot reach the engine: no module of this package imports the service, the campus
   client, the credential store or the settings ladder. A static scan asserts it;
3. **the registry** refuses any provider that does not declare itself a simulation;
4. **the write path** is off unless a deployment enables it *and* supplies a signing key.
"""

from __future__ import annotations

import ast
import os
from pathlib import Path

import pytest

from campus_usc_remote.config import (
    READ_SCOPE,
    ConfigError,
    RemoteConfig,
    reject_engine_environment,
)
from campus_usc_remote.contract import Principal
from campus_usc_remote.isolation import IsolationError, PrincipalRegistry
from campus_usc_remote.simulated import SimulatedReadProvider

SRC = Path(__file__).resolve().parents[1] / "src" / "campus_usc_remote"

# The only part of the engine this package may use: the pure normalisation of the shapes it
# returns. Anything else is a door to a real Campus.
ALLOWED_ENGINE_IMPORTS = {"campus_usc_core.domain"}
FORBIDDEN_ENGINE_MODULES = {
    "campus_usc_core.service",
    "campus_usc_core.campus",
    "campus_usc_core.auth_flow",
    "campus_usc_core.credentials",
    "campus_usc_core.settings",
    "campus_usc_core.session_auth",
    "campus_usc_core.safari_session",
    "campus_usc_core.public_web",
    "campus_usc_core.request_credentials",
}


@pytest.mark.parametrize(
    "flag",
    [
        "REMOTE_ALLOW_ENGINE",
        "REMOTE_ENGINE_MODE",
        "MCP_USC_CONNECTOR_MODE",
        "MCP_USC_CONNECTOR_PUBLIC",
    ],
)
def test_the_engine_switch_is_refused(flag: str) -> None:
    with pytest.raises(ConfigError):
        reject_engine_environment({flag: "engine"})
    with pytest.raises(ConfigError):
        reject_engine_environment({flag: "1"})


@pytest.mark.parametrize(
    "name",
    [
        "USC_MOODLE_SESSION",
        "USC_MOODLE_TOKEN",
        "USC_MOODLE_TOKEN_FILE",
        "USC_CREDENTIALS_FILE",
        "USC_BROWSER_PROFILE",
        "MCP_USC_STATE_SECRET",
    ],
)
def test_a_host_with_a_campus_credential_refuses_to_serve(name: str) -> None:
    with pytest.raises(ConfigError):
        reject_engine_environment({name: "cualquier-valor-inventado"})


def test_a_clean_environment_is_accepted() -> None:
    reject_engine_environment({"REMOTE_ISSUER_URL": "https://remoto.invalid"})


def test_the_app_refuses_to_build_on_a_host_with_a_campus_session(monkeypatch) -> None:
    from campus_usc_remote.app import create_app

    monkeypatch.setenv("USC_MOODLE_SESSION", "MoodleSession=inventada")
    config = RemoteConfig(
        issuer_url="http://127.0.0.1:9080",
        resource_url="http://127.0.0.1:9080/mcp",
        allow_simulated_identities=True,
    ).validated()
    with pytest.raises(ConfigError):
        create_app(config=config)


def test_no_module_of_the_package_imports_the_engine() -> None:
    """A static scan, because the property is about the code, not about a request.

    The prototype's whole claim is that a credential cannot enter the process. An import of the
    engine's service would break it silently, at a place no request-level test would reach.
    """

    offenders: list[str] = []
    for path in sorted(SRC.glob("*.py")):
        tree = ast.parse(path.read_text(encoding="utf-8"))
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    if alias.name.startswith("campus_usc_core") and (
                        alias.name not in ALLOWED_ENGINE_IMPORTS
                    ):
                        offenders.append(f"{path.name}: import {alias.name}")
            elif isinstance(node, ast.ImportFrom):
                module = node.module or ""
                if module.startswith("campus_usc_core") and module not in ALLOWED_ENGINE_IMPORTS:
                    offenders.append(f"{path.name}: from {module} import …")
                if module in FORBIDDEN_ENGINE_MODULES:
                    offenders.append(f"{path.name}: from {module} import …")
    assert offenders == [], f"el paquete remoto importa el motor real: {offenders}"


def test_the_package_never_names_a_real_host_in_code() -> None:
    """No real host in a string literal: a bare ``HOST = "cv.usc.es"`` would be a use, too.

    Reading the AST instead of the lines is the difference between catching a URL and catching
    the constant somebody would actually write.
    """

    real_hosts = ("cv.usc.es", "usc.gal")
    offenders: list[str] = []
    for path in sorted(SRC.glob("*.py")):
        tree = ast.parse(path.read_text(encoding="utf-8"))
        # A docstring may *explain* what the package does not do; that is prose, not a use. Any
        # other literal that names the host would be a use, and is what this catches.
        docstrings: set[int] = set()
        for node in ast.walk(tree):
            if isinstance(node, ast.Module | ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef):
                body = getattr(node, "body", [])
                if (
                    body
                    and isinstance(body[0], ast.Expr)
                    and isinstance(body[0].value, ast.Constant)
                ):
                    docstrings.add(id(body[0].value))
        for node in ast.walk(tree):
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                if id(node) in docstrings:
                    continue
                if any(host in node.value for host in real_hosts):
                    offenders.append(f"{path.name}:{node.lineno}: {node.value[:60]}")
    assert offenders == [], f"hay un host real en un literal del paquete: {offenders}"


def test_the_registry_refuses_a_provider_that_is_not_a_simulation() -> None:
    class Realish(SimulatedReadProvider):
        fictitious = False

    principals = {"prc_alfa": Principal("prc_alfa", "Alfa")}
    with pytest.raises(IsolationError):
        PrincipalRegistry(Realish(), principals)

    class Mute(SimulatedReadProvider):
        # A provider that does not answer the question at all: silence is not a yes.
        fictitious = None  # type: ignore[assignment]

    with pytest.raises(IsolationError):
        PrincipalRegistry(Mute(), principals)


def test_writes_are_off_by_default_and_need_a_key_to_turn_on() -> None:
    base = RemoteConfig(
        issuer_url="http://127.0.0.1:9080",
        resource_url="http://127.0.0.1:9080/mcp",
        scopes=(READ_SCOPE, "campus.escritura"),
        allow_simulated_identities=True,
    )
    assert base.validated().writes_enabled is False
    with pytest.raises(ConfigError):
        RemoteConfig(
            issuer_url="http://127.0.0.1:9080",
            resource_url="http://127.0.0.1:9080/mcp",
            allow_simulated_identities=True,
            writes_enabled=True,
        ).validated()
    with pytest.raises(ConfigError):
        RemoteConfig(
            issuer_url="http://127.0.0.1:9080",
            resource_url="http://127.0.0.1:9080/mcp",
            allow_simulated_identities=True,
            writes_enabled=True,
            ticket_secret="corta",
        ).validated()


def test_an_injected_write_service_cannot_turn_writes_on_by_itself() -> None:
    from campus_usc_remote.app import create_app

    config = RemoteConfig(
        issuer_url="http://127.0.0.1:9080",
        resource_url="http://127.0.0.1:9080/mcp",
        allow_simulated_identities=True,
    ).validated()
    with pytest.raises(ConfigError):
        create_app(config=config, writes=object(), check_environment=False)  # type: ignore[arg-type]


def test_the_environment_is_clean_here(monkeypatch) -> None:
    """A guard on the test environment itself: no Campus credential may be present."""

    present = [
        name
        for name in ("USC_MOODLE_SESSION", "USC_MOODLE_TOKEN", "USC_CREDENTIALS_FILE")
        if os.environ.get(name)
    ]
    assert present == [], f"el entorno de pruebas tiene credenciales: {present}"
