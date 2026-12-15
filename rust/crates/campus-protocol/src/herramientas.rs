//! Las herramientas que el piloto anuncia, copiadas del propio oráculo.
//!
//! Cada fichero de `rust/fixtures/protocol/tools/` es la entrada tal cual la devuelve
//! `tools/list` en el servidor Python: nombre, descripción, `inputSchema`, `outputSchema` y
//! anotaciones. Se copian como datos y no se reescriben a mano porque el contrato es el
//! texto, y una descripción reescrita «casi igual» ya no es el mismo contrato.
//!
//! Los dos generadores (`rust/tools/python-oracle/make_golden.py` para las cuatro del piloto y
//! `make_p1_tools.py` para las P1) reescriben desde el oráculo; la prueba `los_esquemas_anunciados`
//! comprueba que lo que se anuncia aquí sigue coincidiendo con el manifiesto de referencia.
//!
//! El orden de [`herramientas`] es el del oráculo, no el alfabético: se ordena por la posición de
//! cada nombre en `fixtures/golden/tools_manifest.json`, que es el orden en que `tools/list` las
//! devuelve. Un cliente que compare listas no debería ver una diferencia que no existe.

use std::sync::LazyLock;

use serde_json::Value;

/// Los nombres que el **binario del piloto** anuncia: las cuatro que su transporte sintético sabe
/// contestar.
///
/// La superficie anunciada y la implementada no coinciden a propósito. El binario del piloto lleva
/// un Campus de mentira que solo conoce seis funciones webservice: anunciar `list_assignments` ahí
/// sería prometer una herramienta que ese transporte no puede servir. Las P1 están implementadas y
/// despachables ([`HERRAMIENTAS_IMPLEMENTADAS`]); quien las anuncie es el servidor que tenga un
/// transporte de verdad, cambiando esta constante (o llamando a
/// [`crate::registro::Registro::del_piloto`] para `tools/list`).
pub const HERRAMIENTAS_ANUNCIADAS: [&str; 4] = [
    "get_my_grades",
    "list_courses",
    "list_pending_work",
    "simulate_grade",
];

/// Los nombres implementados y despachables: cuatro del piloto (P0) y las P1 de la primera tanda.
pub const HERRAMIENTAS_IMPLEMENTADAS: [&str; 38] = [
    "auth_status",
    "call_student_read",
    "get_my_profile",
    "get_my_preferences",
    "list_course_participants",
    "list_my_groups",
    "get_my_grades",
    "get_my_completion",
    "list_notifications",
    "list_my_badges",
    "get_private_files_info",
    "get_quiz_attempt_review",
    "get_quiz_best_grade",
    "list_courses",
    "list_pending_work",
    "list_conversations",
    "list_discussion_posts",
    "list_assignments",
    "list_quizzes",
    "list_quiz_attempts",
    "simulate_grade",
    // Fase 3.
    "describe_mcp_usc",
    "get_quiz_attempt_summary",
    "get_submission_status",
    "get_work_item",
    "list_announcements",
    "list_calendar_events",
    "list_conversation_messages",
    "list_course_contents",
    "list_course_resources",
    "list_forum_discussions",
    "list_forums",
    "list_messages",
    "list_student_capabilities",
    "list_upcoming_events",
    "read_course_resource",
    "search_campus_content",
    "search_message_contacts",
];

const AUTH_STATUS: &str = include_str!("../../../fixtures/protocol/tools/auth_status.json");
const CALL_STUDENT_READ: &str =
    include_str!("../../../fixtures/protocol/tools/call_student_read.json");
const GET_MY_PROFILE: &str = include_str!("../../../fixtures/protocol/tools/get_my_profile.json");
const GET_MY_PREFERENCES: &str =
    include_str!("../../../fixtures/protocol/tools/get_my_preferences.json");
const LIST_COURSE_PARTICIPANTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_course_participants.json");
const LIST_MY_GROUPS: &str = include_str!("../../../fixtures/protocol/tools/list_my_groups.json");
const GET_MY_GRADES: &str = include_str!("../../../fixtures/protocol/tools/get_my_grades.json");
const GET_MY_COMPLETION: &str =
    include_str!("../../../fixtures/protocol/tools/get_my_completion.json");
const LIST_NOTIFICATIONS: &str =
    include_str!("../../../fixtures/protocol/tools/list_notifications.json");
const LIST_MY_BADGES: &str = include_str!("../../../fixtures/protocol/tools/list_my_badges.json");
const GET_PRIVATE_FILES_INFO: &str =
    include_str!("../../../fixtures/protocol/tools/get_private_files_info.json");
const GET_QUIZ_ATTEMPT_REVIEW: &str =
    include_str!("../../../fixtures/protocol/tools/get_quiz_attempt_review.json");
