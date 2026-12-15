"""RFC 5545 (iCalendar) text: the file `campus calendario --ics` writes, and the tool
``export_calendar_ics`` returns.

Only the standard library, and deliberately no ``zoneinfo``: reading Europe/Madrid from the
system's zone database needs the ``tzdata`` package on Windows, which would be a dependency
just to write a calendar. The two offsets (CET +1, CEST +2) are therefore computed from the
EU rule — summer time from 01:00 UTC on the last Sunday of March to 01:00 UTC on the last
Sunday of October — and every timed event is written in UTC, so no ``VTIMEZONE`` can be
misread and no client has to know the rule.

The text follows the RFC where clients are unforgiving: CRLF after every line, lines folded
at 75 octets and never inside a UTF-8 sequence, TEXT values escaped, and nothing that comes
from the Campus (a teacher's title) able to start a new property or a new component.

Nothing here knows about Moodle or about screens: the surfaces build :class:`Event` objects —
:func:`delivery_events` does it for the Campus's own deadlines — and :func:`calendar` lays them
out. That is what keeps the CLI and the MCP server writing the same calendar.
"""

from __future__ import annotations

import hashlib
import re
from collections.abc import Iterable
from dataclasses import dataclass, replace
from datetime import UTC, date, datetime, timedelta
from typing import Any

from .campus_text import course_title, fold, is_campus_url
from .domain import MADRID

ZONE = "Europe/Madrid"
PRODID = "-//campus-usc//campus calendario//ES"
MAX_LINE = 75  # octets per line, the line break excluded (RFC 5545 §3.1)
MAX_TEXT = 900  # a summary is a line in a calendar, not a document

_CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
_KIND = re.compile(r"[^a-z0-9]+")
# Moodle names a deadline «Práctica 4 (Grupo 3)» or «Práctica 4 está pendiente»: the second
# half is a state, not part of the name.
_DUE_SUFFIX = re.compile(
    r"\s+(?:pendente de entrega|está pendiente|is due|vence|debe entregarse|péchase|closes)$",
    re.IGNORECASE,
)


@dataclass(frozen=True, slots=True)
class Event:
    """One thing in the calendar, with its times as Europe/Madrid's wall clock."""

    uid: str  # stable identity: see :func:`uid`
    start: datetime
    end: datetime | None = None
    summary: str = ""
    description: str = ""
    location: str = ""
    url: str = ""
    categories: str = ""
    all_day: bool = False  # a day, not a moment: DTSTART;VALUE=DATE


# --- reading what the Campus says --------------------------------------------------------


def moment(value: Any) -> datetime | None:
    """``2026-12-01T01:59:00+01:00`` → that instant as Europe/Madrid's wall clock.

    The gateway writes the times with their offset; a naive value is already a wall clock and
    is left alone. Anything unreadable is ``None``: a calendar with an invented date is worse
    than a calendar without that event.
    """

    if not value:
        return None
    try:
        found = datetime.fromisoformat(str(value))
    except (TypeError, ValueError):
        return None
    if found.tzinfo is None:
        return found
    return found.astimezone(MADRID).replace(tzinfo=None)


def activity_name(item: dict[str, Any]) -> str:
    """The activity's name without the «está pendiente» Moodle appends to a deadline."""

    return _DUE_SUFFIX.sub("", str(item.get("name") or "")).strip()


def delivery_events(
    items: Iterable[dict[str, Any]] | None, first: date, last: date, *, limit: int = 500
) -> list[Event]:
    """The Campus's own events (deadlines, quizzes…) that fall inside ``[first, last]``.

    A moment at midnight is a day, not an hour: it is written all-day instead of inventing a
    time. Each event keeps Moodle's id as its identity, so moving a deadline updates the event
    in the calendar instead of duplicating it. ``limit`` stops a runaway list; the caller says
    when it was hit.
    """

    found: list[Event] = []
    for item in items or []:
        if len(found) >= limit:
            break
        if not isinstance(item, dict):
            continue
        start = moment(item.get("sort_at") or item.get("starts_at"))
        if start is None or not first <= start.date() <= last:
            continue
        name = activity_name(item)
        try:
            seconds = max(0, int(float(item.get("duration_seconds") or 0)))
        except (TypeError, ValueError):
            seconds = 0
        all_day = (start.hour, start.minute, start.second) == (0, 0, 0) and not seconds
        identity = item.get("event_id") or start.isoformat()
        found.append(
            Event(
                uid=uid("entrega", identity, item.get("course_id") or "", fold(name)),
                start=start,
                end=start + timedelta(seconds=seconds) if seconds else None,
                summary=f"Entrega: {name}",
                description=course_title(item.get("course_name")) or "",
                url=str(item.get("url") or ""),
                categories=course_title(item.get("course_name")) or "",
                all_day=all_day,
            )
        )
    return found


