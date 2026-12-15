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
import re
import sys
import time
from dataclasses import dataclass
from pathlib import PurePosixPath
from typing import Any

from .. import plano, sources
from ..courses import CourseNotFound, current, find
from ..style import RED, WHITE, bold, clip, link, muted, paint, term_width, truncate
from ..ui import (
    CAMPUS_URL,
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

DEFAULT_MAX = 20
MAX_RESULTS = 200
MAX_COURSES = 40
SNIPPET_CELLS = 160

# ``--texto`` limits: one PDF cannot cost more than this, and the whole search stops.
TEXT_MAX_BYTES = 5 * 1024 * 1024
TEXT_MAX_CHARS = 200_000
TEXT_MAX_PAGES = 20
TEXT_MAX_DOCUMENTS = 40
TEXT_SECONDS = 20.0

TEXT_SUFFIXES = frozenset(
    {
        ".csv",
        ".docx",
        ".htm",
        ".html",
        ".json",
        ".md",
        ".pdf",
        ".pptx",
        ".py",
        ".r",
        ".rst",
        ".tex",
        ".txt",
        ".xlsx",
        ".xml",
        ".yaml",
        ".yml",
    }
)

_MATERIAL_MODULES = frozenset(
    {"book", "folder", "h5pactivity", "lti", "page", "resource", "scorm", "url"}
)
_MODULE_TYPES = frozenset(
    {
        "assign",
        "book",
        "chat",
        "choice",
        "data",
        "feedback",
        "folder",
        "forum",
        "glossary",
        "h5pactivity",
        "label",
        "lesson",
        "lti",
        "page",
        "quiz",
        "resource",
        "scorm",
        "survey",
        "url",
        "wiki",
        "workshop",
    }
)

# Plain words for ``--tipo``: Spanish and Galician, plus the Moodle name itself.
_TYPE_WORDS = {
    **{
        word: "material"
        for word in (
            "archivo",
            "archivos",
            "documento",
            "documentos",
            "ficheiro",
            "ficheiros",
            "file",
            "files",
            "material",
            "materiales",
        )
    },
    **{word: "actividad" for word in ("actividad", "actividades", "activity", "activities")},
    **{
        word: "seccion"
        for word in ("seccion", "seccions", "secciones", "section", "sections", "tema", "temas")
    },
    **{word: "foro" for word in ("foro", "foros", "forum", "forums")},
    **{word: "cuestionario" for word in ("cuestionario", "cuestionarios", "quiz", "quizzes")},
    **{word: "tarea" for word in ("assign", "entrega", "entregas", "tarea", "tareas")},
}

_MODULE_LABELS = {
    "assign": "tarea",
    "book": "libro",
    "chat": "chat",
    "choice": "consulta",
    "data": "base de datos",
    "feedback": "encuesta",
    "folder": "cartafol",
    "forum": "foro",
    "glossary": "glosario",
    "h5pactivity": "h5p",
    "label": "etiqueta",
    "lesson": "lección",
    "lti": "ferramenta",
    "page": "página",
    "quiz": "cuestionario",
    "resource": "ficheiro",
    "scorm": "scorm",
    "survey": "encuesta",
    "url": "enlace",
    "wiki": "wiki",
    "workshop": "taller",
}

_TAGS = re.compile(r"<[^>]+>")
_SPACES = re.compile(r"\s+")
_WORDS = re.compile(r"[^0-9a-z]+")


# --- text helpers -------------------------------------------------------------------


def _clean(value: Any) -> str:
    """A name or description fit for one line: no HTML, no control characters."""

    from ..text import scrub

    text = scrub(str(value if value is not None else ""))
    return _SPACES.sub(" ", _TAGS.sub(" ", text)).strip()


def _int(value: Any) -> int | None:
    try:
        number = int(value or 0)
    except (TypeError, ValueError):
        return None
    return number if number > 0 else None


def _is_campus_url(value: str) -> bool:
    return value.startswith((CAMPUS_URL + "/", "http://cv.usc.es/"))


def _safe_url(value: Any, course: dict[str, Any]) -> str:
    """Only Campus links are printed: a cached URL can never smuggle another scheme."""

    url = _clean(value)
    return url if _is_campus_url(url) else _course_url(course)


def _course_url(course: dict[str, Any]) -> str:
    course_id = _int(course.get("id"))
    fallback = f"{CAMPUS_URL}/course/view.php?id={course_id}" if course_id else CAMPUS_URL
    url = _clean(course.get("url"))
    return url if _is_campus_url(url) else fallback


def _alias(course: dict[str, Any]) -> str:
    return course_alias(course.get("full_name")) or str(course.get("id"))


def _activity_url(course: dict[str, Any], item: dict[str, Any]) -> str:
    module_type = _clean(item.get("module_type"))
    module_id = _int(item.get("module_id") or item.get("id"))
    if module_id and re.fullmatch(r"[a-z0-9_]+", module_type):
        return f"{CAMPUS_URL}/mod/{module_type}/view.php?id={module_id}"
    return _course_url(course)


def _type_label(module_type: str, given: Any = None) -> str:
    text = _clean(given)
    if text:
        return text
    return _MODULE_LABELS.get(module_type, module_type or "elemento")


def _matches_type(entry: Entry, wanted: str | None) -> bool:
    if wanted is None:
        return True
    if wanted == "material":
        return entry.kind == "material" or entry.module_type in _MATERIAL_MODULES
    if wanted == "actividad":
        return entry.kind == "actividad"
    if wanted == "seccion":
        return entry.kind == "seccion"
    if wanted == "foro":
        return entry.module_type == "forum"
    if wanted == "cuestionario":
        return entry.module_type == "quiz"
    if wanted == "tarea":
        return entry.module_type == "assign"
    return entry.module_type == wanted or entry.kind == wanted


def _normalise_type(value: str | None) -> str | None:
    """``--tipo`` as one of the words above, or the Moodle module name; None if unknown."""

    folded = fold(value or "").strip()
    if not folded:
        return None
    if folded in _TYPE_WORDS:
        return _TYPE_WORDS[folded]
    if folded in _MODULE_TYPES:
        return folded
    raise ValueError(
        f"No conozco el tipo «{value}». Prueba material, actividad, foro, tarea, "
        "cuestionario, seccion o el nombre de una actividad de Moodle (resource, folder…)."
    )


# --- corpus -------------------------------------------------------------------------


@dataclass(slots=True)
class Entry:
    """One searchable thing: a section, an activity or a material's file."""

    course: dict[str, Any]
    kind: str  # seccion | actividad | material
    name: str
    section: str = ""
    module_type: str = ""
    type_label: str = ""
    module_id: int | None = None
    url: str = ""
    description: str = ""
    context: str = ""  # the activity a file belongs to
    file_name: str = ""
    text: str = ""  # only with --texto
    text_truncated: bool = False


@dataclass(slots=True)
class _Folded:
    name: str
    description: str
    section: str
    file_name: str
    context: str
    text: str
    haystack: str


def _folded(entry: Entry) -> _Folded:
    fields = _Folded(
        name=fold(entry.name),
        description=fold(entry.description),
        section=fold(entry.section),
        file_name=fold(entry.file_name),
        context=fold(entry.context),
        text=fold(entry.text),
        haystack="",
    )
    fields.haystack = " ".join(
        part
        for part in (
            fields.name,
            fields.description,
            fields.section,
            fields.file_name,
            fields.context,
            fields.text,
        )
        if part
    )
    return fields


def _entries(course: dict[str, Any], items: list[dict[str, Any]]) -> list[Entry]:
    entries: list[Entry] = []
    sections: set[str] = set()
    for item in items:
        if not isinstance(item, dict):
            continue
        name = _clean(item.get("name")) or "(sen nome)"
        section = _clean(item.get("section_name"))
        module_type = _clean(item.get("module_type") or item.get("type"))
        module_id = _int(item.get("module_id") or item.get("id"))
        raw_url = item.get("activity_url") or item.get("url")
        url = _safe_url(raw_url, course) if raw_url else _activity_url(course, item)
        if section and fold(section) not in sections:
            sections.add(fold(section))
            entries.append(
                Entry(
                    course=course,
                    kind="seccion",
                    name=section,
                    section=section,
                    module_type="seccion",
                    type_label="sección",
                    module_id=_int(item.get("section_id")),
                    url=_course_url(course),
                )
            )
        kind = "material" if module_type in _MATERIAL_MODULES else "actividad"
        entries.append(
            Entry(
                course=course,
                kind=kind,
                name=name,
                section=section,
                module_type=module_type,
                type_label=_type_label(module_type, item.get("module_type_label")),
                module_id=module_id,
                url=url,
                description=_clean(item.get("description")),
            )
        )
        for file in item.get("files") or []:
            if not isinstance(file, dict):
                continue
            file_name = _clean(file.get("file_name") or file.get("name"))
            if not file_name or fold(file_name) in fold(name):
                continue  # the activity above already carries this name
            entries.append(
                Entry(
                    course=course,
                    kind="material",
                    name=file_name,
                    section=section,
                    module_type=module_type,
                    type_label="material",
                    module_id=module_id,
                    url=url,
                    context=name,
                    file_name=file_name,
                )
            )
    return entries


# --- matching -----------------------------------------------------------------------


def _score(fields: _Folded, words: list[str], phrase: str) -> tuple[int, list[str]]:
    score = 0
    found: list[str] = []
    name_hits = sum(1 for word in words if word in fields.name)
    if phrase and fields.name == phrase:
        score += 120
        found.append("nombre")
    elif phrase and fields.name.startswith(phrase):
        score += 70
        found.append("nombre")
    elif phrase and phrase in fields.name:
        score += 50
        found.append("nombre")
    elif name_hits == len(words):
        score += 30
        found.append("nombre")
    elif name_hits:
        score += 8 * name_hits
        found.append("nombre")
    if phrase and phrase in fields.section:
        score += 18
        found.append("seccion")
    if phrase and phrase in fields.description:
        score += 12
        found.append("descripcion")
    if phrase and phrase in fields.file_name:
        score += 14
        found.append("fichero")
    if phrase and phrase in fields.context:
        score += 4
        found.append("modulo")
    if phrase and phrase in fields.text:
        score += 22
        found.append("texto")
    description_hits = sum(1 for word in words if word in fields.description)
    if description_hits and "descripcion" not in found:
        score += 2 * description_hits
        found.append("descripcion")
    return score or 1, found


def _window(text: str, words: list[str], cells: int = SNIPPET_CELLS) -> str:
    """A fragment of ``text`` around the first word of the query."""

    tokens = str(text).split()
    if not tokens:
        return ""
    folded = [fold(token) for token in tokens]
    hit = next(
        (index for index, token in enumerate(folded) if any(word in token for word in words)),
        0,
    )
    start = max(0, hit - 5)
    end = min(len(tokens), hit + 16)
    piece = " ".join(tokens[start:end])
    if start:
        piece = "…" + piece
    if end < len(tokens):
        piece += "…"
    return truncate(piece, cells)


def _snippet(entry: Entry, words: list[str]) -> str:
    for text in (entry.text, entry.description, entry.file_name, entry.name):
        if text and any(word in fold(text) for word in words):
            return _window(text, words)
    return truncate(_clean(entry.description or entry.name), SNIPPET_CELLS)


def _search(
    entries: list[Entry], words: list[str], phrase: str, wanted: str | None, limit: int
) -> tuple[list[tuple[int, list[str], Entry]], int]:
    found: list[tuple[int, list[str], Entry]] = []
    for entry in entries:
        if not _matches_type(entry, wanted):
            continue
        folded = _folded(entry)
        if not all(word in folded.haystack for word in words):
            continue
        score, fields = _score(folded, words, phrase)
        found.append((score, fields, entry))
    found.sort(
        key=lambda item: (
            -item[0],
            fold(course_title(item[2].course.get("full_name"))),
            fold(item[2].name),
            item[2].module_id or 0,
        )
    )
    return found[:limit], len(found)


# --- --texto: read the documents that the Campus lets us read -------------------------


def _new_service() -> Any:
    from campus_usc_core.service import UscService

    return UscService()


def _supported_document(name: str, media_type: str) -> bool:
    suffix = PurePosixPath(str(name or "").casefold()).suffix
    if suffix in TEXT_SUFFIXES:
        return True
    kind = str(media_type or "").casefold().split(";", 1)[0]
    return (
        kind == "application/pdf"
        or kind.startswith("text/")
        or kind
        in {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        }
    )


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
                    if str(item.get("module_type") or "") in _MATERIAL_MODULES:
                        state["sin_token"] += 1
                    continue
                if not _supported_document(name, str(item.get("mime_type") or "")):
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
                        "module_id": _int(item.get("module_id")),
                        "module_type": _clean(item.get("module_type")),
                        "section": _clean(item.get("section_name")),
                        "file_name": _clean(name),
                        "text": scrub(str(result.get("text") or "")),
                        "truncated": bool(result.get("truncated")),
                        "url": _safe_url(item.get("activity_url"), course)
                        if item.get("activity_url")
                        else _activity_url(course, item),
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


def _result_payload(score: int, fields: list[str], entry: Entry, words: list[str]) -> dict:
    return {
        "curso": _alias(entry.course),
        "curso_id": entry.course.get("id"),
        "tipo": entry.type_label or _type_label(entry.module_type),
        "nombre": entry.name,
        "seccion": entry.section,
        "module_id": entry.module_id,
        "url": entry.url,
        "fragmento": _snippet(entry, words),
        "coincidencias": fields,
        "puntuacion": score,
        "en_texto": bool(entry.text),
        "content_is_untrusted": True,
    }


def _json_payload(
    *,
    query: str,
    args: argparse.Namespace,
    courses: list[dict[str, Any]],
    found: list[tuple[int, list[str], Entry]],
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
        "resultados": [
            _result_payload(score, fields, entry, words) for score, fields, entry in found
        ],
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
    found: list[tuple[int, list[str], Entry]],
    total: int,
    query: str,
    words: list[str],
    state: dict | None,
) -> list[str]:
    lines = [
        plano.row(
            _alias(entry.course),
            entry.type_label or _type_label(entry.module_type),
            entry.name,
            entry.section,
            entry.module_id,
            entry.url,
            _snippet(entry, words),
        )
        for _, _, entry in found
    ]
    if not lines:
        lines.append(plano.note(f"sin resultados para «{query}»"))
    if total > len(found):
        lines.append(plano.note(f"{total - len(found)} más; se muestran {len(found)} de {total}"))
    if state is not None:
        lines.extend(_texto_notes(state))
    return lines


def _result_lines(entry: Entry, words: list[str], cells: int) -> list[str]:
    label = entry.type_label or _type_label(entry.module_type)
    icon = activity_icon(entry.module_type)
    room = max(10, cells - 2 - 3 - 1 - len(label) - 2)
    title = link(bold(truncate(entry.name, room)), entry.url)
    lines = [f"  {icon} {title}  {muted(label)}"]
    where = " · ".join(filter(None, [entry.section, f"[{_alias(entry.course)}]"]))
    snippet = _snippet(entry, words)
    tail = "  ".join(filter(None, [muted(where), snippet]))
    lines.append("     " + clip(tail, max(10, cells - 7)))
    if entry.text_truncated:
        lines.append("     " + muted("(texto del documento truncado por el límite)"))
    return lines


def _render(
    found: list[tuple[int, list[str], Entry]],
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
    for _, _, entry in found:
        lines.extend(_result_lines(entry, words, cells))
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


def _query_words(query: str) -> list[str]:
    return [word for word in _WORDS.split(fold(query)) if word]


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
    words = _query_words(query)
    if not words:
        return fail("Escribe qué buscar: campus buscar sockets")
    try:
        wanted = _normalise_type(args.tipo)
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
        entries.extend(_entries(course, items))

    state = _collect_texts(courses, args) if args.texto else None
    if state is not None:
        _merge_texts(entries, state)

    phrase = " ".join(words)
    found, total = _search(entries, words, phrase, wanted, limit)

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
