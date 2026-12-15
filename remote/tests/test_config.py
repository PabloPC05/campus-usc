"""Configuration that refuses to run half-configured.

Every test here is a way somebody could try to make the prototype weaker by setting a value:
plain HTTP off loopback, a missing audience, an invented scope, a token that lives a month, or
the synthetic identity flag left on. Each one must stop the process, not degrade it.
"""

from __future__ import annotations

import pytest

from campus_usc_remote.__main__ import main
from campus_usc_remote.app import create_app
from campus_usc_remote.config import READ_SCOPE, WRITE_SCOPE, ConfigError, RemoteConfig
from campus_usc_remote.contract import Principal
from campus_usc_remote.identity import SimulatedIdentities
from campus_usc_remote.isolation import IsolationError, PrincipalRegistry
from campus_usc_remote.simulated import SimulatedReadProvider

from .conftest import ISSUER, RESOURCE


def _config(**overrides) -> RemoteConfig:
    base = {
        "issuer_url": ISSUER,
        "resource_url": RESOURCE,
        "allow_simulated_identities": True,
    }
    base.update(overrides)
    return RemoteConfig(**base)


def test_a_complete_configuration_validates() -> None:
    config = _config().validated()
    assert config.audience == RESOURCE
    assert config.scopes == (READ_SCOPE,)


@pytest.mark.parametrize(
    "overrides",
    [
        {"issuer_url": ""},
        {"resource_url": ""},
        {"issuer_url": "https://remoto.invalid"},
        {"issuer_url": "ftp://remoto.invalid"},
        {"issuer_url": "https://usuario:clave@remoto.invalid"},
        {"issuer_url": "https://remoto.invalid?x=1"},
        {"resource_url": "https://otro.invalid/v1"},
        {"scopes": ()},
        {"scopes": ("campus.todo",)},
        {"scopes": (WRITE_SCOPE,)},
        {"access_ttl": 30},
        {"access_ttl": 86_400},
        {"refresh_ttl": 30},
        {"refresh_ttl": 400 * 24 * 3_600},
        {"code_ttl": 1},
        {"code_ttl": 3_600},
        {"pending_ttl": 10},
        {"pending_ttl": 86_400},
    ],
)
def test_a_weaker_configuration_is_refused(overrides: dict) -> None:
    with pytest.raises(ConfigError):
        _config(**overrides).validated()


def test_http_is_allowed_only_on_loopback() -> None:
    assert _config(
        issuer_url="http://localhost:9080", resource_url="http://localhost:9080/v1"
    ).validated()
    with pytest.raises(ConfigError):
        _config(
            issuer_url="http://remoto.invalid", resource_url="http://remoto.invalid/v1"
        ).validated()


def test_the_audience_is_compared_exactly() -> None:
    config = _config().validated()
    assert config.accepts_audience(RESOURCE)
    assert config.accepts_audience(f"{RESOURCE}/")
    assert not config.accepts_audience(RESOURCE + "extra")
    assert not config.accepts_audience(None)
    assert not config.accepts_audience("")


def test_environment_round_trip(monkeypatch) -> None:
    monkeypatch.setenv("REMOTE_ISSUER_URL", ISSUER)
    monkeypatch.setenv("REMOTE_RESOURCE_URL", RESOURCE)
    monkeypatch.setenv("REMOTE_SCOPES", f"{READ_SCOPE},{WRITE_SCOPE}")
    monkeypatch.setenv("REMOTE_ALLOW_SIMULATED_IDENTITIES", "true")
    config = RemoteConfig.from_environment()
    assert config.scopes == (READ_SCOPE, WRITE_SCOPE)
    assert config.allow_simulated_identities is True


def test_environment_refuses_a_missing_issuer(monkeypatch) -> None:
    monkeypatch.delenv("REMOTE_ISSUER_URL", raising=False)
    monkeypatch.setenv("REMOTE_RESOURCE_URL", RESOURCE)
    with pytest.raises(ConfigError):
        RemoteConfig.from_environment()


