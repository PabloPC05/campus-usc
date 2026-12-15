"""Snapshots of what the Campus already answers, and the difference between two of them.

``campus cambios`` asks the Campus nothing new: it reuses the answers the other screens
consult — the Cronograma's assignments, each course's contents, the grade overview and
the announcements forums — and compares them with the snapshot kept from the last run.

A snapshot is deliberately small: an id, a title, a date, a grade and a short digest of a
folder's files. Never a message body, a description or a grade comment: enough to say
*what* changed, nothing more. Records are matched by Moodle's own stable id (the event,
the course module, the course, the discussion), so a list that moves around is not a list
of changes.

The file lives inside :mod:`campus_usc.store`, so ``campus salir`` and ``campus limpiar``
delete it with the rest of the cache, it is readable only by its owner, and it is kept apart
from any other account's history.

Two rules keep it honest, and both fail closed. Nothing is written before the Campus confirms
which account is in use, and only answers that can be *attributed* to that account take part:
what this very operation read from the Campus. Until the cache itself keeps each account's
answers apart — the security work of #3 — a file read from it may be another student's, so
its age is what separates the two (see :func:`attributable`).
"""

from __future__ import annotations

import hashlib
import re
import time
from datetime import datetime, timedelta
from typing import Any

from . import store

FORMAT = 1
RETENCION = 5  # snapshots kept; the oldest is dropped
KEY = "cambios/historial"
TITLE = 120  # characters of a title kept: they come from the Campus and can be huge

SECCIONES = ("entregas", "contenidos", "notas", "avisos")

# The fields of each section's record, in the order they are stored in the snapshot.
CAMPOS: dict[str, tuple[str, ...]] = {
    "entregas": ("fecha", "titulo", "curso", "abierta"),
    "contenidos": ("titulo", "ficheros", "firma", "visible"),
    "notas": ("nota", "curso"),
    "avisos": ("titulo", "curso", "ultima", "respostas"),
}

# What is compared: a record also carries its course (to show it), but renaming a subject
# is not a change of every announcement, so the course's name is never a difference.
COMPARADOS: dict[str, tuple[str, ...]] = {
    "entregas": ("fecha", "titulo", "abierta"),
    "contenidos": ("titulo", "ficheros", "firma", "visible"),
    "notas": ("nota",),
    "avisos": ("titulo", "ultima", "respostas"),
}

# The cache key of the source each section reads, and the section it feeds.
FUENTES = {"pendientes": "entregas", "contenidos": "contenidos", "notas": "notas", "foro": "avisos"}

_ORDER = {"alta": 0, "cambio": 1, "baixa": 2}
_WORDS = {"hoxe": 0, "hoy": 0, "onte": 1, "ayer": 1, "semana": 7, "mes": 30}
_SPAN = re.compile(r"(\d+)([dh])?")
_FIRST = {"todas", "todo", "principio", "inicio", "primeira"}


# --- small helpers -------------------------------------------------------------------


def section(key: str) -> str:
    """The section a cache key feeds: ``contenidos/301`` → ``contenidos``; ``""`` if none."""

    return FUENTES.get(key.split("/", 1)[0], "")


def builder(key: str) -> Any:
    """The record builder of a key's section, or None when the key is not one of ours."""

    return _BUILDERS.get(section(key))


def _text(value: Any) -> str:
    return " ".join(str(value or "").split())[:TITLE]


def _int(value: Any) -> int:
    try:
        return int(value)
    except (TypeError, ValueError):
        return 0


def _moment(value: Any) -> float:
    try:
        return float(value or 0)
    except (TypeError, ValueError):
        return 0.0


def _stamp(value: Any) -> str:
    """A date as the screens print it (``2026-12-01 01:59``), or ``""``."""

    try:
        return f"{datetime.fromisoformat(str(value)):%Y-%m-%d %H:%M}"
    except (TypeError, ValueError):
        return ""


