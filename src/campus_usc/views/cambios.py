"""«Cambios»: what moved in the Campus since the last time you looked.

``campus cambios`` asks the Campus nothing of its own. It reads the same sources the other
screens read — the Cronograma's assignments, every course's contents, «Cualificacións» and
the announcements forums — and compares them with the snapshot kept from the previous run:

* the first run is a baseline: it says what it kept and invents no changes;
* after that, each record is matched by its Moodle id, so a list that moves is not a list
  of changes: additions, removals and real differences (a due date, a grade, a folder's
  files) are told apart;
* a source that failed or answered half a list is *not* compared, so its silence never
  looks like a deletion; the failure is reported instead;
* nothing is written before the Campus confirms which account these answers belong to, and
  only what this same operation read from the Campus is attributed to it while the cache is
  still shared (see ``changes.attributable``): no file on disk is taken as proof of identity,
  and the kept history is private, bounded, and belongs to that account only.

``--desde`` chooses an older snapshot as the reference (a date, ``7d``, ``12h``, «onte»…).
There is no polling and no daemon: this command runs when you ask for it.
"""

from __future__ import annotations

import argparse
from datetime import datetime
from typing import Any

from .. import changes, plano, sources
from ..courses import current
from ..style import AMBER, BLUE, GREEN, RED, bold, muted, paint, term_width, truncate, width
from ..ui import block, course_chip, course_title, empty
from . import Command, fail, show
from .foros import news_forum

# How each record field is named on screen. `firma` is the digest of a folder's files:
# when it is the only thing that moved, the files changed without changing how many.
_LABELS = {
    "fecha": "data",
    "titulo": "título",
    "curso": "materia",
    "abierta": "admite entrega",
    "ficheros": "ficheiros",
    "firma": "ficheiros",
    "visible": "visible",
    "nota": "nota",
    "ultima": "última resposta",
    "respostas": "respostas",
}
_MARKS = {
    "alta": paint(" + ", GREEN, bold=True),
    "baixa": paint(" − ", RED, bold=True),
    "cambio": paint(" ~ ", AMBER, bold=True),
}
_NAMES = {"entregas": "Entregas", "contenidos": "Contidos", "notas": "Notas", "avisos": "Novas"}
_UNITS = {
    "entregas": ("entrega", "entregas"),
    "contenidos": ("contido", "contidos"),
    "notas": ("nota", "notas"),
    "avisos": ("nova", "novas"),
}


def _unit(section: str, count: int) -> str:
    single, plural = _UNITS.get(section, (section, section))
    return f"{count} {single if count == 1 else plural}"


# --- what to read --------------------------------------------------------------------


def _read(keys: list[str], *, force: bool) -> dict[str, sources.Result]:
    """Load keys, from the Campus when ``force`` (the shared cache proves nothing)."""

    return sources.load(keys, force=force) if keys else {}


def _plan(
    *, force: bool
) -> tuple[list[str], dict[str, str], dict[str, int], dict[str, sources.Result]]:
    """(keys, the course of each key, each course's id, and what planning already read).

    Courses and their contents are read first because the announcements live in the
    «Novas» forum of each course, exactly as ``campus avisos`` finds them. What is read
    here is part of the same operation as the comparison, so it is reused instead of read
    twice.
    """

    plan = _read(["cursos"], force=force)
    loaded = plan.get("cursos")
    courses = current(loaded.data or []) if loaded is not None and loaded.ok else []
    contents = [f"contenidos/{course['id']}" for course in courses]
    names: dict[str, str] = {}
    ids: dict[str, int] = {}
    for course in courses:
        key = f"contenidos/{course['id']}"
        names[key] = course_title(course.get("full_name"))
        ids[key] = int(course["id"])
    read = _read(contents, force=force)
    plan.update(read)
    keys = ["cursos", "pendientes", "notas", *contents]
    for key in contents:
        found = read.get(key)
        forum = news_forum(found.data) if found is not None and found.ok else None
        if forum is not None and forum.get("module_id"):
            forum_key = f"foro/{forum['module_id']}"
            keys.append(forum_key)
            names[forum_key] = names.get(key, "")
            ids[forum_key] = ids.get(key, 0)
    return keys, names, ids, plan


