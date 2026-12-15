"""``campus buscar``: find what is inside your courses, by text.

The search runs over what the Campus already told us for «Os meus cursos»: section
names, activity names, the descriptions some activities carry (labels are the teacher's
text), and the file names of every material. Nothing is downloaded to do this, and no
page is opened: ``core_course_get_contents`` neither registers a view nor marks anything
as read.

Accents and case do not matter (``buscar practica`` finds «Práctica»), all the words of
the query must appear in the same item, and the results are ordered by how well they
match. ``--curso`` narrows to one course, ``--tipo`` to one kind of thing, ``--max`` to a
number of results; ``--json`` and ``--plano`` are the shapes for programs and agents.

``--texto`` is the one thing that talks to the Campus: it reads the *supported* documents
of the selected courses (PDF, text, HTML, Office) with ``read_course_resource``, under
explicit limits of bytes, pages, documents and time, and searches their text too. It is
never on by default, it never opens an activity page (the file is fetched directly from
``pluginfile.php``, which the engine refuses to replace with a ``view.php``), and it does
not touch messages or forums. With a student session Moodle may not expose a direct
download URL without opening each activity, so ``--texto`` says so and returns the
metadata results instead of recording those views.

There is no persistent index: the corpus is built in memory from the cached contents of
the current courses. If one is added later it must be keyed by the account identity and
removed with the rest of the cache.
"""

from __future__ import annotations

import argparse
import sys
import time
from typing import Any

from campus_usc_core.campus_text import one_line
from campus_usc_core.text_search import (
    DEFAULT_MAX,
    MATERIAL_MODULES,
    MAX_COURSES,
    MAX_RESULTS,
    Entry,
    Hit,
    activity_url,
    entries_for,
    normalise_kind,
    positive_int,
    query_words,
    readable_document,
    safe_campus_url,
    search,
    snippet,
    type_label,
)

from .. import plano, sources
from ..courses import CourseNotFound, current, find
from ..style import RED, WHITE, bold, clip, link, muted, paint, term_width, truncate
from ..ui import (
    activity_icon,
    course_alias,
    course_title,
    empty,
    fold,
    navbar,
    out,
    status_line,
)
from . import Command, add_max, emit_json, fail

# ``--texto`` limits: one PDF cannot cost more than this, and the whole search stops.
TEXT_MAX_BYTES = 5 * 1024 * 1024
TEXT_MAX_CHARS = 200_000
TEXT_MAX_PAGES = 20
TEXT_MAX_DOCUMENTS = 40
TEXT_SECONDS = 20.0


def _alias(course: dict[str, Any]) -> str:
    return course_alias(course.get("full_name")) or str(course.get("id"))


# --- --texto: read the documents that the Campus lets us read -------------------------


def _new_service() -> Any:
    from campus_usc_core.service import UscService

    return UscService()


def _text_state() -> dict[str, Any]:
    return {
        "docs": [],
        "leidos": 0,
        "omitidos": 0,
        "sin_token": 0,
        "motivos": [],
        "truncado": False,
        "motivo": "",
        "error": "",
        "sin_leer": [],
    }


