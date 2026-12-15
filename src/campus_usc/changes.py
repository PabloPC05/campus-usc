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


def history(scope: str, *, keep: int = RETENCION) -> list[dict[str, Any]]:
    """The snapshots kept for that account, oldest first."""

    if not scope:
        return []
    cached = store.read(KEY)
    if cached is None:
        return []
    payload = cached[0]
    if not isinstance(payload, dict) or payload.get("v") != FORMAT:
        return []
    if payload.get("cuenta") != scope:  # another person's answers are never read
        return []
    snapped = [item for item in payload.get("instantaneas") or [] if usable(item)]
    return snapped[-keep:]


def remember(snapshot: dict[str, Any], account: str, *, keep: int = RETENCION) -> int:
    """Keep ``snapshot`` as the newest of that account's history; returns how many are kept.

    ``0`` means nothing was written (no account, the account moved under us, or the store
    refused it), which is what the screen reads to decide whether it says «gardado». Nothing is
    stored without an account, and nothing is stored for an account the store no longer agrees
    with *now*: the scope was checked a moment ago, but a login, a logout or a new credential can
    happen in between. A pass that changed nothing replaces the previous snapshot instead of
    piling up copies; the rule itself is
    :func:`campus_usc_core.campus_changes.remembered`, shared with the MCP server's own store.
    """

    if not account:
        return 0
    current = scope()
    if current and current != account:  # the account moved under us: write nothing
        return 0
    kept = remembered(history(account, keep=keep), snapshot, keep=keep)
    # `store.write` would drop the answer silently if the account, the credential or the session
    # changed; `publish` with the operation frozen above says whether it was really kept.
    stored = store.publish(
        store.operation(), KEY, {"v": FORMAT, "cuenta": account, "instantaneas": kept}
    )
    return len(kept) if stored else 0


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