# --- the comparison ------------------------------------------------------------------


def _counts(snapshot: dict[str, Any]) -> dict[str, int]:
    totals = dict.fromkeys(changes.SECCIONES, 0)
    for key, records in (snapshot.get("registros") or {}).items():
        section = changes.section(key)
        if section in totals:
            totals[section] += len(records)
    return totals


def _merge(
    read: dict[str, sources.Result], shown: dict[str, sources.Result]
) -> dict[str, sources.Result]:
    """What this run read, plus whatever ``show`` had to fetch on its own (it retries)."""

    merged = dict(shown)
    for key, result in read.items():
        if result.ok or not (merged.get(key) and merged[key].ok):
            merged[key] = result
    return merged


def _stopped(
    state: dict[str, Any], account: str, snapshot: dict[str, Any] | None = None
) -> dict[str, Any]:
    """Nothing was compared: say why, in a way the three screens can print."""

    changed = bool(state.get("before")) and account != state.get("before")
    if not account:
        error = ""  # the screen already explains an unconfirmed account
    elif changed:
        error = (
            "A conta do Campus cambiou mentres lía, así que o que hai non é dunha soa conta: "
            "non comparo nin gardo nada. Volve executar «campus cambios»."
        )
    else:
        error = (
            "Non puiden ler ningunha fonte que poida atribuír á túa conta: non comparo nin "
            "gardo nada. Proba con «campus cambios --fresco»."
        )
    state["done"] = {
        "error": error,
        "account": account,
        "changes": [],
        "summary": changes.summary([]),
        "baseline": False,
        "reference": None,
        "note": "",
        "saved": 0,
        "snapshot": snapshot or {},
        "sin_linea": [],
        "non_atribuibles": (snapshot or {}).get("non_atribuibles") or [],
        "counts": {},
    }
    return state["done"]


def _analyse(
    args: argparse.Namespace, results: dict[str, sources.Result], state: dict[str, Any]
) -> dict[str, Any]:
    """Compare what arrived with the kept snapshot, and keep this run as the new one.

    Two things are required before anything is compared or written, and both fail closed:
    the account must be confirmed **and** unchanged since this run started, and every
    source that takes part must be attributable to it (fetched by this very operation, or
    read from a cache the store already keeps per account).
    """

    account = changes.scope()
    if not account or (state.get("before") and account != state["before"]):
        return _stopped(state, account)
    snapshot = changes.build(
        _merge(state.get("read") or {}, results),
        cursos=state["names"],
        per_account=bool(state.get("per_account")),
    )
    if not snapshot["fuentes"]:  # nothing can be shown to be this account's
        return _stopped(state, account, snapshot)
    snapped = changes.history(account)
    try:
        reference, note = changes.parse_since(args.desde, snapped)
    except ValueError as exc:  # a --desde we could not understand
        state["done"] = {"error": str(exc), "changes": [], "account": account}
        return state["done"]
    found = changes.difference(reference, snapshot)
    saved = 0
    if not args.no_guardar:
        saved = changes.remember(snapshot, account)
    shared = set((reference or {}).get("fuentes") or [])
    state["done"] = {
        "error": "",
        "account": account,
        "reference": reference,
        "note": note,
        "changes": found,
        "summary": changes.summary(found),
        "baseline": reference is None,
        "saved": saved,
        "snapshot": snapshot,
        "sin_linea": [key for key in snapshot["fuentes"] if key not in shared],
        "non_atribuibles": snapshot["non_atribuibles"],
        "counts": _counts(snapshot),
    }
    return state["done"]


def _course(change: dict[str, Any], state: dict[str, Any]) -> tuple[int, str]:
    """The course of a change: the record's own name, or the one its key belongs to."""

    clave = str(change.get("clave") or "")
    name = str(change.get("curso") or state["names"].get(clave, ""))
    number = state["ids"].get(clave) or 0
    if not number and name:
        number = next(
            (value for key, value in state["ids"].items() if state["names"].get(key) == name), 0
        )
    return int(number), name


