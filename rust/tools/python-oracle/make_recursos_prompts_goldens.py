"""Genera los dorados de recursos y prompts desde el oráculo Python.

Este script es de desarrollo, no de ejecución: habla con el código Python del repositorio, no con
la USC, no abre ninguna conexión y no lee ningún fichero que no sea del propio repositorio. Deja en
`rust/fixtures/protocol/` el JSON exacto que el servidor Rust tiene que reproducir. Los dorados se
commitean, así que las pruebas de Rust no necesitan Python para correr.

Qué copia, tal cual, de `mcp_usc.server.mcp`:

1. `resources/list` → `recursos/lista.json`. Las cuatro entradas del oráculo, en su orden, con su
   `uri`, `name`, `title`, `description` y `mimeType`.
2. `resources/read` de cada recurso → `recursos/cuerpos.json`. El texto que FastMCP pone en
   `contents[0].text` y el `mimeType` con el que lo sirve.
3. `prompts/list` → `prompts/lista.json`, con los argumentos que deduce pydantic del de la función.
4. `prompts/get` de una batería de casos → `prompts/casos.json`. Cada caso guarda el texto del
   mensaje, o el error con el que el oráculo rechaza los argumentos. Los casos incluyen siempre el
   de «sin argumentos», que es el que fija los valores por defecto.

Uso (con un intérprete que tenga `mcp` y `pydantic` fijados por `constraints.txt`):

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_recursos_prompts_goldens.py

El script comprueba al final que lo que acaba de copiar sigue siendo lo que el oráculo contesta; si
el oráculo cambia el orden, un título o una coma de un prompt, esto falla y obliga a mirar.
"""

from __future__ import annotations

import asyncio
import json
from pathlib import Path
from typing import Any

DESTINO = Path(__file__).resolve().parents[2] / "fixtures" / "protocol"

#: Los prompts del oráculo, en el orden en que los devuelve `prompts/list`.
PROMPTS = (
    "daily_briefing",
    "exam_planning",
    "assignment_review",
    "prepare_assignment_submission",
)

#: Los recursos **que el piloto sirve**. Los otros dos del oráculo (`usc://about` y
#: `usc://compatibility`) se quedan fuera a propósito y la razón está escrita en
#: `rust/docs/RECURSOS-PROMPTS.md`: sus cuerpos afirman que el servidor tiene 100 herramientas y
#: que su SDK es `mcp-python`, y en el piloto eso sería mentira. La lista completa del oráculo se
#: copia igualmente en `recursos/lista.json` para que el contrato se pueda comparar entero.
RECURSOS_SERVIDOS = ("usc://safety", "usc://workflows")

#: La batería de casos de `prompts/get`. El primero de cada prompt va sin argumentos, para fijar
#: los valores por defecto; los demás cubren los límites y cada rama de validación.
CASOS: tuple[tuple[str, str, dict[str, Any]], ...] = (
    ("daily_briefing", "sin argumentos: siete días y sin archivados", {}),
    ("daily_briefing", "un solo día", {"days": 1}),
    ("daily_briefing", "el máximo permitido, noventa días", {"days": 90}),
    ("daily_briefing", "treinta días y con archivados", {"days": 30, "include_archived": True}),
    ("daily_briefing", "solo el archivado explícito", {"include_archived": True}),
    ("daily_briefing", "cero días no está permitido", {"days": 0}),
    ("daily_briefing", "noventa y un días no está permitido", {"days": 91}),
    ("daily_briefing", "un entero en texto se acepta, como en pydantic", {"days": "7"}),
    ("exam_planning", "un curso académico normal", {"academic_year": "2025/2026"}),
    ("exam_planning", "los espacios de los extremos se recortan", {"academic_year": " 2024/2025 "}),
    ("exam_planning", "falta el curso académico", {}),
    ("exam_planning", "los dos años no son consecutivos", {"academic_year": "2025/2027"}),
    ("exam_planning", "el separador no es una barra", {"academic_year": "2025-2026"}),
    ("exam_planning", "el siglo tiene que ser veinte", {"academic_year": "1999/2000"}),
    ("assignment_review", "sin argumentos: todas las asignaturas y sesenta días", {}),
    ("assignment_review", "una asignatura concreta", {"course_query": "Álgebra"}),
    (
        "assignment_review",
        "los espacios de los extremos se recortan y el texto va entrecomillado",
        {"course_query": "  Cálculo II  "},
    ),
    ("assignment_review", "cinco días", {"days": 5}),
    ("assignment_review", "cero días no está permitido", {"days": 0}),
    (
        "assignment_review",
        "más de doscientos caracteres no está permitido",
        {"course_query": "x" * 201},
    ),
    (
        "assignment_review",
        "doscientos caracteres justos sí están permitidos",
        {"course_query": "z" * 200},
    ),
    ("prepare_assignment_submission", "solo el identificador: cambio por defecto", {"assignment_id": 42}),
    (
        "prepare_assignment_submission",
        "un cambio escrito por el usuario va entrecomillado como dato literal",
        {"assignment_id": 7, "intended_change": "subir el PDF definitivo"},
    ),
    (
        "prepare_assignment_submission",
        "las comillas y los saltos de línea del usuario se escapan como JSON",
        {"assignment_id": 7, "intended_change": 'cambiar "esto"\ny aquello'},
    ),
    ("prepare_assignment_submission", "falta el identificador", {}),
    (
        "prepare_assignment_submission",
        "el identificador tiene que ser positivo",
        {"assignment_id": 0},
    ),
    (
        "prepare_assignment_submission",
        "un cambio en blanco no vale",
        {"assignment_id": 7, "intended_change": "   "},
    ),
    (
        "prepare_assignment_submission",
        "más de dos mil caracteres no vale",
        {"assignment_id": 7, "intended_change": "x" * 2_001},
    ),
)