async def _read_documents(courses: list[dict[str, Any]], state: dict[str, Any]) -> int:
    from campus_usc_core.campus import AuthenticationRequired, CampusError

    from ..auth import SessionExpired
    from ..text import scrub

    service = _new_service()
    deadline = time.monotonic() + TEXT_SECONDS
    stop = False
    for course in courses:
        offset = 0
        while not stop:
            try:
                page = await service.list_course_resources(int(course["id"]), None, offset, 100)
            except AuthenticationRequired:
                raise SessionExpired from None
            except (CampusError, ValueError) as exc:
                state["sin_leer"].append((course, str(exc)))
                break
            batch = [item for item in page.get("items") or [] if isinstance(item, dict)]
            for item in batch:
                name = str(item.get("file_name") or item.get("module_name") or "")
                token = item.get("resource_token")
                if not token:
                    # With a student session Moodle lists the module but hands out no
                    # pluginfile URL unless each activity page is opened (a recorded
                    # view). Say it instead of opening anything.
                    if str(item.get("module_type") or "") in MATERIAL_MODULES:
                        state["sin_token"] += 1
                    continue
                if not readable_document(name, str(item.get("mime_type") or "")):
                    continue
                if len(state["docs"]) >= TEXT_MAX_DOCUMENTS:
                    state["truncado"] = True
                    state["motivo"] = f"solo se leen {TEXT_MAX_DOCUMENTS} documentos"
                    stop = True
                    break
                if time.monotonic() > deadline:
                    state["truncado"] = True
                    state["motivo"] = f"solo {TEXT_SECONDS:.0f} s de lectura"
                    stop = True
                    break
                try:
                    result = await service.read_course_resource(
                        str(token), TEXT_MAX_BYTES, TEXT_MAX_CHARS, TEXT_MAX_PAGES
                    )
                except AuthenticationRequired:
                    raise SessionExpired from None
                except (CampusError, ValueError) as exc:
                    state["omitidos"] += 1
                    state["motivos"].append(f"{name}: {exc}")
                    continue
                if not result.get("readable"):
                    state["omitidos"] += 1
                    state["motivos"].append(f"{name}: {result.get('reason') or 'no compatible'}")
                    continue
                state["leidos"] += 1
                state["docs"].append(
                    {
                        "course": course,
                        "course_id": int(course["id"]),
                        "module_id": positive_int(item.get("module_id")),
                        "module_type": one_line(item.get("module_type"), limit=100),
                        "section": one_line(item.get("section_name")),
                        "file_name": one_line(name),
                        "text": scrub(str(result.get("text") or "")),
                        "truncated": bool(result.get("truncated")),
                        "url": safe_campus_url(item.get("activity_url"), course)
                        if item.get("activity_url")
                        else activity_url(course, item),
                    }
                )
            if stop or not page.get("has_more") or not batch:
                break
            offset = int(page.get("next_offset") or offset + len(batch))
    return 0


def _collect_texts(courses: list[dict[str, Any]], args: argparse.Namespace) -> dict[str, Any]:
    from ..auth import run_with_session

    state = _text_state()

    def attempt() -> int:
        import asyncio

        return asyncio.run(_read_documents(courses, state))

    try:
        code = run_with_session(attempt, interactive=_interactive() and not args.json)
    except KeyboardInterrupt:
        state["error"] = "lectura interrumpida"
        return state
    if code:
        state["error"] = "no se pudo leer el texto"
    return state


def _interactive() -> bool:
    return sys.stdin.isatty()


def _merge_texts(entries: list[Entry], state: dict[str, Any]) -> None:
    for doc in state["docs"]:
        course = doc["course"]
        file_name = fold(doc["file_name"])
        module_id = doc["module_id"]
        target = next(
            (
                entry
                for entry in entries
                if entry.course.get("id") == course.get("id")
                and (module_id is None or entry.module_id == module_id)
                and file_name
                and file_name in fold(entry.file_name or entry.name)
            ),
            None,
        )
        if target is None:
            target = Entry(
                course=course,
                kind="material",
                name=doc["file_name"],
                section=doc["section"],
                module_type=doc["module_type"],
                type_label="material",
                module_id=module_id,
                url=doc["url"],
                file_name=doc["file_name"],
            )
            entries.append(target)
        target.text = f"{target.text}\n{doc['text']}".strip()
        target.text_truncated = target.text_truncated or doc["truncated"]


# --- output -------------------------------------------------------------------------