# --- text -------------------------------------------------------------------------------


def escape_text(value: Any) -> str:
    """A TEXT value: «\\», «;», «,» and line breaks escaped, control characters dropped."""

    text = str(value if value is not None else "").replace("\r\n", "\n").replace("\r", "\n")
    text = _CONTROL.sub("", text)
    if len(text) > MAX_TEXT:
        text = text[:MAX_TEXT].rstrip() + "…"
    return text.replace("\\", "\\\\").replace(";", "\\;").replace(",", "\\,").replace("\n", "\\n")


def safe_url(value: Any) -> str:
    """The event's link, only when it points at the Campus: anything else is dropped.

    The same policy the screens apply to a cached URL (see :func:`campus_text.is_campus_url`):
    the calendar hands these links to another program, which opens them later.
    """

    text = str(value or "").strip()
    return text if is_campus_url(text) else ""


def uid(kind: str, *parts: Any) -> str:
    """A stable identifier: the same event keeps it across exports, so re-importing a new
    file updates the events instead of duplicating them. It is an identifier (a short
    digest), not a secret and not a signature."""

    seed = "\x1f".join(str(part if part is not None else "") for part in parts)
    digest = hashlib.sha1(seed.encode("utf-8")).hexdigest()[:20]  # noqa: S324 - an id, not a secret
    name = _KIND.sub("-", kind.strip().casefold()).strip("-") or "evento"
    return f"{name}-{digest}@campus-usc"


def fold_line(line: str) -> list[str]:
    """One content line as the lines it takes: at most 75 octets each.

    A continuation starts with a space, and that space counts in its own 75 octets. The cut
    is between characters: a UTF-8 sequence is never split, so accented letters and emoji
    survive every client.
    """

    if "\r" in line or "\n" in line:
        raise ValueError("un salto de línea dentro de una propiedad del calendario")
    if len(line.encode("utf-8")) <= MAX_LINE:
        return [line]
    pieces: list[str] = []
    current, size = "", 0
    for char in line:
        width = len(char.encode("utf-8"))
        if size + width > MAX_LINE:
            pieces.append(current)
            current, size = " ", 1
        current += char
        size += width
    pieces.append(current)
    return pieces


def text_of(lines: Iterable[str]) -> str:
    """The whole file: CRLF after every line, on every system, folded as the RFC wants."""

    body = [chunk for line in lines for chunk in fold_line(line)]
    return "\r\n".join(body) + "\r\n"


# --- Europe/Madrid without the zone database ---------------------------------------------