def volcar(item: Any) -> dict[str, Any]:
    """La entrada tal y como la serializa `manifest.py`: sin campos nulos."""

    return item.model_dump(mode="json", by_alias=True, exclude_none=True)


async def texto_del_prompt(mcp: Any, nombre: str, argumentos: dict[str, Any]) -> tuple[str | None, str | None]:
    """Devuelve `(texto, error)`: exactamente uno de los dos.

    El error se guarda sin el prefijo `Error rendering prompt <nombre>: ` que añade FastMCP al
    envolverlo, porque el mensaje que el piloto tiene que reproducir es el del dominio: el de
    `core/src/campus_usc_core/experience.py`.
    """

    try:
        resultado = await mcp.get_prompt(nombre, argumentos)
    except Exception as error:  # noqa: BLE001 - se copia el mensaje, sea cual sea
        mensaje = str(error)
        prefijo = f"Error rendering prompt {nombre}: "
        return None, mensaje.removeprefix(prefijo)
    assert len(resultado.messages) == 1, "el oráculo devuelve un solo mensaje"
    mensaje = resultado.messages[0]
    assert mensaje.role == "user", "el oráculo devuelve el mensaje como del usuario"
    return mensaje.content.text, None


async def principal() -> None:
    from mcp_usc.server import mcp

    (DESTINO / "recursos").mkdir(parents=True, exist_ok=True)
    (DESTINO / "prompts").mkdir(parents=True, exist_ok=True)

    recursos = [volcar(recurso) for recurso in await mcp.list_resources()]
    prompts = [volcar(prompt) for prompt in await mcp.list_prompts()]

    # El orden del oráculo es el contrato: si cambia, esto falla en vez de reordenar en silencio.
    assert [recurso["uri"] for recurso in recursos] == [
        "usc://about",
        "usc://safety",
        "usc://compatibility",
        "usc://workflows",
    ], "el oráculo ha cambiado la lista de recursos"
    assert [prompt["name"] for prompt in prompts] == list(PROMPTS), (
        "el oráculo ha cambiado la lista de prompts"
    )

    cuerpos: dict[str, dict[str, str]] = {}
    for recurso in recursos:
        if recurso["uri"] not in RECURSOS_SERVIDOS:
            continue
        partes = list(await mcp.read_resource(recurso["uri"]))
        assert len(partes) == 1, "el oráculo devuelve un solo bloque de contenido"
        parte = partes[0]
        assert isinstance(parte.content, str), "el recurso es texto, no binario"
        assert parte.mime_type == recurso["mimeType"], (
            f"{recurso['uri']} anuncia un mime type y sirve otro"
        )
        cuerpos[recurso["uri"]] = {"mimeType": parte.mime_type, "texto": parte.content}

    casos: list[dict[str, Any]] = []
    for nombre, descripcion, argumentos in CASOS:
        texto, error = await texto_del_prompt(mcp, nombre, argumentos)
        caso: dict[str, Any] = {
            "prompt": nombre,
            "caso": descripcion,
            "argumentos": argumentos,
        }
        if texto is not None:
            caso["texto"] = texto
        else:
            caso["error"] = error
        casos.append(caso)

    ficheros = {
        DESTINO / "recursos" / "lista.json": recursos,
        DESTINO / "recursos" / "cuerpos.json": cuerpos,
        DESTINO / "prompts" / "lista.json": prompts,
        DESTINO / "prompts" / "casos.json": casos,
    }
    for ruta, contenido in ficheros.items():
        ruta.write_text(
            json.dumps(contenido, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        print(f"escrito {ruta.relative_to(DESTINO.parents[2])}")

    print(
        f"\n{len(recursos)} recursos en el oráculo, {len(RECURSOS_SERVIDOS)} servidos por el piloto; "
        f"{len(prompts)} prompts y {len(casos)} casos."
    )
    for nombre in PROMPTS:
        aciertos = sum(1 for caso in casos if caso["prompt"] == nombre and "texto" in caso)
        fallos = sum(1 for caso in casos if caso["prompt"] == nombre and "error" in caso)
        print(f"  {nombre}: {aciertos} casos con texto, {fallos} con error")


if __name__ == "__main__":
    asyncio.run(principal())
