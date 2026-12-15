"""Instantáneas de lo que el Campus ya respondió, y la diferencia entre dos de ellas.

Una instantánea es deliberadamente pequeña: un id, un título, una fecha, una nota y un resumen
corto de los archivos de una carpeta. Nunca el cuerpo de un mensaje, una descripción ni el
comentario de una nota: lo justo para decir *qué* cambió, nada más. Los registros se emparejan
por el id que da Moodle (el evento, el módulo del curso, el curso, el debate), así que una lista
que cambia de orden no es una lista de cambios.

Una regla lo mantiene honesto, y falla cerrado: no se compara nada antes de saber qué cuenta se
está usando, y nada se guarda una vez que esa cuenta cambia o la credencial se va. Todas las
respuestas participan: la caché es de una sola cuenta (el trabajo de #3), así que lo que hay en
el disco es de quien está usando el programa, sea cual sea su edad. Una fuente que falló o que
devolvió media lista no cuenta como borrado ni como alta.

Este módulo es la parte pura —qué se guarda, qué se compara, cómo se ordena— y por eso la
comparten ``campus cambios`` y las herramientas del servidor MCP. Dónde vive el archivo de las
instantáneas y con qué cuenta se firma lo deciden las superficies: aquí no se toca el disco,
salvo en los adaptadores que leen una respuesta concreta de Moodle.
"""

from __future__ import annotations

import hashlib
import re
import time
from dataclasses import dataclass
from datetime import datetime, timedelta
from typing import Any

FORMAT = 1
RETENCION = 5  # instantáneas que se guardan; la más vieja se tira
TITLE = 120  # caracteres que se guardan de un título: vienen del Campus y pueden ser enormes

SECCIONES = ("entregas", "contenidos", "notas", "avisos")

# Los campos del registro de cada sección, en el orden en que se guardan.
CAMPOS: dict[str, tuple[str, ...]] = {
    "entregas": ("fecha", "titulo", "curso", "abierta"),
    "contenidos": ("titulo", "ficheros", "firma", "visible"),
    "notas": ("nota", "curso"),
    "avisos": ("titulo", "curso", "ultima", "respostas"),
}

# Lo que se compara: un registro lleva también su curso (para enseñarlo), pero renombrar una
# asignatura no es un cambio en todos sus avisos, así que el nombre del curso nunca es diferencia.
COMPARADOS: dict[str, tuple[str, ...]] = {
    "entregas": ("fecha", "titulo", "abierta"),
    "contenidos": ("titulo", "ficheros", "firma", "visible"),
    "notas": ("nota",),
    "avisos": ("titulo", "ultima", "respostas"),
}

# La clave de cada fuente y la sección a la que alimenta.
FUENTES = {"pendientes": "entregas", "contenidos": "contenidos", "notas": "notas", "foro": "avisos"}

_ORDER = {"alta": 0, "cambio": 1, "baixa": 2}
_WORDS = {"hoxe": 0, "hoy": 0, "onte": 1, "ayer": 1, "semana": 7, "mes": 30}
_SPAN = re.compile(r"(\d+)([dh])?")
_FIRST = {"todas", "todo", "principio", "inicio", "primeira"}


# --- piezas pequeñas ------------------------------------------------------------------


def section(key: str) -> str:
    """La sección a la que alimenta una clave: ``contenidos/301`` → ``contenidos``; ``""`` si no."""

    return FUENTES.get(key.split("/", 1)[0], "")


def builder(key: str) -> Any:
    """El lector de registros de la sección de una clave, o None si la clave no es nuestra."""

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
    """Una fecha como la escriben las pantallas (``2026-12-01 01:59``), o ``""``."""

    try:
        return f"{datetime.fromisoformat(str(value)):%Y-%m-%d %H:%M}"
    except (TypeError, ValueError):
        return ""


def _fingerprint(files: list[dict[str, Any]]) -> str:
    """Un resumen corto de los archivos de una carpeta: nombres, tamaños y cuándo cambiaron."""

    rows = [
        f"{file.get('file_name')}|{file.get('file_size')}|{file.get('modified_at')}"
        for file in files
    ]
    return hashlib.sha1("\n".join(rows).encode("utf-8", "replace")).hexdigest()[:8]  # noqa: S324


def _ident(value: Any) -> tuple[int, int, str]:
    """Ordena los ids como números cuando lo son, para que el 9 vaya antes que el 10."""

    text = str(value)
    return (0, int(text), "") if text.isdigit() else (1, 0, text)


