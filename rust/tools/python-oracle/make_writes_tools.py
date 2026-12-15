"""Genera el catálogo de `campus-writes` desde `tools/list` del oráculo Python.

Este script es de desarrollo: habla con el código Python del repositorio, no con la USC, y deja
en `rust/crates/campus-writes/fixtures/herramientas.json` la copia literal de las entradas que
anuncian los dos lotes del crate. Las pruebas de Rust no necesitan Python: el JSON se commitea.

Qué entra en el catálogo, y no más:

* lote 1 — las cuatro acciones del oráculo que ya estaban portadas (finalización manual de
  actividad, auto-finalización de curso y los dos eventos personales de calendario);
* lote 2 — entrega de archivos, envío a calificación, discusión de foro y mensaje directo.

Los cuestionarios no entran: el crate los rechaza por su nombre y no se anuncian.

Uso (con el entorno fijado por `constraints.txt`):

    PYTHONPATH=mcp/src:core/src python3 rust/tools/python-oracle/make_writes_tools.py

Sale con 1 si el manifiesto no trae alguna de las herramientas esperadas: es preferible un
catálogo incompleto declarado que una herramienta inventada.
"""

from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
DESTINO = RAIZ / "crates" / "campus-writes" / "fixtures" / "herramientas.json"

LOTE_1 = (
    "preview_update_activity_completion_status_manually",
    "update_activity_completion_status_manually",
    "preview_mark_course_self_completed",
    "mark_course_self_completed",
    "preview_create_personal_calendar_event",
    "create_personal_calendar_event",
    "preview_delete_personal_calendar_event",
    "delete_personal_calendar_event",
)

LOTE_2 = (
    "preview_replace_submission_files",
    "replace_submission_files",
    "preview_submit_assignment",
    "submit_assignment",
    "preview_create_forum_discussion",
    "create_forum_discussion",
    "preview_message",
    "send_message",
)

ESPERADAS = (*LOTE_1, *LOTE_2)


def _manifiesto() -> list[dict[str, Any]]:
    from mcp_usc.manifest import build_manifest

    return asyncio.run(build_manifest())["tools"]


def catalogo(herramientas: list[dict[str, Any]]) -> dict[str, Any]:
    """Las entradas pedidas, en el orden en que las anuncia el servidor Python."""

    por_nombre = {herramienta["name"]: herramienta for herramienta in herramientas}
    faltan = [nombre for nombre in ESPERADAS if nombre not in por_nombre]
    if faltan:
        raise SystemExit(f"el manifiesto del oráculo no trae: {', '.join(faltan)}")
    seleccion = [por_nombre[nombre] for nombre in ESPERADAS]
    return {
        "herramientas": seleccion,
        "origen": {
            "inventario": "mcp_usc.manifest.build_manifest() (servidor Python de este árbol)",
            "nota": (
                "Copia literal de las 16 entradas de tools/list de los lotes 1 y 2. Si el oráculo "
                "cambia una firma, esta copia hay que regenerarla con este script, no retocarla a "
                "mano."
            ),
            "oraculo": "servidor Python campus-usc, #34 d2c58673ff52d3220eea55080fd35714eb9e3cab",
        },
    }


def main() -> int:
    herramientas = _manifiesto()
    resultado = catalogo(herramientas)
    texto = json.dumps(resultado, ensure_ascii=False, indent=2, sort_keys=False) + "\n"
    DESTINO.write_text(texto, encoding="utf-8")
    print(f"{DESTINO}: {len(resultado['herramientas'])} herramientas")
    return 0


if __name__ == "__main__":
    sys.exit(main())
