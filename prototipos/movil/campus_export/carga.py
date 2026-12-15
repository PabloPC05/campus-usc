"""De lo que el alumno comparte a una carga para su asistente, sin tocar la sesión.

Una carga es un diccionario JSON pequeño y explícito: qué archivos se compartieron, su
huella, el texto limpio y lo que no se ha hecho (ni red, ni credenciales, ni cookies).
Es lo que una Share Extension de iOS o una acción de Atajos entregaría al asistente.
"""

from __future__ import annotations

import hashlib
from dataclasses import dataclass
from datetime import UTC, datetime
from urllib.parse import urlsplit

from .limpieza import SecretoEnLaCarga, detectar_secretos, texto_plano

ESQUEMA = "campus-compartido/1"
MAX_ARCHIVOS = 8
MAX_CARACTERES_POR_ARCHIVO = 200_000
MAX_CARACTERES_TOTALES = 600_000
MAX_LARGO_NOMBRE = 120
INTENCIONES = ("resumir", "explicar", "comparar", "guardar")
TIPOS = ("texto", "markdown", "html", "url")


class CargaInvalida(ValueError):
    """Lo compartido no se puede convertir en una carga segura y explícita."""


@dataclass(frozen=True)
class ArchivoCompartido:
    """Un elemento que la persona eligió en la hoja de compartir."""

    nombre: str
    tipo: str
    contenido: str

    def __post_init__(self) -> None:
        nombre = self.nombre.strip()
        if not nombre or "/" in nombre or "\\" in nombre or nombre in {".", ".."}:
            raise CargaInvalida("el nombre del archivo debe ser un nombre simple, sin rutas")
        if len(nombre) > MAX_LARGO_NOMBRE:
            raise CargaInvalida(f"el nombre del archivo supera {MAX_LARGO_NOMBRE} caracteres")
        if self.tipo not in TIPOS:
            raise CargaInvalida(f"tipo no soportado: {self.tipo}. Válidos: {', '.join(TIPOS)}")
        if not self.contenido.strip():
            raise CargaInvalida(f"«{nombre}» está vacío; no hay nada que preparar")


def _validar_enlace(contenido: str) -> str:
    partes = urlsplit(contenido.strip())
    if partes.scheme != "https" or not partes.hostname:
        raise CargaInvalida("solo se aceptan enlaces https completos")
    if partes.username or partes.password:
        raise CargaInvalida(
            "el enlace lleva credenciales incrustadas; quítalas antes de compartirlo"
        )
    if len(contenido) > 2048:
        raise CargaInvalida("el enlace es demasiado largo")
    return contenido.strip()


def _huella(texto: str) -> str:
    return hashlib.sha256(texto.encode("utf-8")).hexdigest()


def construir_carga(
    archivos: list[ArchivoCompartido],
    *,
    intencion: str = "resumir",
    curso: str | None = None,
    asignatura: str | None = None,
    ahora: datetime | None = None,
) -> dict[str, object]:
    """Carga lista para el asistente. Sin red, sin sesión, sin sorpresas."""

    if not archivos:
        raise CargaInvalida("no se ha compartido ningún archivo")
    if len(archivos) > MAX_ARCHIVOS:
        raise CargaInvalida(f"como máximo {MAX_ARCHIVOS} archivos por vez")
    if intencion not in INTENCIONES:
        raise CargaInvalida(
            f"intención no soportada: {intencion}. Válidas: {', '.join(INTENCIONES)}"
        )

    preparados: list[dict[str, object]] = []
    enlaces: list[str] = []
    bloques: list[str] = []
    secretos: list[str] = []

    for archivo in archivos:
        if archivo.tipo == "url":
            enlace = _validar_enlace(archivo.contenido)
            enlaces.append(enlace)
            preparados.append({"nombre": archivo.nombre, "tipo": "url", "caracteres": len(enlace)})
            continue

        crudo = archivo.contenido
        if len(crudo) > MAX_CARACTERES_POR_ARCHIVO:
            raise CargaInvalida(
                f"«{archivo.nombre}» supera {MAX_CARACTERES_POR_ARCHIVO} caracteres; "
                "comparte solo la parte que necesitas"
            )
        secretos.extend(detectar_secretos(crudo))
        texto = texto_plano(crudo, archivo.tipo)
        if not texto:
            raise CargaInvalida(f"«{archivo.nombre}» no tiene texto legible después de limpiarlo")
        bloques.append(f"## {archivo.nombre}\n\n{texto}")
        preparados.append(
            {
                "nombre": archivo.nombre,
                "tipo": archivo.tipo,
                "caracteres": len(texto),
                "sha256": _huella(texto),
            }
        )

    if secretos:
        raise SecretoEnLaCarga(secretos)

    texto_total = "\n\n".join(bloques)
    if len(texto_total) > MAX_CARACTERES_TOTALES:
        raise CargaInvalida(
            f"entre todos los archivos suman más de {MAX_CARACTERES_TOTALES} caracteres; "
            "reduce lo compartido"
        )

    marca = ahora or datetime.now(UTC)
    return {
        "esquema": ESQUEMA,
        "creado_en": marca.astimezone(UTC).isoformat(timespec="seconds"),
        "intencion": intencion,
        "destino": "asistente",
        "curso": (curso or "").strip() or None,
        "asignatura": (asignatura or "").strip() or None,
        "archivos": preparados,
        "enlaces": enlaces,
        "texto": texto_total,
        "procedencia": {
            "via": "compartido-por-la-persona",
            "red": False,
            "sesion": False,
            "credenciales": False,
        },
        "limites": {
            "archivos": len(archivos),
            "caracteres": len(texto_total),
            "tope_caracteres": MAX_CARACTERES_TOTALES,
        },
    }


def resumen_para_pegar(carga: dict[str, object], *, limite: int = 600) -> str:
    """Texto corto para enseñar antes de enviar: qué se comparte y qué no."""

    archivos = carga.get("archivos") or []
    nombres = ", ".join(str(item.get("nombre")) for item in archivos if isinstance(item, dict))
    enlaces = carga.get("enlaces") or []
    lineas = [
        "Voy a compartir con el asistente un contenido que he elegido yo:",
        f"- Archivos: {nombres or 'ninguno'}",
        f"- Enlaces (sin abrirlos): {len(enlaces)}",
        f"- Texto total: {carga.get('limites', {}).get('caracteres', 0)} caracteres",
        "- No se envía la sesión del Campus, ni cookies, ni contraseñas.",
        "- El asistente solo recibe lo que está en esta carga.",
    ]
    texto = "\n".join(lineas)
    return texto if len(texto) <= limite else texto[: limite - 1] + "…"
