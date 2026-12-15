"""Genera los dorados diferenciales de las lecturas P1 desde el oráculo Python.

Mismo trato que `make_golden.py` con las cuatro del piloto: se ejecuta el código Python del
repositorio con un Campus de mentira, se guarda el JSON exacto y el texto que el servidor pone en
`content[0].text`, y las pruebas de Rust comparan byte a byte sin necesitar Python.

Lo que hace distinto a `make_golden.py`:

- el Campus de mentira se define aquí, con las mismas respuestas que sirve el Moodle ficticio de
  `campus-auth/tests/soporte/servidor.rs`, y se guardan en `fixtures/moodle/<funcion>.json` para
  que las dos partes lean el mismo fichero;
- cubre las diecisiete lecturas P1 de la primera tanda, incluidas las que fallan cerradas y los
  errores de validación, porque «no falla» también es contrato;
- no arranca ningún servidor: llama al servicio del oráculo con el gateway falso inyectado.

Uso (con el entorno fijado por `constraints.txt`):

    python3 rust/tools/python-oracle/make_p1_goldens.py
"""

from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures"

USER_ID = 4242

# --------------------------------------------------------------------------------------------
# Las respuestas del Campus de mentira. Son las mismas que sirve el servidor de bucle local de
# las pruebas de Rust, y llevan ruido a propósito: HTML en los nombres, `0` donde no hay fecha,
# un `wstoken` colado en un objeto de Moodle para comprobar que el saneado lo tira.
# --------------------------------------------------------------------------------------------

SITIO = {
    "sitename": "Campus Virtual <b>USC</b>",
    "username": "alumno.sintetico",
    "fullname": "Alumno Sintético",
    "userid": USER_ID,
    "release": "4.5",
    "uploadfiles": 1,
    "functions": [
        {"name": "core_webservice_get_site_info", "version": "4.5"},
        {"name": "core_user_get_users_by_field", "version": "4.5"},
        {"name": "core_user_get_user_preferences", "version": "4.5"},
        {"name": "core_enrol_get_enrolled_users", "version": "4.5"},
        {"name": "core_group_get_course_user_groups", "version": "4.5"},
        {"name": "core_completion_get_activities_completion_status", "version": "4.5"},
        {"name": "core_completion_get_course_completion_status", "version": "4.5"},
        {"name": "message_popup_get_popup_notifications", "version": "4.5"},
        {"name": "core_badges_get_user_badges", "version": "4.5"},
        {"name": "core_user_get_private_files_info", "version": "4.5"},
        {"name": "mod_quiz_get_attempt_review", "version": "4.5"},
        {"name": "mod_quiz_get_user_best_grade", "version": "4.5"},
        {"name": "mod_assign_get_assignments", "version": "4.5"},
        {"name": "mod_quiz_get_quizzes_by_courses", "version": "4.5"},
        {"name": "mod_quiz_get_user_attempts", "version": "4.5"},
    ],
}

