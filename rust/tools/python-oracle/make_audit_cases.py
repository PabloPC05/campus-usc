"""Genera los dorados **de la auditoría** desde el oráculo Python del repositorio.

No es un generador del producto: `make_golden.py` es el del producto y no se toca. Este escribe
`rust/fixtures/golden/auditoria_cases.json`, un juego de casos que **no** está en
`pilot_cases.json`, elegido por la auditoría para buscar bordes que el juego del producto no
toca (archivados con tipos raros, curso inexistente, límites 0 y 366, notas negativas, nombres
vacíos, acentos, escalas pequeñas).

Habla con el código Python del repositorio, no con la USC: el gateway es falso y los payloads son
las fixtures sintéticas del propio repositorio. No hace red, no lee credenciales y no escribe
fuera de `rust/fixtures/golden/`.

Uso, desde la raíz del repositorio y con el entorno de `constraints.txt`:

    python rust/tools/python-oracle/make_audit_cases.py
"""

from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path
from typing import Any

AQUI = Path(__file__).resolve().parent
sys.path.insert(0, str(AQUI))

import make_golden  # noqa: E402 - reutiliza el gateway falso y el reloj congelado

RAIZ = make_golden.RAIZ
REPOSITORIO = make_golden.REPOSITORIO
DESTINO = RAIZ / "fixtures" / "golden" / "auditoria_cases.json"


def casos() -> list[dict[str, Any]]:
    """Los casos de la auditoría, con nombre propio y sin repetir los del producto."""
    return [
        # --- list_courses: qué cuenta como «archivado» cuando el valor no es un booleano.
        {"herramienta": "list_courses", "argumentos": {"include_archived": "0"}},
        {"herramienta": "list_courses", "argumentos": {"include_archived": []}},
        {"herramienta": "list_courses", "argumentos": {"include_archived": 0}},
        {"herramienta": "list_courses", "argumentos": {"include_archived": None}},
        {"herramienta": "list_courses", "argumentos": {"include_archived": "no"}},
        # --- list_pending_work: los dos extremos de la ventana y un curso que no existe.
        {"herramienta": "list_pending_work", "argumentos": {"days": 1}},
        {"herramienta": "list_pending_work", "argumentos": {"days": 366}},
        {"herramienta": "list_pending_work", "argumentos": {"days": 367}},
        {"herramienta": "list_pending_work", "argumentos": {"limit": 0}},
        {"herramienta": "list_pending_work", "argumentos": {"course_ids": []}},
        {"herramienta": "list_pending_work", "argumentos": {"course_ids": [999_999]}},
        {
            "herramienta": "list_pending_work",
            "argumentos": {"course_ids": [101, 102], "days": 60, "include_overdue": True},
        },
        {"herramienta": "list_pending_work", "argumentos": {"include_overdue": 0}},
        # --- get_my_grades: un curso que no está y uno imposible.
        {"herramienta": "get_my_grades", "argumentos": {"course_id": 999_999}},
        {"herramienta": "get_my_grades", "argumentos": {"course_id": -5}},
        {"herramienta": "get_my_grades", "argumentos": {"course_id": None}},
        # --- simulate_grade: nombres, pesos y escalas en los bordes.
        {"herramienta": "simulate_grade", "argumentos": {"parts": [{"name": "A", "grade": 5}]}},
        {
            "herramienta": "simulate_grade",
            "argumentos": {"parts": [{"name": "", "weight": 100}]},
        },
        {"herramienta": "simulate_grade", "argumentos": {"parts": [{"weight": 100}]}},
        {
            "herramienta": "simulate_grade",
            "argumentos": {
                "parts": [
                    {"name": "Enxeñaría de Requisitos", "weight": 30, "grade": 8.5},
                    {"name": "Programación", "weight": 70, "grade": 6},
                ]
            },
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {"parts": [{"name": "A", "weight": 100, "grade": -1}]},
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {"parts": [{"name": "A", "weight": 100, "grade": 0.5}], "scale": 1},
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {"parts": [{"name": "A", "weight": 100}], "target": -1},
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {"parts": [{"name": "A", "weight": 100}], "decimals": -1},
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {
                "parts": [
                    {"name": "Teoría", "weight": "33,3", "grade": "6,7"},
                    {"name": "B", "weight": 66.7},
                ],
                "decimals": 3,
            },
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {
                "parts": [
                    {"name": "Doblada", "weight": 50},
                    {"name": " doblada ", "weight": 50},
                ]
            },
        },
        {
            "herramienta": "simulate_grade",
            "argumentos": {"parts": [{"name": "A", "weight": 100, "grade": 5}], "target": 11},
        },
        # --- Controles del hallazgo de `course_ids: []`: con `null` y con una lista con algo, los
        # dos lados tienen que coincidir. Si estos fallaran, el problema no sería el caso vacío.
        {"herramienta": "list_pending_work", "argumentos": {"course_ids": None}},
        {
            "herramienta": "list_pending_work",
            "argumentos": {"course_ids": [101], "limit": 1},
        },
    ]


async def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    falso = make_golden.GatewayFalso()
    servicio_py.create_campus_gateway = lambda _settings=None: falso

    async def invocar(herramienta: str, argumentos: dict[str, Any]) -> Any:
        if herramienta == "simulate_grade":
            return await servidor.simulate_grade(**argumentos)
        if herramienta == "list_courses":
            return await servidor.list_courses(**argumentos)
        if herramienta == "list_pending_work":
            return await servidor.list_pending_work(**argumentos)
        if herramienta == "get_my_grades":
            return await servidor.get_my_grades(**argumentos)
        raise AssertionError(herramienta)

    registrados: list[dict[str, Any]] = []
    for indice, caso in enumerate(casos(), start=1):
        herramienta = caso["herramienta"]
        argumentos = caso["argumentos"]
        nombre = f"auditoria_{indice:02d}_{herramienta}"
        try:
            with make_golden.RelojFalso(servicio_py):
                resultado = await invocar(herramienta, argumentos)
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            registrados.append(
                {
                    "nombre": nombre,
                    "herramienta": herramienta,
                    "argumentos": argumentos,
                    "texto": f"Error executing tool {herramienta}: {error}",
                    "es_error": True,
                }
            )
            continue
        registrados.append(
            {
                "nombre": nombre,
                "herramienta": herramienta,
                "argumentos": argumentos,
                "texto": make_golden.texto_de(resultado),
                "es_error": False,
            }
        )

    documento = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_audit_cases.py",
        "ahora": make_golden.AHORA,
        "proposito": (
            "Casos de la auditoría independiente: bordes que pilot_cases.json no toca. "
            "Mismo transporte sintético y mismo reloj que el juego del producto."
        ),
        "casos": registrados,
    }
    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text(json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    aciertos = sum(1 for caso in registrados if not caso["es_error"])
    con_error = len(registrados) - aciertos
    print(
        f"escritos {len(registrados)} casos en {DESTINO.relative_to(RAIZ)} "
        f"({aciertos} con resultado, {con_error} con error)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main()))
