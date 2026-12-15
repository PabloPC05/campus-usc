//! Las cuatro lecturas P1 de calendario y cuestionarios que faltaban.
//!
//! Port de `campus_usc_core.service` con los mismos argumentos, los mismos límites y los mismos
//! textos de error, y con el mismo JSON de salida, incluido el orden de las claves:
//!
//! - [`eventos_de_calendario`] es `list_calendar_events`;
//! - [`eventos_proximos`] es `list_upcoming_events`;
//! - [`elemento_de_trabajo`] es `get_work_item`;
//! - [`resumen_de_intento_no_disponible`] es `get_quiz_attempt_summary`, que el oráculo bloquea.
//!
//! ## Lo que hace Moodle y lo que se hace aquí
//!
//! `list_calendar_events` no fusiona nada en el cliente: el oráculo pasa los indicadores
//! `userevents`, `siteevents` y la lista `courseids` a `core_calendar_get_calendar_events` y es
//! Moodle quien devuelve la vista con los eventos de curso, de usuario y de sitio ya juntos. Aquí
//! se copia tal cual, a través de [`call_student_read`], que añade la lista blanca, la identidad
//! atada a la cuenta, la comprobación de funciones y el saneado.
//!
//! `list_upcoming_events` tampoco usa la vista de próximos eventos: el servidor del oráculo la
//! resuelve con `list_events(include_overdue=False)`, es decir, con el timeline paginado por
//! `core_calendar_get_action_events_by_timesort` y normalizado con `normalise_event`. Eso ya está
//! portado en [`crate::servicio::listar_eventos`], y esta función solo lo devuelve como la lista
//! JSON que la herramienta publica.
//!
//! La guarda de alcance no se comprueba aquí: el registro la aplica antes de invocar y estas
//! funciones reciben un curso ya validado.

use serde_json::{Value, json};

use campus_core::domain::normalise_event;

use crate::TransporteCampus;
use crate::lecturas::call_student_read;
use crate::servicio::{ServicioError, listar_eventos};

/// El máximo de cursos que admite la vista del calendario, como en el oráculo.
pub const MAX_CURSOS_DEL_CALENDARIO: usize = 100;

/// La función webservice de la vista del calendario.
const FUNCION_DEL_CALENDARIO: &str = "core_calendar_get_calendar_events";
/// La función webservice del detalle de un evento.
const FUNCION_DEL_EVENTO: &str = "core_calendar_get_calendar_event_by_id";

/// `list_calendar_events`: todos los eventos visibles de un intervalo.
///
/// Los indicadores deciden qué mete Moodle en la vista: `incluir_usuario` añade los eventos
/// personales de la cuenta, `incluir_sitio` los del sitio y `cursos` limita a esas materias (vacío
/// significa todas). Copia el oráculo al pie de la letra, incluido `ignorehidden: false`.
///
/// # Errors
///
/// [`ServicioError::Argumento`] con el texto del oráculo si el intervalo no vale o si `cursos`
/// trae más de [`MAX_CURSOS_DEL_CALENDARIO`] identificadores o alguno no es positivo; las de
/// [`call_student_read`] para el resto.
pub fn eventos_de_calendario(
    transporte: &dyn TransporteCampus,
    inicio: i64,
    fin: i64,
    cursos: Option<&[i64]>,
    incluir_usuario: bool,
    incluir_sitio: bool,
) -> Result<Value, ServicioError> {
    if inicio < 0 || fin <= inicio {
        return Err(ServicioError::Argumento(
            "El intervalo del calendario no es válido".to_owned(),
        ));
    }
    let identificadores = cursos.unwrap_or_default();
    if identificadores.len() > MAX_CURSOS_DEL_CALENDARIO
        || identificadores.iter().any(|curso| *curso <= 0)
    {
        return Err(ServicioError::Argumento(
            "course_ids contiene identificadores no válidos".to_owned(),
        ));
    }
    call_student_read(
        transporte,
        FUNCION_DEL_CALENDARIO,
        &json!({
            "events": {
                "eventids": [],
                "courseids": identificadores,
                "groupids": [],
                "categoryids": [],
            },
            "options": {
                "userevents": incluir_usuario,
                "siteevents": incluir_sitio,
                "timestart": inicio,
                "timeend": fin,
                "ignorehidden": false,
            },
        }),
    )
}