def _value(campo: str, value: Any) -> str:
    if campo in {"abierta", "visible"}:
        return "si" if value else "non"
    return str(value) if value not in (None, "") else "—"


def _details(change: dict[str, Any]) -> list[str]:
    """«nota: 7,5 → 8,5»: one phrase per field that moved."""

    rows = [row for row in change.get("campos") or [] if isinstance(row, dict)]
    if any(row.get("campo") == "ficheros" for row in rows):
        rows = [row for row in rows if row.get("campo") != "firma"]  # the count says it better
    phrases = []
    for row in rows:
        campo = str(row.get("campo"))
        if campo == "firma":  # the same files, changed: there is no before → after to show
            phrases.append("os ficheiros cambiaron")
            continue
        label = _LABELS.get(campo, campo)
        before, after = _value(campo, row.get("antes")), _value(campo, row.get("agora"))
        phrases.append(f"{label}: {before} → {after}")
    return phrases


def _gist(change: dict[str, Any]) -> list[str]:
    """What an added or removed item is, in one phrase (nothing else is known about it)."""

    datos = change.get("datos") or {}
    section = str(change.get("seccion"))
    phrases = []
    if section == "entregas" and datos.get("fecha"):
        phrases.append(f"entrega o {datos['fecha']}")
    elif section == "contenidos":
        count = int(datos.get("ficheros") or 0)
        if count:
            phrases.append(f"{count} {'ficheiro' if count == 1 else 'ficheiros'}")
        if datos.get("visible") is False:
            phrases.append("oculto")
    elif section == "notas" and datos.get("nota"):
        phrases.append(f"nota {datos['nota']}")
    elif section == "avisos":
        if datos.get("ultima"):
            phrases.append(f"última resposta {datos['ultima']}")
        replies = int(datos.get("respostas") or 0)
        if replies:
            phrases.append(f"{replies} {'resposta' if replies == 1 else 'respostas'}")
    return phrases


# --- the screens ---------------------------------------------------------------------


def _right(data: dict[str, Any]) -> str:
    if data.get("error"):
        return ""
    if not data.get("account"):
        return "sen identidade"
    if data["baseline"]:
        return "primeira instantánea"
    return f"desde o {changes.moment_text(data['reference'])}"


def _render(
    results: dict[str, sources.Result], args: argparse.Namespace, state: dict[str, Any]
) -> list[str]:
    cells = term_width()
    data = _analyse(args, results, state)
    lines = [block("Cambios", _right(data), cells)]
    if data.get("error"):
        return [*lines, "", empty(str(data["error"]))]
    if not data.get("account"):
        return [*lines, "", *_no_account(cells)]
    if data["baseline"]:
        return [*lines, "", *_baseline(data, cells)]
    lines.append("")
    if not data["changes"]:
        lines.append(empty(f"Sen cambios desde o {changes.moment_text(data['reference'])}."))
        return [*lines, *_notes(data)]
    for section in changes.SECCIONES:
        rows = [item for item in data["changes"] if item["seccion"] == section]
        if not rows:
            continue
        lines.append(_heading(section, len(rows)))
        for change in rows:
            lines.extend(_change_lines(change, cells, state))
        lines.append("")
    return [*lines, *_notes(data)]


def _heading(section: str, count: int) -> str:
    return "  " + paint(_NAMES.get(section, section), BLUE, bold=True) + muted(f"  {count}")


def _change_lines(change: dict[str, Any], cells: int, state: dict[str, Any]) -> list[str]:
    mark = _MARKS.get(str(change.get("tipo")), _MARKS["cambio"])
    number, course = _course(change, state)
    title = truncate(str(change.get("titulo") or f"#{change.get('id')}"), max(10, cells - 8))
    first = f" {mark}{bold(title)}"
    if course:
        chip = course_chip(number, course, max(16, cells - 22))
        first += " " * max(2, cells - width(first) - width(chip)) + chip
    lines = [first]
    details = _details(change) or _gist(change)
    if details:
        lines.append(f"      {muted(truncate(' · '.join(details), max(20, cells - 8)))}")
    return lines


