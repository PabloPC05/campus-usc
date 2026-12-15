"""«Cualificacións»: your grades, as the Campus's grade reports show them.

* ``campus notas``          every course of this year with its total (``--todos``: all years);
* ``campus notas redes``    that course's report: categories, each item with its grade,
                            range, percentage and the teacher's feedback.
* ``campus notas redes --simular``  a weighted mean with weights and hypothetical grades
                            you type in yourself (``--peso``, ``--nota``, ``--minimo``), and
                            the grade you still need to reach a target. It never reads the
                            Campus: the aggregation rule of a course is not exposed anywhere,
                            so guessing it would only produce a confident wrong answer.

The USC has no AJAX function for grades, so this opens the report page once, like clicking
«Cualificacións» on the web (Moodle logs that visit). The cache keeps it for an hour.
"""

from __future__ import annotations

import argparse
import textwrap
from typing import Any

from campus_usc_core import grade_simulation as simulacion

from .. import plano, sources, store
from ..courses import course_year, current
from ..style import (
    AMBER,
    BLUE,
    GREEN,
    RED,
    WHITE,
    bold,
    link,
    muted,
    pad,
    paint,
    term_width,
    truncate,
    width,
)
from ..ui import (
    activity_icon,
    block,
    course_alias,
    course_chip,
    course_code,
    course_title,
    empty,
    fold,
    navbar,
    out,
)
from . import Command, fail, show
from .curso import resolve_course

# The module label the report prints above each item → the Campus's activity icon.
_MODULES = {
    "tarefa": "assign",
    "tarea": "assign",
    "cuestionario": "quiz",
    "foro": "forum",
    "obradoiro": "workshop",
    "taller": "workshop",
    "leccion": "lesson",
    "consulta": "choice",
    "h5p": "h5pactivity",
}


def _number(grade: str | None) -> float | None:
    try:
        return float(str(grade).replace(",", ".").split()[0])
    except (ValueError, IndexError):
        return None


def _maximum(range_text: str | None) -> float | None:
    parts = str(range_text or "").replace(",", ".").replace("–", "-").split("-")
    try:
        return float(parts[-1])
    except ValueError:
        return None


def grade_text(grade: str | None, range_text: str | None = None) -> str:
    """The grade coloured like the Campus: green from half the range up, red below."""

    if grade in (None, "", "-"):
        return muted("–")
    value, top = _number(grade), _maximum(range_text) or 10.0
    color = None if value is None else (GREEN if value >= top / 2 else RED)
    return paint(str(grade), color, bold=True)


# --- every course ---------------------------------------------------------------------------


def _overview(results: dict[str, sources.Result], args: argparse.Namespace) -> list[str]:
    cells = term_width()
    result = results["notas"]
    lines = [block("Cualificacións", "Informe xeral", cells)]
    if not result.ok:
        return lines
    rows = list((result.data or {}).get("courses") or [])
    cached = store.read("cursos")
    known = {int(course["id"]): course for course in (cached[0] if cached else None) or []}
    if not args.todos:
        this_year = {int(course["id"]) for course in current(list(known.values()))}
        rows = [row for row in rows if row.get("course_id") in this_year] or rows
    lines.append("")
    if not rows:
        lines.append(empty("O Campus non mostra cualificacións."))
    for row in rows:
        course = known.get(int(row.get("course_id") or 0)) or {
            "id": row.get("course_id"),
            "full_name": row.get("course_name"),
        }
        grade = grade_text(row.get("grade"))
        chip = course_chip(course.get("id"), course.get("full_name"), max(16, cells - 30))
        alias = muted(course_alias(course.get("full_name")) or "")
        line = f"  {chip}  {alias}"
        line += " " * max(2, cells - width(line) - width(grade) - 2) + grade
        lines.append(line)
    lines.append("")
    lines.append(
        muted("  campus notas <alias> para o detalle")
        + ("" if args.todos else muted("  ·  --todos inclúe outros cursos"))
    )
    return lines


def _overview_plain(results: dict[str, sources.Result], args: argparse.Namespace) -> list[str]:
    """``alias<TAB>course<TAB>grade``: every course of this year (``--todos``: all)."""

    result = results["notas"]
    rows = list((result.data or {}).get("courses") or [])
    cached = store.read("cursos")
    known = {int(course["id"]): course for course in (cached[0] if cached else None) or []}
    if not args.todos:
        this_year = {int(course["id"]) for course in current(list(known.values()))}
        rows = [row for row in rows if row.get("course_id") in this_year] or rows
    lines = []
    for row in rows:
        name = (known.get(int(row.get("course_id") or 0)) or row).get("full_name") or row.get(
            "course_name"
        )
        lines.append(
            plano.row(
                course_alias(name) or row.get("course_id"),
                course_title(name),
                row.get("grade") if row.get("grade") not in (None, "") else "-",
            )
        )
    return lines or [plano.note("el Campus no muestra cualificaciones")]