# --- una instantánea ------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class Answer:
    """Una respuesta del Campus tal como la miran las instantáneas.

    ``campus cambios`` pasa las suyas (leídas de esta cuenta); el servidor MCP, las que acaba de
    leer. Solo importan dos cosas: si llegó entera y qué trajo. De quién son no se decide aquí: la
    caché es de una sola cuenta (el trabajo de #3), así que lo que hay es de quien está usando el
    programa.
    """

    data: Any
    ok: bool = True
    truncated: bool = False


def _entregas(data: Any, _curso: str) -> dict[str, list[Any]]:
    found: dict[str, list[Any]] = {}
    for item in data or []:
        if not isinstance(item, dict):
            continue
        number = _int(item.get("event_id"))
        if number <= 0:  # sin el id de Moodle no hay nada que seguir: no se compara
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


# --- adaptadores: una respuesta de Moodle como la página que se compara ----------------


def grades_page(overview: Any, names: dict[int, str] | None = None) -> dict[str, Any]:
    """``gradereport_overview_get_course_grades`` como la lista que comparan las instantáneas.

    ``names`` pone el nombre de cada asignatura (la respuesta de Moodle solo trae el id); si
    falta, el registro queda sin nombre, que es peor de leer pero nunca una nota equivocada.
    """

    names = names or {}
    rows: list[dict[str, Any]] = []
    for grade in (overview or {}).get("grades") or []:
        if not isinstance(grade, dict):
            continue
        course_id = _int(grade.get("courseid") or grade.get("course_id"))
        if course_id <= 0:
            continue
        value = grade.get("grade")
        if value in (None, ""):
            value = grade.get("rawgrade")
        rows.append(
            {
                "course_id": course_id,
                "course_name": names.get(course_id, ""),
                "grade": value,
            }
        )
    return {"courses": rows}


def announcements_page(items: Any) -> dict[str, Any]:
    """Los avisos del Campus como la lista de debates que comparan las instantáneas.

    El número de respuestas no viaja en esa lectura, así que se guarda siempre como 0: un campo
    constante no puede inventar un cambio.
    """

    discussions: list[dict[str, Any]] = []
    for item in items or []:
        if not isinstance(item, dict):
            continue
        discussions.append(
            {
                "discussion_id": item.get("discussion_id"),
                "subject": item.get("title"),
                "last_post_at": item.get("modified_at") or item.get("created_at"),
                "replies": 0,
            }
        )
    return {"discussions": discussions}


# --- construir y comparar -------------------------------------------------------------


def build(
    results: dict[str, Any],
    *,
    cursos: dict[str, str] | None = None,
    now: float | None = None,
) -> dict[str, Any]:
    """Una instantánea a partir de las respuestas que una pantalla ya tiene.

    Salen dos listas, y solo la primera se compara o se guarda: ``fuentes`` (respuestas completas)
    y ``fallidas`` (fallaron o vinieron cortas). Nada se lee como borrado porque una fuente calle.
    Toda respuesta de aquí es de la cuenta en uso —lo que esta pasada leyó, o lo que su caché
    guarda, que ya está separada por cuenta (el trabajo de #3)—, así que no hay nada que separar
    por su edad.
    """

    cursos = cursos or {}
    fuentes: list[str] = []
    fallidas: list[str] = []
    registros: dict[str, dict[str, list[Any]]] = {}
    for key, result in results.items():
        make = builder(key)
        if make is None:
            continue
        if not getattr(result, "ok", False) or getattr(result, "truncated", False):
            fallidas.append(key)
            continue
        fuentes.append(key)
        registros[key] = make(result.data, cursos.get(key, ""))
    return {
        "tomado_en": time.time() if now is None else float(now),
        "fuentes": sorted(fuentes),
        "fallidas": sorted(fallidas),
        "registros": registros,
    }


def _label(seccion: str, record: list[Any]) -> tuple[str, str]:
    """(título, curso) de un registro, como lo enseñarían las pantallas."""

    campos = CAMPOS[seccion]

    def value(name: str) -> str:
        if name not in campos or not record:
            return ""
        index = campos.index(name)
        return str(record[index]) if index < len(record) else ""

    return (value("titulo") or value("curso"), value("curso"))