def _no_account(cells: int) -> list[str]:
    return [
        empty("Non puiden comprobar con que conta estás entrado no Campus."),
        muted("  Non comparo nin gardo nada: un historial sen conta non é teu."),
        muted("  Con «campus entrar», ou cando volva haber conexión, xa se pode comparar."),
        muted(f"  {truncate('Mentres: campus entregas · campus notas · campus avisos', cells)}"),
    ]


def _baseline(data: dict[str, Any], cells: int) -> list[str]:
    counts = data.get("counts") or {}
    kept = ", ".join(_unit(key, counts.get(key, 0)) for key in changes.SECCIONES)
    lines = [
        empty("Primeira instantánea: aínda non hai nada con que comparar."),
        muted(f"  {truncate(f'Gardo {kept} como liña base.', cells)}"),
    ]
    if data.get("saved"):
        lines.append(muted("  A próxima vez, «campus cambios» xa di que cambiou."))
    else:
        lines.append(muted("  Non se gardou nada: pedíchelo con --no-guardar."))
    return [*lines, *_notes(data)]


def _notes(data: dict[str, Any]) -> list[str]:
    lines: list[str] = []
    if data.get("note"):
        lines.append("")
        lines.append(muted("  " + str(data["note"])))
    if data.get("sin_linea") and not data["baseline"]:
        count = len(data["sin_linea"])
        plural = "s" if count != 1 else ""
        lines.append("")
        lines.append(muted(f"  {count} fonte{plural} sen liña base: non se compara."))
    unattributed = data.get("non_atribuibles") or []
    if unattributed:
        count = len(unattributed)
        plural = "s" if count != 1 else ""
        lines.append("")
        lines.append(
            muted(f"  {count} fonte{plural} que non podo atribuír á túa conta: non se compara.")
        )
    if any(item["tipo"] == "baixa" and item["seccion"] == "entregas" for item in data["changes"]):
        lines.append("")
        lines.append(
            muted("  Unha entrega que xa non está pendente non di se a enviaches ti ou se a pechou")
        )
        lines.append(muted("  o profesorado: o Cronograma só lista o que aínda pide algo de ti."))
    lines.append("")
    if data.get("saved"):
        lines.append(
            muted(f"  Historial privado desta conta ({changes.RETENCION} instantáneas) · ")
            + muted("campus cambios --olvidar bórrao")
        )
    elif not data["baseline"]:
        lines.append(muted("  Non se gardou esta instantánea (--no-guardar)."))
    return lines


def _plain(
    results: dict[str, sources.Result], args: argparse.Namespace, state: dict[str, Any]
) -> list[str]:
    data = _analyse(args, results, state)
    if data.get("error"):
        return [plano.note(str(data["error"]))]
    if not data.get("account"):
        return [plano.note("sen identidade verificada: non se compara nin se garda nada")]
    if data["baseline"]:
        counts = data.get("counts") or {}
        kept = ", ".join(_unit(key, counts.get(key, 0)) for key in changes.SECCIONES)
        return [plano.note(f"primeira instantánea: liña base con {kept}")]
    lines = [
        plano.row(
            change.get("tipo"),
            change["seccion"],
            change.get("id"),
            change.get("titulo"),
            _course(change, state)[1],
            " · ".join(_details(change) or _gist(change)),
        )
        for change in data["changes"]
    ]
    if not lines:
        lines.append(plano.note(f"sen cambios desde o {changes.moment_text(data['reference'])}"))
    if data.get("sin_linea"):
        lines.append(plano.note(f"{len(data['sin_linea'])} fuentes sin línea base"))
    if data.get("non_atribuibles"):
        lines.append(plano.note(f"{len(data['non_atribuibles'])} fuentes sin atribuir a la cuenta"))
    return lines


