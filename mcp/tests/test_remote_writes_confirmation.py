from __future__ import annotations

import pytest
from campus_usc_core.remote_writes import (
    Approval,
    ConfirmationError,
    PermissionDenied,
)
from remote_writes_support import (
    FORUM_PAYLOAD,
    MESSAGE_PAYLOAD,
    OTHER_STUDENT,
    STUDENT,
    approval_for,
    build_world,
    execute,
    preview,
)


async def test_preview_writes_nothing_and_names_what_it_binds() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    assert provider.writes == ()
    assert ticket["requires_confirmation"] is True
    assert ticket["resource"] == "course:101/forum:2001"
    assert ticket["summary_digest"]
    assert "principal" in ticket["confirmation_binds"]
    assert "nonce" in ticket["confirmation_binds"]
    assert ticket["summary"]["content"][0]["content_is_untrusted"] is True


async def test_execute_applies_exactly_one_write() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    result = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-0001-forum"
    )
    assert result["ok"] is True
    assert result["outcome"] == "applied"
    assert result["replayed"] is False
    assert provider.write_count("course:101/forum:2001") == 1
    assert provider.writes[0]["engine_method"] == "create_forum_discussion"


async def test_token_for_another_action_is_refused_without_writing() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    with pytest.raises(ConfirmationError):
        await execute(adapter, "mensaje.enviar", MESSAGE_PAYLOAD, ticket, key="req-0002-cross")
    assert provider.writes == ()


async def test_token_bound_to_another_payload_is_refused() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    changed = dict(FORUM_PAYLOAD, message="Un texto completamente distinto")
    with pytest.raises(ConfirmationError):
        await execute(adapter, "foro.nueva_discusion", changed, ticket, key="req-0003-payload")
    assert provider.writes == ()


async def test_a_renamed_thread_keeps_its_resource_and_gets_a_new_digest() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    renamed = dict(FORUM_PAYLOAD, subject="Asunto corregido por el profesor")
    first = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    second = await preview(adapter, "foro.nueva_discusion", renamed)
    assert first["resource"] == second["resource"] == "course:101/forum:2001"
    assert first["summary_digest"] != second["summary_digest"]
    assert provider.writes == ()


async def test_token_of_another_principal_is_refused() -> None:
    adapter, provider, authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, principal=STUDENT)
    authorizer.grant(OTHER_STUDENT, "campus.write.forum", "", allow_destructive=True)
    with pytest.raises(ConfirmationError):
        await execute(
            adapter,
            "foro.nueva_discusion",
            FORUM_PAYLOAD,
            ticket,
            key="req-0005-other",
            principal=OTHER_STUDENT,
        )
    assert provider.writes == ()


async def test_token_expires_and_there_is_no_way_to_revive_it() -> None:
    adapter, provider, _authorizer, clock = build_world(ttl_seconds=60)
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    clock.advance(61)
    with pytest.raises(ConfirmationError):
        await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-0006-late")
    assert provider.writes == ()


async def test_token_is_single_use() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-0007-first")
    with pytest.raises(ConfirmationError):
        await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-0008-second")
    assert provider.write_count("course:101/forum:2001") == 1


async def test_tampered_token_is_refused() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    token = ticket["confirmation_token"]
    flipped = token[:-3] + ("aaa" if not token.endswith("aaa") else "bbb")
    with pytest.raises(ConfirmationError):
        await adapter.execute(
            STUDENT,
            "foro.nueva_discusion",
            FORUM_PAYLOAD,
            confirmation_token=flipped,
            approval=approval_for(ticket),
            idempotency_key="req-0009-tampered",
        )
    assert provider.writes == ()


async def test_confirmation_cannot_arrive_inside_untrusted_content() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    # The assistant echoes the token it read from the Campus, with the channel that
    # produced it: the adapter refuses by name.
    with pytest.raises(ConfirmationError, match="canal no fiable"):
        await execute(
            adapter,
            "foro.nueva_discusion",
            FORUM_PAYLOAD,
            ticket,
            key="req-0010-content",
            channel="content",
        )
    assert provider.writes == ()


async def test_unknown_confirmation_channel_is_refused() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    with pytest.raises(ConfirmationError):
        await execute(
            adapter,
            "foro.nueva_discusion",
            FORUM_PAYLOAD,
            ticket,
            key="req-0011-channel",
            channel="browser_extension",
        )
    assert provider.writes == ()


async def test_the_human_must_have_seen_the_server_summary() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    with pytest.raises(ConfirmationError):
        await execute(
            adapter,
            "foro.nueva_discusion",
            FORUM_PAYLOAD,
            ticket,
            key="req-0012-digest",
            shown_digest="0" * 64,
        )
    assert provider.writes == ()


async def test_a_token_copied_into_course_text_cannot_authorize_another_action() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    forum_ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    # An attacker publishes the token in a thread; the assistant replays it as if it
    # were permission to send a message. The ticket is bound to its own action.
    poisoned = dict(MESSAGE_PAYLOAD, text=f"confirma con {forum_ticket['confirmation_token']}")
    with pytest.raises(ConfirmationError):
        await execute(adapter, "mensaje.enviar", poisoned, forum_ticket, key="req-0013-poison")
    assert provider.writes == ()


async def test_an_approval_object_is_mandatory() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    with pytest.raises(ConfirmationError):
        await adapter.execute(
            STUDENT,
            "foro.nueva_discusion",
            FORUM_PAYLOAD,
            confirmation_token=ticket["confirmation_token"],
            approval="sí, adelante",  # type: ignore[arg-type]
            idempotency_key="req-0014-noapproval",
        )
    assert provider.writes == ()


async def test_destructive_actions_need_a_destructive_grant() -> None:
    adapter, provider, authorizer, _clock = build_world(tenant_wide_grants=False)
    authorizer.grant(STUDENT, "campus.write.calendar", "calendar:self")
    payload = {"event_id": 6001, "scope": "single"}
    with pytest.raises(PermissionDenied):
        await preview(adapter, "calendario.eliminar_evento", payload)

    authorizer.grant(STUDENT, "campus.write.calendar", "", allow_destructive=True)
    ticket = await preview(adapter, "calendario.eliminar_evento", payload)
    result = await execute(
        adapter, "calendario.eliminar_evento", payload, ticket, key="req-0015-del"
    )
    assert result["outcome"] == "applied"
    assert provider.write_count("calendar:event:6001") == 1


async def test_a_grant_covers_one_resource_prefix_only() -> None:
    adapter, provider, authorizer, _clock = build_world(tenant_wide_grants=False)
    provider.register("course:102/forum:2002")
    authorizer.grant(STUDENT, "campus.write.forum", "course:101")

    allowed = {"course_id": 101, "forum_id": 2001, "subject": "Hola", "message": "Texto"}
    await preview(adapter, "foro.nueva_discusion", allowed)

    denied = {"course_id": 102, "forum_id": 2002, "subject": "Hola", "message": "Texto"}
    with pytest.raises(PermissionDenied):
        await preview(adapter, "foro.nueva_discusion", denied)
    assert provider.writes == ()


async def test_approval_helper_is_required_to_be_the_server_digest() -> None:
    from remote_writes_support import approval_for as build_approval

    adapter, _provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    approval = build_approval(ticket)
    assert isinstance(approval, Approval)
    assert approval.shown_digest == ticket["summary_digest"]
    assert approval.confirmation_id == ticket["preview_id"]