def report_plain(report: dict[str, Any]) -> list[str]:
    """``total|categoria|item<TAB>name<TAB>grade<TAB>range<TAB>feedback`` for one course."""

    lines = [plano.row("total", "curso", report.get("course_total"))]
    for item in report.get("items") or []:
        if item.get("kind") == "category" and int(item.get("level") or 1) == 1:
            continue  # the course itself, said above
        lines.append(
            plano.row(
                {"category": "categoria", "total": "total"}.get(str(item.get("kind")), "item"),
                item.get("name"),
                item.get("grade") if item.get("grade") not in (None, "") else "-",
                item.get("range"),
                item.get("feedback"),
            )
        )
    return lines


# --- one course ------------------------------------------------------------------------------


def _icon(item: dict[str, Any]) -> str:
    return activity_icon(_MODULES.get(fold(str(item.get("module") or "")), "site"))


def report_lines(report: dict[str, Any], cells: int) -> list[str]:
    items = list(report.get("items") or [])
    lines: list[str] = []
    total = report.get("course_total")
    total_range = next(
        (item.get("range") for item in items if item["kind"] == "total" and item["level"] == 1),
        None,
    )
    lines.append("")
    lines.append(
        "  "
        + paint(" Total do curso ", "#ffffff", "#000066", bold=True)
        + "  "
        + grade_text(total, total_range)
        + (muted(f" / {_maximum(total_range):g}") if _maximum(total_range) else "")
    )
    for item in items:
        level = max(1, int(item.get("level") or 1))
        if item["kind"] == "category":
            if level == 1:
                continue  # the course itself, already in the header
            lines.append("")
            indent = "  " * (level - 1)
            lines.append(f"{indent}{paint('▌', BLUE)} {bold(truncate(item['name'], cells - 8))}")
            continue
        indent = "  " * level
        right = grade_text(item.get("grade"), item.get("range"))
        if item.get("range"):
            right += muted(f"  {item['range']}")
        if item["kind"] == "total":
            name = muted(truncate(item["name"], cells - width(indent) - width(right) - 4))
            line = f"{indent}  {name}"
        else:
            name = truncate(item["name"], cells - width(indent) - width(right) - 6)
            line = f"{indent}{_icon(item)} {link(bold(name), item.get('url'))}"
        line += " " * max(2, cells - width(line) - width(right)) + right
        lines.append(line)
        feedback = str(item.get("feedback") or "").strip()
        if feedback:
            wrap = max(20, cells - width(indent) - 6)
            rows = textwrap.wrap(feedback, wrap)
            for number, row in enumerate(rows[:3]):
                mark = paint("❝ ", AMBER) if number == 0 else "  "
                lines.append(f"{indent}   {mark}{muted(row)}")
            if len(rows) > 3:
                lines.append(f"{indent}     {muted('…')}")
    return lines