RESPUESTAS: dict[str, Any] = {
    "core_webservice_get_site_info": SITIO,
    "core_user_get_users_by_field": [
        {
            "id": USER_ID,
            "username": "alumno.sintetico",
            "fullname": "Alumno <b>Sintético</b>",
            "email": "alumno@usc.gal",
            "wstoken": "no-debe-salir",
        }
    ],
    "core_user_get_user_preferences": {
        "preferences": [
            {"name": "auth_forcepasswordchange", "value": "0"},
            {"name": "calendar_weekend", "value": "1"},
        ]
    },
    "core_enrol_get_enrolled_users": [
        {
            "id": 7,
            "fullname": "Otra Persona",
            "roles": [{"roleid": 5, "name": "Estudiante", "shortname": "student"}],
        }
    ],
    "core_group_get_course_user_groups": {"groups": [{"id": 3, "name": "Grupo A"}], "warnings": []},
    "core_completion_get_activities_completion_status": {
        "statuses": [{"cmid": 11, "modname": "assign", "state": 1}],
        "warnings": [],
    },
    "core_completion_get_course_completion_status": {
        "completionstatus": {"completed": False, "aggregation": 1},
        "warnings": [],
    },
    "message_popup_get_popup_notifications": {
        "notifications": [
            {"id": 1, "read": False, "subject": "Aviso <i>1</i>", "shortenedsubject": "Aviso 1"},
            {"id": 2, "read": True, "subject": "Leído", "shortenedsubject": "Leído"},
        ]
    },
    "core_badges_get_user_badges": {
        "badges": [{"id": 5, "name": "Puntual", "description": "<p>Sin retrasos</p>"}],
        "warnings": [],
    },
    "core_user_get_private_files_info": {"filecount": 3, "filesize": 1024, "filesizelimit": 2048},
    "mod_quiz_get_attempt_review": {
        "questions": [{"slot": 1, "html": "<p>Enunciado</p>", "status": "Correcto"}],
        "warnings": [],
    },
    "mod_quiz_get_user_best_grade": {"hasgrade": True, "grade": "7.50000"},
    "mod_assign_get_assignments": {
        "courses": [
            {
                "id": 9,
                "fullname": "Cálculo <b>I</b>",
                "shortname": "CALC1",
                "assignments": [
                    {
                        "id": 1,
                        "name": "Hoja 1",
                        "intro": "<p>Hazla</p>",
                        "duedate": 1765000000,
                        "nosubmissions": 0,
                        "wstoken": "no-debe-salir",
                    }
                ],
            }
        ],
        "warnings": [
            {
                "item": "Hoja 1",
                "itemid": 1,
                "warningcode": "x",
                "message": "<b>ojo</b>",
            }
        ],
    },
    "mod_quiz_get_quizzes_by_courses": {
        "quizzes": [
            {
                "id": 4,
                "course": 9,
                "coursemodule": 33,
                "name": "Cuestionario <b>1</b>",
                "intro": "<p>Dos intentos</p>",
                "timeopen": 0,
                "timeclose": 1765000000,
                "timelimit": 1800,
                "attempts": 2,
                "preferredbehaviour": "deferredfeedback",
                "browsersecurity": "-",
            }
        ],
        "warnings": [],
    },
    "mod_quiz_get_user_attempts": {
        "attempts": [
            {
                "id": 8,
                "quiz": 4,
                "userid": USER_ID,
                "attempt": 1,
                "state": "finished",
                "timestart": 1765000000,
                "timefinish": 1765000900,
                "timemodified": 1765000900,
                "timecheckstate": 0,
                "sumgrades": 7.5,
            }
        ],
        "warnings": [],
    },
}

# Los casos: nombre, herramienta y argumentos con los que se invoca igual en Python y en Rust.
CASOS: tuple[tuple[str, str, dict[str, Any]], ...] = (
    ("auth_status", "auth_status", {}),
    ("perfil", "get_my_profile", {}),
    ("preferencias", "get_my_preferences", {}),
    ("preferencias_por_nombre", "get_my_preferences", {"name": "calendar_weekend"}),
    ("preferencias_nombre_largo", "get_my_preferences", {"name": "x" * 101}),
    ("participantes", "list_course_participants", {"course_id": 9}),
    ("participantes_pagina", "list_course_participants", {"course_id": 9, "offset": 50, "limit": 100}),
    ("participantes_limite", "list_course_participants", {"course_id": 9, "limit": 101}),
    ("grupos", "list_my_groups", {"course_id": 9}),
    ("grupos_curso_cero", "list_my_groups", {"course_id": 0}),
    ("completitud", "get_my_completion", {"course_id": 9}),
    ("notificaciones_no_leidas", "list_notifications", {}),
    ("notificaciones_todas", "list_notifications", {"status": "all", "limit": 5}),
    ("notificaciones_leidas", "list_notifications", {"status": "read"}),
    ("notificaciones_estado_raro", "list_notifications", {"status": "todas"}),
    ("insignias", "list_my_badges", {}),
    ("archivos_privados", "get_private_files_info", {}),
    ("revision_intento", "get_quiz_attempt_review", {"attempt_id": 8}),
    ("revision_intento_pagina", "get_quiz_attempt_review", {"attempt_id": 8, "page": 2}),
    ("mejor_nota", "get_quiz_best_grade", {"quiz_id": 4}),
    ("mejor_nota_cero", "get_quiz_best_grade", {"quiz_id": 0}),
    ("conversaciones_bloqueadas", "list_conversations", {}),
    ("publicaciones_bloqueadas", "list_discussion_posts", {"discussion_id": 5}),
    ("tareas", "list_assignments", {}),
    ("tareas_por_curso", "list_assignments", {"course_ids": [9]}),
    ("tareas_curso_negativo", "list_assignments", {"course_ids": [-1]}),
    ("cuestionarios", "list_quizzes", {}),
    ("cuestionarios_por_curso", "list_quizzes", {"course_ids": [9]}),
    ("intentos", "list_quiz_attempts", {"quiz_id": 4}),
    ("intentos_finalizados", "list_quiz_attempts", {"quiz_id": 4, "status": "finished"}),
    ("intentos_sin_quiz", "list_quiz_attempts", {"quiz_id": None}),
    ("lectura_generica", "call_student_read", {"function": "core_user_get_user_preferences"}),
    (
        "lectura_generica_privada",
        "call_student_read",
        {"function": "core_user_get_private_files_info", "arguments": {}},
    ),
    ("lectura_generica_no_permitida", "call_student_read", {"function": "core_user_update_user_preferences"}),
    (
        "lectura_generica_con_token",
        "call_student_read",
        {"function": "core_user_get_user_preferences", "arguments": {"wstoken": "abc"}},
    ),
)


