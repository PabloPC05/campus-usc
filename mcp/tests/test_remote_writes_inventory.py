from __future__ import annotations

import inspect
import json

import pytest
from campus_usc_core.remote_writes import (
    ACTIONS,
    SCOPES,
    WRITE_EXCLUSIONS,
    ActionNotAvailableRemotely,
    PayloadError,
    build_resource,
    describe_inventory,
    get_action,
    payload_digest,
    validate_payload,
)
from campus_usc_core.service import UscService
from remote_writes_support import build_world, preview


def _engine_write_coroutines() -> dict[str, inspect.Signature]:
    """Every engine coroutine that asks for a confirmation, by name."""

    found: dict[str, inspect.Signature] = {}
    for name, member in inspect.getmembers(UscService, predicate=inspect.iscoroutinefunction):
        signature = inspect.signature(member)
        if "confirmation_token" in signature.parameters:
            found[name] = signature
    return found


def test_every_engine_write_is_inventoried_or_explicitly_excluded() -> None:
    inventoried = {action.engine_method for action in ACTIONS.values()}
    known = inventoried | set(WRITE_EXCLUSIONS)
    missing = sorted(set(_engine_write_coroutines()) - known)
    assert not missing, (
        "El motor ganó escrituras que el adaptador remoto no declara ni explica: "
        + ", ".join(missing)
    )


def test_every_inventoried_action_uses_a_real_engine_coroutine() -> None:
    for action in ACTIONS.values():
        member = getattr(UscService, action.engine_method, None)
        assert member is not None, f"{action.id} apunta a {action.engine_method}, que no existe"
        assert inspect.iscoroutinefunction(member), (
            f"{action.engine_method} no es una corrutina del motor"
        )


def test_every_declared_scope_is_known() -> None:
    for action in ACTIONS.values():
        assert action.scope in SCOPES


def test_assessed_quizzes_are_present_and_blocked_with_a_reason() -> None:
    blocked = [action for action in ACTIONS.values() if not action.available_remotely]
    assert {action.id for action in blocked} == {
        "cuestionario.iniciar",
        "cuestionario.guardar_respuestas",
        "cuestionario.entregar",
    }
    for action in blocked:
        assert action.blocked_reason
        assert "evaluad" in action.blocked_reason


async def test_a_blocked_quiz_action_never_reaches_the_provider() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    with pytest.raises(ActionNotAvailableRemotely):
        await preview(adapter, "cuestionario.entregar", {"attempt_id": 1})
    assert provider.writes == ()


def test_a_quiz_action_cannot_be_smuggled_with_a_valid_payload_shape() -> None:
    action = get_action("cuestionario.guardar_respuestas")
    assert action.fields == ()
    with pytest.raises(ActionNotAvailableRemotely):
        build_resource(action, {})


def test_unknown_action_is_refused() -> None:
    from campus_usc_core.remote_writes import UnknownActionError

    with pytest.raises(UnknownActionError):
        get_action("foro.borrar_todo")


def test_payload_rejects_undeclared_fields() -> None:
    action = get_action("foro.nueva_discusion")
    payload = dict(
        course_id=101, forum_id=2001, subject="Hola", message="Texto", group_id=0, admin=True
    )
    with pytest.raises(PayloadError):
        validate_payload(action, payload)


def test_payload_rejects_missing_required_fields() -> None:
    action = get_action("foro.nueva_discusion")
    with pytest.raises(PayloadError):
        validate_payload(action, {"course_id": 101, "forum_id": 2001, "subject": "Hola"})


def test_payload_rejects_a_submission_without_the_statement() -> None:
    action = get_action("entrega.enviar")
    with pytest.raises(PayloadError):
        validate_payload(
            action,
            {"assignment_id": 4001, "accept_submission_statement": False, "course_module_id": None},
        )


def test_payload_rejects_text_over_its_limit() -> None:
    action = get_action("mensaje.enviar")
    with pytest.raises(PayloadError):
        validate_payload(action, {"recipient_user_id": 5001, "text": "x" * 5_000})


def test_payload_rejects_a_nul_byte() -> None:
    action = get_action("mensaje.enviar")
    with pytest.raises(PayloadError):
        validate_payload(action, {"recipient_user_id": 5001, "text": "hola\x00mundo"})


def test_payload_rejects_booleans_where_an_identifier_is_expected() -> None:
    action = get_action("progreso.completar_curso")
    with pytest.raises(PayloadError):
        validate_payload(action, {"course_id": True})


def test_resource_identifiers_never_come_from_titles_or_text() -> None:
    action = get_action("foro.nueva_discusion")
    first = validate_payload(
        action,
        {
            "course_id": 101,
            "forum_id": 2001,
            "subject": "Duda del tema 3",
            "message": "¿Entra el tema 3?",
        },
    )
    second = validate_payload(
        action,
        {
            "course_id": 101,
            "forum_id": 2001,
            "subject": "Otro asunto completamente distinto",
            "message": "Renombrado por el profesor",
        },
    )
    assert (
        build_resource(action, first) == build_resource(action, second) == ("course:101/forum:2001")
    )
    assert payload_digest(action, first) != payload_digest(action, second)


def test_submission_resource_needs_exactly_one_identifier() -> None:
    action = get_action("entrega.enviar")
    with pytest.raises(PayloadError):
        validate_payload(
            action,
            {
                "assignment_id": 4001,
                "accept_submission_statement": True,
                "course_module_id": 4501,
            },
        )
    only_module = validate_payload(
        action,
        {"assignment_id": None, "accept_submission_statement": True, "course_module_id": 4501},
    )
    assert build_resource(action, only_module) == "course_module:4501"


def test_inventory_description_is_json_serialisable() -> None:
    payload = json.dumps(describe_inventory(), ensure_ascii=False)
    assert "foro.nueva_discusion" in payload
    assert "cuestionario.entregar" in payload
