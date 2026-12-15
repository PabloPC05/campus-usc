"""«Expediente»: o resumo académico que o Campus pode dar, dito polo que realmente é.

Que hai, comprobado no motor e nas páxinas que xa le ``campus notas``:

* **Moodle, coa sesión que xa usa campus** — «Os meus cursos» (``list_courses``, tamén os
  arquivados) e «Cualificacións» (``inspect_my_grades``): o total de cada curso e, materia
  a materia, categorías, ítems coa súa nota, rango e comentarios. É todo o académico que
  expón o Campus. Na USC non hai función AJAX para as notas: páxina web, e Moodle apunta
  a visita (o mesmo que fai `campus notas`). Esta pantalla só reutiliza as fontes ``notas``
  e ``cursos``: non pide nada distinto nin abre ningunha outra página.
* **usc.gal, público e anónimo** — catálogo de graos e plans de estudo
  (``StudyPlanSubject``: código, nome, folla, curso e cuadrimestre) e calendarios oficiais
  de exames. O plan de estudos **non** publica créditos ECTS e o repositorio non le ningunha
  páxina de secretaría.

Por iso o que se pinta é un resumo **non oficial**: pon xunto as dúas fontes, di de cando
son e que falta, e non calcula nota media, nin créditos aprobados, nin actas. Unha
cualificación de Moodle é o que o profesorado publicou na asignatura; non é unha acta
pechada nin proba de que unha materia estea superada. Os ECTS só se poderían amosar cunha
correspondencia fiable co plan docente, que hoxe ningunha fonte fiable dá, así que non se
amosan.

O expediente oficial non se automatiza: está noutro portal da USC, con outras credenciais,
e fóra do que esta sesión pode ver. O comando di iso e remite a quen o emite.
"""

from __future__ import annotations

import argparse
import textwrap
from collections import Counter
from datetime import datetime, timedelta
from typing import Any

from .. import plano, sources
from ..courses import course_year
from ..style import AMBER, BLUE, GRAY, bold, link, muted, paint, term_width, truncate, width
from ..ui import block, course_alias, course_chip, course_code, course_title, fold
from . import Command, show

# What each row comes from, written for people and for `--plano`/`--json`.
FUENTE = "Campus Virtual · Cualificacións (Moodle)"
FUENTE_CLAVE = "moodle_cualificacions"

NO_OFICIAL = "Resumo NON oficial: notas de Moodle, non actas; sen créditos ECTS nin nota media."
SIN_ECTS = (
    "Sen créditos ECTS: o Campus non dá a equivalencia co plan docente, e unha nota de "
    "Moodle non é unha materia aprobada."
)
OFICIAL = (
    "O expediente oficial (actas e créditos) non está no Campus Virtual: pídelo na "
    "Secretaría da túa facultade ou escola. campus non automatiza ese portal."
)

EN_CURSO, ARQUIVADA, NON_LISTADA = "en_curso", "arquivada", "non_listada"
PUBLICADA, SEN_PUBLICAR = "publicada", "sen_publicar"


# --- the data ----------------------------------------------------------------------


def _grade(value: Any) -> str | None:
    """The grade exactly as Moodle printed it (``8,5``, ``Suspenso``, ``MATRÍCULA…``)."""

    text = str(value if value is not None else "").strip()
    return text if text and text != "-" else None


def _situacion(course: dict[str, Any] | None, year: str) -> str:
    if course is None:
        return NON_LISTADA  # a grade row whose course is not in «Os meus cursos»
    course_academic_year = course_year(course)
    if course_academic_year is not None and course_academic_year != year:
        return ARQUIVADA
    return EN_CURSO


