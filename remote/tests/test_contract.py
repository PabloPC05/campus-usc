"""The contract must not have a door for a credential, and must not guess a principal."""

from __future__ import annotations

import inspect

import pytest

from campus_usc_remote import fixtures
from campus_usc_remote.contract import (
    Principal,
    PrincipalNotFound,
    ReadProvider,
    ResourceNotFound,
    WriteProvider,
    parse_subject,
)
from campus_usc_remote.inventory import Forbidden
from campus_usc_remote.isolation import (
    IsolationError,
    PrincipalCache,
    PrincipalRegistry,
    cache_key,
)
from campus_usc_remote.provider import NoWrites
from campus_usc_remote.simulated import SimulatedReadProvider

from .conftest import FORBIDDEN_PARAMETERS


def _protocol_methods(protocol: type) -> list[tuple[str, inspect.Signature]]:
    methods = []
    for name, member in vars(protocol).items():
        if name.startswith("_") or not callable(member):
            continue
        methods.append((name, inspect.signature(member)))
    return methods


@pytest.mark.parametrize("protocol", [ReadProvider, WriteProvider])
def test_no_provider_method_accepts_a_credential(protocol: type) -> None:
    offenders = []
    for name, signature in _protocol_methods(protocol):
        for parameter in signature.parameters:
            if parameter.casefold() in FORBIDDEN_PARAMETERS:
                offenders.append(f"{protocol.__name__}.{name}({parameter})")
    assert offenders == [], f"el contrato acepta credenciales: {offenders}"


@pytest.mark.parametrize("protocol", [ReadProvider, WriteProvider])
def test_every_provider_method_names_its_principal(protocol: type) -> None:
    for name, signature in _protocol_methods(protocol):
        # `name` is the provider's own label; every other method answers for a principal.
        assert "principal" in signature.parameters, f"{name} no recibe principal"


def test_principal_refuses_to_be_anonymous() -> None:
    with pytest.raises(ValueError):
        Principal(principal_id="", display_name="Alguien")
    with pytest.raises(ValueError):
        Principal(principal_id="prc con espacio", display_name="Alguien")
    with pytest.raises(ValueError):
        Principal(principal_id="prc_alfa", display_name="   ")


def test_registry_refuses_unknown_principal_instead_of_defaulting() -> None:
    registry = PrincipalRegistry(SimulatedReadProvider(), {"prc_alfa": Principal("prc_alfa", "A")})
    with pytest.raises(PrincipalNotFound):
        registry.resolve("prc_desconocido")


def test_registry_refuses_a_principal_it_was_not_built_with() -> None:
    registry = PrincipalRegistry(SimulatedReadProvider(), {"prc_alfa": Principal("prc_alfa", "A")})
    with pytest.raises(PrincipalNotFound):
        registry.provider_for(Principal("prc_intruso", "Intruso"))


def test_simulated_provider_answers_only_for_known_principals() -> None:
    provider = SimulatedReadProvider()
    with pytest.raises(PrincipalNotFound):
        provider.courses(Principal("prc_desconocido", "Nadie"))


def test_simulated_provider_does_not_sell_another_students_course() -> None:
    provider = SimulatedReadProvider()
    alfa = Principal(fixtures.ALFA, "Alfa")
    # 9201 is Beta's course; asking as Alfa must be "not found", with no hint that it exists.
    with pytest.raises(ResourceNotFound):
        provider.course_contents(alfa, 9201)


def test_simulated_provider_filters_events_by_principal() -> None:
    provider = SimulatedReadProvider()
    alfa = provider.events(Principal(fixtures.ALFA, "Alfa"))
    beta = provider.events(Principal(fixtures.BETA, "Beta"))
    assert {event["course_id"] for event in alfa} == {9101, 9102}
    assert {event["course_id"] for event in beta} == {9201}


def test_a_read_only_deployment_refuses_every_write() -> None:
    writes = NoWrites()
    with pytest.raises(Forbidden):
        writes.snapshot(Principal(fixtures.ALFA, "Alfa"), "course:9101/forum:5001")
    with pytest.raises(Forbidden):
        writes.apply(Principal(fixtures.ALFA, "Alfa"), expected_version=1)


def test_identity_is_a_pair_and_a_bare_subject_is_refused() -> None:
    assert parse_subject("simulado/prc_alfa") == ("simulado", "prc_alfa")
    with pytest.raises(ValueError):
        parse_subject("prc_alfa")
    with pytest.raises(ValueError):
        parse_subject("simulado/prc_alfa/otro")
    with pytest.raises(ValueError):
        Principal("prc_alfa", "Alfa", provider="Simulado Con Espacios")


def test_cache_refuses_a_lookup_without_a_principal() -> None:
    cache = PrincipalCache()
    with pytest.raises(IsolationError):
        cache.get(None, "http://127.0.0.1:9080/mcp", "k")  # type: ignore[arg-type]


def test_cache_keys_are_stable_and_argument_order_insensitive() -> None:
    assert cache_key("contenido", {"course_id": 1, "x": 2}) == cache_key(
        "contenido", {"x": 2, "course_id": 1}
    )
    assert cache_key("contenido", {"course_id": 1}) != cache_key("contenido", {"course_id": 2})