const GET_QUIZ_BEST_GRADE: &str =
    include_str!("../../../fixtures/protocol/tools/get_quiz_best_grade.json");
const LIST_COURSES: &str = include_str!("../../../fixtures/protocol/tools/list_courses.json");
const LIST_PENDING_WORK: &str =
    include_str!("../../../fixtures/protocol/tools/list_pending_work.json");
const LIST_CONVERSATIONS: &str =
    include_str!("../../../fixtures/protocol/tools/list_conversations.json");
const LIST_DISCUSSION_POSTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_discussion_posts.json");
const LIST_ASSIGNMENTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_assignments.json");
const LIST_QUIZZES: &str = include_str!("../../../fixtures/protocol/tools/list_quizzes.json");
const LIST_QUIZ_ATTEMPTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_quiz_attempts.json");
const SIMULATE_GRADE: &str = include_str!("../../../fixtures/protocol/tools/simulate_grade.json");

// Fase 3: las dieciséis lecturas que entran con el registro ampliado.
const DESCRIBE_MCP_USC: &str =
    include_str!("../../../fixtures/protocol/tools/describe_mcp_usc.json");
const GET_QUIZ_ATTEMPT_SUMMARY: &str =
    include_str!("../../../fixtures/protocol/tools/get_quiz_attempt_summary.json");
const GET_SUBMISSION_STATUS: &str =
    include_str!("../../../fixtures/protocol/tools/get_submission_status.json");
const GET_WORK_ITEM: &str = include_str!("../../../fixtures/protocol/tools/get_work_item.json");
const LIST_ANNOUNCEMENTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_announcements.json");
const LIST_CALENDAR_EVENTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_calendar_events.json");
const LIST_CONVERSATION_MESSAGES: &str =
    include_str!("../../../fixtures/protocol/tools/list_conversation_messages.json");
const LIST_COURSE_CONTENTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_course_contents.json");
const LIST_COURSE_RESOURCES: &str =
    include_str!("../../../fixtures/protocol/tools/list_course_resources.json");
const LIST_FORUM_DISCUSSIONS: &str =
    include_str!("../../../fixtures/protocol/tools/list_forum_discussions.json");
const LIST_FORUMS: &str = include_str!("../../../fixtures/protocol/tools/list_forums.json");
const LIST_MESSAGES: &str = include_str!("../../../fixtures/protocol/tools/list_messages.json");
const LIST_STUDENT_CAPABILITIES: &str =
    include_str!("../../../fixtures/protocol/tools/list_student_capabilities.json");
const LIST_UPCOMING_EVENTS: &str =
    include_str!("../../../fixtures/protocol/tools/list_upcoming_events.json");
const SEARCH_CAMPUS_CONTENT: &str =
    include_str!("../../../fixtures/protocol/tools/search_campus_content.json");
const SEARCH_MESSAGE_CONTACTS: &str =
    include_str!("../../../fixtures/protocol/tools/search_message_contacts.json");
const READ_COURSE_RESOURCE: &str =
    include_str!("../../../fixtures/protocol/tools/read_course_resource.json");

static MANIFIESTO: &str = include_str!("../../../fixtures/golden/tools_manifest.json");

/// Las entradas de `tools/list` del binario del piloto, en el orden del oráculo.
///
/// Son las cuatro de [`HERRAMIENTAS_ANUNCIADAS`] y **solo** esas: quien anuncia es el binario, y el
/// binario del piloto lleva un transporte sintético que no sabe contestar las demás.
static ANUNCIADAS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let todas = herramientas_implementadas();
    HERRAMIENTAS_ANUNCIADAS
        .iter()
        .map(|nombre| {
            todas
                .iter()
                .find(|entrada| entrada.get("name").and_then(Value::as_str) == Some(*nombre))
                .cloned()
                .unwrap_or_else(|| panic!("{nombre} no está entre las implementadas"))
        })
        .collect()
});

