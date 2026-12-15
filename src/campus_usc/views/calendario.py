"""«Calendario»: a Moodle-style month grid with its «Próximos eventos», in the terminal.

Deliveries come from the cached «Cronograma» (about 60 days ahead, plus this year's
overdue work) and exams from the official schedule. Days with a delivery are marked in
Moodle's assessment pink, exam days in red, today in the Campus navy.

``campus calendario --ics`` writes the same events as an iCalendar file instead of drawing
them: the Campus's own events, plus the classes and official exams of the optional
``horarios`` module when it is installed.
"""

from __future__ import annotations

import argparse
import calendar
import contextlib
import os
import re
import sys
import tempfile
from dataclasses import dataclass
from datetime import date, datetime, timedelta
from pathlib import Path
from typing import Any

from .. import ics, modulos, plano, sources
from ..style import (
    AMBER,
    BLUE,
    GRAY,
    MINT,
    NAVY,
    PURPOSE,
    RED,
    WHITE,
    bold,
    caps,
    link,
    muted,
    pad,
    paint,
    term_width,
    truncate,
    width,
)
from ..ui import (
    MONTHS,
    WEEKDAYS_SHORT,
    activity_icon,
    block,
    course_chip,
    course_title,
    empty,
    fold,
    long_day,
    parse_moment,
)
from . import Command, fail, show
from .cronograma import activity_name

PINK = PURPOSE["assessment"]
GRID = 28  # 7 cells of 4
_WIDE = 88  # the grid goes beside the events from this width on
_AHEAD = 60  # days the «Cronograma» source reaches
_HEADERS = ("Lu", "Ma", "Mé", "Xo", "Ve", "Sá", "Do")
_MONTHS_ES = (
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
)


def _today() -> date:
    return date.today()


def _now() -> datetime:
    return datetime.now()


# --- the grid --------------------------------------------------------------------------


def _cell(day: int, weekday: int, has_delivery: bool, has_exam: bool, is_today: bool) -> str:
    """4 cells: a pad, the day number and one marker («•» entrega, «▲» exame, «◆» both)."""

    number = f"{day:>2}"
    if has_delivery and has_exam:
        marker, number_color, marker_color = "◆", PINK, RED
    elif has_exam:
        marker, number_color, marker_color = "▲", RED, RED
    elif has_delivery:
        marker, number_color, marker_color = "•", PINK, PINK
    else:
        marker, number_color, marker_color = " ", (GRAY if weekday >= 5 else None), None
    strong = has_delivery or has_exam
    if is_today:
        if caps.color:
            body = paint(" " + number, MINT, NAVY, bold=True)
        else:  # no colour: brackets say «today»
            body = "[" + number
            marker = marker if marker != " " else "]"
        return body + (paint(marker, marker_color, bold=True) if marker_color else marker)
    body = paint(" " + number, number_color, bold=strong) if number_color else " " + number
    return body + (paint(marker, marker_color, bold=True) if marker_color else marker)


def month_grid(
    year: int,
    month: int,
    deadlines: dict[date, int],
    exams: dict[date, int],
    today: date,
) -> list[str]:
    """Title, weekday header and weeks of the month: 28 cells wide, no navbar."""

    title = f"{MONTHS[month - 1]} de {year}"
    lines = [pad(bold(title), GRID, "^")]
    lines.append(
        "".join(
            paint(f" {name} ", GRAY, bold=True) if index >= 5 else paint(f" {name} ", bold=True)
            for index, name in enumerate(_HEADERS)
        )
    )
    for week in calendar.Calendar(firstweekday=0).monthdatescalendar(year, month):
        cells = []
        for index, day in enumerate(week):
            if day.month != month:
                cells.append("    ")
                continue
            cells.append(
                _cell(day.day, index, day in deadlines, day in exams, day == today),
            )
        lines.append("".join(cells))
    return lines


def _legend() -> list[str]:
    return [
        paint("•", PINK, bold=True)
        + muted(" entrega  ")
        + paint("▲", RED, bold=True)
        + muted(" exame"),
        paint("◆", RED, bold=True) + muted(" ambos   ") + muted("[ ] hoxe"),
    ]


