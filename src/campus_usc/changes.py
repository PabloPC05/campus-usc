"""The CLI's change history: where the snapshots live and which account signs them.

What *is* compared —the records that are kept, matching by Moodle's id, the sources that take
part and the order of the changes— lives in :mod:`campus_usc_core.campus_changes`, because the
MCP server does exactly the same. What is left here is what only the CLI has: the
:mod:`campus_usc.store` cache (``campus salir`` and ``campus limpiar`` delete the snapshots with
the rest of it), the account that signs them and that account's snapshots.

One rule keeps it honest, and it fails closed: nothing is compared or written before the store
says which account the cache belongs to, and nothing is kept once that account moves or the
credential goes away. Every answer takes part: the cache is kept per account, so what is on
disk is this account's (see :func:`scope`).
"""

from __future__ import annotations

from typing import Any

from campus_usc_core.campus_changes import (  # noqa: F401 - reexportado para las pantallas
    CAMPOS,
    COMPARADOS,
    FUENTES,
    RETENCION,
    SECCIONES,
    build,
    builder,
    check_since,
    difference,
    moment_text,
    parse_since,
    remembered,
    section,
    sort_changes,
    summary,
    usable,
)

from . import store

FORMAT = 1
KEY = "cambios/historial"


# --- this account's history -----------------------------------------------------------


def _snapshots(payload: Any, account: str, keep: int) -> list[dict[str, Any]]:
    """The usable snapshots of ``payload`` when they are ``account``'s; ``[]`` otherwise."""

    if not isinstance(payload, dict) or payload.get("v") != FORMAT:
        return []
    if payload.get("cuenta") != account:  # another person's answers are never read
        return []
    snapped = [item for item in payload.get("instantaneas") or [] if usable(item)]
    return snapped[-keep:]


def history(scope: str, *, keep: int = RETENCION) -> list[dict[str, Any]]:
    """The snapshots kept for that account, oldest first."""

    if not scope:
        return []
    cached = store.read(KEY)
    if cached is None:
        return []
    return _snapshots(cached[0], scope, keep)


def remember(snapshot: dict[str, Any], account: str, *, keep: int = RETENCION) -> int:
    """Keep ``snapshot`` as the newest of that account's history; returns how many are kept.

    ``0`` means nothing was written (no account, the account moved under us, or the store
    refused it), which is what the screen reads to decide whether to say «gardado».

    The account, the credential digest, the identity counter and the session generation are
    frozen here —**before anything is read**— into one :class:`store.Operation`, and the read
    of the history, the append and the write happen inside **one** store lock
    (:func:`store.update`). Freezing it later is the old leak: reading the history as whoever
    is logged in now and freezing the operation at the moment of writing means the write is
    checked against the account that arrived in between, passes, and leaves one student's
    snapshot in the next one's folder. The lock closes the other half: two live instances —
    Claude Desktop and ChatGPT Desktop both talking to the local server, or `campus` in
    another window— appending at the same time used to read the same history and the second
    write erased the first. A log-in, a log-out or a swapped credential still lands between
    the reads and :func:`store.update` has the last word: nothing is kept, and nothing is
    recreated after a log-out. A run that changed nothing replaces the previous snapshot
    instead of piling up.
    """

    if not account:
        return 0
    frozen = store.operation()
    if frozen is None or frozen.scope != account:  # nobody, or not who we were told
        return 0
    written: dict[str, list[dict[str, Any]]] = {}

    def mutate(payload: Any) -> dict[str, Any]:
        kept = _snapshots(payload, account, keep) if payload is not None else []
        kept = remembered(kept, snapshot, keep=keep)
        written["kept"] = kept
        return {"v": FORMAT, "cuenta": account, "instantaneas": kept}

    # `update` reads and writes under the lock and re-checks the frozen operation: if the
    # account, the credential or the session moved since, nothing is written and the screen
    # is told so.
    stored = store.update(frozen, KEY, mutate)
    return len(written.get("kept") or ()) if stored else 0


def forget() -> None:
    """Drop the kept snapshots: the next pass starts a new baseline."""

    store.write(KEY, {"v": FORMAT, "cuenta": "", "instantaneas": []})


# --- whose answers are these? ----------------------------------------------------------


def scope() -> str:
    """``u123``: the account the per-account cache belongs to; ``""`` while unknown.

    Nothing is written and nothing is compared without it: another student's snapshot must
    never be read as this one's. The identity is what the store already namespaces the cache
    with, so nothing is asked of the Campus here.
    """

    current = getattr(store, "current_scope", None)
    if not callable(current):
        return ""
    try:
        return str(current() or "")
    except Exception:  # noqa: BLE001 - an unreadable identity is no identity
        return ""


__all__ = [
    "CAMPOS",
    "COMPARADOS",
    "FORMAT",
    "FUENTES",
    "KEY",
    "RETENCION",
    "SECCIONES",
    "build",
    "builder",
    "check_since",
    "difference",
    "forget",
    "history",
    "moment_text",
    "parse_since",
    "remember",
    "scope",
    "section",
    "sort_changes",
    "summary",
    "usable",
]
