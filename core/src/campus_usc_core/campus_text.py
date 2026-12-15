"""Texto compartido por la CLI y el servidor MCP.

Aquí viven las operaciones de texto que las dos superficies necesitan y que, con una copia en
cada una, acabarían respondiendo distinto: comparar sin tildes ni mayúsculas, quitar el sufijo
que Moodle añade al nombre de un curso, dejar un nombre ajeno en una sola línea y decidir qué
enlace es del Campus.

Nada de esto toca la red ni el disco, y nada de lo que llega se interpreta: los nombres de los
cursos y las descripciones los escriben otras personas.
"""

from __future__ import annotations

import re
import unicodedata
from typing import Any

CAMPUS_URL = "https://cv.usc.es"
# Los demás nombres con los que el Campus se sirve a sí mismo: el mismo sitio, sin TLS.
_OTHER_CAMPUS = ("http://cv.usc.es/",)


def is_campus_url(value: str) -> bool:
    """Un enlace del Campus, y solo del Campus: la única política para lo que viene de la caché.

    Las pantallas imprimen estos enlaces y el calendario los exporta, y las dos cosas acaban en
    otro programa que los abre después: una URL cacheada no puede colar otro host ni otro
    esquema. Vive aquí, junto a ``CAMPUS_URL``, para que la CLI y el servidor MCP no tengan dos
    copias que puedan responder distinto.
    """

    return value.startswith((CAMPUS_URL + "/", *_OTHER_CAMPUS))


# «Redes [G4012224] [2026/2027]» → «Redes»: el sufijo que Moodle añade al nombre del curso.
_COURSE_SUFFIX = re.compile(r"\s*\[(?:G\d{4}[0-9A-Z]{3}[A-Z]?|\d{4}/\d{4})\]", re.IGNORECASE)
# C0 (salvo tabulador y salto de línea), DEL y C1: incluidos ESC, CSI y OSC. Un nombre no
# puede mover el cursor de una terminal ni teñir la pantalla.
_CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f-\x9f]")
_SPACES = re.compile(r"\s+")
MAX_LINE_CHARS = 160


def fold(value: Any) -> str:
    """Sin tildes y sin mayúsculas: «Práctica», «practica» y «PRÁCTICA» se comparan igual."""

    decomposed = unicodedata.normalize("NFKD", str(value if value is not None else "").casefold())
    return "".join(char for char in decomposed if not unicodedata.combining(char))


def course_title(name: str | None) -> str:
    """El nombre del curso sin los corchetes que añade Moodle: «Redes»."""

    return _COURSE_SUFFIX.sub("", name or "").strip()


def one_line(value: Any, limit: int = MAX_LINE_CHARS) -> str:
    """Un nombre o una descripción en una sola línea: sin HTML, sin controles, con espacios."""

    # `security` se importa aquí y no arriba: arrastra BeautifulSoup, y este módulo lo importan
    # las pantallas al arrancar (el Tab importa todas). Lo que se usa sin HTML no paga ese precio.
    from .security import html_to_text

    source = str(value if value is not None else "")
    text = html_to_text(_CONTROL.sub("", source), limit=limit)
    return _SPACES.sub(" ", _CONTROL.sub("", text)).strip()


__all__ = [
    "CAMPUS_URL",
    "MAX_LINE_CHARS",
    "course_title",
    "fold",
    "is_campus_url",
    "one_line",
]