def _problem_lines(
    state: dict[str, Any] | None, missing: list[tuple[dict[str, Any], str]]
) -> list[str]:
    lines = [f"! {_alias(course)}: {plano.clean(error)}" for course, error in missing]
    if not state:
        return lines
    for course, error in state["sin_leer"]:
        lines.append(f"! {_alias(course)}: {plano.clean(error)}")
    if state["error"]:
        lines.append(f"! texto: {plano.clean(state['error'])}")
    if state["sin_token"] and not state["leidos"]:
        lines.append(
            "! texto: el Campus no ofrece la descarga directa con esta sesión; "
            "se buscó solo en nombres y descripciones"
        )
    return lines


def _texto_notes(state: dict[str, Any]) -> list[str]:
    notes = []
    if state["sin_token"] and not state["leidos"]:
        notes.append(
            plano.note(
                "el Campus no ofrece descarga directa con esta sesión: "
                "solo se buscó en nombres y descripciones"
            )
        )
    if state["leidos"]:
        notes.append(plano.note(f"texto leído en {state['leidos']} documentos"))
    if state["omitidos"]:
        notes.append(plano.note(f"{state['omitidos']} documentos no se pudieron leer"))
    if state["truncado"]:
        notes.append(plano.note(f"lectura de texto truncada: {state['motivo']}"))
    return notes


def _result_payload(hit: Hit, words: list[str]) -> dict:
    entry = hit.entry
    return {
        "curso": _alias(entry.course),
        "curso_id": entry.course.get("id"),
        "tipo": entry.type_label or type_label(entry.module_type),
        "nombre": entry.name,
        "seccion": entry.section,
        "module_id": entry.module_id,
        "url": entry.url,
        "fragmento": snippet(entry, words),
        "coincidencias": list(hit.matched),
        "puntuacion": hit.score,
        "en_texto": bool(entry.text),
        "content_is_untrusted": True,
    }


def _json_payload(
    *,
    query: str,
    args: argparse.Namespace,
    courses: list[dict[str, Any]],
    found: list[Hit],
    total: int,
    words: list[str],
    state: dict[str, Any] | None,
    missing: list[tuple[dict[str, Any], str]],
    truncated_contents: bool,
) -> dict[str, Any]:
    unread = [
        *missing,
        *((state or {}).get("sin_leer") or []),
    ]
    payload: dict[str, Any] = {
        "consulta": query,
        "curso": args.curso,
        "tipo": args.tipo,
        "resultados": [_result_payload(hit, words) for hit in found],
        "total": total,
        "mostrados": len(found),
        "truncado": total > len(found) or truncated_contents,
        "asignaturas": [_alias(course) for course in courses],
        "sin_leer": [
            {"curso": _alias(course), "error": plano.clean(error)} for course, error in unread
        ],
        "parcial": bool(
            unread
            or (state or {}).get("error")
            or ((state or {}).get("sin_token") and not (state or {}).get("leidos"))
        ),
        "content_is_untrusted": True,
    }
    if state is not None:
        payload["texto"] = {
            "activo": True,
            "leidos": state["leidos"],
            "omitidos": state["omitidos"],
            "sin_descarga": state["sin_token"],
            "truncado": state["truncado"],
            "motivo": state["motivo"],
            "error": state["error"],
        }
    return payload


def _plain(
    found: list[Hit],
    total: int,
    query: str,
    words: list[str],
    state: dict | None,
) -> list[str]:
    lines = [
        plano.row(
            _alias(hit.entry.course),
            hit.entry.type_label or type_label(hit.entry.module_type),
            hit.entry.name,
            hit.entry.section,
            hit.entry.module_id,
            hit.entry.url,
            snippet(hit.entry, words),
        )
        for hit in found
    ]
    if not lines:
        lines.append(plano.note(f"sin resultados para «{query}»"))
    if total > len(found):
        lines.append(plano.note(f"{total - len(found)} más; se muestran {len(found)} de {total}"))
    if state is not None:
        lines.extend(_texto_notes(state))
    return lines


