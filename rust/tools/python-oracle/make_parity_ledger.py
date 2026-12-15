"""Genera `docs/PARITY-LEDGER.md` a partir del manifiesto del oráculo.

El manifiesto (`rust/fixtures/golden/tools_manifest.json`) lo escribe `make_golden.py` desde el
propio servidor Python, así que la lista de 100 herramientas no se copia a mano: se lee. Lo que
sí es una decisión escrita aquí es el destino y la prioridad de cada una.

Uso:

    python3 rust/tools/python-oracle/make_parity_ledger.py
"""

from __future__ import annotations

import json
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
MANIFIESTO = RAIZ / "fixtures" / "golden" / "tools_manifest.json"
DESTINO = RAIZ / "docs" / "PARITY-LEDGER.md"

IMPLEMENTADAS = {
    "simulate_grade": ("campus-core::grades", "P0"),
    "list_courses": ("campus-auth::servicio", "P0"),
    "list_pending_work": ("campus-auth::servicio", "P0"),
    "get_my_grades": ("campus-auth::servicio", "P0"),
}

# Lecturas P1 ya portadas y despachadas por el registro, con pruebas diferenciales contra el
# oráculo. El binario del piloto no las anuncia porque su transporte sintético no las puede
# servir; un servidor con transporte HTTP real sí, con una línea (ver docs/HTTP-TRANSPORT.md).
IMPLEMENTADAS_P1 = {
    "auth_status": "campus-auth::lecturas",
    "call_student_read": "campus-auth::lecturas",
    "get_my_completion": "campus-auth::lecturas",
    "get_my_preferences": "campus-auth::lecturas",
    "get_my_profile": "campus-auth::lecturas",
    "get_private_files_info": "campus-auth::lecturas",
    "get_quiz_attempt_review": "campus-auth::lecturas",
    "get_quiz_best_grade": "campus-auth::lecturas",
    "list_assignments": "campus-auth::lecturas",
    "list_conversations": "campus-auth::lecturas",
    "list_course_participants": "campus-auth::lecturas",
    "list_discussion_posts": "campus-auth::lecturas",
    "list_my_badges": "campus-auth::lecturas",
    "list_my_groups": "campus-auth::lecturas",
    "list_notifications": "campus-auth::lecturas",
    "list_quiz_attempts": "campus-auth::lecturas",
    "list_quizzes": "campus-auth::lecturas",
    # Fase 3: calendario, mensajería, contenidos, búsqueda y las dos de texto.
    "describe_mcp_usc": "campus-core::proyecto",
    "get_quiz_attempt_summary": "campus-auth::calendario (falla cerrada)",
    "get_submission_status": "campus-auth::contenidos",
    "get_work_item": "campus-auth::calendario",
    "list_announcements": "campus-auth::mensajeria",
    "list_calendar_events": "campus-auth::calendario",
    "list_conversation_messages": "campus-auth::mensajeria",
    "list_course_contents": "campus-auth::contenidos",
    "list_course_resources": "campus-auth::contenidos",
    "list_forum_discussions": "campus-auth::mensajeria",
    "list_forums": "campus-auth::mensajeria",
    "list_messages": "campus-auth::mensajeria",
    "list_student_capabilities": "campus-auth::capacidades",
    "list_upcoming_events": "campus-auth::calendario",
    "search_campus_content": "campus-auth::busqueda",
    "search_message_contacts": "campus-auth::mensajeria",
}

# Lecturas que caben en el mismo transporte que el piloto ya tiene: REST de Moodle, sin
# ficheros locales y sin escribir nada. Son las siguientes que se migran.
LECTURAS_P1 = {
    "auth_status",
    "call_student_read",
    "describe_mcp_usc",
    "get_my_completion",
    "get_my_preferences",
    "get_my_profile",
    "get_private_files_info",
    "get_quiz_attempt_review",
    "get_quiz_attempt_summary",
    "get_quiz_best_grade",
    "get_submission_status",
    "get_work_item",
    "list_announcements",
    "list_assignments",
    "list_calendar_events",
    "list_conversation_messages",
    "list_conversations",
    "list_course_contents",
    "list_course_participants",
    "list_course_resources",
    "list_discussion_posts",
    "list_forum_discussions",
    "list_forums",
    "list_messages",
    "list_my_badges",
    "list_my_groups",
    "list_notifications",
    "list_quiz_attempts",
    "list_quizzes",
    "list_student_capabilities",
    "list_upcoming_events",
    "read_course_resource",
    "search_campus_content",
    "search_message_contacts",
}

