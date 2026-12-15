"""Genera los dorados de las superficies de recursos, prompts y catálogo del oráculo Python.

Mismo trato que `make_p1_goldens.py`, pero para lo que no es una lectura del Campus:

- la lista de recursos MCP tal cual la anuncia `list_resources()` (nombre, título, URI,
  descripción y `mimeType`), y el contenido exacto de cada uno de los cuatro;
- la lista de prompts tal cual la anuncia `list_prompts()` (nombre, título, descripción y
  argumentos), y el texto completo que el servidor devuelve al pedir cada prompt, incluidos los
  errores de validación de `experience.py` y los del propio SDK;
- `describe_mcp_usc` y `list_student_capabilities`, con el texto que el servidor pondría en
  `content[0].text`.

El catálogo de capacidades necesita un Campus detrás, así que aquí se monta el mismo Campus de
mentira de `make_p1_goldens.py`: un gateway con respuestas fijas, sin red y sin cuenta. Hay dos
variantes, porque la disponibilidad del token es un dato distinto en cada motor: con token REST
(la lista de `site_info`) y con sesión HTTP, donde el oráculo no puede saberla y devuelve `null`.

Uso:

    python3 rust/tools/python-oracle/make_recursos_goldens.py

Y para comprobar que lo commiteado sigue coincidiendo con el oráculo, sin escribir nada:

    python3 rust/tools/python-oracle/make_recursos_goldens.py --comprobar
"""

from __future__ import annotations

import asyncio
import json
import logging
import sys
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures"

USER_ID = 4242

# Una URI que el servidor no conoce: la lectura tiene que fallar con su texto, no en silencio.
URI_DESCONOCIDA = "usc://no-existe"

# Las funciones que el token del Campus de mentira declara habilitadas. Son las mismas que usa
# `make_p1_goldens.py` para las lecturas P1, más `core_webservice_get_site_info`, que es la que el
# propio transporte necesita.
FUNCIONES_DEL_TOKEN = (
    "core_webservice_get_site_info",
    "core_user_get_users_by_field",
    "core_user_get_user_preferences",
    "core_enrol_get_enrolled_users",
    "core_group_get_course_user_groups",
    "core_completion_get_activities_completion_status",
    "core_completion_get_course_completion_status",
    "message_popup_get_popup_notifications",
    "core_badges_get_user_badges",
    "core_user_get_private_files_info",
    "mod_quiz_get_attempt_review",
    "mod_quiz_get_user_best_grade",
    "mod_assign_get_assignments",
    "mod_quiz_get_quizzes_by_courses",
    "mod_quiz_get_user_attempts",
)

SITIO = {
    "sitename": "Campus Virtual <b>USC</b>",
    "username": "alumno.sintetico",
    "fullname": "Alumno Sintético",
    "userid": USER_ID,
    "release": "4.5",
    "uploadfiles": 1,
    "functions": [{"name": nombre, "version": "4.5"} for nombre in FUNCIONES_DEL_TOKEN],
}

# Los casos de `list_student_capabilities`: nombre, argumentos y si el gateway finge ser el de
# sesión HTTP (sin lista de funciones del token).
CASOS_CAPACIDADES: tuple[tuple[str, dict[str, Any], bool], ...] = (
    ("catalogo_completo", {}, True),
    ("catalogo_por_categoria", {"category": "grades_and_completion"}, True),
    ("catalogo_categoria_y_acceso", {"category": "account", "access": "read"}, True),
    ("catalogo_solo_acciones", {"access": "action"}, True),
    ("catalogo_solo_disponibles", {"available_only": True}, True),
    ("catalogo_sin_token", {"category": "account"}, False),
    ("catalogo_categoria_desconocida", {"category": "quizzes"}, True),
    ("catalogo_acceso_invalido", {"access": "write"}, True),
    # La cadena vacía es un valor, no un «no lo dijo»: el oráculo la rechaza y el envoltorio del
    # registro tiene que dejar que la rechace, en vez de devolver el catálogo entero.
    ("catalogo_categoria_vacia", {"category": ""}, True),
    ("catalogo_acceso_vacio", {"access": ""}, True),
)

# Los casos de los cuatro prompts. Se piden como los pide un cliente MCP, para que el dorado
# recoja también el texto que añade el SDK cuando el argumento no vale.
CASOS_PROMPTS: tuple[tuple[str, dict[str, Any]], ...] = (
    ("daily_briefing", {}),
    ("daily_briefing", {"days": 3, "include_archived": True}),
    ("daily_briefing", {"days": 90}),
    ("daily_briefing", {"days": 0}),
    ("daily_briefing", {"days": 91}),
    ("exam_planning", {"academic_year": "2024/2025"}),
    ("exam_planning", {"academic_year": "2024/2026"}),
    ("exam_planning", {}),
    ("assignment_review", {}),
    ("assignment_review", {"course_query": "  Cálculo I  ", "days": 30}),
    ("assignment_review", {"course_query": "x" * 201}),
    ("prepare_assignment_submission", {"assignment_id": 12}),
    (
        "prepare_assignment_submission",
        {"assignment_id": 12, "intended_change": 'subir el PDF "final" \n'},
    ),
    ("prepare_assignment_submission", {"assignment_id": 0}),
    ("prepare_assignment_submission", {"assignment_id": 12, "intended_change": "   "}),
    (
        "prepare_assignment_submission",
        {"assignment_id": 12, "intended_change": "x" * 2001},
    ),
    ("prepare_assignment_submission", {}),
    ("no_existe", {}),
)