/// `list_upcoming_events`: los próximos eventos accionables del timeline.
///
/// `ahora` es la marca de tiempo UTC en segundos y entra como argumento para que las pruebas sean
/// deterministas; el servidor le pasa el reloj. Nunca incluye lo retrasado: el oráculo llama a
/// `list_events` con `include_overdue=False`, así que la ventana empieza en `ahora`.
///
/// # Errors
///
/// Las de [`listar_eventos`]: [`ServicioError::Argumento`] si `dias` no está entre 1 y
/// [`crate::servicio::MAX_DIAS`] o `limite` no está entre 1 y
/// [`crate::servicio::MAX_ELEMENTOS`], y las del transporte.
pub fn eventos_proximos(
    transporte: &dyn TransporteCampus,
    ahora: i64,
    dias: i64,
    cursos: Option<&[i64]>,
    limite: i64,
) -> Result<Value, ServicioError> {
    // `course_ids or []` en el oráculo: una lista vacía no filtra nada, y `listar_eventos` sí
    // distingue «sin filtro» de «filtro vacío» al pedir la página, así que se normaliza aquí.
    let cursos = cursos.filter(|identificadores| !identificadores.is_empty());
    let eventos = listar_eventos(transporte, ahora, dias, false, cursos, limite)?;
    Ok(Value::Array(
        eventos.into_iter().map(Value::Object).collect(),
    ))
}

/// `get_work_item`: el detalle visible de un evento por su identificador de Moodle.
///
/// Moodle puede envolver el evento en `{"event": {...}}` o devolverlo suelto; el oráculo acepta
/// las dos formas y falla con [`ServicioError::Dominio`] si no es un objeto. Es la vía para leer
/// la descripción completa que el listado recorta.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si el identificador no es positivo, las del transporte, y
/// [`ServicioError::Dominio`] si la respuesta no es un objeto o no es JSON.
pub fn elemento_de_trabajo(
    transporte: &dyn TransporteCampus,
    evento: i64,
) -> Result<Value, ServicioError> {
    if evento <= 0 {
        return Err(ServicioError::Argumento(
            "event_id debe ser positivo".to_owned(),
        ));
    }
    let payload = transporte.invocar(FUNCION_DEL_EVENTO, &json!({ "eventid": evento }))?;
    let Value::Object(mapa) = &payload else {
        return Err(ServicioError::Dominio(
            "Moodle devolvió un evento con un formato inesperado.".to_owned(),
        ));
    };
    let evento = match mapa.get("event") {
        Some(Value::Object(interior)) => Value::Object(interior.clone()),
        _ => payload,
    };
    Ok(Value::Object(normalise_event(&evento)))
}

/// `get_quiz_attempt_summary`: falla cerrada, como el oráculo.
///
/// Leer el resumen con `mod_quiz_get_attempt_summary` puede procesar automáticamente un tiempo
/// agotado y cambiar el intento, así que el oráculo la bloquea y remite al flujo de inspección con
/// confirmación. El oráculo ignora el `attempt_id`, de modo que aquí tampoco hay nada que validar:
/// falla igual con cualquier argumento, que es el contrato que la prueba diferencial compara.
///
/// # Errors
///
/// Siempre, con el texto del oráculo.
pub fn resumen_de_intento_no_disponible() -> Result<Value, ServicioError> {
    Err(ServicioError::NoDisponible(
        "Consultar el resumen puede procesar automáticamente un timeout y cambiar el intento. \
         Usa preview_inspect_quiz_attempt con summary=true y después inspect_quiz_attempt."
            .to_owned(),
    ))
}