# Previsualizaciones y escrituras: exigen el modelo de confirmación (preview + token) y, en
# varios casos, formularios HTML con sesskey. Es la fase con más riesgo y va después.
ESCRITURAS_P2 = {
    "preview_cancel_choice_response",
    "preview_create_forum_discussion",
    "preview_create_personal_calendar_event",
    "preview_delete_personal_calendar_event",
    "preview_delete_submission_files",
    "preview_finish_quiz",
    "preview_inspect_discussion_posts",
    "preview_inspect_quiz_attempt",
    "preview_inspect_submission_status",
    "preview_mark_course_self_completed",
    "preview_message",
    "preview_remove_submission",
    "preview_replace_submission_files",
    "preview_reply_forum_post",
    "preview_save_online_submission",
    "preview_save_quiz_answers",
    "preview_start_quiz",
    "preview_student_action",
    "preview_submit_assignment",
    "preview_submit_choice_response",
    "preview_update_activity_completion_status_manually",
    "cancel_choice_response",
    "create_forum_discussion",
    "create_personal_calendar_event",
    "delete_personal_calendar_event",
    "delete_submission_files",
    "execute_student_action",
    "finish_quiz",
    "inspect_discussion_posts",
    "inspect_quiz_attempt",
    "inspect_submission_status",
    "mark_course_self_completed",
    "remove_submission",
    "replace_submission_files",
    "reply_forum_post",
    "save_online_submission",
    "save_quiz_answers",
    "send_message",
    "start_quiz",
    "submit_assignment",
    "submit_choice_response",
    "update_activity_completion_status_manually",
}

# Todo lo que depende de algo que el piloto no tiene: módulos de horarios, web pública de la
# USC, calendario oficial de exámenes, catálogo de grados, caché en disco, ficheros locales o
# scraping de páginas HTML.
MODULOS_P3 = {
    "check_submission_reopen": "campus-writes (necesita el estado del envío)",
    "download_course_files": "campus-files (escribe en el disco del alumno)",
    "preview_download_course_files": "campus-files",
    "export_calendar_ics": "campus-core::calendar_ics (RFC 5545, sin red)",
    "list_campus_changes": "campus-history (instantáneas en disco)",
    "preview_save_campus_snapshot": "campus-history",
    "save_campus_snapshot": "campus-history",
    "get_quiz_attempt_page": "campus-pages (scraping de HTML con sesión)",
    "get_my_class_timetable": "campus-schedules (módulo horarios + web USC)",
    "get_my_subjects_timetable": "campus-schedules",
    "get_degree_class_timetable": "campus-schedules",
    "list_degree_timetables": "campus-schedules",
    "get_my_official_exam_schedule": "campus-exams (calendario oficial)",
    "get_official_exam_dates": "campus-exams",
    "list_official_exam_degrees": "campus-exams",
    "list_official_exam_subjects": "campus-exams",
    "list_exam_sources": "campus-exams",
    "search_exam_dates": "campus-exams",
    "list_usc_degrees": "campus-public (web pública de la USC)",
    "locate_usc_subject_codes": "campus-public",
}

ORDEN_PRIORIDAD = ["P0", "P1", "P2", "P3"]

DESCRIPCION_PRIORIDAD = {
    "P0": "Implementada y con paridad verificada contra el oráculo.",
    "P1": "Lectura por webservice REST, sin ficheros ni escrituras: el mismo transporte del piloto.",
    "P2": "Previsualización o escritura: necesita el modelo de confirmación y sesskey de formularios.",
    "P3": "Depende de un módulo que el piloto no tiene (horarios, exámenes oficiales, web pública, "
    "caché en disco, ficheros del alumno o scraping con sesión).",
}


def clasificar(nombre: str) -> tuple[str, str]:
    if nombre in IMPLEMENTADAS:
        crate, prioridad = IMPLEMENTADAS[nombre]
        return crate, prioridad
    if nombre in IMPLEMENTADAS_P1:
        return f"{IMPLEMENTADAS_P1[nombre]} (implementada)", "P1"
    if nombre in LECTURAS_P1:
        return "campus-auth::servicio", "P1"
    if nombre in ESCRITURAS_P2:
        return "campus-protocol::despacho + campus-writes", "P2"
    if nombre in MODULOS_P3:
        return MODULOS_P3[nombre], "P3"
    raise SystemExit(f"la herramienta {nombre} no tiene destino asignado: decide y anótalo aquí")