def test_environment_refuses_a_bad_boolean(monkeypatch) -> None:
    monkeypatch.setenv("REMOTE_ISSUER_URL", ISSUER)
    monkeypatch.setenv("REMOTE_RESOURCE_URL", RESOURCE)
    monkeypatch.setenv("REMOTE_ALLOW_SIMULATED_IDENTITIES", "quizá")
    with pytest.raises(ConfigError):
        RemoteConfig.from_environment()


def test_the_app_refuses_to_build_without_an_identity_assertion() -> None:
    config = _config(allow_simulated_identities=False).validated()
    with pytest.raises(ConfigError):
        create_app(config=config, register_log_filter=False)


def test_the_app_builds_with_an_explicit_simulated_assertion() -> None:
    config = _config(allow_simulated_identities=False).validated()
    directory = PrincipalRegistry(SimulatedReadProvider(), {"prc_alfa": Principal("prc_alfa", "A")})
    app = create_app(
        config=config,
        identities=SimulatedIdentities(directory),
        register_log_filter=False,
    )
    assert app is not None


def test_a_registry_with_no_principals_is_refused() -> None:
    with pytest.raises(IsolationError):
        PrincipalRegistry(SimulatedReadProvider(), {})


def test_the_check_command_refuses_to_serve(monkeypatch, capsys) -> None:
    monkeypatch.setenv("REMOTE_ISSUER_URL", ISSUER)
    monkeypatch.setenv("REMOTE_RESOURCE_URL", RESOURCE)
    assert main(["--serve"]) == 2
    assert "no se sirve" in capsys.readouterr().err


def test_the_check_command_reports_a_valid_configuration(monkeypatch, capsys) -> None:
    monkeypatch.setenv("REMOTE_ISSUER_URL", ISSUER)
    monkeypatch.setenv("REMOTE_RESOURCE_URL", RESOURCE)
    assert main(["--check"]) == 0
    out = capsys.readouterr().out
    assert ISSUER in out
    assert "solo lectura" in out


def test_the_check_command_fails_without_configuration(monkeypatch, capsys) -> None:
    monkeypatch.delenv("REMOTE_ISSUER_URL", raising=False)
    monkeypatch.delenv("REMOTE_RESOURCE_URL", raising=False)
    assert main([]) == 1
    assert "Configuración no válida" in capsys.readouterr().err


def test_writes_without_an_authenticated_human_surface_are_refused() -> None:
    """The form of the original finding, in configuration: writes on, nothing to approve them.

    Without this check, a deployment could enable writes with a ticket secret and no identity
    able to consent, which is "approved by whoever asked" with extra steps. It has no test of its
    own in the first version of this file, so the rule could be deleted without anything failing.
    """

    secret = "clave-de-prueba-con-mas-de-treinta-y-dos-caracteres"
    with pytest.raises(ConfigError, match="human_passwords"):
        _config(writes_enabled=True, ticket_secret=secret, human_passwords={}).validated()
    with pytest.raises(ConfigError, match="ticket_secret"):
        _config(
            writes_enabled=True,
            ticket_secret="corta",
            human_passwords={"simulado/prc_alfa": "frase-de-paso-suficientemente-larga"},
        ).validated()
    # And the two together are accepted, so the check is a gate and not a wall.
    assert (
        _config(
            writes_enabled=True,
            ticket_secret=secret,
            human_passwords={"simulado/prc_alfa": "frase-de-paso-suficientemente-larga"},
        )
        .validated()
        .writes_enabled
    )


def test_passphrases_need_the_secret_they_are_stored_with() -> None:
    """Writes off but phrases configured: validation passed and `create_app` raised a ValueError.

    A diagnostic that says "valid" and then fails at construction is worse than a refusal: the
    operator reads `--check`, believes the deployment, and finds out at start-up.
    """

    with pytest.raises(ConfigError, match="ticket_secret"):
        _config(
            human_passwords={"simulado/prc_alfa": "frase-de-paso-suficientemente-larga"}
        ).validated()
    assert (
        _config(
            ticket_secret="clave-de-prueba-con-mas-de-treinta-y-dos-caracteres",
            human_passwords={"simulado/prc_alfa": "frase-de-paso-suficientemente-larga"},
        )
        .validated()
        .human_passwords
    )
