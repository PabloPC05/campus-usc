//! `project_overview`: la descripción del servidor que se sirve en `usc://about` y en
//! `describe_mcp_usc`.
//!
//! Port de `campus_usc_core.project_info`. Todo lo que hay aquí es estático: ni red, ni reloj, ni
//! credenciales, así que la descripción se puede servir siempre, incluso antes de iniciar sesión.
//! El orden de las claves importa, porque el dorado
//! (`rust/fixtures/golden/recursos_cases.json`, generado desde el oráculo) compara el texto ya
//! serializado y no solo el valor.
//!
//! La versión es la del oráculo y se escribe aquí a mano, igual que el agente de usuario de
//! `campus-auth`: es un dato del proyecto Python que el piloto reproduce, no la versión de este
//! crate. La prueba de paridad compara esta constante con el dorado, así que un salto de versión
//! en el oráculo se ve como una prueba en rojo y no como una diferencia silenciosa.

use serde_json::{Map, Value, json};

/// La URL del repositorio que el oráculo usa para construir la documentación.
pub const URL_DEL_PROYECTO: &str = "https://github.com/PabloPC05/mcp-usc";

/// `campus_usc_core.__version__`: la versión que el oráculo publica en su descripción.
pub const VERSION_DEL_ORACULO: &str = "0.11.0";

/// Cuántas herramientas anuncia el oráculo en total (`TOOL_INVENTORY["total"]`).
pub const TOTAL_HERRAMIENTAS: usize = 100;
/// Cuántas son de solo lectura.
pub const HERRAMIENTAS_DE_LECTURA: usize = 54;
/// Cuántas son previsualizaciones sin efecto.
pub const HERRAMIENTAS_DE_PREVIEW: usize = 23;
/// Cuántas tienen efecto sobre el Campus.
pub const HERRAMIENTAS_CON_EFECTO: usize = 20;
/// Cuántas escriben solo en local.
pub const HERRAMIENTAS_CON_ESCRITURA_LOCAL: usize = 1;
/// Cuántas lecturas dejan rastro en Moodle.
pub const HERRAMIENTAS_DE_LECTURA_CON_ESTADO: usize = 2;

/// Las cuatro URI de recurso, con el nombre corto que usa `RESOURCE_URIS`.
pub const URIS_DE_RECURSOS: [(&str, &str); 4] = [
    ("about", "usc://about"),
    ("safety", "usc://safety"),
    ("compatibility", "usc://compatibility"),
    ("workflows", "usc://workflows"),
];

/// Los cuatro prompts, en el orden en que el oráculo los anuncia (`PROMPT_NAMES`).
pub const NOMBRES_DE_PROMPTS: [&str; 4] = [
    "daily_briefing",
    "exam_planning",
    "assignment_review",
    "prepare_assignment_submission",
];