def _fields(seccion: str, record: list[Any]) -> dict[str, Any]:
    """El registro como ``campo → valor`` (para las pantallas que enseñan un elemento entero)."""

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
    if tipo != "cambio":  # qué es el elemento, cuando es un alta o una baja
        change["datos"] = _fields(seccion, record or before)
    return change


def sort_changes(changes: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Orden de sección, después altas, cambios y bajas, y por último el id."""

    def key(change: dict[str, Any]) -> tuple[int, int, tuple[int, int, str]]:
        seccion = str(change.get("seccion") or "")
        return (
            SECCIONES.index(seccion) if seccion in SECCIONES else len(SECCIONES),
            _ORDER.get(str(change.get("tipo")), len(_ORDER)),
            _ident(change.get("id")),
        )

    return sorted(changes, key=key)


def difference(reference: dict[str, Any] | None, current: dict[str, Any]) -> list[dict[str, Any]]:
    """Qué es nuevo, qué desapareció y qué cambió entre dos instantáneas.

    Solo se comparan las fuentes que respondieron en *ambas*: una fuente que falló, que devolvió
    media lista o que nunca se vio no tiene línea base, así que su ausencia no es un borrado ni
    su presencia un alta. Nunca se inventa nada.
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
            if change["campos"]:  # solo cuenta lo que se compara: el nombre del curso no
                found.append(change)
        for ident in set(before) - set(after):
            found.append(_change("baixa", clave, ident, [], before[ident]))
    return sort_changes(found)


def summary(changes: list[dict[str, Any]]) -> dict[str, int]:
    """Cuántos de cada tipo, para la cabecera y para ``--json``."""

    counts = {"altas": 0, "cambios": 0, "baixas": 0}
    names = {"alta": "altas", "cambio": "cambios", "baixa": "baixas"}
    for change in changes:
        counts[names.get(str(change.get("tipo")), "cambios")] += 1
    return counts


# --- ¿cuál es una instantánea que se puede usar? --------------------------------------


def usable(snapshot: Any) -> bool:
    """Si esos bytes son una instantánea de este formato (y no un archivo raro)."""

    return (
        isinstance(snapshot, dict)
        and isinstance(snapshot.get("registros"), dict)
        and isinstance(snapshot.get("fuentes"), list)
        and _moment(snapshot.get("tomado_en")) > 0
    )


def remembered(
    kept: list[dict[str, Any]], snapshot: dict[str, Any], *, keep: int = RETENCION
) -> list[dict[str, Any]]:
    """La historia que deja ``snapshot``: la sustituye si no cambió nada, o la añade al final.

    Es la única copia de esta regla. El almacén de la CLI y el archivo por cuenta del servidor MCP
    guardan en sitios distintos y con ciclos de vida distintos, pero deciden lo mismo sobre qué se
    conserva: las últimas ``keep`` instantáneas, y una pasada que no cambió nada no amontona una
    copia idéntica de la anterior.
    """

    if keep <= 0:
        return []
    if kept and kept[-1].get("registros") == snapshot.get("registros"):
        return [*kept[:-1], snapshot][-keep:]
    return [*kept, snapshot][-keep:]


def _taken(snapshot: dict[str, Any]) -> float:
    return _moment(snapshot.get("tomado_en"))


def moment_text(snapshot: dict[str, Any]) -> str:
    """``01/12/2026 10:15``: cuándo se tomó la instantánea."""

    return f"{datetime.fromtimestamp(_taken(snapshot)):%d/%m/%Y %H:%M}"


# --- comparar con cuál -----------------------------------------------------------------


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
    """Lanza ValueError para un ``--desde`` que no se entiende, antes de leer nada."""

    text = (value or "").strip()
    if not text or text.casefold() in _FIRST:
        return
    if _target(text, now or datetime.now()) is None:
        raise _bad_since(text)


def parse_since(
    value: str | None, snapped: list[dict[str, Any]], now: datetime | None = None
) -> tuple[dict[str, Any] | None, str]:
    """(la instantánea con la que comparar, una nota cuando no es la que se pidió)."""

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


__all__ = [
    "CAMPOS",
    "COMPARADOS",
    "FORMAT",
    "FUENTES",
    "RETENCION",
    "SECCIONES",
    "Answer",
    "announcements_page",
    "build",
    "builder",
    "check_since",
    "difference",
    "grades_page",
    "moment_text",
    "parse_since",
    "remembered",
    "section",
    "sort_changes",
    "summary",
    "usable",
]
