"""De HTML o Markdown a texto legible, y una guarda contra secretos compartidos por error.

Un alumno puede compartir sin querer una página guardada con su cookie de sesión
dentro. La guarda no intenta adivinar quién es: rechaza la carga entera y lo explica
sin repetir el valor encontrado, porque el mensaje de error también acaba en un chat.
"""

from __future__ import annotations

import re
from html.parser import HTMLParser

# Nombres y formas que aparecen cuando se guarda una página del Campus con la sesión
# dentro: cookies de Moodle/SimpleSAML, cabeceras de autorización y JWT.
_PATRONES_SECRETO: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("cookie de Moodle", re.compile(r"\bMoodleSession\s*=", re.IGNORECASE)),
    ("cookie de SimpleSAML", re.compile(r"\bSimpleSAMLSessionID\s*=", re.IGNORECASE)),
    ("cookie de PHP", re.compile(r"\bPHPSESSID\s*=", re.IGNORECASE)),
    ("sesión de la USC", re.compile(r"\bSESS(?:ID|KEY)\s*=\s*[A-Za-z0-9]{8,}", re.IGNORECASE)),
    ("cabecera de autorización", re.compile(r"\bAuthorization\s*:\s*\S", re.IGNORECASE)),
    ("token de portador", re.compile(r"\bBearer\s+[A-Za-z0-9._~+/-]{16,}")),
    ("token JWT", re.compile(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}")),
    ("contraseña en claro", re.compile(r"\b(?:password|contrasena|contraseña)\s*[=:]\s*\S+", re.I)),
)

_ESPACIOS = re.compile(r"[ \t\u00a0]+")
_SALTOS = re.compile(r"\n{3,}")
_BLOQUES_SIN_TEXTO = ("script", "style", "noscript", "template")


class SecretoEnLaCarga(ValueError):
    """El archivo compartido contiene algo que parece una credencial o una sesión."""

    def __init__(self, clases: list[str]) -> None:
        self.clases = clases
        detalle = ", ".join(sorted(set(clases)))
        super().__init__(
            "El archivo compartido parece incluir una sesión o una credencial "
            f"({detalle}). No se ha preparado nada: vuelve a compartir solo el documento, "
            "sin guardar la página desde el navegador."
        )


def detectar_secretos(texto: str) -> list[str]:
    """Clases de secreto encontradas. Nunca devuelve el valor, solo la clase."""

    encontradas: list[str] = []
    for clase, patron in _PATRONES_SECRETO:
        if patron.search(texto):
            encontradas.append(clase)
    return encontradas


class _ExtractorTexto(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self._piezas: list[str] = []
        self._ocultos = 0

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag in _BLOQUES_SIN_TEXTO:
            self._ocultos += 1
        elif tag in {"p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6"}:
            self._piezas.append("\n")

    def handle_endtag(self, tag: str) -> None:
        if tag in _BLOQUES_SIN_TEXTO and self._ocultos:
            self._ocultos -= 1

    def handle_data(self, data: str) -> None:
        if not self._ocultos:
            self._piezas.append(data)

    def texto(self) -> str:
        return "".join(self._piezas)


def _normalizar(texto: str) -> str:
    lineas = [
        _ESPACIOS.sub(" ", linea).strip() for linea in texto.replace("\r\n", "\n").split("\n")
    ]
    return _SALTOS.sub("\n\n", "\n".join(lineas)).strip()


def texto_plano(contenido: str, tipo: str) -> str:
    """Texto legible para el asistente según el tipo que declaró la hoja de compartir."""

    if tipo == "html":
        extractor = _ExtractorTexto()
        extractor.feed(contenido)
        extractor.close()
        return _normalizar(extractor.texto())
    if tipo in {"texto", "markdown"}:
        return _normalizar(contenido)
    raise ValueError(f"tipo de archivo no soportado en el prototipo: {tipo}")