/// Todas las entradas implementadas, en el orden del oráculo.
static IMPLEMENTADAS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let mut entradas: Vec<(usize, Value)> = [
        AUTH_STATUS,
        CALL_STUDENT_READ,
        GET_MY_PROFILE,
        GET_MY_PREFERENCES,
        LIST_COURSE_PARTICIPANTS,
        LIST_MY_GROUPS,
        GET_MY_GRADES,
        GET_MY_COMPLETION,
        LIST_NOTIFICATIONS,
        LIST_MY_BADGES,
        GET_PRIVATE_FILES_INFO,
        GET_QUIZ_ATTEMPT_REVIEW,
        GET_QUIZ_BEST_GRADE,
        LIST_COURSES,
        LIST_PENDING_WORK,
        LIST_CONVERSATIONS,
        LIST_DISCUSSION_POSTS,
        LIST_ASSIGNMENTS,
        LIST_QUIZZES,
        LIST_QUIZ_ATTEMPTS,
        SIMULATE_GRADE,
        DESCRIBE_MCP_USC,
        GET_QUIZ_ATTEMPT_SUMMARY,
        GET_SUBMISSION_STATUS,
        GET_WORK_ITEM,
        LIST_ANNOUNCEMENTS,
        LIST_CALENDAR_EVENTS,
        LIST_CONVERSATION_MESSAGES,
        LIST_COURSE_CONTENTS,
        LIST_COURSE_RESOURCES,
        LIST_FORUM_DISCUSSIONS,
        LIST_FORUMS,
        LIST_MESSAGES,
        LIST_STUDENT_CAPABILITIES,
        LIST_UPCOMING_EVENTS,
        READ_COURSE_RESOURCE,
        SEARCH_CAMPUS_CONTENT,
        SEARCH_MESSAGE_CONTACTS,
    ]
    .into_iter()
    .map(|texto| {
        serde_json::from_str(texto).unwrap_or_else(|error| {
            panic!("la herramienta copiada del oráculo no es JSON válido: {error}")
        })
    })
    .map(|entrada| (indice_en_el_manifiesto(&entrada), entrada))
    .collect();
    entradas.sort_by_key(|(indice, _)| *indice);
    entradas.into_iter().map(|(_, entrada)| entrada).collect()
});

/// La posición del nombre en el manifiesto del oráculo.
fn indice_en_el_manifiesto(entrada: &Value) -> usize {
    let nombre = entrada
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    manifiesto()
        .iter()
        .position(|otra| otra.get("name").and_then(Value::as_str) == Some(nombre))
        .unwrap_or_else(|| panic!("{nombre} no está en el manifiesto del oráculo"))
}

/// El manifiesto del oráculo: las 100 herramientas con su descripción y sus anotaciones.
#[must_use]
pub fn manifiesto() -> &'static [Value] {
    static MANIFIESTO_JSON: LazyLock<Vec<Value>> = LazyLock::new(|| {
        serde_json::from_str(MANIFIESTO)
            .unwrap_or_else(|error| panic!("el manifiesto del oráculo no es JSON válido: {error}"))
    });
    &MANIFIESTO_JSON
}

/// Las entradas de `tools/list` que anuncia el binario del piloto, en el orden del oráculo.
///
/// Es la función **pura**: no mira el entorno, para que una prueba no dependa de cómo esté la
/// máquina. Quien quiera el catálogo con el módulo de correo encendido usa [`herramientas_con`] o,
/// si es el binario, [`herramientas_por_entorno`].
#[must_use]
pub fn herramientas() -> &'static [Value] {
    &ANUNCIADAS
}

/// Las entradas de `tools/list` mirando los interruptores del entorno.
///
/// Es lo que llama el binario. Con el módulo de correo apagado —lo normal— son las cuatro de
/// siempre; con `CAMPUS_USC_RS_CORREO=1`, el crate de correo añade **una** herramienta de estado que
/// dice lo que hay y lo que falta, y ninguna de lectura, porque el permiso no está demostrado.
#[must_use]
pub fn herramientas_por_entorno() -> Vec<Value> {
    herramientas_con(campus_mail::capacidad::activa())
}

/// Las entradas de `tools/list` con el módulo de correo encendido o apagado, sin mirar el entorno.
///
/// Existe para poder probar las dos ramas sin variable de entorno: en Rust 2024 escribir el entorno
/// de un proceso de prueba no es algo que este workspace permita.
#[must_use]
pub fn herramientas_con(correo_activo: bool) -> Vec<Value> {
    let mut anunciadas: Vec<Value> = herramientas().to_vec();
    anunciadas.extend(campus_mail::capacidad::herramientas_con(correo_activo));
    anunciadas
}

/// Las entradas de `tools/list` de todo lo implementado, en el orden del oráculo.
///
/// Es lo que debe anunciar un servidor con transporte real. El binario sintético del piloto sigue
/// anunciando solo [`HERRAMIENTAS_ANUNCIADAS`] porque su Campus de mentira no contesta las demás.
#[must_use]
pub fn herramientas_implementadas() -> &'static [Value] {
    &IMPLEMENTADAS
}

/// La entrada de `tools/list` de una herramienta, si está implementada.
#[must_use]
pub fn herramienta(nombre: &str) -> Option<&'static Value> {
    IMPLEMENTADAS
        .iter()
        .find(|entrada| entrada.get("name").and_then(Value::as_str) == Some(nombre))
}