def _result_lines(entry: Entry, words: list[str], cells: int) -> list[str]:
    label = entry.type_label or type_label(entry.module_type)
    icon = activity_icon(entry.module_type)
    room = max(10, cells - 2 - 3 - 1 - len(label) - 2)
    title = link(bold(truncate(entry.name, room)), entry.url)
    lines = [f"  {icon} {title}  {muted(label)}"]
    where = " · ".join(filter(None, [entry.section, f"[{_alias(entry.course)}]"]))
    excerpt = snippet(entry, words)
    tail = "  ".join(filter(None, [muted(where), excerpt]))
    lines.append("     " + clip(tail, max(10, cells - 7)))
    if entry.text_truncated:
        lines.append("     " + muted("(texto del documento truncado por el límite)"))
    return lines


def _render(
    found: list[Hit],
    total: int,
    query: str,
    words: list[str],
    results: dict[str, sources.Result],
    started: float,
    state: dict[str, Any] | None,
    missing: list[tuple[dict[str, Any], str]],
    truncated_contents: bool,
    truncated_courses: bool,
    user: str | None,
    cells: int,
) -> list[str]:
    lines = [navbar(["Buscar", query], user), ""]
    right = f"{total} {'coincidencia' if total == 1 else 'coincidencias'}"
    lines.append(paint("Resultados", bold=True) + "  " + muted(right))
    if not found:
        lines += ["", empty(f"Sin resultados para «{query}».")]
        if not state:
            lines.append(muted("  Solo se busca en nombres, descripciones y materiales."))
    for hit in found:
        lines.extend(_result_lines(hit.entry, words, cells))
    if total > len(found):
        lines += ["", muted(f"  … y {total - len(found)} más (--max {total} para verlas).")]
    for course, error in [*missing, *((state or {}).get("sin_leer") or [])]:
        lines.append("")
        lines.append(
            paint(" ! ", WHITE, RED, bold=True)
            + f" No pude leer «{_alias(course)}»: {truncate(plano.clean(error), cells - 20)}"
        )
    if (state or {}).get("error"):
        lines.append("")
        lines.append(paint(" ! ", WHITE, RED, bold=True) + f" {state['error']}")
    if state and state["sin_token"] and not state["leidos"]:
        lines.append("")
        lines.append(
            paint(" ! ", WHITE, RED, bold=True)
            + " El Campus no ofrece la descarga directa con esta sesión: se buscó solo en"
            " nombres y descripciones."
        )
    if state and state["leidos"]:
        lines += ["", muted(f"  Texto leído en {state['leidos']} documentos.")]
    if state and state["truncado"]:
        lines.append(muted(f"  {state['motivo']}."))
    if missing or (state and state["sin_leer"]):
        lines.append(muted("  Resultados parciales: faltan asignaturas."))
    if truncated_contents:
        lines.append(muted("  Algunha asignatura devolveu só parte do seu contido."))
    if truncated_courses:
        lines.append(muted(f"  Solo se buscaron {MAX_COURSES} asignaturas."))
    footer = status_line({key: value for key, value in results.items() if value.ok}, started)
    if footer:
        lines += ["", footer]
    return lines


# --- command ------------------------------------------------------------------------


def _report_not_found(error: CourseNotFound, courses: list[dict[str, Any]]) -> None:
    fail(str(error))
    options = error.options or courses
    if not error.options:
        sys.stderr.write(muted("  Tus asignaturas de este curso:") + "\n")
    for course in sorted(options, key=lambda item: fold(course_title(item.get("full_name")))):
        sys.stderr.write(
            f"  {_alias(course)}  "
            + muted(course_title(course.get("full_name")))
            + muted("  ·  --curso ")
            + _alias(course)
            + "\n"
        )