def comprobar_conjuntos(nombres: set[str]) -> None:
    """Falla si alguna decisión de este fichero habla de una herramienta que el oráculo no tiene.

    Sin esto, renombrar una herramienta en el oráculo dejaba una fila huérfana aquí y el ledger
    seguía contando como si existiera.
    """
    for conjunto, etiqueta in (
        (set(IMPLEMENTADAS), "IMPLEMENTADAS"),
        (set(IMPLEMENTADAS_P1), "IMPLEMENTADAS_P1"),
        (LECTURAS_P1, "LECTURAS_P1"),
        (ESCRITURAS_P2, "ESCRITURAS_P2"),
        (set(MODULOS_P3), "MODULOS_P3"),
    ):
        desconocidas = sorted(conjunto - nombres)
        if desconocidas:
            raise SystemExit(
                f"{etiqueta} menciona herramientas que el oráculo no anuncia: "
                + ", ".join(desconocidas)
            )
    fuera_de_p1 = sorted(set(IMPLEMENTADAS_P1) - LECTURAS_P1)
    if fuera_de_p1:
        raise SystemExit(
            "hay lecturas marcadas como implementadas que no están en LECTURAS_P1: "
            + ", ".join(fuera_de_p1)
        )
    solapadas = sorted(set(IMPLEMENTADAS) & LECTURAS_P1)
    if solapadas:
        raise SystemExit(
            "una herramienta no puede ser P0 y P1 a la vez: " + ", ".join(solapadas)
        )
    if len(LECTURAS_P1) + len(ESCRITURAS_P2) + len(MODULOS_P3) + len(IMPLEMENTADAS) != len(
        nombres
    ):
        raise SystemExit("los cuatro conjuntos de prioridad no cubren el manifiesto entero")



