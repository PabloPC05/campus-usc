"""Genera los datos de la fase 2 que salen del oráculo: herramientas P1 y catálogo de capacidades.

Este script es de desarrollo, no de ejecución. Habla con el código Python del repositorio (la
referencia #34), nunca con la USC, y deja en `rust/fixtures/` el JSON exacto que el servidor
Rust tiene que reproducir. Los ficheros se commitean, así que las pruebas de Rust no necesitan
Python para correr, y `pytest` del lado Python no se toca.

Qué escribe:

1. `fixtures/protocol/tools/<herramienta>.json` para las 34 herramientas P1 del ledger, con la
   entrada de `tools/list` tal cual la devuelve el oráculo: descripción, `inputSchema`,
   `outputSchema` y anotaciones. Es el mismo formato que ya usan las cuatro del piloto.
2. `fixtures/golden/student_capabilities.json` con la lista blanca de `student_capabilities.py`:
   límites de argumentos y resultado, acciones genéricas y la tabla de capacidades. El servidor
   Rust la incrusta y la usa para `call_student_read` en vez de reescribir 470 líneas a mano.

Uso (con el entorno fijado por `constraints.txt`):

    python3 rust/tools/python-oracle/make_p1_tools.py

Y para comprobar que lo commiteado sigue coincidiendo con el oráculo, sin escribir nada:

    python3 rust/tools/python-oracle/make_p1_tools.py --comprobar
"""

from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
DESTINO = RAIZ / "fixtures"

# Las 34 herramientas de la fase 2, en el orden del ledger (`docs/PARITY-LEDGER.md`, sección P1).
P1 = (
    "describe_mcp_usc",
    "auth_status",
    "list_student_capabilities",
    "call_student_read",
    "get_my_profile",
    "get_my_preferences",
    "list_course_participants",
    "list_my_groups",
    "get_my_completion",
    "list_notifications",
    "list_calendar_events",
    "list_my_badges",
    "get_private_files_info",
    "get_quiz_attempt_review",
    "get_quiz_best_grade",
    "list_upcoming_events",
    "get_work_item",
    "list_announcements",
    "list_conversations",
    "list_messages",
    "list_conversation_messages",
    "list_forums",
    "list_forum_discussions",
    "list_discussion_posts",
    "list_course_contents",
    "list_course_resources",
    "read_course_resource",
    "list_assignments",
    "get_submission_status",
    "search_message_contacts",
    "list_quizzes",
    "list_quiz_attempts",
    "get_quiz_attempt_summary",
    "search_campus_content",
)


def escribir(ruta: Path, datos: object, *, comprobar: bool) -> bool:
    texto = json.dumps(datos, ensure_ascii=False, indent=2) + "\n"
    if comprobar:
        actual = ruta.read_text(encoding="utf-8") if ruta.exists() else ""
        if actual != texto:
            print(f"desactualizado: {ruta.relative_to(REPOSITORIO)}", file=sys.stderr)
            return False
        return True
    ruta.parent.mkdir(parents=True, exist_ok=True)
    ruta.write_text(texto, encoding="utf-8")
    return True


async def main() -> int:
    comprobar = "--comprobar" in sys.argv[1:]
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import student_capabilities as capacidades
    from mcp_usc import server as servidor

    anunciadas = {herramienta.name: herramienta for herramienta in await servidor.mcp.list_tools()}
    faltan = [nombre for nombre in P1 if nombre not in anunciadas]
    if faltan:
        raise SystemExit(f"el oráculo ya no anuncia estas herramientas P1: {faltan}")

    correcto = True
    for nombre in P1:
        datos = anunciadas[nombre].model_dump(by_alias=True, exclude_none=True)
        correcto &= escribir(DESTINO / "protocol" / "tools" / f"{nombre}.json", datos, comprobar=comprobar)

    tabla = sorted(capacidades.CAPABILITIES.values(), key=lambda item: (item.category, item.function))
    catalogo = {
        "limites": {
            "max_argument_nodes": capacidades.MAX_ARGUMENT_NODES,
            "max_argument_depth": capacidades.MAX_ARGUMENT_DEPTH,
            "max_argument_string": capacidades.MAX_ARGUMENT_STRING,
            "max_argument_bytes": capacidades.MAX_ARGUMENT_BYTES,
            "max_result_bytes": capacidades.MAX_RESULT_BYTES,
        },
        "generic_actions": sorted(capacidades.GENERIC_ACTIONS),
        "capabilities": [
            {
                "function": item.function,
                "category": item.category,
                "access": item.access,
                "description": item.description,
                "consequence": item.consequence,
                "destructive": item.destructive,
            }
            for item in tabla
        ],
    }
    correcto &= escribir(DESTINO / "golden" / "student_capabilities.json", catalogo, comprobar=comprobar)

    if not correcto:
        return 1
    print(
        f"{'comprobadas' if comprobar else 'escritas'}: {len(P1)} herramientas P1 y "
        f"{len(catalogo['capabilities'])} capacidades del oráculo"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main()))