def _fingerprint(files: list[dict[str, Any]]) -> str:
    """A short digest of a folder's files: names, sizes and when they were last changed."""

    rows = [
        f"{file.get('file_name')}|{file.get('file_size')}|{file.get('modified_at')}"
        for file in files
    ]
    return hashlib.sha1("\n".join(rows).encode("utf-8", "replace")).hexdigest()[:8]


def _ident(value: Any) -> tuple[int, int, str]:
    """Order ids as numbers when they are numbers, so 9 comes before 10."""

    text = str(value)
    return (0, int(text), "") if text.isdigit() else (1, 0, text)


# --- a snapshot ----------------------------------------------------------------------


def _entregas(data: Any, _curso: str) -> dict[str, list[Any]]:
    found: dict[str, list[Any]] = {}
    for item in data or []:
        if not isinstance(item, dict):
            continue
        number = _int(item.get("event_id"))
        if number <= 0:  # without Moodle's id there is nothing to follow: not compared
            continue
        found[str(number)] = [
            _stamp(item.get("sort_at") or item.get("starts_at")),
            _text(item.get("name")),
            _text(item.get("course_name")),
            bool(item.get("actionable")),
        ]
    return found


def _contenidos(data: Any, _curso: str) -> dict[str, list[Any]]:
    found: dict[str, list[Any]] = {}
    for item in (data or {}).get("items") or []:
        if not isinstance(item, dict):
            continue
        number = _int(item.get("module_id"))
        if number <= 0:
            continue
        files = [file for file in item.get("files") or [] if isinstance(file, dict)]
        found[str(number)] = [
            _text(item.get("name")),
            len(files),
            _fingerprint(files),
            bool(item.get("visible", True)),
        ]
    return found


def _notas(data: Any, _curso: str) -> dict[str, list[Any]]:
    found: dict[str, list[Any]] = {}
    for row in (data or {}).get("courses") or []:
        if not isinstance(row, dict):
            continue
        number = _int(row.get("course_id"))
        if number <= 0:
            continue
        found[str(number)] = [_text(row.get("grade")), _text(row.get("course_name"))]
    return found


def _avisos(data: Any, curso: str) -> dict[str, list[Any]]:
    found: dict[str, list[Any]] = {}
    for item in (data or {}).get("discussions") or []:
        if not isinstance(item, dict):
            continue
        number = _int(item.get("discussion_id"))
        if number <= 0:
            continue
        found[str(number)] = [
            _text(item.get("subject")),
            curso,
            _stamp(item.get("last_post_at") or item.get("started_at")),
            _int(item.get("replies")),
        ]
    return found


_BUILDERS = {
    "entregas": _entregas,
    "contenidos": _contenidos,
    "notas": _notas,
    "avisos": _avisos,
}


def attributable(result: Any, *, per_account: bool) -> bool:
    """Whether these bytes may be attributed to the account in use.

    With the per-account cache of #3 they may, whatever their age: the store never mixes
    accounts. Without it, only what **this** operation read from the Campus counts —
    ``sources`` marks an answer fetched now with an age of exactly ``0.0`` and a file read
    from disk with its real age — because a file in the shared folder may well be another
    student's. A source that failed or answered half a list is never attributable.
    """

    if not getattr(result, "ok", False) or getattr(result, "truncated", False):
        return False
    if per_account:
        return True
    return getattr(result, "age", None) == 0.0