def _payload(
    results: dict[str, sources.Result], args: argparse.Namespace, state: dict[str, Any]
) -> Any:
    data = _analyse(args, results, state)
    body: dict[str, Any] = {
        "desde": _iso(data.get("reference")),
        "hasta": _iso(data.get("snapshot")),
        "linea_base": bool(data.get("baseline")),
        "identidad_verificada": bool(data.get("account")),
        "guardado": int(data.get("saved") or 0),
        "resumen": data.get("summary") or changes.summary([]),
        "cambios": data.get("changes") or [],
    }
    if data.get("error"):
        body["error"] = str(data["error"])
    if data.get("note"):
        body["aviso"] = str(data["note"])
    if data.get("sin_linea"):
        body["sin_linea_base"] = list(data["sin_linea"])
    if data.get("non_atribuibles"):
        body["sin_atribuir"] = list(data["non_atribuibles"])
    origin = (data.get("snapshot") or {}).get("orixe")
    if origin:
        body["origen"] = str(origin)
    # Which sources were compared, and which of them had no baseline yet. `--meta` repeats the
    # per-source health in `meta.sources`, but *this* list is part of the answer: the uniform
    # contract says `datos` is exactly what `--json` gives on its own, so it does not change.
    body["fuentes"] = [
        {
            "clave": key,
            "ok": bool(result.ok),
            "error": result.error,
            "sin_linea_base": key in (data.get("sin_linea") or []),
        }
        for key, result in results.items()
        if changes.builder(key) is not None
    ]
    return body


def _iso(snapshot: dict[str, Any] | None) -> str | None:
    try:
        moment = float((snapshot or {}).get("tomado_en") or 0)
    except (TypeError, ValueError):
        return None
    if moment <= 0:
        return None
    return datetime.fromtimestamp(moment).astimezone().isoformat(timespec="seconds")


# --- the command ---------------------------------------------------------------------


def run(args: argparse.Namespace) -> int:
    from ..ui import out

    if args.olvidar:
        changes.forget()
        out(
            [
                "  Borrei o historial de cambios deste ordenador.",
                muted("  A próxima execución garda unha liña base nova."),
            ]
        )
        return 0
    try:
        changes.check_since(args.desde)
    except ValueError as exc:
        return fail(str(exc))
    # Where the cache keeps one folder for everybody (no #3 yet), a file read from it says
    # nothing about whose answers it holds: what is compared has to be read now, in this
    # same operation, so the account confirmed below is the one that produced it.
    per_account = changes.per_account_cache()
    force = not per_account or bool(args.fresco)
    before = changes.scope()
    keys, names, ids, read = _plan(force=force)
    read.update(_read([key for key in keys if key not in read], force=force))
    state: dict[str, Any] = {
        "names": names,
        "ids": ids,
        "read": read,
        "before": before,
        "per_account": per_account,
    }
    code = show(
        args,
        keys,
        lambda results, options: _render(results, options, state),
        ["Cambios"],
        json_payload=lambda results: _payload(results, args, state),
        plain=lambda results, options: _plain(results, options, state),
        lean=True,
    )
    # Nothing compared (or nothing attributable) means this run did not do its job.
    done = state.get("done") or {}
    if done.get("error") or ("account" in done and not done["account"]):
        return 1
    return code


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--desde",
        metavar="cando",
        default=None,
        help="Compara con esa instantánea: 2026-12-01, 7d, 12h, «onte», «semana», «todas»",
    )
    parser.add_argument(
        "--no-guardar",
        dest="no_guardar",
        action="store_true",
        help="Compara pero non garda esta instantánea (non move a liña base)",
    )
    parser.add_argument(
        "--olvidar",
        action="store_true",
        help="Borra o historial de cambios desta conta e sae",
    )


COMMANDS = [
    Command(
        "cambios",
        "Qué cambiou no Campus desde a última vez",
        run,
        configure,
        aliases=("novedades", "cambios-campus"),
    )
]

__all__ = ["COMMANDS"]