/// `CAPABILITY_TOOL_GROUPS`: las herramientas agrupadas como las cuenta la descripción.
pub const GRUPOS_DE_HERRAMIENTAS: [(&str, &[&str]); 8] = [
    (
        "server_and_catalog",
        &[
            "describe_mcp_usc",
            "auth_status",
            "list_student_capabilities",
            "call_student_read",
            "preview_student_action",
            "execute_student_action",
        ],
    ),
    (
        "profile_and_progress",
        &[
            "get_my_profile",
            "get_my_preferences",
            "list_course_participants",
            "list_my_groups",
            "get_my_grades",
            "get_my_completion",
            "preview_update_activity_completion_status_manually",
            "update_activity_completion_status_manually",
            "preview_mark_course_self_completed",
            "mark_course_self_completed",
            "list_notifications",
            "list_my_badges",
            "get_private_files_info",
        ],
    ),
    (
        "courses_and_calendar",
        &[
            "list_courses",
            "list_pending_work",
            "list_upcoming_events",
            "get_work_item",
            "list_announcements",
            "list_calendar_events",
            "preview_create_personal_calendar_event",
            "create_personal_calendar_event",
            "preview_delete_personal_calendar_event",
            "delete_personal_calendar_event",
        ],
    ),
    (
        "collaboration",
        &[
            "list_conversations",
            "list_messages",
            "list_conversation_messages",
            "search_message_contacts",
            "preview_message",
            "send_message",
            "list_forums",
            "list_forum_discussions",
            "list_discussion_posts",
            "preview_inspect_discussion_posts",
            "inspect_discussion_posts",
            "preview_create_forum_discussion",
            "create_forum_discussion",
            "preview_reply_forum_post",
            "reply_forum_post",
            "preview_submit_choice_response",
            "submit_choice_response",
            "preview_cancel_choice_response",
            "cancel_choice_response",
        ],
    ),
    (
        "materials_and_exams",
        &[
            "list_course_contents",
            "list_course_resources",
            "read_course_resource",
            "preview_download_course_files",
            "download_course_files",
            "list_exam_sources",
            "search_exam_dates",
            "list_usc_degrees",
            "list_degree_timetables",
            "get_degree_class_timetable",
            "get_my_class_timetable",
            "get_my_subjects_timetable",
            "locate_usc_subject_codes",
            "list_official_exam_degrees",
            "list_official_exam_subjects",
            "get_official_exam_dates",
            "get_my_official_exam_schedule",
        ],
    ),
    (
        "assignments",
        &[
            "list_assignments",
            "get_submission_status",
            "preview_inspect_submission_status",
            "inspect_submission_status",
            "check_submission_reopen",
            "preview_save_online_submission",
            "save_online_submission",
            "preview_replace_submission_files",
            "replace_submission_files",
            "preview_delete_submission_files",
            "delete_submission_files",
            "preview_submit_assignment",
            "submit_assignment",
            "preview_remove_submission",
            "remove_submission",
        ],
    ),
    (
        "search_changes_and_calendar",
        &[
            "search_campus_content",
            "list_campus_changes",
            "preview_save_campus_snapshot",
            "save_campus_snapshot",
            "simulate_grade",
            "export_calendar_ics",
        ],
    ),
    (
        "quizzes",
        &[
            "list_quizzes",
            "list_quiz_attempts",
            "get_quiz_attempt_page",
            "get_quiz_attempt_summary",
            "get_quiz_attempt_review",
            "get_quiz_best_grade",
            "preview_inspect_quiz_attempt",
            "inspect_quiz_attempt",
            "preview_start_quiz",
            "start_quiz",
            "preview_save_quiz_answers",
            "save_quiz_answers",
            "preview_finish_quiz",
            "finish_quiz",
        ],
    ),
];

/// Una URL de la documentación del proyecto, como la compone el oráculo.
fn documentacion(ruta: &str) -> String {
    format!("{URL_DEL_PROYECTO}/blob/main/{ruta}")
}