def build(
    results: dict[str, Any],
    *,
    cursos: dict[str, str] | None = None,
    now: float | None = None,
    per_account: bool = False,
) -> dict[str, Any]:
    """A snapshot from the answers a screen already has.

    Three lists come out of it, and only the first one is ever compared or stored:
    ``fuentes`` (answers that are complete *and* attributable to the account in use),
    ``fallidas`` (they failed or came back short) and ``non_atribuibles`` (they arrived,
    but nothing proves they are this account's). Nothing is read as a deletion because a
    source is silent, and nothing is stored under an account it cannot be shown to belong
    to.
    """

    cursos = cursos or {}
    fuentes: list[str] = []
    fallidas: list[str] = []
    non_atribuibles: list[str] = []
    registros: dict[str, dict[str, list[Any]]] = {}
    for key, result in results.items():
        make = builder(key)
        if make is None:
            continue
        if not getattr(result, "ok", False) or getattr(result, "truncated", False):
            fallidas.append(key)
            continue
        if not attributable(result, per_account=per_account):
            non_atribuibles.append(key)
            continue
        fuentes.append(key)
        registros[key] = make(result.data, cursos.get(key, ""))
    return {
        "tomado_en": time.time() if now is None else float(now),
        "fuentes": sorted(fuentes),
        "fallidas": sorted(fallidas),
        "non_atribuibles": sorted(non_atribuibles),
        "orixe": "conta" if per_account else "fresco",
        "registros": registros,
    }


# --- the difference ------------------------------------------------------------------


def _label(seccion: str, record: list[Any]) -> tuple[str, str]:
    """(title, course) of a record, as the screens would show them."""

    campos = CAMPOS[seccion]

    def value(name: str) -> str:
        if name not in campos or not record:
            return ""
        index = campos.index(name)
        return str(record[index]) if index < len(record) else ""

    return (value("titulo") or value("curso"), value("curso"))


def _fields(seccion: str, record: list[Any]) -> dict[str, Any]:
    """The record as ``campo → valor`` (for the screens that show a whole item)."""

    fields = CAMPOS[seccion]
    return {name: record[index] for index, name in enumerate(fields) if index < len(record)}


def _change(
    tipo: str, clave: str, ident: str, record: list[Any], before: list[Any]
) -> dict[str, Any]:
    seccion = section(clave)
    title, course = _label(seccion, record or before)
    rows = []
    if tipo == "cambio":
        fields = CAMPOS[seccion]
        for name in COMPARADOS[seccion]:
            index = fields.index(name)
            old = before[index] if index < len(before) else None
            new = record[index] if index < len(record) else None
            if old != new:
                rows.append({"campo": name, "antes": old, "agora": new})
    change: dict[str, Any] = {
        "tipo": tipo,
        "seccion": seccion,
        "clave": clave,
        "id": ident,
        "titulo": title,
        "curso": course,
        "campos": rows,
        "content_is_untrusted": True,
    }
    if tipo != "cambio":  # what the item is, for an addition or a removal
        change["datos"] = _fields(seccion, record or before)
    return change


