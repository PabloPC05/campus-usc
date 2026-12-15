"""Pruebas del servidor de ejemplo: solo lee, usa fixtures y coincide con su superficie."""

from __future__ import annotations

import asyncio
import json
from pathlib import Path

import pytest

pytest.importorskip("mcp")

import servidor_demo

PAQUETE = Path(__file__).resolve().parents[1] / "paquete-demo"


def _declaradas() -> list[dict[str, object]]:
    datos = json.loads((PAQUETE / "datos" / "herramientas.json").read_text(encoding="utf-8"))
    return datos["herramientas"]


def test_la_superficie_del_servidor_coincide_con_la_declarada() -> None:
    herramientas = asyncio.run(servidor_demo.mcp.list_tools())

    assert {herramienta.name for herramienta in herramientas} == {
        declarada["nombre"] for declarada in _declaradas()
    }
    for herramienta in herramientas:
        assert herramienta.annotations is not None
        assert herramienta.annotations.readOnlyHint is True
        assert herramienta.annotations.destructiveHint is False
        assert herramienta.annotations.openWorldHint is False


def test_el_catalogo_filtra_por_materia() -> None:
    datos = asyncio.run(servidor_demo.campus_demo_catalogo("Programación"))

    assert datos["ficticio"] is True
    assert datos["total"] == 1
    assert datos["materias"][0]["id"] == "demo-materia-programacion"


def test_el_calendario_filtra_por_fechas() -> None:
    datos = asyncio.run(servidor_demo.campus_demo_calendario("2026-12-15", "2026-12-21"))

    assert datos["total"] == 2
    assert {evento["fecha"] for evento in datos["eventos"]} == {"2026-12-16", "2026-12-18"}


def test_el_expediente_es_ficticio() -> None:
    datos = asyncio.run(servidor_demo.campus_demo_expediente())

    assert datos["ficticio"] is True
    assert datos["alumno"]["id"] == "demo-000"
    assert "no son reales" in datos["aviso"]


def test_ni_el_servidor_ni_los_datos_mencionan_el_campus_real() -> None:
    fuente = Path(servidor_demo.__file__).read_text(encoding="utf-8")

    assert "cv.usc.es" not in fuente
    assert "usc.es" not in fuente
    for ruta in (PAQUETE / "datos").glob("*.json"):
        assert "usc.es" not in ruta.read_text(encoding="utf-8")