def _last_sunday(year: int, month: int) -> date:
    following = date(year + month // 12, month % 12 + 1, 1)
    last = following - timedelta(days=1)
    return last - timedelta(days=(last.weekday() + 1) % 7)


def switch_hours(year: int) -> tuple[datetime, datetime]:
    """When summer time starts and ends that year, in UTC: 01:00, as the EU agreed."""

    return (
        datetime.combine(_last_sunday(year, 3), datetime.min.time()) + timedelta(hours=1),
        datetime.combine(_last_sunday(year, 10), datetime.min.time()) + timedelta(hours=1),
    )


def offset_hours(utc: datetime) -> int:
    """Europe/Madrid's offset at that UTC instant: 2 hours in summer, 1 in winter."""

    start, end = switch_hours(utc.year)
    return 2 if start <= utc < end else 1


def to_utc(local: datetime) -> datetime:
    """A Europe/Madrid wall clock as a naive UTC datetime.

    On the two changeover nights a wall clock is either ambiguous (October: 02:30 happens
    twice, summer time first) or does not exist (March: 02:30 never happens). The first
    occurrence wins; a time that never happens is read with the offset in force before the
    change, which lands it an hour later, inside the new day.
    """

    if local.tzinfo is not None:
        return local.astimezone(UTC).replace(tzinfo=None)
    for hours in (2, 1):  # summer first: that is the first of the two 02:30s in October
        candidate = local - timedelta(hours=hours)
        if offset_hours(candidate) == hours:
            return candidate
    return local - timedelta(hours=1)


# --- writing ----------------------------------------------------------------------------


def _stamp(moment: datetime) -> str:
    return moment.strftime("%Y%m%dT%H%M%SZ")


def _day(day: date) -> str:
    return day.strftime("%Y%m%d")


def _now_utc(now: datetime | None) -> datetime:
    moment = now or datetime.now(UTC)
    return moment.astimezone(UTC).replace(tzinfo=None) if moment.tzinfo else moment


def _event_lines(event: Event, stamp: str) -> list[str]:
    lines = ["BEGIN:VEVENT", f"UID:{event.uid}", f"DTSTAMP:{stamp}"]
    if event.all_day:
        first = event.start.date()
        last = max(first, event.end.date()) if event.end else first
        lines.append(f"DTSTART;VALUE=DATE:{_day(first)}")
        lines.append(f"DTEND;VALUE=DATE:{_day(last + timedelta(days=1))}")  # exclusive, per RFC
    else:
        lines.append(f"DTSTART:{_stamp(to_utc(event.start))}")
        if event.end is not None and event.end > event.start:
            lines.append(f"DTEND:{_stamp(to_utc(event.end))}")
    lines.append(f"SUMMARY:{escape_text(event.summary)}")
    if event.description:
        lines.append(f"DESCRIPTION:{escape_text(event.description)}")
    if event.location:
        lines.append(f"LOCATION:{escape_text(event.location)}")
    if event.categories:
        lines.append(f"CATEGORIES:{escape_text(event.categories)}")
    url = safe_url(event.url)
    if url:
        lines.append(f"URL:{url}")
    lines.append("END:VEVENT")
    return lines


def _join(first: str, second: str) -> str:
    """«Aula 1 · Aula 2»: both values, once each, in the order they came."""

    return " · ".join(dict.fromkeys(part for part in (first, second) if part))


def merge(first: Event, second: Event) -> Event:
    """Two copies of one event: one, keeping every room and the longest span."""

    start = min(first.start, second.start)
    ends = [item.end for item in (first, second) if item.end is not None]
    end = max(ends) if ends else None
    return replace(
        first,
        start=start,
        end=end if end is not None and end > start else None,
        description=_join(first.description, second.description),
        location=_join(first.location, second.location),
        categories=_join(first.categories, second.categories),
        url=first.url or second.url,
        all_day=first.all_day and second.all_day,
    )


def dedupe(events: Iterable[Event]) -> list[Event]:
    """One event per UID, in the order they first appear.

    The timetable publishes every group of a subject, so the same class arrives several
    times, with its own room; the Campus and a module can also describe the same exam. The
    UID says when two are the same event, and :func:`merge` keeps what each one added.
    """

    unique: dict[str, Event] = {}
    for event in events:
        current = unique.get(event.uid)
        unique[event.uid] = event if current is None else merge(current, event)
    return list(unique.values())


def calendar(
    events: Iterable[Event],
    *,
    name: str = "Campus USC",
    description: str = "",
    now: datetime | None = None,
) -> str:
    """The complete ``text/calendar`` file: duplicates collapsed, ordered by start.

    ``now`` only feeds ``DTSTAMP`` (tests fix it); the UIDs and times never depend on it, so
    exporting the same data twice gives byte-identical output.
    """

    stamp = _stamp(_now_utc(now))
    ordered = sorted(
        dedupe(events), key=lambda event: (event.start, event.end or event.start, event.summary)
    )
    lines = [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        f"PRODID:{PRODID}",
        "CALSCALE:GREGORIAN",
        "METHOD:PUBLISH",
        f"X-WR-CALNAME:{escape_text(name)}",
        f"X-WR-TIMEZONE:{ZONE}",
    ]
    if description:
        lines.append(f"X-WR-CALDESC:{escape_text(description)}")
    for event in ordered:
        lines.extend(_event_lines(event, stamp))
    lines.append("END:VCALENDAR")
    return text_of(lines)


__all__ = [
    "MAX_LINE",
    "PRODID",
    "ZONE",
    "Event",
    "activity_name",
    "calendar",
    "dedupe",
    "delivery_events",
    "escape_text",
    "fold_line",
    "merge",
    "moment",
    "offset_hours",
    "safe_url",
    "switch_hours",
    "text_of",
    "to_utc",
    "uid",
]