/// `project_overview()`: qué es el servidor, con quién habla y qué no hace.
///
/// No recibe nada y no toca nada: la respuesta es la misma en cada llamada, también sin sesión.
#[must_use]
pub fn descripcion_del_proyecto() -> Value {
    let mut grupos = Map::new();
    for (nombre, herramientas) in GRUPOS_DE_HERRAMIENTAS {
        grupos.insert(nombre.to_owned(), json!(herramientas));
    }
    let mut recursos = Map::new();
    for (nombre, uri) in URIS_DE_RECURSOS {
        recursos.insert(nombre.to_owned(), json!(uri));
    }
    json!({
        "name": "mcp-usc",
        "version": VERSION_DEL_ORACULO,
        "status": "community_preview",
        "purpose": "Conectar asistentes MCP con el Campus Virtual Moodle y las fuentes académicas públicas de la Universidade de Santiago de Compostela.",
        "audience": "Alumnado de la USC que ejecuta el servidor localmente con su propia cuenta.",
        "example_requests": [
            "¿Qué trabajos tengo pendientes esta semana?",
            "Resume los avisos recientes de mis asignaturas.",
            "¿Cuándo son mis exámenes oficiales de este curso?",
            "¿Cuál es el horario oficial de segundo curso de mi grado esta semana?",
            "Consulta mi horario de hoy usando mi perfil académico local.",
            "Enséñame el estado de una entrega sin modificarla.",
        ],
        "capability_groups": [
            "cursos, agenda, avisos y progreso",
            "mensajes, conversaciones, foros y actividades Choice",
            "materiales y recursos descargables",
            "tareas, borradores, archivos y entregas",
            "cuestionarios e intentos propios",
            "grados, planes de estudio, horarios lectivos y exámenes oficiales USC",
        ],
        "tool_groups": Value::Object(grupos),
        "tool_inventory": {
            "total": TOTAL_HERRAMIENTAS,
            "read_only": HERRAMIENTAS_DE_LECTURA,
            "previews": HERRAMIENTAS_DE_PREVIEW,
            "effects": HERRAMIENTAS_CON_EFECTO,
            "local_writes": HERRAMIENTAS_CON_ESCRITURA_LOCAL,
            "stateful_reads": HERRAMIENTAS_DE_LECTURA_CON_ESTADO,
        },
        "mcp_surface": {
            "tools": TOTAL_HERRAMIENTAS,
            "resources": Value::Object(recursos),
            "prompts": NOMBRES_DE_PROMPTS,
        },
        "transport": {
            "mcp": "STDIO local",
            "campus": "HTTP-first: REST oficial o MoodleSession/AJAX same-origin",
            "browser": "Opcional y solo para el bootstrap interactivo de Microsoft/MFA",
        },
        "safety": {
            "read_first": true,
            "writes_require_preview": true,
            "writes_require_one_use_confirmation": true,
            "host_approval_recommended": "writes",
            "remote_content_is_untrusted": true,
            "credentials_are_never_returned": true,
        },
        "boundaries": [
            "No consulta correo, Microsoft Teams ni sistemas ajenos al Campus/USC.",
            "No eleva privilegios y solo puede hacer lo permitido a la cuenta autenticada.",
            "La disponibilidad real depende de la configuración y versión de Moodle.",
            "No acepta políticas ni consentimientos legales en nombre del usuario.",
            "Es un proyecto comunitario independiente, no un servicio oficial de la USC.",
        ],
        "documentation": {
            "repository": URL_DEL_PROYECTO,
            "getting_started": documentacion("docs/getting-started.md"),
            "tools": documentacion("docs/tools.md"),
            "architecture": documentacion("docs/architecture.md"),
            "mcp_surface": documentacion("docs/mcp-surface.md"),
            "compatibility": documentacion("docs/compatibility.md"),
            "security": documentacion("SECURITY.md"),
        },
        "network_contacted": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_descripcion_no_toca_la_red_y_cuenta_lo_que_anuncia() {
        let descripcion = descripcion_del_proyecto();
        assert_eq!(descripcion["network_contacted"], json!(false));
        assert_eq!(descripcion["version"], json!(VERSION_DEL_ORACULO));
        assert_eq!(
            descripcion["mcp_surface"]["tools"],
            json!(TOTAL_HERRAMIENTAS)
        );
        assert_eq!(
            descripcion["mcp_surface"]["prompts"],
            json!(NOMBRES_DE_PROMPTS)
        );
        let uris = descripcion["mcp_surface"]["resources"]
            .as_object()
            .expect("resources es un objeto");
        assert_eq!(uris.len(), URIS_DE_RECURSOS.len());
    }

    #[test]
    fn las_herramientas_de_los_grupos_suman_el_inventario() {
        let suma: usize = GRUPOS_DE_HERRAMIENTAS
            .iter()
            .map(|(_, herramientas)| herramientas.len())
            .sum();
        assert_eq!(suma, TOTAL_HERRAMIENTAS);
    }
}
