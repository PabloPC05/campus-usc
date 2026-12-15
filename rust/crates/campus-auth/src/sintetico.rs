//! Transporte sintético: payloads de Moodle escritos a mano, compilados dentro del binario.
//!
//! Ni red, ni ficheros fuera del ejecutable, ni reloj. Los payloads viven en
//! `rust/fixtures/synthetic/` y se incrustan con `include_str!`, así que el binario funciona
//! igual en macOS, Windows y Linux y no depende del directorio desde el que se lance.
//!
//! Lo que devuelve cada función imita la forma de Moodle —incluido el ruido: HTML en los
//! nombres, `null` donde falta un dato, ids como cadenas— porque el objetivo es ejercitar la
//! normalización, no enseñar un JSON bonito.

use serde_json::{Value, json};

use crate::{Identidad, TransporteCampus, TransporteError};

/// El `userid` de la cuenta sintética.
pub const USER_ID: i64 = 4242;

const CURSOS_EN_CURSO: &str = include_str!("../../../fixtures/synthetic/courses.json");
const CURSOS_TODOS: &str = include_str!("../../../fixtures/synthetic/courses_all.json");
const CURSOS_OCULTOS: &str = include_str!("../../../fixtures/synthetic/courses_hidden.json");
const EVENTOS: &str = include_str!("../../../fixtures/synthetic/events.json");
const NOTAS_GLOBALES: &str = include_str!("../../../fixtures/synthetic/grades_overview.json");
const NOTAS_CURSO: &str = include_str!("../../../fixtures/synthetic/grades_course.json");
const SITIO: &str = include_str!("../../../fixtures/synthetic/site_info.json");

/// Las funciones webservice que el transporte sintético sabe contestar.
pub const FUNCIONES: [&str; 6] = [
    "core_webservice_get_site_info",
    "core_course_get_enrolled_courses_by_timeline_classification",
    "core_calendar_get_action_events_by_timesort",
    "core_calendar_get_calendar_event_by_id",
    "gradereport_overview_get_course_grades",
    "gradereport_user_get_grade_items",
];

/// El estado de la sesión que el transporte sintético representa.
///
/// Sin esto, el sintético estaba **siempre autenticado** y el camino de error de sesión no
/// existía: no se podía probar que el servidor falla cerrado cuando no hay credencial, y el
/// oráculo sí lo hace. Los tres estados son los que el Campus distingue de verdad.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Credencial {
    /// Hay credencial y el Campus sintético la acepta.
    #[default]
    Valida,
    /// No hay credencial: el caso de una instalación recién hecha.
    Ausente,
    /// Hay credencial y el Campus la rechaza: caducada o inventada.
    Rechazada,
}

/// Un Campus de mentira que contesta lo que el piloto necesita, y nada más.
#[derive(Debug, Clone, Default)]
pub struct Sintetico {
    credencial: Credencial,
}

impl Sintetico {
    /// El transporte sintético con los fixtures compilados dentro y una credencial válida.
    #[must_use]
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// El mismo transporte, con el estado de sesión que se le pida.
    #[must_use]
    pub fn con_credencial(credencial: Credencial) -> Self {
        Self { credencial }
    }

    /// La sesión que exige toda lectura: o se puede hablar con el Campus, o se dice por qué no.
    fn exigir_credencial(&self) -> Result<(), TransporteError> {
        match self.credencial {
            Credencial::Valida => Ok(()),
            Credencial::Ausente => Err(TransporteError::SinSesion),
            Credencial::Rechazada => Err(TransporteError::CredencialRechazada),
        }
    }
}

impl TransporteCampus for Sintetico {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        self.exigir_credencial()?;
        Ok(Identidad { user_id: USER_ID })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        self.exigir_credencial()?;
        match funcion {
            "core_webservice_get_site_info" => leer(SITIO),
            "core_course_get_enrolled_courses_by_timeline_classification" => {
                let clasificacion = argumentos
                    .get("classification")
                    .and_then(Value::as_str)
                    .unwrap_or("inprogress");
                match clasificacion {
                    "all" => leer(CURSOS_TODOS),
                    "hidden" => leer(CURSOS_OCULTOS),
                    _ => leer(CURSOS_EN_CURSO),
                }
            }
            "core_calendar_get_action_events_by_timesort" => pagina_de_eventos(argumentos),
            "core_calendar_get_calendar_event_by_id" => {
                let buscado = argumentos.get("eventid").and_then(Value::as_i64);
                let eventos = leer(EVENTOS)?;
                let lista = eventos
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let encontrado = lista
                    .into_iter()
                    .find(|evento| evento.get("id").and_then(Value::as_i64) == buscado)
                    .ok_or_else(|| TransporteError::Protocolo("evento no encontrado".to_owned()))?;
                Ok(json!({ "event": encontrado }))
            }
            "gradereport_overview_get_course_grades" => leer(NOTAS_GLOBALES),
            "gradereport_user_get_grade_items" => leer(NOTAS_CURSO),
            otra => Err(TransporteError::FuncionNoDisponible {
                funcion: otra.to_owned(),
            }),
        }
    }
}

fn leer(fixture: &str) -> Result<Value, TransporteError> {
    serde_json::from_str(fixture)
        .map_err(|error| TransporteError::Protocolo(format!("fixture sintético inválido: {error}")))
}

/// `_paged_action_events`: el timeline como lo pagina Moodle, con `aftereventid` y 50 por página.
fn pagina_de_eventos(argumentos: &Value) -> Result<Value, TransporteError> {
    let desde = argumentos
        .get("timesortfrom")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let hasta = argumentos
        .get("timesortto")
        .and_then(Value::as_i64)
        .unwrap_or(i64::MAX);
    let despues = argumentos
        .get("aftereventid")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let limite = argumentos
        .get("limitnum")
        .and_then(Value::as_i64)
        .and_then(|valor| usize::try_from(valor.max(0)).ok())
        .unwrap_or(50);
    let eventos = leer(EVENTOS)?;
    let lista = eventos
        .get("events")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut salida = Vec::new();
    for evento in lista {
        let orden = evento.get("timesort").and_then(Value::as_i64).unwrap_or(0);
        let id = evento.get("id").and_then(Value::as_i64).unwrap_or(0);
        if orden < desde || orden > hasta || id <= despues {
            continue;
        }
        salida.push(evento);
        if salida.len() >= limite {
            break;
        }
    }
    Ok(json!({ "events": salida }))
}