# --- entries ---------------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class Entry:
    when: datetime
    kind: str  # "deadline" | "exam"
    title: str
    course_id: int | None
    course_name: str | None
    module: str | None = None
    url: str | None = None
    span: str = ""  # exams: time range
    rooms: str = ""  # exams: where


def _deadline_entries(events: list[dict[str, Any]] | None) -> list[Entry]:
    found = []
    for item in events or []:
        moment = parse_moment(item.get("sort_at") or item.get("starts_at"))
        if moment is None:
            continue
        found.append(
            Entry(
                moment,
                "deadline",
                activity_name(item),
                item.get("course_id"),
                item.get("course_name"),
                item.get("module"),
                item.get("url"),
            )
        )
    return found


def by_day(entries: list[Entry]) -> dict[date, int]:
    counts: dict[date, int] = {}
    for entry in entries:
        counts[entry.when.date()] = counts.get(entry.when.date(), 0) + 1
    return counts


def _entry_lines(
    entry: Entry,
    cells: int,
    today: date,
    now: datetime,
    *,
    first_of_day: bool,
    two_line: bool,
    chip_cells: int = 24,
) -> list[str]:
    day = entry.when.date()
    label = f"{WEEKDAYS_SHORT[day.weekday()]} {day.day:>2}" if first_of_day else " " * 6
    if day == today:
        label = paint(label, BLUE, bold=True)
    elif day < today:
        label = muted(label)
    exam = entry.kind == "exam"
    icon = paint(" ▲ ", WHITE, RED, bold=True) if exam else activity_icon(entry.module)
    clock = entry.span if exam else f"{entry.when:%H:%M}"
    overdue = not exam and entry.when < now
    prefix = f"  {label}  {icon} "
    indent = " " * width(prefix)
    room = width(prefix)
    if two_line:
        if exam:
            first = (
                prefix
                + bold("Exame")
                + muted(" · " + " · ".join(filter(None, [clock, entry.rooms])))
            )
            return [first, indent + course_chip(entry.course_id, entry.course_name, cells - room)]
        first = prefix + link(bold(truncate(entry.title, cells - room)), entry.url)
        chip = course_chip(entry.course_id, entry.course_name, cells - room - len(clock) - 3)
        when = paint(clock + " · atrasada", RED, bold=True) if overdue else muted(clock)
        return [first, indent + chip + muted(" · ") + when]
    tail = paint(clock, RED, bold=True) if overdue else muted(clock)
    tail = pad(tail, 11, ">")
    name_cells = max(8, cells - room - chip_cells - 11 - 4)
    if exam:
        text = bold("Exame") + muted(
            truncate(" · " + entry.rooms, name_cells - 5) if entry.rooms else ""
        )
    else:
        text = link(bold(truncate(entry.title, name_cells)), entry.url)
    chip = course_chip(entry.course_id, entry.course_name, chip_cells)
    return [prefix + pad(text, name_cells) + "  " + pad(chip, chip_cells) + "  " + tail]


def _events_block(
    entries: list[Entry], cells: int, today: date, now: datetime, *, two_line: bool
) -> list[str]:
    title = paint("Próximos eventos", bold=True)
    lines = [f"{title} {paint('─' * max(2, cells - width(title) - 1), GRAY)}"]
    if not entries:
        return [*lines, "", empty("Non hai eventos este mes.")]
    lines.append("")
    previous: date | None = None
    chip_cells = min(24, max(width(course_title(entry.course_name)) + 2 for entry in entries))
    for entry in entries:
        day = entry.when.date()
        lines += _entry_lines(
            entry,
            cells,
            today,
            now,
            first_of_day=day != previous,
            two_line=two_line,
            chip_cells=chip_cells,
        )
        previous = day
    return lines


# --- month selection ---------------------------------------------------------------------