def main() -> int:
    manifiesto = json.loads(MANIFIESTO.read_text(encoding="utf-8"))
    comprobar_conjuntos({herramienta["name"] for herramienta in manifiesto})
    filas = []
    for herramienta in manifiesto:
        nombre = herramienta["name"]
        anotaciones = herramienta["annotations"]
        crate, prioridad = clasificar(nombre)
        tipo = (
            "lectura"
            if anotaciones.get("readOnlyHint")
            else ("escritura" if anotaciones.get("destructiveHint") else "lectura con efecto")
        )
        filas.append(
            {
                "nombre": nombre,
                "tipo": tipo,
                "crate": crate,
                "prioridad": prioridad,
                "descripcion": (herramienta.get("description") or "").strip().splitlines()[0],
            }
        )

    if len(filas) != len(manifiesto):
        raise SystemExit("se perdió alguna herramienta por el camino")
    if len({fila["nombre"] for fila in filas}) != len(filas):
        raise SystemExit("hay herramientas repetidas en el manifiesto")

    por_prioridad: dict[str, list[dict[str, str]]] = {clave: [] for clave in ORDEN_PRIORIDAD}
    for fila in filas:
        por_prioridad[fila["prioridad"]].append(fila)

    # Los tres números que este documento repite salen de contar, no de escribirlos a mano: la
    # versión anterior restaba las 21 implementadas a las 34 P1 y publicaba «13 restantes» cuando
    # quedaban 17, porque las cuatro del piloto no son P1.
    implementadas = len(por_prioridad["P0"]) + len(IMPLEMENTADAS_P1)
    pendientes_p1 = len(LECTURAS_P1) - len(IMPLEMENTADAS_P1)
    if pendientes_p1 < 0:
        raise SystemExit("hay más lecturas P1 implementadas que lecturas P1 en el ledger")

    lineas = [
        "# Ledger de paridad: las 100 herramientas del oráculo",
        "",
        "Generado por `rust/tools/python-oracle/make_parity_ledger.py` a partir de",
        "`rust/fixtures/golden/tools_manifest.json`, que es la lista de herramientas que devuelve",
        "el servidor Python de este mismo repositorio. No se copia a mano: si el oráculo añade",
        "una herramienta, este script falla y obliga a decidir su destino.",
        "",
        f"Total: **{len(filas)}** herramientas. Implementadas y despachadas: **"
        f"{implementadas}** "
        f"({len(por_prioridad['P0'])} del piloto y {len(IMPLEMENTADAS_P1)} lecturas P1 de la "
        f"fase 2).",
        "",
        "| Prioridad | Cuántas | Qué significa |",
        "| --- | --- | --- |",
    ]
    for clave in ORDEN_PRIORIDAD:
        lineas.append(
            f"| {clave} | {len(por_prioridad[clave])} | {DESCRIPCION_PRIORIDAD[clave]} |"
        )

    lineas.extend(
        [
            "",
            "Dos superficies, a propósito:",
            "",
            "- El **binario del piloto** anuncia cuatro herramientas, porque su transporte es",
            "  sintético y solo conoce seis funciones webservice. Anunciar más sería prometer lo que",
            "  ese transporte no puede servir.",
            "- El **registro** (`campus-protocol::registro`) despacha las "
            f"{implementadas} implementadas. Un",
            "  servidor con el transporte HTTP de la fase 2 las anuncia todas con una línea; ver",
            "  `docs/HTTP-TRANSPORT.md`.",
            "",
            f"Las {pendientes_p1} lecturas P1 restantes siguen aquí para que la migración total"
            if pendientes_p1 != 1
            else "La única lectura P1 que queda sigue aquí para que la migración total",
            (
                "tenga un plan contable, no para prometerlas: no tienen código todavía."
                if pendientes_p1 != 1
                else "tenga un plan contable, no para prometerla: no tiene código todavía."
            ),
            "",
        ]
    )

    for clave in ORDEN_PRIORIDAD:
        lineas.extend(
            [
                f"## {clave} — {DESCRIPCION_PRIORIDAD[clave]}",
                "",
                "| Herramienta | Tipo | Crate destino | Descripción del oráculo |",
                "| --- | --- | --- | --- |",
            ]
        )
        for fila in por_prioridad[clave]:
            descripcion = fila["descripcion"].replace("|", "\\|")
            estado = "implementada" if clave == "P0" else fila["crate"]
            lineas.append(
                f"| `{fila['nombre']}` | {fila['tipo']} | {estado} | {descripcion} |"
            )
        lineas.append("")

    lineas.extend(
        [
            "## Divergencias conocidas de las cuatro implementadas",
            "",
            "Ninguna afecta a un caso de uso real del Campus, y todas están probadas en",
            "`crates/campus-core/tests/micro_paridad.rs` o en la suite de protocolo.",
            "",
            "El **empaquetado del texto** no está en esta tabla porque ya no diverge: cuando una",
            "herramienta devuelve una lista, el oráculo manda un bloque de `content` por elemento y",
            "el piloto hace lo mismo desde que se midió el cable de verdad",
            "(`rust/tools/python-oracle/capturar_cable.py`, guardado en",
            "`rust/fixtures/golden/cable_listas.json`). Antes el piloto mandaba el array en un solo",
            "bloque, que es lo que `json.dumps` del valor daría, pero no lo que FastMCP escribe.",
            "",
            "| Qué | Motivo | Qué hace Rust |",
            "| --- | --- | --- |",
            "| Horas de Madrid anteriores a 1996 | España cambió de regla ese año y portar la base "
            "de datos de husos horarios cuesta cientos de KiB | devuelve `null` en vez de inventar "
            "el desfase (`desde` 1996, `hasta` 2200) |",
            "| Campo obligatorio ausente o de tipo equivocado (`parts`, `course_id`, `days`) | el "
            "mensaje lo produce pydantic, con texto propio | se usa el mensaje del oráculo para el "
            "caso equivalente |",
            "| Entidades HTML5 que no aparecen en el Campus | se portó la tabla de las que sí "
            "aparecen | deja el `&nombre;` tal cual |",
            "| Guiones bajos en un número (`1_000`) | Python los acepta en `Decimal` desde 3.6 | lo "
            "rechaza como número inválido |",
            "| Recodificación de URL al sanear con `%XX` raros | se replica `urlencode` para los "
            "parámetros redactados | mismo resultado en los casos probados |",
            "",
        ]
    )

    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text("\n".join(lineas), encoding="utf-8")
    print(f"escrito {DESTINO.relative_to(RAIZ)} con {len(filas)} herramientas")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
