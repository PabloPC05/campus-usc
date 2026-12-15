//! `normalise_course` y `normalise_event`: los nombres de campo que ve un agente.
//!
//! Port de `campus_usc_core.domain`. Dos detalles del original que se copian a propósito,
//! porque son contrato y no estilo: `short_name` **no** pasa por `html_to_text` (solo
//! `full_name` lo hace), y `visible` cae a `not hidden` cuando el payload no trae `visible`.

use std::fmt;

use serde_json::{Map, Value, json};

use crate::html::html_to_text;
use crate::madrid::isoformat;
use crate::valores::{campo, como_entero, o, python_str, truthy};

/// Lo que impide normalizar un payload: un campo obligatorio que no está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DominioError {
    mensaje: String,
}

impl DominioError {
    /// Un error con un mensaje para leer.
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
        }
    }
}

impl fmt::Display for DominioError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.mensaje)
    }
}

impl std::error::Error for DominioError {}

/// `normalise_course`: los campos del curso tal y como los devuelve `list_courses`.
///
/// # Errors
///
/// Devuelve [`DominioError`] si el payload no trae `id`, que es el único campo que el oráculo
/// indexa en vez de leer con `get`.
pub fn normalise_course(curso: &Value) -> Result<Map<String, Value>, DominioError> {
    let mapa = curso.as_object();
    let Some(id) = campo(mapa, "id").and_then(|valor| como_entero(Some(valor))) else {
        return Err(DominioError::nuevo(
            "el curso no trae id: Moodle devolvió un curso sin identificador",
        ));
    };
    let visible = match campo(mapa, "visible") {
        Some(Value::Null) | None => !truthy(campo(mapa, "hidden")),
        Some(valor) => truthy(Some(valor)),
    };
    let mut salida = Map::new();
    salida.insert("id".to_owned(), json!(id));
    salida.insert(
        "short_name".to_owned(),
        Value::String(python_str(o(
            campo(mapa, "shortname"),
            campo(mapa, "short_name"),
        ))),
    );
    salida.insert(
        "full_name".to_owned(),
        Value::String(html_to_text(
            texto(o(campo(mapa, "fullname"), campo(mapa, "full_name"))).as_deref(),
            crate::html::LIMITE_POR_DEFECTO,
        )),
    );
    salida.insert(
        "url".to_owned(),
        o(campo(mapa, "viewurl"), campo(mapa, "url"))
            .filter(|valor| truthy(Some(valor)))
            .cloned()
            .unwrap_or(Value::Null),
    );
    salida.insert(
        "start_at".to_owned(),
        opcional(campo(mapa, "startdate").and_then(marca_de_tiempo)),
    );
    salida.insert(
        "end_at".to_owned(),
        opcional(campo(mapa, "enddate").and_then(marca_de_tiempo)),
    );
    salida.insert("visible".to_owned(), json!(visible));
    salida.insert(
        "dashboard_hidden".to_owned(),
        json!(truthy(campo(mapa, "hidden"))),
    );
    salida.insert("content_is_untrusted".to_owned(), json!(true));
    Ok(salida)
}

/// `normalise_event`: los campos del evento tal y como los devuelve `list_pending_work`.
#[must_use]
pub fn normalise_event(evento: &Value) -> Map<String, Value> {
    let mapa = evento.as_object();
    let curso = campo(mapa, "course").and_then(Value::as_object);
    let accion = campo(mapa, "action").and_then(Value::as_object);
    let mut salida = Map::new();
    salida.insert(
        "event_id".to_owned(),
        json!(
            campo(mapa, "id")
                .and_then(|valor| como_entero(Some(valor)))
                .unwrap_or(0)
        ),
    );
    salida.insert(
        "name".to_owned(),
        Value::String(html_to_text(
            texto(campo(mapa, "name")).as_deref(),
            crate::html::LIMITE_POR_DEFECTO,
        )),
    );
    salida.insert(
        "description".to_owned(),
        Value::String(html_to_text(
            texto(campo(mapa, "description")).as_deref(),
            12_000,
        )),
    );
    salida.insert(
        "event_type".to_owned(),
        crudo(o(campo(mapa, "eventtype"), campo(mapa, "event_type"))),
    );
    salida.insert(
        "module".to_owned(),
        crudo(o(campo(mapa, "modulename"), campo(mapa, "module"))),
    );
    salida.insert(
        "course_id".to_owned(),
        crudo(o(campo(mapa, "courseid"), campo(curso, "id"))),
    );
    salida.insert(
        "course_name".to_owned(),
        Value::String(html_to_text(
            texto(o(campo(curso, "fullname"), campo(curso, "fullnamedisplay"))).as_deref(),
            crate::html::LIMITE_POR_DEFECTO,
        )),
    );
    salida.insert(
        "starts_at".to_owned(),
        opcional(campo(mapa, "timestart").and_then(marca_de_tiempo)),
    );
    salida.insert(
        "sort_at".to_owned(),
        opcional(campo(mapa, "timesort").and_then(marca_de_tiempo)),
    );
    salida.insert(
        "duration_seconds".to_owned(),
        campo(mapa, "timeduration")
            .cloned()
            .unwrap_or_else(|| json!(0)),
    );
    salida.insert(
        "url".to_owned(),
        campo(mapa, "url").cloned().unwrap_or(Value::Null),
    );
    salida.insert(
        "action_name".to_owned(),
        Value::String(html_to_text(
            texto(campo(accion, "name")).as_deref(),
            crate::html::LIMITE_POR_DEFECTO,
        )),
    );
    salida.insert(
        "action_url".to_owned(),
        campo(accion, "url").cloned().unwrap_or(Value::Null),
    );
    salida.insert(
        "actionable".to_owned(),
        campo(accion, "actionable").cloned().unwrap_or(Value::Null),
    );
    salida.insert(
        "time_left".to_owned(),
        Value::String(html_to_text(
            texto(campo(mapa, "formattedtime")).as_deref(),
            crate::html::LIMITE_POR_DEFECTO,
        )),
    );
    salida.insert("content_is_untrusted".to_owned(), json!(true));
    salida
}

/// `_timestamp`: un entero de Moodle a hora de Madrid en ISO 8601.
#[must_use]
pub fn marca_de_tiempo(valor: &Value) -> Option<String> {
    match valor {
        Value::Number(numero) => isoformat(numero.as_i64()?),
        Value::String(texto) if !texto.is_empty() && texto != "0" => {
            isoformat(texto.trim().parse::<i64>().ok()?)
        }
        // `None`, `""`, `"0"`, `0` y `False` son «sin fecha» en el oráculo.
        _ => None,
    }
}

fn texto(valor: Option<&Value>) -> Option<String> {
    match valor {
        Some(Value::String(texto)) => Some(texto.clone()),
        Some(Value::Null) | None => None,
        Some(otro) => Some(python_str(Some(otro))),
    }
}

fn opcional(valor: Option<String>) -> Value {
    valor.map_or(Value::Null, Value::String)
}

fn crudo(valor: Option<&Value>) -> Value {
    valor
        .filter(|valor| truthy(Some(valor)))
        .cloned()
        .unwrap_or(Value::Null)
}