def parse_month(text: str | None, today: date) -> tuple[int, int]:
    """«12», «2026-12», «+1», «-1», «dec»… → (year, month). Raises ValueError."""

    value = (text or "").strip()
    if not value or fold(value) in {"hoxe", "hoy", "hoje", "0"}:
        return today.year, today.month
    index = today.year * 12 + today.month - 1
    if re.fullmatch(r"[+-]\d+", value):
        index += int(value)
        return index // 12, index % 12 + 1
    match = re.fullmatch(r"(\d{4})\s*[-/.]\s*(\d{1,2})", value) or re.fullmatch(
        r"(\d{1,2})\s*[-/.]\s*(\d{4})", value
    )
    if match:
        first, second = int(match.group(1)), int(match.group(2))
        year, month = (first, second) if first > 31 else (second, first)
        if 1 <= month <= 12:
            return year, month
        raise ValueError(value)
    if value.isdigit():
        month = int(value)
        if not 1 <= month <= 12:
            raise ValueError(value)
        # The next time that month comes round (this month counts), so «1» means January.
        return (today.year if month >= today.month else today.year + 1), month
    folded = fold(value)
    if len(folded) >= 3 and folded.isalpha():
        hits = {
            number
            for names in (MONTHS, _MONTHS_ES)
            for number, name in enumerate(names, 1)
            if fold(name).startswith(folded)
        }
        if len(hits) == 1:
            month = hits.pop()
            return (today.year if month >= today.month else today.year + 1), month
    raise ValueError(value)


def _shift(year: int, month: int, step: int) -> str:
    index = year * 12 + month - 1 + step
    return f"{index // 12}-{index % 12 + 1:02d}"


def _notes(year: int, month: int, today: date, have_deliveries: bool) -> list[str]:
    """What the data cannot say about this month, as muted hints."""

    first = date(year, month, 1)
    last = date(year, month, calendar.monthrange(year, month)[1])
    horizon = today + timedelta(days=_AHEAD)
    if not have_deliveries:
        return []
    if first > horizon:
        return [
            "Las entregas solo alcanzan unos 60 días: de este mes solo se muestran los exámenes."
        ]
    if last > horizon:
        return [
            f"Las entregas llegan hasta el {long_day(horizon)}; después solo se muestran exámenes."
        ]
    if last < today.replace(day=1):
        return ["De meses pasados solo se conservan las entregas atrasadas y los exámenes."]
    return []


def render_month(
    year: int,
    month: int,
    events: list[dict[str, Any]] | None,
    extra: list[Entry] | None,
    cells: int,
    *,
    today: date | None = None,
    now: datetime | None = None,
    have_deliveries: bool = True,
) -> list[str]:
    today = today or _today()
    now = now or datetime.combine(today, datetime.now().time())
    deliveries = _deadline_entries(events)
    exam_entries = list(extra or [])  # from installed modules (exam dates)
    grid = month_grid(year, month, by_day(deliveries), by_day(exam_entries), today)
    in_month = sorted(
        (
            entry
            for entry in [*deliveries, *exam_entries]
            if (entry.when.year, entry.when.month) == (year, month)
        ),
        key=lambda entry: (entry.when, entry.kind),
    )
    lines = [block("Calendario", "Mes", cells), ""]
    if cells >= _WIDE:
        left = [*grid, "", *_legend()]
        right = _events_block(in_month, cells - GRID - 4, today, now, two_line=True)
        rows = max(len(left), len(right))
        left += [""] * (rows - len(left))
        right += [""] * (rows - len(right))
        lines += [pad(a, GRID) + "    " + b for a, b in zip(left, right, strict=True)]
    else:
        lines += [" " + line for line in grid]
        lines += ["", " " + "   ".join(_legend())]
        lines += [
            "",
            *_events_block(in_month, cells, today, now, two_line=cells < 96),
        ]
    for note in _notes(year, month, today, have_deliveries):
        lines += ["", muted("  " + note)]
    previous, following = _shift(year, month, -1), _shift(year, month, 1)
    lines += ["", muted(f"  ‹ campus cal {previous}   ·   campus cal {following} ›")]
    return lines