class GatewayFalso:
    """Lo que el servicio del oráculo necesita del Campus, con respuestas fijas."""

    def __init__(self, con_token: bool) -> None:
        self._con_token = con_token

    async def status(self) -> dict[str, Any]:
        return {
            "authenticated": True,
            "method": "moodle_webservice" if self._con_token else "moodle_http_session",
            "site_name": "Campus Virtual USC",
            "user_name": "Alumno Sintético",
            "user_id": USER_ID,
        }

    async def verify_status(self) -> dict[str, Any]:
        return await self.status()

    async def account_identity(self) -> int:
        return USER_ID

    async def available_functions(self) -> set[str] | None:
        if not self._con_token:
            return None
        return set(FUNCIONES_DEL_TOKEN)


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


def volcado(item: Any) -> dict[str, Any]:
    """El mismo `model_dump` que usa `mcp_usc.manifest`: alias y sin campos nulos."""

    return item.model_dump(mode="json", by_alias=True, exclude_none=True)


async def main() -> int:
    comprobar = "--comprobar" in sys.argv[1:]
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    # El SDK registra cada prompt en el log cuando falla; el dorado no necesita ese ruido.
    logging.disable(logging.CRITICAL)

    from campus_usc_core import __version__
    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    recursos = [volcado(item) for item in await servidor.mcp.list_resources()]
    prompts = [volcado(item) for item in await servidor.mcp.list_prompts()]
    lecturas = []
    for recurso in [
        *recursos,
        {"uri": URI_DESCONOCIDA, "name": "", "mimeType": "", "description": "", "title": ""},
    ]:
        try:
            leido = await servidor.mcp.read_resource(recurso["uri"])
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            lecturas.append(
                {
                    "uri": recurso["uri"],
                    "mime_type": recurso["mimeType"],
                    "texto": str(error),
                    "es_error": True,
                }
            )
            continue
        lecturas.append(
            {
                "uri": recurso["uri"],
                "mime_type": recurso["mimeType"],
                "texto": leido[0].content,
                "es_error": False,
            }
        )

    prompt_render: list[dict[str, Any]] = []
    for nombre, argumentos in CASOS_PROMPTS:
        try:
            resultado = await servidor.mcp.get_prompt(nombre, argumentos)
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            prompt_render.append(
                {
                    "nombre": nombre,
                    "argumentos": argumentos,
                    "texto": str(error),
                    "es_error": True,
                }
            )
            continue
        prompt_render.append(
            {
                "nombre": nombre,
                "argumentos": argumentos,
                "texto": resultado.messages[0].content.text,
                "es_error": False,
            }
        )

    casos: list[dict[str, Any]] = [
        {
            "nombre": "descripcion",
            "herramienta": "describe_mcp_usc",
            "motor": "rest",
            "argumentos": {},
            "texto": json.dumps(servidor.project_overview(), ensure_ascii=False, indent=2),
            "es_error": False,
        }
    ]
    for nombre, argumentos, con_token in CASOS_CAPACIDADES:
        servicio_py.create_campus_gateway = lambda _settings=None, con_token=con_token: (
            GatewayFalso(con_token)
        )
        motor = "rest" if con_token else "sesion"
        try:
            resultado = await servidor.list_student_capabilities(**argumentos)
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            casos.append(
                {
                    "nombre": nombre,
                    "herramienta": "list_student_capabilities",
                    "motor": motor,
                    "argumentos": argumentos,
                    "texto": f"Error executing tool list_student_capabilities: {error}",
                    "es_error": True,
                }
            )
            continue
        casos.append(
            {
                "nombre": nombre,
                "herramienta": "list_student_capabilities",
                "motor": motor,
                "argumentos": argumentos,
                "texto": json.dumps(resultado, ensure_ascii=False, indent=2),
                "es_error": False,
            }
        )

    dorado = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_recursos_goldens.py. Los textos salen de "
            "list_resources(), list_prompts(), de la lectura de cada recurso y del servidor con "
            "un Campus de mentira. No se ha hablado con la USC."
        ),
        "version": __version__,
        "usuario": USER_ID,
        "funciones_del_token": list(FUNCIONES_DEL_TOKEN),
        "superficie": {"resources": recursos, "prompts": prompts},
        "recursos": lecturas,
        "prompts_render": prompt_render,
        "casos": casos,
    }
    destino = FIXTURES / "golden" / "recursos_cases.json"
    if not escribir(destino, dorado, comprobar=comprobar):
        return 1
    print(
        f"{'comprobado' if comprobar else 'escrito'}: {len(recursos)} recursos, "
        f"{len(prompts)} prompts, {len(prompt_render)} textos de prompt y {len(casos)} casos "
        f"en {destino.relative_to(REPOSITORIO)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main()))