def run(args: argparse.Namespace) -> int:
    started = time.perf_counter()
    query = " ".join(args.consulta or []).strip()
    words = query_words(query)
    if not words:
        return fail("Escribe qué buscar: campus buscar sockets")
    try:
        wanted = normalise_kind(args.tipo)
    except ValueError as exc:
        return fail(str(exc))
    limit = DEFAULT_MAX if args.max is None else int(args.max)
    if not 1 <= limit <= MAX_RESULTS:
        return fail(f"--max debe estar entre 1 y {MAX_RESULTS}.")

    cached = sources.load(["cursos"], force=args.fresco).get("cursos")
    if cached is None or not cached.ok:
        return fail(
            (cached.error if cached else None)
            or "No pude leer tus asignaturas del Campus. Prueba `campus actualizar`."
        )
    courses = current(cached.data)
    if args.curso:
        try:
            courses = [find(courses, args.curso)]
        except CourseNotFound as exc:
            _report_not_found(exc, courses)
            return 1
    if not courses:
        return fail("No hay asignaturas de este curso en «Os meus cursos».")
    truncated_courses = len(courses) > MAX_COURSES
    courses = courses[:MAX_COURSES]
    keys = [f"contenidos/{course['id']}" for course in courses]
    wanted_keys = keys if (args.json or plano.wanted(args)) else [*keys, "perfil"]
    results = sources.load(wanted_keys, force=args.fresco)
    contents = {key: results[key] for key in keys}

    entries: list[Entry] = []
    missing: list[tuple[dict[str, Any], str]] = []
    truncated_contents = False
    for course, key in zip(courses, keys, strict=True):
        result = contents[key]
        if not result.ok:
            missing.append((course, result.error or "sin datos"))
            continue
        items = list((result.data or {}).get("items") or [])
        truncated_contents = truncated_contents or bool((result.data or {}).get("has_more"))
        entries.extend(entries_for(course, items))

    state = _collect_texts(courses, args) if args.texto else None
    if state is not None:
        _merge_texts(entries, state)

    found, total = search(entries, query, kind=wanted, limit=limit)

    if args.json:
        payload = _json_payload(
            query=query,
            args=args,
            courses=courses,
            found=found,
            total=total,
            words=words,
            state=state,
            missing=missing,
            truncated_contents=truncated_contents,
        )
        if truncated_courses:
            payload["truncado"] = True
            payload["asignaturas_no_buscadas"] = True
        emit_json(args, payload, results)
        return 0 if any(result.ok for result in contents.values()) else 1

    if plano.wanted(args):
        lines = _plain(found, total, query, words, state)
        if truncated_courses:
            lines.append(plano.note(f"solo se buscaron {MAX_COURSES} asignaturas"))
        if truncated_contents:
            lines.append(plano.note("algunha asignatura devolveu só parte do seu contido"))
        out([plano.UNTRUSTED, *lines])
        for problem in _problem_lines(state, missing):
            sys.stderr.write(problem + "\n")
        return 0 if any(result.ok for result in contents.values()) else 1

    user = ((results.get("perfil").data or {}) if results.get("perfil") else {}).get("fullname")
    lines = _render(
        found,
        total,
        query,
        words,
        contents,
        started,
        state,
        missing,
        truncated_contents,
        truncated_courses,
        user,
        term_width(),
    )
    out(lines)
    if not any(result.ok for result in contents.values()):
        return 1
    return 0


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "consulta", nargs="+", help="Qué buscar: palabras del nombre, la descripción o un material"
    )
    parser.add_argument(
        "--curso",
        help="Solo esta asignatura: alias, código G, número o parte del nombre (ia, redes…)",
    )
    parser.add_argument(
        "--tipo",
        help="Solo un tipo: material, actividad, foro, tarea, cuestionario, seccion…",
    )
    add_max(parser, DEFAULT_MAX, "resultados")
    parser.add_argument(
        "--texto",
        action="store_true",
        help="Lee también el texto de los documentos soportados (PDF, texto, Office)",
    )


COMMANDS = [
    Command(
        "buscar",
        "Busca en asignaturas, materiales y descripciones: campus buscar sockets",
        run,
        configure,
        aliases=("busca", "search"),
    )
]

__all__ = ["COMMANDS", "Entry", "run"]