def plain_month(
    year: int,
    month: int,
    events: list[dict[str, Any]] | None,
    extra: list[Entry] | None,
    *,
    now: datetime,
) -> list[str]:
    """``2026-12-01 01:59<TAB>entrega<TAB>name<TAB>course<TAB>atrasada`` (exams: ``exame``,
    with their time range and rooms in the last column)."""

    entries = sorted(
        (
            entry
            for entry in [*_deadline_entries(events), *(extra or [])]
            if (entry.when.year, entry.when.month) == (year, month)
        ),
        key=lambda entry: (entry.when, entry.kind),
    )
    lines = []
    for entry in entries:
        exam = entry.kind == "exam"
        lines.append(
            plano.row(
                plano.moment(entry.when),
                "exame" if exam else "entrega",
                "Exame" if exam else entry.title,
                course_title(entry.course_name),
                " ".join(filter(None, [entry.span, entry.rooms]))
                if exam
                else ("atrasada" if entry.when < now else ""),
            )
        )
    return lines or [plano.note(f"sin eventos en {year}-{month:02d}")]


# --- --ics ------------------------------------------------------------------------------

_PIECES = ("entregas", "horario", "examenes")  # what «--solo» can leave in the calendar
_MAX_DAYS = 366  # a longer window is a mistake, not a calendar
_MAX_WEEKS = 26  # the timetable is read one week at a time, so each week is a fetch

_NEEDS_MODULE = (
    "El calendario con clases y exámenes oficiales necesita el módulo horarios, que no está "
    "instalado («campus modulos» dice cómo añadirlo). Si solo quieres lo del Campus: "
    "«campus calendario --ics --solo entregas»."
)


def _warn(message: str) -> None:
    """Something the calendar cannot say by itself. Never on stdout: that is the file."""

    sys.stderr.write(paint(" ! ", WHITE, AMBER, bold=True) + " " + message + "\n")


def _parse_day(value: str, flag: str) -> date | str:
    try:
        return date.fromisoformat(value.strip())
    except ValueError:
        return f"{flag} no es una fecha: «{value}». Escribe AAAA-MM-DD, por ejemplo 2026-11-02."


def _window(args: argparse.Namespace) -> tuple[date, date] | str:
    """The days to export, or the sentence that explains why they cannot be read."""

    first = _today()
    if args.desde is not None:
        parsed = _parse_day(args.desde, "--desde")
        if isinstance(parsed, str):
            return parsed
        first = parsed
    last = first + timedelta(days=_AHEAD)
    if args.hasta is not None:
        parsed = _parse_day(args.hasta, "--hasta")
        if isinstance(parsed, str):
            return parsed
        last = parsed
    if last < first:
        return f"El intervalo va al revés: --desde {first} es posterior a --hasta {last}."
    days = (last - first).days
    if days > _MAX_DAYS:
        return f"El intervalo es demasiado largo ({days} días; el máximo es {_MAX_DAYS})."
    if "horario" in (args.solo or _PIECES):
        weeks = (sources.monday_of(last) - sources.monday_of(first)).days // 7 + 1
        if weeks > _MAX_WEEKS:
            return (
                f"El horario se lee semana a semana y este intervalo son {weeks} semanas "
                f"(el máximo es {_MAX_WEEKS}): acótalo con --desde y --hasta, o deja fuera "
                "las clases con --solo entregas --solo examenes."
            )
    return first, last


def _why(result: sources.Result) -> str:
    if result.login_needed:
        return "la sesión caducó · campus entrar"
    return result.error or "no se pudo leer"


def _module_ready() -> bool:
    """Whether an installed module knows how to export classes and official exams."""

    return any(
        getattr(module, "calendar_ics_keys", None) is not None for _, module in modulos.loaded()
    )


def _seconds(value: Any) -> int:
    try:
        return max(0, int(float(value or 0)))
    except (TypeError, ValueError):
        return 0