class GatewayFalso:
    """Lo que el servicio del oráculo necesita del Campus, con respuestas fijas."""

    def __init__(self, respuestas: dict[str, Any]) -> None:
        self._respuestas = respuestas
        self.pedidas: list[tuple[str, dict[str, Any]]] = []

    async def status(self) -> dict[str, Any]:
        return {
            "authenticated": True,
            "method": "moodle_webservice",
            "site_name": "Campus Virtual USC",
            "user_name": "Alumno Sintético",
            "user_id": USER_ID,
        }

    async def verify_status(self) -> dict[str, Any]:
        return await self.status()

    async def account_identity(self) -> int:
        return USER_ID

    async def require_functions(self, functions: set[str]) -> None:
        from campus_usc_core.campus import CampusCapabilityUnavailable

        disponibles = {item["name"] for item in self._respuestas["core_webservice_get_site_info"]["functions"]}
        faltan = sorted(functions - disponibles)
        if faltan:
            raise CampusCapabilityUnavailable(
                "El token de Moodle no habilita estas funciones requeridas: " + ", ".join(faltan)
            )

    async def available_functions(self) -> set[str]:
        return {item["name"] for item in self._respuestas["core_webservice_get_site_info"]["functions"]}

    async def invoke(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        from campus_usc_core.campus import CampusCapabilityUnavailable

        self.pedidas.append((function, dict(arguments or {})))
        if function not in self._respuestas:
            raise CampusCapabilityUnavailable(
                f"La función de Moodle {function} no está disponible para esta cuenta o servidor."
            )
        return json.loads(json.dumps(self._respuestas[function]))


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    (FIXTURES / "moodle").mkdir(parents=True, exist_ok=True)
    for funcion, payload in RESPUESTAS.items():
        ruta = FIXTURES / "moodle" / f"{funcion}.json"
        ruta.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    falso = GatewayFalso(RESPUESTAS)
    servicio_py.create_campus_gateway = lambda _settings=None: falso

    async def invocar(herramienta: str, argumentos: dict[str, Any]) -> Any:
        funcion = getattr(servidor, herramienta)
        return await funcion(**argumentos)

    casos: list[dict[str, Any]] = []
    for nombre, herramienta, argumentos in CASOS:
        try:
            resultado = asyncio.run(invocar(herramienta, argumentos))
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            casos.append(
                {
                    "nombre": nombre,
                    "herramienta": herramienta,
                    "argumentos": argumentos,
                    "texto": f"Error executing tool {herramienta}: {error}",
                    "es_error": True,
                }
            )
            continue
        casos.append(
            {
                "nombre": nombre,
                "herramienta": herramienta,
                "argumentos": argumentos,
                "texto": json.dumps(resultado, indent=2, ensure_ascii=False),
                "valor": resultado,
                "es_error": False,
            }
        )

    dorado = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_p1_goldens.py con un Campus de mentira. "
            "Los payloads están en rust/fixtures/moodle/. No se ha hablado con la USC."
        ),
        "usuario": USER_ID,
        "respuestas": sorted(RESPUESTAS),
        "casos": casos,
    }
    destino = FIXTURES / "golden" / "p1_cases.json"
    destino.write_text(json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    errores = sum(1 for caso in casos if caso["es_error"])
    print(f"escritos: {len(casos)} casos ({errores} de error) en {destino.relative_to(REPOSITORIO)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
