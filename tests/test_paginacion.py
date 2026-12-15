"""Every list that Moodle pages is walked to its end, or the screen says it could not.

No screen may show the first page of a course, of the notifications or of the messages as
if it were all of them: that is how an assignment (or a grade) disappears without anyone
noticing. Walking the pages is the normal path; giving up is an error, never a prefix.
"""

from __future__ import annotations

import asyncio

import pytest

from campus_usc import sources


class FakeService:
    """Moodle's pages, in order per call: a short (or empty) page ends the list."""

    def __init__(
        self,
        *,
        contenidos: list[list[dict]] | None = None,
        notificaciones: list[list[dict]] | None = None,
        mensajes: dict[str, list[list[dict]]] | None = None,
    ) -> None:
        self.contenidos = list(contenidos or [])
        self.notificaciones = list(notificaciones or [])
        self.mensajes = {name: list(pages) for name, pages in (mensajes or {}).items()}
        self.asked: list[tuple] = []

    def _take(self, pages: list[list[dict]]) -> list[dict]:
        return pages.pop(0) if pages else []

    async def list_course_contents(self, course_id, section, offset, limit):
        self.asked.append(("contenidos", offset, limit))
        batch = self._take(self.contenidos)
        has_more = bool(self.contenidos)
        return {
            "items": batch,
            "has_more": has_more,
            "next_offset": offset + len(batch) if has_more else 0,
            "offset": offset,
            "returned": len(batch),
        }

    async def list_notifications(self, status, offset, limit):
        self.asked.append(("notificaciones", offset, limit))
        return {
            "result": {
                "notifications": self._take(self.notificaciones),
                "unreadcount": 7,
                "status_filter": status,
            }
        }

    async def list_messages(self, direction, message_type, read_status, offset, limit, newest):
        self.asked.append(("mensajes", direction, offset, limit))
        return {"items": self._take(self.mensajes.setdefault(direction, []))}

    async def message_member_names(self, user_ids):
        return {user_id: f"Persona {user_id}" for user_id in user_ids}


def _item(number: int) -> dict:
    return {"module_id": number, "module_type": "assign", "name": f"Tarea {number}"}


def _notification(number: int, read: bool = False) -> dict:
    return {"id": number, "subject": f"N {number}", "read": read}


def _message(number: int) -> dict:
    return {"user_id_from": 1, "user_id_to": 2, "text": f"hola {number}"}


def test_a_course_is_read_to_its_last_page():
    service = FakeService(contenidos=[[_item(1), _item(2)], [_item(3)], [_item(4), _item(6)]])
    data = asyncio.run(sources._contenidos(service, "301"))  # noqa: SLF001
    assert [item["module_id"] for item in data["items"]] == [1, 2, 3, 4, 6]
    assert data["has_more"] is False and data["returned"] == 5
    assert [call[1] for call in service.asked] == [0, 2, 3]  # it continued where it was


def test_a_course_that_never_ends_is_an_error_not_half_a_course():
    endless = [[_item(n) for n in range(100)] for _ in range(sources.MAX_PAGES + 1)]
    service = FakeService(contenidos=endless)
    with pytest.raises(sources.PaginationIncomplete) as error:
        asyncio.run(sources._contenidos(service, "301"))  # noqa: SLF001
    assert "no se muestra una lista incompleta" in str(error.value)
    assert len(service.asked) == sources.MAX_PAGES


def test_notifications_are_all_of_them():
    first = [_notification(n, read=n % 2 == 0) for n in range(sources.NOTIFICATIONS_PAGE)]
    second = [_notification(100 + n) for n in range(4)]
    service = FakeService(notificaciones=[first, second])
    data = asyncio.run(sources._notificaciones(service, ""))  # noqa: SLF001
    assert len(data["items"]) == sources.NOTIFICATIONS_PAGE + 4  # a full page is not the end
    assert data["unread"] == 7
    assert [call[1] for call in service.asked] == [0, sources.NOTIFICATIONS_PAGE]


def test_notifications_that_never_end_are_an_error():
    endless = [
        [_notification(n) for n in range(sources.NOTIFICATIONS_PAGE)]
        for _ in range(sources.MAX_PAGES + 1)
    ]
    with pytest.raises(sources.PaginationIncomplete):
        asyncio.run(sources._notificaciones(FakeService(notificaciones=endless), ""))  # noqa: SLF001


def test_messages_are_read_in_both_directions_to_the_end():
    received = [
        [_message(n) for n in range(sources.MESSAGES_PAGE)],
        [_message(999)],
    ]
    sent = [[_message(500), _message(501)]]  # a short page: one call is enough
    service = FakeService(mensajes={"received": received, "sent": sent})
    data = asyncio.run(sources._mensajes(service, ""))  # noqa: SLF001
    assert len(data["items"]) == sources.MESSAGES_PAGE + 1 + 2
    assert {item["sent"] for item in data["items"]} == {True, False}
    directions = [call[1] for call in service.asked if call[0] == "mensajes"]
    assert directions == ["received", "received", "sent"]
    assert data["names"] == {"1": "Persona 1", "2": "Persona 2"}


def test_messages_that_never_end_are_an_error():
    endless = {
        "received": [
            [_message(n) for n in range(sources.MESSAGES_PAGE)]
            for _ in range(sources.MAX_PAGES + 1)
        ]
    }
    with pytest.raises(sources.PaginationIncomplete):
        asyncio.run(sources._mensajes(FakeService(mensajes=endless), ""))  # noqa: SLF001


def test_the_cronograma_asks_for_the_ceiling_and_the_cli_flags_it():
    asked: list[int] = []
    events = [{"event_id": n, "name": f"T{n}"} for n in range(sources.EVENT_LIMIT)]

    class Service:
        async def list_events(self, *, days, include_overdue, course_ids, limit):
            asked.append(limit)
            return events

    assert asyncio.run(sources._pendientes(Service(), "")) == events  # noqa: SLF001
    assert asked == [sources.EVENT_LIMIT]

    result = sources.Result("pendientes", events, 0.0)
    sources._flag_truncation(result)  # noqa: SLF001
    assert result.truncated is True
    assert str(sources.EVENT_LIMIT) in (sources.truncation_note(result) or "")

    short = sources.Result("pendientes", events[:-1], 0.0)
    sources._flag_truncation(short)  # noqa: SLF001
    assert short.truncated is False and sources.truncation_note(short) is None