def _delivery_events(
    events: list[dict[str, Any]] | None, first: date, last: date
) -> list[ics.Event]:
    """The Campus's own events (deliveries, quizzes…) that fall inside the window."""

    found = []
    for item in events or []:
        moment = parse_moment(item.get("sort_at") or item.get("starts_at"))
        if moment is None or not first <= moment.date() <= last:
            continue
        name = activity_name(item)
        seconds = _seconds(item.get("duration_seconds"))
        # A due moment at midnight is a day, not an hour: all-day, with no invented time.
        all_day = (moment.hour, moment.minute, moment.second) == (0, 0, 0) and not seconds
        # Moodle's own event id identifies the event; the moment is only the fallback, so
        # moving a deadline updates the event in the calendar instead of duplicating it.
        identity = item.get("event_id") or moment.isoformat()
        found.append(
            ics.Event(
                uid=ics.uid("entrega", identity, item.get("course_id") or "", fold(name)),
                start=moment,
                end=moment + timedelta(seconds=seconds) if seconds else None,
                summary=f"Entrega: {name}",
                description=course_title(item.get("course_name")) or "",
                url=item.get("url") or "",
                categories=course_title(item.get("course_name")) or "",
                all_day=all_day,
            )
        )
    return found


def _write(target: str, calendar_text: str, *, force: bool) -> int:
    """stdout (default or «-») or a file, in bytes: CRLF must stay CRLF on Windows too."""

    if target in ("", "-"):
        data = calendar_text.encode("utf-8")
        stream = getattr(sys.stdout, "buffer", None)
        try:
            if stream is not None:
                stream.write(data)
                stream.flush()
            else:
                sys.stdout.write(calendar_text)
                sys.stdout.flush()
        except BrokenPipeError:  # `campus cal --ics | head`
            pass
        return 0
    return _save(Path(target), calendar_text, force=force)


def _save(path: Path, calendar_text: str, *, force: bool) -> int:
    """Write the file in one go, and never over something that is already there."""

    if path.is_dir():
        return fail(
            f"«{path}» es una carpeta: elige un fichero, por ejemplo {path / 'campus.ics'}."
        )
    folder = path.parent
    if not folder.is_dir():
        return fail(f"La carpeta «{folder}» no existe: créala antes de exportar el calendario.")
    if path.exists() and not force:
        return fail(f"«{path}» ya existe. Añade --forzar para sobrescribirlo.")
    temporary: Path | None = None
    try:
        # A temporary file next to the target, replaced in one step: no half-written
        # calendar if anything fails, and 0600 from the start (it is a student's schedule).
        with tempfile.NamedTemporaryFile(
            "wb", dir=folder, prefix=".campus-ics-", delete=False
        ) as handle:
            temporary = Path(handle.name)
            handle.write(calendar_text.encode("utf-8"))
        os.replace(temporary, path)
    except OSError as exc:
        if temporary is not None:
            with contextlib.suppress(OSError):
                temporary.unlink()
        return fail(f"No pude escribir «{path}»: {exc}")
    return 0


def export(args: argparse.Namespace) -> int:
    """``--ics``: the events as a text/calendar stream, and nothing else on stdout."""

    if args.mes:
        return fail("Con --ics no se usa un mes: acota con --desde y --hasta (AAAA-MM-DD).")
    if args.json or plano.wanted(args):
        return fail("--ics escribe solo el calendario: quita --json o --plano.")
    window = _window(args)
    if isinstance(window, str):
        return fail(window)
    first, last = window
    pieces = tuple(dict.fromkeys(args.solo or _PIECES))
    if set(pieces) - {"entregas"} and not _module_ready():
        return fail(_NEEDS_MODULE)
    keys = ["pendientes"] if "entregas" in pieces else []
    keys += modulos.collect("calendar_ics_keys", pieces, first, last)
    results = sources.load(list(dict.fromkeys(keys)), force=args.fresco)
    problems = [
        f"{sources.source(key).label}: {_why(result)}"
        for key, result in results.items()
        if not result.ok
    ]
    if problems:
        # A calendar missing a whole source would say «no tienes clases» when the truth is
        # «no pude preguntar»: nothing is written and the reason goes to stderr.
        return fail("No puedo exportar el calendario, faltan datos: " + "; ".join(sorted(problems)))
    events: list[ics.Event] = []
    if "entregas" in pieces:
        events += _delivery_events(results["pendientes"].data, first, last)
        horizon = _today() + timedelta(days=_AHEAD)
        if last > horizon:
            _warn(
                f"Las entregas del Campus solo alcanzan unos {_AHEAD} días: este calendario "
                f"no las incluye después del {horizon.isoformat()}."
            )
    events += modulos.collect("calendar_ics_events", results, pieces, first, last)
    if not events:
        _warn(f"No hay eventos entre el {first} y el {last}: el calendario va vacío.")
    return _write(
        (args.salida or "").strip(),
        ics.calendar(
            events,
            name="Campus USC",
            description="Entregas, clases y exámenes del Campus Virtual de la USC",
            now=_now(),
        ),
        force=args.forzar,
    )


