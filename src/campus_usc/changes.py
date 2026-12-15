"""El historial de cambios de la CLI: dónde se guardan las instantáneas y con qué cuenta.

La parte que decide *qué* se compara —los registros que se guardan, el emparejamiento por id de
Moodle, las tres listas de fuentes y el orden de los cambios— vive en
:mod:`campus_usc_core.campus_changes`, porque el servidor MCP hace exactamente lo mismo. Lo que
queda aquí es lo que solo tiene la CLI: el almacén de ``campus_usc.store`` (que ``campus salir``
y ``campus limpiar`` borran con el resto de la caché), la cuenta que lo firma y las instantáneas
guardadas de esa cuenta.

Dos reglas se mantienen de aquella versión y siguen fallando cerrado. Nada se escribe antes de
que el Campus confirme qué cuenta se está usando, y solo entran las respuestas que se pueden
*atribuir* a esa cuenta: lo que esta misma operación acaba de leer.
"""

from __future__ import annotations

import asyncio
from typing import Any

from campus_usc_core.campus_changes import (  # noqa: F401 - reexportado para las pantallas
    CAMPOS,
    COMPARADOS,
    FUENTES,
    RETENCION,
    SECCIONES,
    attributable,
    build,
    builder,
    check_since,
    difference,
    moment_text,
    parse_since,
    section,
    sort_changes,
    summary,
    usable,
)

from . import store

FORMAT = 1
KEY = "cambios/historial"


# --- el historial de esta cuenta -------------------------------------------------------


def history(scope: str, *, keep: int = RETENCION) -> list[dict[str, Any]]:
    """Las instantáneas guardadas de esa cuenta, de la más vieja a la más nueva."""

    if not scope:
        return []
    cached = store.read(KEY)
    if cached is None:
        return []
    payload = cached[0]
    if not isinstance(payload, dict) or payload.get("v") != FORMAT:
        return []
    if payload.get("cuenta") != scope:  # las respuestas de otra persona no se leen
        return []
    snapped = [item for item in payload.get("instantaneas") or [] if usable(item)]
    return snapped[-keep:]


def store_scope() -> str:
    """La cuenta a la que el almacén escribiría ahora mismo (``""`` en una caché plana)."""

    current = getattr(store, "current_scope", None)
    if not callable(current):
        return ""
    try:
        return str(current() or "")
    except Exception:  # noqa: BLE001 - una identidad ilegible no es una identidad
        return ""


def remember(snapshot: dict[str, Any], scope: str, *, keep: int = RETENCION) -> int:
    """Guarda ``snapshot`` como la más nueva de esa cuenta; dice cuántas quedaron.

    ``0`` significa que no se escribió nada (sin cuenta, la cuenta cambió bajo nuestros pies o el
    almacén lo rechazó), que es lo que lee la pantalla para decidir si dice «gardado». Nada se
    guarda sin cuenta, y nada se guarda para una cuenta con la que el almacén no está de acuerdo
    *ahora*: el ámbito se comprobó hace un momento, pero entre medias puede haber un inicio de
    sesión, un cierre o un cambio de credencial. Una pasada que no cambió nada sustituye la
    instantánea anterior en vez de amontonar copias.
    """

    if not scope:
        return 0
    current = store_scope()
    if current and current != scope:  # la cuenta cambió bajo nuestros pies: no se escribe
        return 0
    kept = history(scope, keep=keep)
    if kept and kept[-1].get("registros") == snapshot.get("registros"):
        kept[-1] = snapshot
    else:
        kept.append(snapshot)
    kept = kept[-keep:]
    # `store.write` tiraría la respuesta sin decir nada si cambió la cuenta, la credencial o la
    # sesión; `publish` con la operación congelada arriba dice si de verdad se guardó.
    stored = store.publish(
        store.operation(), KEY, {"v": FORMAT, "cuenta": scope, "instantaneas": kept}
    )
    return len(kept) if stored else 0


def forget() -> None:
    """Tira las instantáneas guardadas: la próxima pasada empieza una línea base nueva."""

    store.write(KEY, {"v": FORMAT, "cuenta": "", "instantaneas": []})


# --- ¿de quién son estas respuestas? ---------------------------------------------------


def per_account_cache() -> bool:
    """Si la caché local ya es de una sola cuenta (el trabajo de seguridad de #3).

    Sin #3 hay una carpeta para quien haya usado este ordenador, así que un archivo leído de
    ella no dice *de quién* son sus respuestas: solo se puede atribuir lo que esta pasada leyó
    del Campus. Este es el único sitio donde se decide esa dependencia.
    """

    return callable(getattr(store, "current_scope", None))


def scope() -> str:
    """``u123``: la cuenta a la que pertenecen estas respuestas; ``""`` si no se puede probar."""

    current = getattr(store, "current_scope", None)
    if callable(current):
        found = current()
        if found:
            return str(found)
    return ask_the_campus()


def ask_the_campus() -> str:
    """El id de Moodle que hay detrás de la credencial en uso, como ``u123`` (``""`` si no)."""

    try:
        from campus_usc_core.service import UscService

        status = asyncio.run(UscService()._campus().status())  # noqa: SLF001 - como sources
        user_id = int(status.get("user_id") or 0)
    except Exception:  # noqa: BLE001 - sin sesión, caducada u offline: sin identidad, sin historial
        return ""
    return f"u{user_id}" if user_id > 0 else ""


__all__ = [
    "CAMPOS",
    "COMPARADOS",
    "FORMAT",
    "FUENTES",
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
    "usable",
]
