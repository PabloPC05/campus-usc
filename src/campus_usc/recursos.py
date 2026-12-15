"""Which activity of a course `campus abrir <curso> <recurso>` means, and its one safe URL.

`campus abrir` only ever opens one shape of address: Moodle's own page for an activity,
``https://cv.usc.es/mod/<type>/view.php?id=<course module id>``. That page is what a click
on the course page opens, so anything Moodle shows there (a quiz, a forum, a task, a
folder, an external link) is reachable without new scraping: no page is fetched here.

What this module refuses, and why:

* **download URLs.** ``pluginfile.php`` links carry a per-session token in the query and
  expire; opening one is not "opening the material", it is a temporary address. The
  canonical activity page is the honest one, so ``item["files"]`` is never read;
* **anything that is not that page.** The URL is built here from two validated fields — a
  module type that is a plain Moodle module name and a positive integer id — and then
  checked again with the engine's ``validate_usc_url`` (https, ``cv.usc.es``, no user or
  password, no port, no ``sesskey``/``token``/``wstoken`` in the query). A cached
  ``activity_url`` is used only when it is exactly that page: another host, another path
  or a token in the query is ignored, never followed, never opened;
* **external sites.** A ``url`` module (an "enlace" the teacher added) opens Moodle's page
  for it, not the site it points to: jumping to a third-party host from a command line is
  not something this does without a person clicking it;
* **hidden activities**, and ``label`` modules, which have no page of their own.

Resolution is by stable id (``module_id``, Moodle's ``cmid``) or by exact name; several
matches are reported with their ids instead of anyone picking the first one.
"""

from __future__ import annotations

import re
from typing import Any
from urllib.parse import parse_qs, urlparse

from .ui import fold

CAMPUS = "https://cv.usc.es"

_MODULE_TYPE = re.compile(r"[a-z][a-z0-9_]{0,49}")
_NO_PAGE = frozenset({"label"})  # text inside the course: it has no page to open
_SPLIT = re.compile(r"[^0-9a-z]+")


class RecursoNotFound(LookupError):
    """Nothing in the course matches: the caller shows the message."""

    def __init__(self, message: str) -> None:
        super().__init__(message)


class RecursoAmbiguo(LookupError):
    """Several activities match: the caller lists them with their ids, never picks one."""

    def __init__(self, message: str, options: list[dict[str, Any]]) -> None:
        super().__init__(message)
        self.options = options


def module_id(item: dict[str, Any]) -> int | None:
    """Moodle's course module id (the stable id a link repeats), or None if unusable."""

    value = item.get("module_id")
    if isinstance(value, bool):
        return None
    try:
        identifier = int(str(value).strip())
    except (TypeError, ValueError):
        return None
    return identifier if identifier > 0 else None


def name_of(item: dict[str, Any]) -> str:
    """The activity's name as one line: no tabs, no runs of spaces, no markup."""

    return " ".join(str(item.get("name") or "").split())


def type_of(item: dict[str, Any]) -> str:
    return str(item.get("module_type") or "").strip().casefold()


def type_label(item: dict[str, Any]) -> str:
    return " ".join(str(item.get("module_type_label") or type_of(item) or "").split())


def _is_activity_page(url: str, module_type: str, cmid: int) -> bool:
    """Whether ``url`` is exactly Moodle's page for that activity, and a safe destination."""

    from campus_usc_core.security import UnsafeUrlError, validate_usc_url

    try:
        candidate = validate_usc_url(url, campus=True)
    except UnsafeUrlError:
        return False
    parsed = urlparse(candidate)
    query = parse_qs(parsed.query, keep_blank_values=True)
    return (
        parsed.path == f"/mod/{module_type}/view.php"
        and set(query) == {"id"}
        and len(query["id"]) == 1
        and query["id"][0] == str(cmid)
        and not parsed.fragment
    )


def activity_url(item: dict[str, Any]) -> str | None:
    """The canonical page of one course activity, or None when it must not be opened."""

    if item.get("visible") is False:
        return None
    module_type = type_of(item)
    if not _MODULE_TYPE.fullmatch(module_type) or module_type in _NO_PAGE:
        return None
    cmid = module_id(item)
    if cmid is None:
        return None
    cached = str(item.get("activity_url") or "").strip()
    if cached:
        # A listing's value is trusted only when it is the canonical page itself.
        if _is_activity_page(cached, module_type, cmid):
            return cached
        return None
    expected = f"{CAMPUS}/mod/{module_type}/view.php?id={cmid}"
    return expected if _is_activity_page(expected, module_type, cmid) else None


def openable(items: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """The activities of a course that `campus abrir` can take you to, in listing order."""

    return [item for item in items if activity_url(item) is not None]


def _words(value: Any) -> list[str]:
    return [word for word in _SPLIT.split(fold(str(value or ""))) if word]


def resolve(items: list[dict[str, Any]], query: str, *, course: str = "") -> dict[str, Any]:
    """The one activity ``query`` names, from the course's contents.

    ``query`` is the stable id (``module_id``) or the name; an exact name wins, then every
    word of the query, then its beginning, then a piece of it. Whatever is not unique is
    an :class:`RecursoAmbiguo` with the candidates, never the first of them.
    """

    text = " ".join(str(query or "").split())
    where = f" en «{course}»" if course else ""
    if not text:
        raise RecursoNotFound("Indica el recurso: su nombre o su id." + where)
    candidates = openable(items)
    if not candidates:
        raise RecursoNotFound(
            f"No hay ninguna actividad visible que se pueda abrir en «{course}»."
            if course
            else "No hay actividades que se puedan abrir."
        )
    if text.isdigit():  # the stable id, the one every link repeats
        wanted = int(text)
        found = [item for item in candidates if module_id(item) == wanted]
        if len(found) == 1:
            return found[0]
        if not found:
            raise RecursoNotFound(
                f"No hay ninguna actividad con id {wanted}{where}. "
                "Los ids de la asignatura, con `campus abrir <asignatura> --lista`."
            )
        raise RecursoAmbiguo(f"El id {wanted} aparece más de una vez{where}:", found)
    folded = fold(text)
    words = _words(text)
    rules = (
        lambda item: fold(name_of(item)) == folded,
        lambda item: all(word in _words(name_of(item)) for word in words),
        lambda item: all(any(t.startswith(word) for t in _words(name_of(item))) for word in words),
        lambda item: folded in fold(name_of(item)),
    )
    found: list[dict[str, Any]] = []
    for rule in rules:
        found = [item for item in candidates if rule(item)]
        if found:
            break
    if len(found) == 1:
        return found[0]
    if not found:
        raise RecursoNotFound(
            f"No encontré ningún recurso que coincida con «{text}»{where}. "
            "Los nombres y los ids, con `campus abrir <asignatura> --lista`."
        )
    raise RecursoAmbiguo(f"«{text}» coincide con varios recursos{where}:", found)


__all__ = [
    "CAMPUS",
    "RecursoAmbiguo",
    "RecursoNotFound",
    "activity_url",
    "module_id",
    "name_of",
    "openable",
    "resolve",
    "type_label",
    "type_of",
]