def summary_rows(
    notas: dict[str, Any] | None,
    cursos: list[dict[str, Any]] | None,
    *,
    todos: bool = False,
    year: str | None = None,
) -> list[dict[str, Any]]:
    """One row per subject: what the Campus says, where it says it, and what it does not.

    ``notas`` is the cached «Cualificacións» overview (``{"courses": [...]}``) and ``cursos``
    the cached «Os meus cursos» list. Nothing is inferred: a subject without a grade row is
    ``sen_publicar``, a grade row without a course is ``non_listada``, and grades are kept
    verbatim (no scale conversion, no average).
    """

    year = year or sources.academic_year()
    by_id: dict[int, dict[str, Any]] = {}
    for course in cursos or []:
        try:
            by_id[int(course.get("id"))] = course
        except (TypeError, ValueError):
            continue  # a course without a usable id cannot be matched to a grade row
    rows: list[dict[str, Any]] = []
    matched: set[int] = set()
    for item in (notas or {}).get("courses") or []:
        raw_id = item.get("course_id")
        course_id = None
        try:
            course_id = int(raw_id) if raw_id is not None else None
        except (TypeError, ValueError):
            course_id = None
        course = by_id.get(course_id) if course_id is not None else None
        if course_id is not None and course is not None:
            matched.add(course_id)
        name = (
            course.get("full_name")
            if course
            else (item.get("course_name") or f"curso {course_id or '?'}")
        )
        grade = _grade(item.get("grade"))
        rows.append(_row(course_id, name, course, grade, year))
    for course_id, course in by_id.items():
        if course_id in matched:
            continue
        rows.append(_row(course_id, course.get("full_name"), course, None, year))
    if not todos:
        rows = [row for row in rows if row["situacion"] != ARQUIVADA]
    return sorted(rows, key=_order)


def _row(
    course_id: int | None,
    name: Any,
    course: dict[str, Any] | None,
    grade: str | None,
    year: str,
) -> dict[str, Any]:
    """One row. ``alias`` only for a course really in «Os meus cursos»: the other commands
    resolve subjects against that list, so an alias for an unknown course would lie."""

    title = course_title(str(name or "")) or str(name or "")
    return {
        "course_id": course_id,
        "asignatura": title,
        "alias": (course_alias(name) or None) if course is not None else None,
        "codigo": course_code(name),
        "curso_academico": course_year(course) if course else None,
        "nota_moodle": grade,
        "estado": PUBLICADA if grade else SEN_PUBLICAR,
        "situacion": _situacion(course, year),
        "url": (course or {}).get("url"),
        "fuente": FUENTE_CLAVE,
        "content_is_untrusted": True,
    }


def _order(row: dict[str, Any]) -> tuple[int, int, str]:
    """Current subjects with a grade first, then the rest, each alphabetically."""

    return (
        0 if row["situacion"] == EN_CURSO else 1,
        0 if row["estado"] == PUBLICADA else 1,
        fold(row["asignatura"]),
    )


def fetched_on(result: sources.Result | None) -> str | None:
    """The date the data was fetched, from how old the cache says it is."""

    if result is None or result.age is None:
        return None
    return (datetime.now() - timedelta(seconds=result.age)).date().isoformat()


