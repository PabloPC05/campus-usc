from __future__ import annotations

import pytest
from campus_usc_core.remote_writes import (
    AuthorizationChanged,
    ConfirmationError,
    IdempotencyConflict,
    RealWriteProvider,
    RealWritesDisabled,
    ResourceConflict,
    SimulatedWriteProvider,
    TicketRevoked,
)
from remote_writes_support import (
    FORUM_PAYLOAD,
    STUDENT,
    build_world,
    execute,
    preview,
)


async def test_the_same_key_never_writes_twice() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    first_ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    first = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, first_ticket, key="req-1000-retry"
    )
    second_ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    second = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, second_ticket, key="req-1000-retry"
    )
    assert first["outcome"] == "applied"
    assert second["replayed"] is True
    assert second["detail"] == first["detail"]
    assert provider.write_count("course:101/forum:2001") == 1


async def test_the_same_key_with_other_parameters_is_refused() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1001-reuse")
    other = dict(FORUM_PAYLOAD, message="Otro contenido distinto")
    other_ticket = await preview(adapter, "foro.nueva_discusion", other)
    with pytest.raises(IdempotencyConflict):
        await execute(adapter, "foro.nueva_discusion", other, other_ticket, key="req-1001-reuse")
    assert provider.write_count("course:101/forum:2001") == 1


async def test_a_stale_resource_is_a_conflict_and_the_key_stays_usable() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    provider.register("course:101/forum:2001", 8)  # someone else wrote meanwhile
    with pytest.raises(ResourceConflict):
        await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1002-stale")
    assert provider.writes == ()

    fresh = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    result = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, fresh, key="req-1002-stale"
    )
    assert result["outcome"] == "applied"
    assert provider.write_count("course:101/forum:2001") == 1


async def test_two_writes_on_one_resource_cannot_overlap() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    async with adapter._locks.hold(STUDENT, "course:101/forum:2001"):  # noqa: SLF001
        with pytest.raises(ResourceConflict):
            await execute(
                adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1003-busy"
            )
    assert provider.writes == ()
    assert (
        adapter._idempotency.lookup(  # noqa: SLF001
            STUDENT, "foro.nueva_discusion", "req-1003-busy"
        )
        is None
    )


async def test_a_different_resource_is_not_blocked() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    async with adapter._locks.hold(STUDENT, "course:101/forum:2001"):  # noqa: SLF001
        adapter._provider.register("user:5001")  # noqa: SLF001
        message = {"recipient_user_id": 5001, "text": "Hola"}
        ticket = await preview(adapter, "mensaje.enviar", message)
        result = await execute(adapter, "mensaje.enviar", message, ticket, key="req-1004-other")
    assert result["outcome"] == "applied"
    assert provider.write_count("user:5001") == 1


async def test_a_revoked_ticket_cannot_be_spent() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    assert adapter.revoke_ticket(ticket["preview_id"]) is True
    with pytest.raises(TicketRevoked):
        await execute(
            adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1005-revoked"
        )
    assert provider.writes == ()


async def test_grants_withdrawn_after_the_preview_stop_the_write() -> None:
    adapter, provider, authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    assert authorizer.revoke_principal(STUDENT) > 0
    with pytest.raises(AuthorizationChanged):
        await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1006-grant")
    assert provider.writes == ()


async def test_revoking_a_principal_withdraws_tickets_and_grants() -> None:
    adapter, provider, authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    revoked = adapter.revoke_principal(STUDENT)
    assert revoked == 1
    assert authorizer.active(STUDENT) == ()
    with pytest.raises((TicketRevoked, ConfirmationError)):
        await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1007-gone")
    assert provider.writes == ()


async def test_an_uncertain_outcome_is_declared_and_never_retried() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    provider.inject_fault("course:101/forum:2001", "timeout_after")
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    result = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1008-unknown"
    )
    assert result["ok"] is False
    assert result["outcome"] == "unknown"
    assert result["do_not_retry"] is True
    assert result["request_may_have_been_sent"] is True
    # The provider applied the write and then lost the answer: that is the uncertainty.
    assert provider.write_count("course:101/forum:2001") == 1

    # Retrying with the same key must not produce a second write.
    retry_ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    retry = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, retry_ticket, key="req-1008-unknown"
    )
    assert retry["outcome"] == "unknown"
    assert retry["do_not_retry"] is True
    assert provider.write_count("course:101/forum:2001") == 1


async def test_reconciliation_settles_an_uncertain_outcome() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    provider.inject_fault("course:101/forum:2001", "timeout_after")
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1009-reconcile")

    reconciled = await adapter.reconcile(STUDENT, "foro.nueva_discusion", "req-1009-reconcile")
    assert reconciled["ok"] is True
    assert reconciled["outcome"] == "applied"
    assert reconciled["detail"]["reconciled"] is True
    assert provider.write_count("course:101/forum:2001") == 1


async def test_a_rejected_write_is_replayed_as_rejected() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    provider.inject_fault("course:101/forum:2001", "reject")
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    with pytest.raises(Exception, match="rechazó"):
        await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1010-rej")
    assert provider.writes == ()

    retry_ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    replayed = await execute(
        adapter, "foro.nueva_discusion", FORUM_PAYLOAD, retry_ticket, key="req-1010-rej"
    )
    assert replayed["outcome"] == "rejected"
    assert replayed["ok"] is False
    assert provider.writes == ()


async def test_campus_permissions_are_respected_before_a_confirmation_exists() -> None:
    adapter, provider, authorizer, _clock = build_world(tenant_wide_grants=False)
    authorizer.grant(STUDENT, "campus.write.forum", "")
    provider.deny("course:101/forum:2001")
    with pytest.raises(Exception, match="no permite"):
        await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    assert provider.writes == ()


async def test_the_real_provider_cannot_even_be_constructed() -> None:
    with pytest.raises(RealWritesDisabled):
        RealWriteProvider()


def test_the_adapter_refuses_anything_that_is_not_the_simulator() -> None:
    from campus_usc_core.remote_writes import RemoteWriteAdapter

    class LookAlike(SimulatedWriteProvider):
        simulated = True

    with pytest.raises(RealWritesDisabled):
        RemoteWriteAdapter(LookAlike())  # type: ignore[arg-type]


def test_real_writes_are_disabled_by_default() -> None:
    from campus_usc_core.remote_writes import REAL_WRITES_ENABLED

    assert REAL_WRITES_ENABLED is False
    adapter, _provider, _authorizer, _clock = build_world()
    assert adapter.describe()["real_writes_enabled"] is False


async def test_the_audit_trail_explains_every_decision() -> None:
    adapter, _provider, _authorizer, _clock = build_world()
    ticket = await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD)
    await execute(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, ticket, key="req-1011-audit")
    decisions = [record.decision for record in adapter.audit.records()]
    assert decisions == ["previewed", "applied"]
    for record in adapter.audit.records():
        assert record.tenant == "sim"
        assert record.subject == "student-1"
        assert record.action == "foro.nueva_discusion"
        assert record.summary_digest is not None or record.decision == "applied"
    # The trail never stores the message body.
    rendered = repr([record.describe() for record in adapter.audit.records()])
    assert "el examen entra" not in rendered