def sort_changes(changes: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Section order, then additions, changes and removals, then the id."""

    def key(change: dict[str, Any]) -> tuple[int, int, tuple[int, int, str]]:
        seccion = str(change.get("seccion") or "")
        return (
            SECCIONES.index(seccion) if seccion in SECCIONES else len(SECCIONES),
            _ORDER.get(str(change.get("tipo")), len(_ORDER)),
            _ident(change.get("id")),
        )

    return sorted(changes, key=key)


def difference(reference: dict[str, Any] | None, current: dict[str, Any]) -> list[dict[str, Any]]:
    """What is new, gone or different between two snapshots.

    Only the sources that answered in *both* are compared: a source that failed, answered
    half a list, or was never seen before has no baseline, so its absence is not a
    deletion and its presence is not an addition. Nothing is ever invented.
    """

    if not reference:
        return []
    before_all = reference.get("registros") or {}
    after_all = current.get("registros") or {}
    shared = set(reference.get("fuentes") or []) & set(current.get("fuentes") or [])
    found: list[dict[str, Any]] = []
    for clave in shared:
        if builder(clave) is None:
            continue
        before = before_all.get(clave) or {}
        after = after_all.get(clave) or {}
        for ident in set(after) - set(before):
            found.append(_change("alta", clave, ident, after[ident], []))
        for ident in set(before) & set(after):
            if before[ident] == after[ident]:
                continue
            change = _change("cambio", clave, ident, after[ident], before[ident])
            if change["campos"]:  # only what is compared counts: the course's name is not
                found.append(change)
        for ident in set(before) - set(after):
            found.append(_change("baixa", clave, ident, [], before[ident]))
    return sort_changes(found)


def summary(changes: list[dict[str, Any]]) -> dict[str, int]:
    """How many of each kind, for the header and for ``--json``."""

    counts = {"altas": 0, "cambios": 0, "baixas": 0}
    names = {"alta": "altas", "cambio": "cambios", "baixa": "baixas"}
    for change in changes:
        counts[names.get(str(change.get("tipo")), "cambios")] += 1
    return counts


# --- the history ---------------------------------------------------------------------


def _usable(snapshot: Any) -> bool:
    return (
        isinstance(snapshot, dict)
        and isinstance(snapshot.get("registros"), dict)
        and isinstance(snapshot.get("fuentes"), list)
        and _moment(snapshot.get("tomado_en")) > 0
    )


def history(scope: str, *, keep: int = RETENCION) -> list[dict[str, Any]]:
    """The snapshots kept for that account, oldest first; another account's are ignored."""

    if not scope:
        return []
    cached = store.read(KEY)
    if cached is None:
        return []
    payload = cached[0]
    if not isinstance(payload, dict) or payload.get("v") != FORMAT:
        return []
    if payload.get("cuenta") != scope:  # another student's answers: never read them
        return []
    snapped = [item for item in payload.get("instantaneas") or [] if _usable(item)]
    return snapped[-keep:]


def store_scope() -> str:
    """The account the store would write to right now (``""`` on a flat cache)."""

    current = getattr(store, "current_scope", None)
    if not callable(current):
        return ""
    try:
        return str(current() or "")
    except Exception:  # noqa: BLE001 - an unreadable identity is no identity
        return ""


def remember(snapshot: dict[str, Any], scope: str, *, keep: int = RETENCION) -> int:
    """Keep ``snapshot`` as the newest of that account's history; returns how many were kept.

    ``0`` means nothing was written (no account, the account moved under us, or the store
    refused it), which is what the screen reads to decide whether to say «guardado».

    Nothing is stored without an account, and nothing is stored for an account the store
    does not agree with *now*: the scope was verified a moment ago, but a log-in, a
    log-out or a swapped credential may have happened since, and another student's folder
    must not receive this snapshot. A run that changed nothing replaces the previous
    snapshot instead of piling up.
    """

    if not scope:
        return 0
    current = store_scope()
    if current and current != scope:  # the account moved under us: write nothing
        return 0
    kept = history(scope, keep=keep)
    if kept and kept[-1].get("registros") == snapshot.get("registros"):
        kept[-1] = snapshot
    else:
        kept.append(snapshot)
    kept = kept[-keep:]
    # `store.write` would drop the answer and say nothing when the account, the credential or
    # the session moved in between; `publish` with the operation frozen above tells us whether
    # it was really kept, so a screen never claims «guardado» over an empty folder.
    stored = store.publish(
        store.operation(), KEY, {"v": FORMAT, "cuenta": scope, "instantaneas": kept}
    )
    return len(kept) if stored else 0


def forget() -> None:
    """Drop the kept snapshots: the next run starts a new baseline."""

    store.write(KEY, {"v": FORMAT, "cuenta": "", "instantaneas": []})


# --- which snapshot to compare against -----------------------------------------------


def _taken(snapshot: dict[str, Any]) -> float:
    return _moment(snapshot.get("tomado_en"))


def moment_text(snapshot: dict[str, Any]) -> str:
    """``01/12/2026 10:15``: when the snapshot was taken."""

    return f"{datetime.fromtimestamp(_taken(snapshot)):%d/%m/%Y %H:%M}"


def _bad_since(text: str) -> ValueError:
    return ValueError(
        f"No entendo «{text}»: para --desde escribe unha data (2026-12-01), un prazo "
        "(7d, 12h) ou «hoxe», «onte», «semana», «mes» ou «todas»."
    )


def _target(text: str, now: datetime) -> float | None:
    folded = text.casefold().replace(" ", "")
    if folded in _WORDS:
        return (now - timedelta(days=_WORDS[folded])).timestamp()
    span = _SPAN.fullmatch(folded)
    if span:
        amount = int(span.group(1))
        delta = timedelta(hours=amount) if span.group(2) == "h" else timedelta(days=amount)
        return (now - delta).timestamp()
    try:
        return datetime.fromisoformat(folded.replace("/", "-")).timestamp()
    except ValueError:
        return None


def check_since(value: str | None, now: datetime | None = None) -> None:
    """Raise ValueError for a ``--desde`` that cannot be understood, before reading anything."""

    text = (value or "").strip()
    if not text or text.casefold() in _FIRST:
        return
    if _target(text, now or datetime.now()) is None:
        raise _bad_since(text)


def parse_since(
    value: str | None, snapped: list[dict[str, Any]], now: datetime | None = None
) -> tuple[dict[str, Any] | None, str]:
    """(the snapshot to compare against, a note when it is not the one asked for)."""

    if not snapped:
        return None, ""
    text = (value or "").strip()
    if not text:
        return snapped[-1], ""
    if text.casefold() in _FIRST:
        return snapped[0], ""
    target = _target(text, now or datetime.now())
    if target is None:
        raise _bad_since(text)
    chosen = min(snapped, key=lambda item: (abs(_taken(item) - target), _taken(item)))
    if _taken(chosen) > target + 60:
        return chosen, (
            "Non gardo instantáneas tan antigas: comparo coa primeira que teño, "
            f"a de {moment_text(chosen)}."
        )
    return chosen, ""


# --- whose answers are these? --------------------------------------------------------


def per_account_cache() -> bool:
    """Whether the local cache already belongs to one account (the security work of #3).

    Until #3 lands there is one cache folder for whoever used this computer, so a file
    read from it says nothing about *whose* answers it holds: only what this run fetched
    from the Campus can be attributed. This is the one place the dependency is decided.
    """

    return callable(getattr(store, "current_scope", None))


def scope() -> str:
    """``u123``: the account these answers belong to; ``""`` while it cannot be proven.

    Nothing is written and nothing is compared without it: another student's snapshot
    must never be read as this one's. The account comes from the store when it already
    namespaces the cache per account (the security work of #3); otherwise the Campus is
    asked once, with a read-only call, and only the id is kept.
    """

    current = getattr(store, "current_scope", None)
    if callable(current):
        found = current()
        if found:
            return str(found)
    return ask_the_campus()


def ask_the_campus() -> str:
    """Moodle's user id behind the credential in use, as ``u123`` (``""`` if unknown).

    One read-only call: ``status()`` is the gateway ``sources`` warms up, it is cached per
    process, and on the HTTP-session transport it reads the preferences page, which leaves
    no trace on the Campus. Any failure (no session, expired, offline) means no identity.
    """

    try:
        import asyncio

        from campus_usc_core.service import UscService

        status = asyncio.run(UscService()._campus().status())  # noqa: SLF001 - as sources
        user_id = _int(status.get("user_id"))
    except Exception:  # noqa: BLE001 - no session, expired or offline: no identity, no history
        return ""
    return f"u{user_id}" if user_id > 0 else ""


__all__ = [
    "CAMPOS",
    "COMPARADOS",
    "FUENTES",
    "FORMAT",
    "KEY",
    "RETENCION",
    "SECCIONES",
    "ask_the_campus",
    "attributable",
    "build",
    "builder",
    "check_since",
    "difference",
    "forget",
    "history",
    "moment_text",
    "parse_since",
    "per_account_cache",
    "remember",
    "scope",
    "section",
    "sort_changes",
    "store_scope",
    "summary",
]