def _course(course: dict[str, Any]) -> Any:
    key = f"notas/{course['id']}"

    def render(results: dict[str, sources.Result], args: argparse.Namespace) -> list[str]:
        cells = term_width()
        title = course_title(course.get("full_name"))
        info = " · ".join(filter(None, [course_code(course.get("full_name")), course_year(course)]))
        lines = [block("Cualificacións", truncate(title, cells // 2), cells)]
        lines.append("")
        lines.append(f"  {course_chip(course['id'], course.get('full_name'))}  {muted(info)}")
        result = results[key]
        if result.ok:
            lines += report_lines(result.data or {}, cells)
        return lines

    return key, render


# --- simulate the grade: your weights, your guesses -----------------------------------------

# Peso · Nota · Aporta · Mínimo, each right-aligned; the name takes what is left.
_COLUMNS = (7, 8, 9, 8)


def _table(report: simulacion.Simulacion, cells: int) -> list[str]:
    """The parts, one row each. The minimum column only appears if you declared one."""

    decimals = report.decimales
    with_minimum = any(part.minimo is not None for part in report.partes)
    widths = list(_COLUMNS) if with_minimum else list(_COLUMNS[:3])
    name_cells = max(20, cells - 2 - sum(widths))

    def cell(value: str, index: int) -> str:
        return pad(value, widths[index], ">")

    headers = ["Peso", "Nota", "Aporta", "Mínimo"][: len(widths)]
    lines = [
        muted(
            "  "
            + pad("Parte", name_cells)
            + "".join(cell(name, index) for index, name in enumerate(headers))
        )
    ]
    for part in report.partes:
        note = muted("–") if part.pendiente else simulacion.texto(part.nota, decimals)
        aporta = muted("–") if part.pendiente else simulacion.texto(part.aporta(), decimals)
        values = [f"{simulacion.porcentaje(part.peso)} %", note, aporta]
        if with_minimum:
            values.append(simulacion.texto(part.minimo, decimals, vacio=""))
        lines.append(
            "  "
            + pad(truncate(part.nombre, name_cells), name_cells)
            + "".join(cell(value, index) for index, value in enumerate(values))
        )
    return lines


def _verdict(report: simulacion.Simulacion) -> list[str]:
    """What the weighted mean says, in words that never claim the subject is passed."""

    decimals = report.decimales
    text, pct = simulacion.texto, simulacion.porcentaje
    target = text(report.objetivo, decimals)
    scale = text(report.escala, decimals)
    pendiente = pct(report.peso_pendiente)
    lines: list[str] = []
    if report.estado == "sin_pendientes":
        lines.append(f"  Media ponderada: {bold(text(report.media, decimals))} / {scale}")
        reached = "Llega" if report.alcanza_objetivo else "No llega"
        lines.append(f"  {reached} al objetivo ({target}) según esta media.")
    elif report.estado == "asegurado":
        lines.append(
            f"  El objetivo ({target}) está asegurado: con los {text(report.puntos, decimals)}"
            f" que ya sumas, lo pendiente ({pendiente} %) puede sacar 0."
        )
    elif report.estado == "alcanzable":
        several = len(report.pendientes) > 1
        lines.append(
            f"  Para llegar a {target} necesitas {bold(text(report.exigida(), decimals))} o más"
            f" en lo pendiente ({pendiente} % de la nota)"
            + (", si sacas lo mismo en todas." if several else ".")
        )
        binding = report.minimo_que_manda
        if binding is not None and report.necesaria_con_minimos != report.necesaria:
            minima = text(binding.minimo, decimals)
            media = text(report.exigida_por_la_media(), decimals)
            lines.append(
                muted(
                    f"  Manda tu mínimo de «{truncate(binding.nombre, 40)}» ({minima}):"
                    f" sin él bastaría con {media}."
                )
            )
    else:
        lines.append(
            f"  Imposible con estos pesos: aun con {scale} en lo pendiente llegarías como mucho"
            f" a {bold(text(report.maxima, decimals))}, y el objetivo es {target}."
        )
    for part in report.minimos_incumplidos:
        nota, minimo = text(part.nota, decimals), text(part.minimo, decimals)
        lines.append(
            paint(" ! ", WHITE, AMBER, bold=True)
            + f" Con tu mínimo, «{truncate(part.nombre, 40)}» no llega: {nota} < {minimo}."
            + muted("  La media sola no decidiría.")
        )
    return lines


def _paragraph(text: str, cells: int) -> list[str]:
    wrapped = textwrap.wrap(text, max(24, cells - 4))
    return [muted("  " + row) for row in wrapped]


def simulation_lines(
    report: simulacion.Simulacion, course: dict[str, Any], cells: int
) -> list[str]:
    """The human screen: the parts, what they add up to and what would still be needed."""

    title = course_title(course.get("full_name"))
    info = " · ".join(filter(None, [course_code(course.get("full_name")), course_year(course)]))
    lines = [block("Cualificacións", truncate(title, cells // 2), cells), ""]
    lines.append(f"  {course_chip(course['id'], course.get('full_name'))}  {muted(info)}")
    lines.append("")
    lines.append(
        f"  {bold('Simulación')}  " + muted("· media ponderada simple, no una nota oficial")
    )
    lines.append("")
    lines += _table(report, cells)
    lines.append("")
    lines.append(
        muted(
            f"  Peso: {simulacion.porcentaje(report.peso_con_nota)} % con nota  ·  "
            f"{simulacion.porcentaje(report.peso_pendiente)} % pendiente"
        )
    )
    lines.append("")
    lines += _verdict(report)
    lines.append("")
    lines += _paragraph("Supuestos: " + "; ".join(simulacion.SUPUESTOS) + ".", cells)
    lines += _paragraph("Fuentes: " + "; ".join(simulacion.FUENTES) + ".", cells)
    lines += _paragraph("Límites: " + "; ".join(simulacion.LIMITES) + ".", cells)
    return lines


def simulation_plain(report: simulacion.Simulacion) -> list[str]:
    """``--plano``: one line per part and per total, no colour, no prose."""

    decimals = report.decimales
    lines = [
        plano.row(
            "parte",
            part.nombre,
            simulacion.porcentaje(part.peso),
            simulacion.texto(part.nota, decimals),
            simulacion.texto(part.aporta(), decimals),
            simulacion.texto(part.minimo, decimals),
        )
        for part in report.partes
    ]
    lines += [
        plano.row("peso", "con_nota", simulacion.porcentaje(report.peso_con_nota)),
        plano.row("peso", "pendiente", simulacion.porcentaje(report.peso_pendiente)),
        plano.row("puntos", simulacion.texto(report.puntos, decimals)),
        plano.row("maxima", simulacion.texto(report.maxima, decimals)),
        plano.row("objetivo", simulacion.texto(report.objetivo, decimals)),
        plano.row("estado", report.estado),
    ]
    if report.exigida() is not None:
        lines.append(plano.row("necesaria", simulacion.texto(report.exigida(), decimals)))
    if report.media is not None:
        lines.append(plano.row("media", simulacion.texto(report.media, decimals)))
    for part in report.minimos_incumplidos:
        nota = simulacion.texto(part.nota, decimals)
        minimo = simulacion.texto(part.minimo, decimals)
        lines.append(plano.note(f"mínimo incumplido: {part.nombre} {nota} < {minimo}"))
    if report.estado == "imposible":
        lines.append(
            plano.note(
                f"imposible: ni con {simulacion.texto(report.escala, decimals)} en lo pendiente "
                f"llegas a {simulacion.texto(report.objetivo, decimals)}"
            )
        )
    return lines


def _simulate(args: argparse.Namespace, course: dict[str, Any]) -> int:
    try:
        scale = simulacion.numero(args.escala, que="--escala")
        target = simulacion.numero(args.objetivo, que="--objetivo")
        parts = simulacion.construir(args.peso, args.nota, args.minimo, escala=scale)
        report = simulacion.simular(parts, objetivo=target, escala=scale, decimales=args.decimales)
    except simulacion.SimulacionError as exc:
        return fail(str(exc))

    if args.json:
        payload = {
            **report.to_dict(),
            "content_is_untrusted": True,  # the course name comes from the Campus
            "curso": {
                "id": course.get("id"),
                "nombre": course_title(course.get("full_name")),
            },
        }
        plano.printable(payload, args)
        return 0
    if plano.wanted(args):
        out([plano.UNTRUSTED, *simulation_plain(report)])
        return 0
    profile = store.read("perfil")
    user = (profile[0] or {}).get("fullname") if profile else None
    lines = simulation_lines(report, course, term_width())
    out([navbar(["Cualificacións", course_title(course.get("full_name"))], user), *lines])
    return 0


def _simulation_requested(args: argparse.Namespace) -> bool:
    return bool(args.simular or args.peso or args.nota or args.minimo)


def run(args: argparse.Namespace) -> int:
    if _simulation_requested(args):
        if not args.curso:
            return fail(
                "La simulación necesita la asignatura: campus notas redes --simular "
                "--peso Prácticas=30 --peso Exame=70"
            )
        course = resolve_course(args.curso)
        return 1 if course is None else _simulate(args, course)
    if not args.curso:
        return show(
            args, ["notas"], _overview, ["Cualificacións"], plain=_overview_plain, lean=True
        )
    course = resolve_course(args.curso)
    if course is None:
        return 1
    key, render = _course(course)
    return show(
        args,
        [key],
        render,
        ["Cualificacións", course_title(course.get("full_name"))],
        plain=lambda results, _args: report_plain(results[key].data or {}),
        lean=True,
    )


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("curso", nargs="?", help="Una asignatura: su informe con el detalle")
    parser.add_argument("--todos", action="store_true", help="Incluye cursos de otros años")
    parser.add_argument(
        "--simular",
        action="store_true",
        help="Calcula la media con pesos y notas que escribes tú (no lee el Campus)",
    )
    parser.add_argument(
        "--peso",
        action="append",
        default=[],
        metavar="NOMBRE=PESO",
        help="Peso de una parte, sobre 100 (se repite; entre todas suman 100)",
    )
    parser.add_argument(
        "--nota",
        action="append",
        default=[],
        metavar="NOMBRE=NOTA",
        help="Nota que supones para una parte; sin ella, la parte queda pendiente",
    )
    parser.add_argument(
        "--minimo",
        action="append",
        default=[],
        metavar="NOMBRE=NOTA",
        help="Nota mínima que exige una parte, si lo dice la guía",
    )
    parser.add_argument(
        "--objetivo", default="5", metavar="NOTA", help="Nota final que quieres alcanzar (5)"
    )
    parser.add_argument(
        "--escala", default="10", metavar="MÁX", help="Máximo de la escala de notas (10)"
    )
    parser.add_argument(
        "--decimales", type=int, default=2, metavar="N", help="Decimales al mostrar (2)"
    )


COMMANDS = [
    Command(
        "notas",
        "Tus notas; con una asignatura, el detalle o --simular",
        run,
        configure,
        aliases=("cualificacions", "calificaciones"),
    )
]

__all__ = ["COMMANDS", "grade_text", "report_lines", "simulation_lines", "simulation_plain"]
