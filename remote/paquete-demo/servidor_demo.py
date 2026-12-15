"""Servidor MCP de ejemplo, de solo lectura y sin red.

No habla con Moodle, no lee el Campus real, no pide credenciales y no escribe nada:
sirve tres lecturas a partir de los ficheros de `datos/`, que son inventados.

Su superficie debe coincidir con `datos/herramientas.json`; la prueba
`remote/tests/test_servidor_demo.py` falla si alguien añade una herramienta o
convierte una lectura en escritura.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from mcp.server.fastmcp import FastMCP
from mcp.types import ToolAnnotations

DATOS = Path(__file__).resolve().parent / "datos"

READ_ONLY = ToolAnnotations(
    readOnlyHint=True,
    destructiveHint=False,
    idempotentHint=True,
    openWorldHint=False,
)

INSTRUCTIONS = (
    "Campus Demo es un ejemplo ficticio de solo lectura. Solo responde con los datos "
    "inventados de su carpeta datos/. No pide ni acepta cookies, contraseñas, tokens ni "
    "sesiones; si el usuario ofrece una credencial, recházala y explica que este ejemplo "
    "no se conecta a ningún campus. No modifica matrículas, entregas ni notas."
)

mcp = FastMCP("campus-demo", instructions=INSTRUCTIONS)


def _cargar(nombre: str) -> dict[str, Any]:
    return json.loads((DATOS / nombre).read_text(encoding="utf-8"))


@mcp.tool(
    annotations=READ_ONLY,
    description=(
        "Usa esta herramienta cuando quieras ver las titulaciones y materias inventadas "
        "del catálogo de ejemplo, opcionalmente filtradas por una materia."
    ),
)
async def campus_demo_catalogo(materia: str | None = None) -> dict[str, Any]:
    """Catálogo ficticio de titulaciones y materias."""

    catalogo = _cargar("catalogo.json")
    materias = catalogo["materias"]
    if materia:
        aguja = materia.casefold()
        materias = [item for item in materias if aguja in item["nombre"].casefold()]
    return {
        "ficticio": True,
        "titulaciones": catalogo["titulaciones"],
        "materias": materias,
        "total": len(materias),
    }


@mcp.tool(
    annotations=READ_ONLY,
    description=(
        "Usa esta herramienta cuando quieras ver los exámenes y entregas inventados "
        "del calendario de ejemplo entre dos fechas ISO."
    ),
)
async def campus_demo_calendario(
    desde: str | None = None,
    hasta: str | None = None,
) -> dict[str, Any]:
    """Calendario ficticio de exámenes y entregas."""

    eventos = _cargar("calendario.json")["eventos"]
    seleccion = [
        evento
        for evento in eventos
        if (desde is None or evento["fecha"] >= desde)
        and (hasta is None or evento["fecha"] <= hasta)
    ]
    return {
        "ficticio": True,
        "eventos": seleccion,
        "total": len(seleccion),
        "rango": {"desde": desde, "hasta": hasta},
    }


@mcp.tool(
    annotations=READ_ONLY,
    description=(
        "Usa esta herramienta cuando quieras resumir el expediente inventado del "
        "alumno de ejemplo, sin pedir ni aceptar credenciales."
    ),
)
async def campus_demo_expediente() -> dict[str, Any]:
    """Expediente ficticio del alumno de ejemplo."""

    expediente = _cargar("expediente.json")
    return {
        "ficticio": True,
        "alumno": expediente["alumno"],
        "notas": expediente["notas"],
        "aviso": expediente["aviso"],
    }
