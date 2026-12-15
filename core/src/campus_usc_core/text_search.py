"""Buscar por texto dentro de lo que el Campus ya dijo de cada asignatura.

El corpus no se descarga ni se indexa: se construye en memoria con lo que
``core_course_get_contents`` devuelve para cada curso —los nombres de las secciones, los de las
actividades, las descripciones que llevan algunas (las etiquetas las escribe el profesorado) y
el nombre de cada archivo de cada material—. Leer el contenido no registra ninguna visita ni
marca nada como leído.

Las tildes y las mayúsculas no importan (``practica`` encuentra «Práctica»), todas las palabras
de la consulta tienen que aparecer en el mismo elemento y los resultados se ordenan por lo bien
que encajan.

Este módulo es el que comparten ``campus buscar`` y la herramienta ``search_campus_content``
del servidor MCP: sin él habría dos búsquedas que responderían distinto. No sabe nada de
pantallas, ni de colores, ni de JSON: devuelve :class:`Hit` y :class:`Entry`, y cada superficie
los presenta a su manera.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from pathlib import PurePosixPath
from typing import Any

from .campus_text import CAMPUS_URL, course_title, fold, one_line

DEFAULT_MAX = 20
MAX_RESULTS = 200
MAX_COURSES = 40
SNIPPET_CELLS = 160

# Un enlace que venga de la caché solo se acepta si es del Campus: nunca otro esquema.
_OTHER_CAMPUS = "http://cv.usc.es/"

MATERIAL_MODULES = frozenset(
    {"book", "folder", "h5pactivity", "lti", "page", "resource", "scorm", "url"}
)
MODULE_TYPES = frozenset(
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

# Palabras llanas para el tipo: castellano y gallego, además del nombre de Moodle.
TYPE_WORDS: dict[str, str] = {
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

MODULE_LABELS = {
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

_WORDS = re.compile(r"[^0-9a-z]+")


# --- enlaces ------------------------------------------------------------------------------


def positive_int(value: Any) -> int | None:
    """Un id de Moodle como número positivo, o ``None`` si no lo es."""

    try:
        number = int(value or 0)
    except (TypeError, ValueError):
        return None
    return number if number > 0 else None


_int = positive_int


def is_campus_url(value: str) -> bool:
    """Solo se aceptan enlaces del propio Campus Virtual."""

    return value.startswith((CAMPUS_URL + "/", _OTHER_CAMPUS))


def course_url(course: dict[str, Any]) -> str:
    """La página del curso, o el Campus a secas cuando no hay identificador."""

    course_id = _int(course.get("id"))
    fallback = f"{CAMPUS_URL}/course/view.php?id={course_id}" if course_id else CAMPUS_URL
    url = one_line(course.get("url"), limit=2_048)
    return url if is_campus_url(url) else fallback


def safe_campus_url(value: Any, course: dict[str, Any]) -> str:
    """El enlace dado si es del Campus; si no, el del curso (un enlace raro no se propaga)."""

    url = one_line(value, limit=2_048)
    return url if is_campus_url(url) else course_url(course)


def activity_url(course: dict[str, Any], item: dict[str, Any]) -> str:
    """El enlace de la actividad, construido con su id y su tipo de Moodle."""

    module_type = one_line(item.get("module_type"), limit=100)
    module_id = _int(item.get("module_id") or item.get("id"))
    if module_id and re.fullmatch(r"[a-z0-9_]+", module_type):
        return f"{CAMPUS_URL}/mod/{module_type}/view.php?id={module_id}"
    return course_url(course)


def type_label(module_type: str, given: Any = None) -> str:
    """Cómo se llama ese tipo de actividad para una persona (sus palabras, si las trae)."""

    text = one_line(given)
    if text:
        return text
    return MODULE_LABELS.get(module_type, module_type or "elemento")


def normalise_kind(value: str | None) -> str | None:
    """El tipo pedido como una de las palabras de :data:`TYPE_WORDS` o el de Moodle.

    ``None`` significa «de todo»; un tipo desconocido es un error que se le enseña a la persona.
    """

    folded = fold(value).strip()
    if not folded:
        return None
    if folded in TYPE_WORDS:
        return TYPE_WORDS[folded]
    if folded in MODULE_TYPES:
        return folded
    raise ValueError(
        f"No conozco el tipo «{value}». Prueba material, actividad, foro, tarea, "
        "cuestionario, seccion o el nombre de una actividad de Moodle (resource, folder…)."
    )


# --- el corpus ----------------------------------------------------------------------------


@dataclass(slots=True)
class Entry:
    """Una cosa que se puede encontrar: una sección, una actividad o un archivo."""

    course: dict[str, Any]
    kind: str  # seccion | actividad | material
    name: str
    section: str = ""
    module_type: str = ""
    type_label: str = ""
    module_id: int | None = None
    url: str = ""
    description: str = ""
    context: str = ""  # la actividad a la que pertenece un archivo
    file_name: str = ""
    text: str = ""  # solo cuando la superficie leyó el documento
    text_truncated: bool = False  # el documento era más largo que el límite de lectura


@dataclass(slots=True)
class Hit:
    """Un resultado: lo que se encontró, cuánto encaja y por qué campos."""

    entry: Entry
    score: int = 1
    matched: tuple[str, ...] = field(default_factory=tuple)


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


def entries_for(course: dict[str, Any], items: list[dict[str, Any]]) -> list[Entry]:
    """Las entradas buscables de un curso, a partir de ``core_course_get_contents``."""

    entries: list[Entry] = []
    sections: set[str] = set()
    for item in items:
        if not isinstance(item, dict):
            continue
        name = one_line(item.get("name")) or "(sen nome)"
        section = one_line(item.get("section_name"))
        module_type = one_line(item.get("module_type") or item.get("type"), limit=100)
        module_id = _int(item.get("module_id") or item.get("id"))
        raw_url = item.get("activity_url") or item.get("url")
        url = safe_campus_url(raw_url, course) if raw_url else activity_url(course, item)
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
                    url=course_url(course),
                )
            )
        kind = "material" if module_type in MATERIAL_MODULES else "actividad"
        entries.append(
            Entry(
                course=course,
                kind=kind,
                name=name,
                section=section,
                module_type=module_type,
                type_label=type_label(module_type, item.get("module_type_label")),
                module_id=module_id,
                url=url,
                description=one_line(item.get("description")),
            )
        )
        for file in item.get("files") or []:
            if not isinstance(file, dict):
                continue
            file_name = one_line(file.get("file_name") or file.get("name"))
            if not file_name or fold(file_name) in fold(name):
                continue  # la actividad de arriba ya lleva ese nombre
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


# --- comparar -----------------------------------------------------------------------------


def query_words(query: str) -> list[str]:
    """Las palabras de la consulta, ya plegadas: lo que se busca de verdad."""

    return [word for word in _WORDS.split(fold(query)) if word]


def matches_kind(entry: Entry, wanted: str | None) -> bool:
    """Si una entrada es del tipo pedido (``None``: de todos)."""

    if wanted is None:
        return True
    if wanted == "material":
        return entry.kind == "material" or entry.module_type in MATERIAL_MODULES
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
    """Un trozo de ``text`` alrededor de la primera palabra de la consulta."""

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
    return piece if len(piece) <= cells else piece[: max(1, cells - 1)].rstrip() + "…"


def snippet(entry: Entry, words: list[str]) -> str:
    """El fragmento que se enseña de una entrada: donde coincidió, o su descripción."""

    for text in (entry.text, entry.description, entry.file_name, entry.name):
        if text and any(word in fold(text) for word in words):
            return _window(text, words)
    return one_line(entry.description or entry.name, limit=SNIPPET_CELLS)


def search(
    entries: list[Entry],
    query: str,
    *,
    kind: str | None = None,
    limit: int = DEFAULT_MAX,
    offset: int = 0,
) -> tuple[list[Hit], int]:
    """Los resultados de ``query``, ordenados, y cuántos hay en total.

    ``offset`` pagina sin volver a puntuar desde cero: el orden es estable porque depende solo
    de la puntuación, del nombre del curso y del id de la actividad.
    """

    words = query_words(query)
    if not words:
        return [], 0
    phrase = " ".join(words)
    found: list[Hit] = []
    for entry in entries:
        if not matches_kind(entry, kind):
            continue
        fields = _folded(entry)
        if not all(word in fields.haystack for word in words):
            continue
        score, matched = _score(fields, words, phrase)
        found.append(Hit(entry=entry, score=score, matched=tuple(matched)))
    found.sort(
        key=lambda hit: (
            -hit.score,
            fold(course_title(hit.entry.course.get("full_name"))),
            fold(hit.entry.name),
            hit.entry.module_id or 0,
        )
    )
    start = max(0, offset)
    return found[start : start + max(0, limit)], len(found)


def readable_document(name: str, media_type: str) -> bool:
    """Si el documento es de un tipo que se puede leer como texto (PDF, texto, Office)."""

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


__all__ = [
    "DEFAULT_MAX",
    "MAX_COURSES",
    "MAX_RESULTS",
    "MATERIAL_MODULES",
    "MODULE_LABELS",
    "MODULE_TYPES",
    "SNIPPET_CELLS",
    "TYPE_WORDS",
    "Entry",
    "Hit",
    "activity_url",
    "course_url",
    "entries_for",
    "is_campus_url",
    "matches_kind",
    "normalise_kind",
    "positive_int",
    "query_words",
    "readable_document",
    "safe_campus_url",
    "search",
    "snippet",
    "type_label",
]