# --- command ----------------------------------------------------------------------------


def run(args: argparse.Namespace) -> int:
    if args.ics:
        return export(args)
    extras = [
        flag
        for flag, given in (
            ("--salida", args.salida),
            ("--desde", args.desde),
            ("--hasta", args.hasta),
            ("--solo", args.solo),
            ("--forzar", args.forzar),
        )
        if given
    ]
    if extras:
        return fail(f"{', '.join(extras)} solo sirve para exportar: campus calendario --ics …")
    today = _today()
    try:
        year, month = parse_month(args.mes, today)
    except ValueError:
        return fail(
            f"Mes no válido: «{args.mes}». Usa 12, 2026-12, +1, -1 o un nombre (xan, dic…)."
        )
    keys = ["pendientes", *modulos.collect("calendar_keys", today)]

    def render(results: dict[str, sources.Result], _args: argparse.Namespace) -> list[str]:
        pending = results["pendientes"]
        return render_month(
            year,
            month,
            pending.data if pending.ok else None,
            modulos.collect("calendar_entries", results),
            term_width(),
            today=today,
            now=_now(),
            have_deliveries=pending.ok,
        )

    def plain(results: dict[str, sources.Result], _args: argparse.Namespace) -> list[str]:
        pending = results["pendientes"]
        return plain_month(
            year,
            month,
            pending.data if pending.ok else None,
            modulos.collect("calendar_entries", results),
            now=_now(),
        )

    def payload(results: dict[str, sources.Result]) -> Any:
        pending = results["pendientes"]
        in_month = [
            item
            for item in pending.data or []
            if (moment := parse_moment(item.get("sort_at")))
            and (moment.year, moment.month) == (year, month)
        ]
        found: dict[str, Any] = {"month": f"{year}-{month:02d}", "deadlines": in_month}
        for extra in modulos.collect("calendar_json", results, year, month):
            found.update(extra)
        return found

    return show(
        args,
        keys,
        render,
        ["Taboleiro", "Calendario"],
        json_payload=payload,
        plain=plain,
        lean=True,
    )


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "mes",
        nargs="?",
        help="Mes a mostrar: 12, 2026-12, +1, -1 o nombre (por defecto, el actual)",
    )
    parser.add_argument(
        "--ics",
        action="store_true",
        help="Exporta a un calendario (.ics, RFC 5545) en vez de dibujar el mes",
    )
    parser.add_argument(
        "--salida", metavar="RUTA", help="Fichero .ics a escribir (por defecto, la salida estándar)"
    )
    parser.add_argument("--desde", metavar="AAAA-MM-DD", help="Primer día del calendario (hoy)")
    parser.add_argument(
        "--hasta",
        metavar="AAAA-MM-DD",
        help=f"Último día, ambos incluidos ({_AHEAD} días después de --desde)",
    )
    parser.add_argument(
        "--solo",
        action="append",
        choices=_PIECES,
        metavar="PARTE",
        help="Solo «entregas», «horario» o «examenes» (repetible)",
    )
    parser.add_argument(
        "--forzar", action="store_true", help="Sobrescribe el fichero de --salida si ya existe"
    )


COMMANDS = [
    Command(
        "calendario",
        "El calendario del mes, con tus entregas",
        run,
        configure,
        aliases=("cal",),
    )
]

__all__ = ["COMMANDS", "month_grid", "parse_month", "render_month"]