def _pending(rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return [row for row in rows if row["estado"] == SEN_PUBLICAR]


def _orphans(rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return [row for row in rows if row["situacion"] == NON_LISTADA]


def _duplicates(rows: list[dict[str, Any]]) -> list[str]:
    """Subjects appearing more than once: same name, different enrolment or year."""

    seen = Counter(row["asignatura"] for row in rows)
    return [title for title, count in seen.items() if count > 1]


# --- screen ------------------------------------------------------------------------


def _wrapped(text: str, cells: int, indent: str = "  ") -> list[str]:
    return textwrap.wrap(
        text, max(20, cells - len(indent)), initial_indent=indent, subsequent_indent=indent
    ) or [indent]


def _badge(text: str, cells: int) -> list[str]:
    """«non oficial» in a coloured tag, then the sentence, wrapped inside the terminal."""

    badge = paint(" non oficial ", "#ffffff", AMBER, bold=True)
    room = max(20, cells - width(badge) - 4)
    rows = textwrap.wrap(text, room) or [""]
    indent = " " * (3 + width(badge))
    return [f"  {badge} {muted(rows[0])}", *(indent + muted(row) for row in rows[1:])]


def _warnings(notas: sources.Result, cursos: sources.Result, cells: int) -> list[str]:
    """What a missing source would make this screen lie about, said out loud."""

    lines: list[str] = []
    if not notas.ok:
        lines += _wrapped(
            "Non puiden ler «Cualificacións»: unha materia sen nota non proba que non a teña.",
            cells,
        )
    if not cursos.ok:
        lines += _wrapped(
            "Non puiden ler «Os meus cursos»: as materias sen curso académico veñen das notas.",
            cells,
        )
    return lines


def _render(results: dict[str, sources.Result], args: argparse.Namespace) -> list[str]:
    cells = term_width()
    year = sources.academic_year()
    notas, cursos = results["notas"], results["cursos"]
    right = "Todos" if args.todos else f"En curso · {year}"
    lines = [block("Expediente", right, cells)]
    lines.append("")
    lines.extend(_badge(NO_OFICIAL, cells))
    rows = summary_rows(
        notas.data if notas.ok else None,
        cursos.data if cursos.ok else None,
        todos=args.todos,
        year=year,
    )
    lines.append("")
    lines.extend(muted(line) for line in _warnings(notas, cursos, cells))
    if not (notas.ok or cursos.ok):
        lines.append(muted("  Sen datos do Campus: executa campus entrar."))
    elif not rows:
        lines.append(muted("  O Campus non amosa materias con cualificacións."))
    for row in rows:
        lines.append(_line(row, cells))
    pending = _pending(rows)
    orphans = _orphans(rows)
    if rows:
        lines.append("")
        summary = f"  {len(rows)} materias · {len(rows) - len(pending)} con nota de Moodle"
        if pending:
            summary += f" · {len(pending)} sen cualificación publicada"
        lines.append(muted(summary))
        for row in pending:
            label = row["asignatura"] + (
                f" ({row['curso_academico']})" if row["curso_academico"] else ""
            )
            lines.append(
                "   "
                + paint("·", GRAY)
                + f" {truncate(label, max(10, cells - 24))}"
                + muted("  sen nota")
            )
        for row in orphans:
            lines.append(
                "   "
                + paint("!", AMBER, bold=True)
                + f" {truncate(row['asignatura'], max(10, cells - 36))}"
                + muted("  non está en «Os meus cursos»")
            )
        for title in _duplicates(rows):
            lines.append(
                "   "
                + paint("!", AMBER, bold=True)
                + f" {truncate(title, max(10, cells - 54))}"
                + muted("  varias matrículas: distíngueas o curso académico")
            )
    lines.append("")
    lines.extend(muted(line) for line in _wrapped(SIN_ECTS, cells))
    lines.extend(muted(line) for line in _wrapped(OFICIAL, cells))
    lines.append(muted(f"  Fonte: {FUENTE} · {fetched_on(notas) or 'sen datos'}"))
    if width("  campus notas <alias>  para o detalle dunha materia") <= cells:
        lines.append(
            muted("  campus notas ")
            + paint("<alias>", BLUE)
            + muted("  para o detalle dunha materia")
        )
    else:
        lines.append(muted("  campus notas <alias> para o detalle"))
    return lines


def _line(row: dict[str, Any], cells: int) -> str:
    tags = ""
    if row["situacion"] == ARQUIVADA:
        tags = muted(" · arquivada")
    elif row["situacion"] == NON_LISTADA:
        tags = paint(" · fóra da lista de cursos", AMBER)
    grade = row["nota_moodle"]
    right = bold(str(grade)) if grade else muted("sen cualificación")
    tail = tags + (" " + muted(f"· {row['curso_academico']}") if row["curso_academico"] else "")
    fixed = 2 + width(tail) + 2 + width(right)
    chip = link(
        course_chip(row["course_id"], row["asignatura"], max(12, cells - fixed)), row["url"]
    )
    line = "  " + chip + tail
    return line + " " * max(2, cells - width(line) - width(right)) + right


def _payload(results: dict[str, sources.Result], args: argparse.Namespace) -> dict[str, Any]:
    notas, cursos = results["notas"], results["cursos"]
    rows = summary_rows(
        notas.data if notas.ok else None, cursos.data if cursos.ok else None, todos=args.todos
    )
    return {
        "no_oficial": True,
        "es_acta": False,
        "aviso": NO_OFICIAL,
        "fuente": {
            "cualificaciones": FUENTE,
            "fecha": fetched_on(notas),
            "cursos_fecha": fetched_on(cursos),
        },
        "cursos": rows,
        "faltantes": [
            {
                "course_id": row["course_id"],
                "asignatura": row["asignatura"],
                "motivo": "o Campus non publica cualificación",
            }
            for row in _pending(rows)
        ],
        # Not because nobody asked: because no source has it (see the module docstring).
        "ects": {"disponible": False, "motivo": SIN_ECTS},
        "nota_media": {"disponible": False, "motivo": "campus non calcula unha media oficial"},
        "content_is_untrusted": True,
    }


def _plain(results: dict[str, sources.Result], args: argparse.Namespace) -> list[str]:
    """``alias<TAB>código<TAB>asignatura<TAB>curso<TAB>nota<TAB>estado<TAB>situación<TAB>fonte<TAB>fecha``."""

    notas, cursos = results["notas"], results["cursos"]
    rows = summary_rows(
        notas.data if notas.ok else None, cursos.data if cursos.ok else None, todos=args.todos
    )
    date = fetched_on(notas) or ""
    lines = [
        plano.row(
            row["alias"] or row["course_id"],
            row["codigo"],
            row["asignatura"],
            row["curso_academico"],
            row["nota_moodle"] or "-",
            row["estado"],
            row["situacion"],
            row["fuente"],
            date,
        )
        for row in rows
    ]
    if not notas.ok:
        lines.append(
            plano.note("sen «Cualificacións»: unha materia sen nota non proba que non a teña")
        )
    if not cursos.ok:
        lines.append(plano.note("sen «Os meus cursos»: as materias sen curso veñen das notas"))
    lines.append(plano.note(NO_OFICIAL))
    lines.append(plano.note(SIN_ECTS))
    for row in _pending(rows):
        lines.append(plano.note(f"sen cualificación: {row['asignatura']}"))
    for row in _orphans(rows):
        lines.append(plano.note(f"fóra de «Os meus cursos»: {row['asignatura']}"))
    for title in _duplicates(rows):
        lines.append(plano.note(f"varias matrículas: {title} (distíngueas `curso_academico`)"))
    if not rows:
        lines.append(
            plano.note(
                "o Campus non amosa materias con cualificacións"
                if notas.ok or cursos.ok
                else "sen datos do Campus: executa `campus entrar`"
            )
        )
    return lines


def run(args: argparse.Namespace) -> int:
    return show(
        args,
        ["notas", "cursos"],
        _render,
        ["Expediente"],
        json_payload=lambda results: _payload(results, args),
        plain=_plain,
        lean=True,
    )


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--todos", action="store_true", help="Incluye materias de cursos anteriores (archivadas)"
    )


COMMANDS = [
    Command(
        "expediente",
        "Resumen académico (no oficial): notas de Moodle y qué falta",
        run,
        configure,
        aliases=("academico", "resumen"),
    )
]

__all__ = [
    "COMMANDS",
    "EN_CURSO",
    "ARQUIVADA",
    "NON_LISTADA",
    "PUBLICADA",
    "SEN_PUBLICAR",
    "FUENTE_CLAVE",
    "fetched_on",
    "summary_rows",
]
