//! Eventos personales del calendario, portado de `contextual_actions.py`.
//!
//! El oráculo solo permite tocar eventos **personales aislados**: `eventtype == "user"`,
//! `courseid == 0`, `groupid == 0`, y del propietario autenticado. Cualquier otro evento se rechaza
//! con su código, no se «intenta y se ve». La creación comprueba además que Moodle permita eventos
//! personales (`canmanageownentries` y `"user"` entre los tipos permitidos), porque un token válido
//! no debe poder saltarse un permiso.

use serde_json::{Map, Value, json};

use crate::acciones::comun::{self, avisos, entero_de, mapa, texto_remoto};
use crate::acciones::{Alcance, FalloEjecucion, ResultadoEjecucion};
use crate::error::ErrorEscritura;
use crate::proveedor::{IdentidadSesion, ProveedorEscrituras};

/// Caracteres máximos del nombre de un evento, como el oráculo.
pub const MAX_CARACTERES_NOMBRE: usize = 255;
/// Bytes máximos de la descripción, como el oráculo.
pub const MAX_BYTES_DESCRIPCION: usize = 64 * 1024;
/// Repeticiones adicionales máximas.
pub const MAX_REPETICIONES: i64 = 52;
/// Duración máxima de un evento, en segundos (366 días).
pub const MAX_DURACION: i64 = 366 * 24 * 60 * 60;
/// El `format` HTML que usa Moodle para la descripción.
const FORMATO_HTML: i64 = 2;

/// Los valores de un evento que se quiere crear, ya juntos para que la firma no crezca.
#[derive(Debug, Clone, Copy)]
pub struct NuevoEvento<'a> {
    /// Nombre visible.
    pub nombre: &'a str,
    /// Inicio, en segundos desde la época.
    pub inicio: i64,
    /// Descripción (puede ir vacía).
    pub descripcion: &'a str,
    /// Duración en segundos.
    pub duracion: i64,
    /// Repeticiones adicionales de la serie.
    pub repeticiones: i64,
}

/// Recorta y valida el nombre del evento.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si está vacío, lleva NUL o pasa los límites.
pub fn validar_nombre(nombre: &str) -> Result<String, ErrorEscritura> {
    let texto = nombre.trim();
    if texto.is_empty() {
        return Err(ErrorEscritura::Peticion(
            "name no puede estar vacío".to_owned(),
        ));
    }
    if texto.contains('\u{0}')
        || texto.chars().count() > MAX_CARACTERES_NOMBRE
        || texto.len() > MAX_CARACTERES_NOMBRE * 4
    {
        return Err(ErrorEscritura::Peticion(
            "name supera el límite permitido".to_owned(),
        ));
    }
    Ok(texto.to_owned())
}

/// Recorta y valida la descripción, que puede ir vacía.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si lleva NUL o pasa los límites.
pub fn validar_descripcion(descripcion: &str) -> Result<String, ErrorEscritura> {
    let texto = descripcion.trim();
    if texto.contains('\u{0}') || texto.len() > MAX_BYTES_DESCRIPCION {
        return Err(ErrorEscritura::Peticion(
            "description supera el límite permitido".to_owned(),
        ));
    }
    Ok(texto.to_owned())
}

/// Valida la duración.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si es negativa o pasa de 366 días.
pub fn validar_duracion(duracion: i64) -> Result<i64, ErrorEscritura> {
    comun::entero_no_negativo(duracion, "duration", Some(MAX_DURACION))
}

/// Valida las repeticiones.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si son negativas o pasan de 52.
pub fn validar_repeticiones(repeticiones: i64) -> Result<i64, ErrorEscritura> {
    comun::entero_no_negativo(repeticiones, "repeats", Some(MAX_REPETICIONES))
}

/// La vista previa de crear un evento personal.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] o [`ErrorEscritura::Protocolo`] si los permisos de Moodle no se
/// pueden leer con seguridad.
pub fn previsualizar_creacion(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    evento: &NuevoEvento<'_>,
) -> Result<Value, ErrorEscritura> {
    let nombre = validar_nombre(evento.nombre)?;
    comun::entero_positivo(evento.inicio, "timestart")?;
    let descripcion = validar_descripcion(evento.descripcion)?;
    let duracion = validar_duracion(evento.duracion)?;
    let repeticiones = validar_repeticiones(evento.repeticiones)?;

    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;
    let acceso = comun::leer(
        proveedor,
        "core_calendar_get_calendar_access_information",
        &json!({"courseid": 0}),
    )?;
    let tipos = comun::leer(
        proveedor,
        "core_calendar_get_allowed_event_types",
        &json!({"courseid": 0}),
    )?;
    let permitidos = mapa(&tipos, "los tipos de evento permitidos")?;
    let lista = permitidos
        .get("allowedeventtypes")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ErrorEscritura::Protocolo(
                "Moodle no devolvió los tipos de evento permitidos.".to_owned(),
            )
        })?;
    if lista.iter().any(|tipo| !tipo.is_string()) {
        return Err(ErrorEscritura::Protocolo(
            "Moodle no devolvió los tipos de evento permitidos.".to_owned(),
        ));
    }
    let acceso_mapa = mapa(&acceso, "los permisos del calendario")?;
    let puede_gestionar = acceso_mapa.get("canmanageownentries") == Some(&Value::Bool(true));
    let permite_personal = lista.iter().any(|tipo| tipo.as_str() == Some("user"));
    let mut lista_avisos = avisos(&acceso, true)?;
    lista_avisos.extend(avisos(&tipos, true)?);

    if !puede_gestionar || !permite_personal {
        return Ok(json!({
            "allowed": false,
            "action": "create_personal_calendar_event",
            "code": "personal_events_not_allowed",
            "reason": "Moodle no permite crear eventos personales al usuario actual.",
            "requires_confirmation": false,
            "owner_user_id": user_id,
            "owner_full_name": nombre_usuario,
            "warnings": lista_avisos,
            "content_is_untrusted": true,
        }));
    }

    Ok(json!({
        "allowed": true,
        "action": "create_personal_calendar_event",
        "requires_confirmation": true,
        "event_type": "user",
        "owner_user_id": user_id,
        "owner_full_name": nombre_usuario,
        "name": nombre,
        "description": descripcion,
        "timestart": evento.inicio,
        "duration": duracion,
        "repeat_scope": if repeticiones == 0 { "single" } else { "series" },
        "additional_repeats_requested": repeticiones,
        "course_id": 0,
        "group_id": 0,
        "warnings": lista_avisos,
        "content_is_untrusted": true,
    }))
}

/// La creación, exactamente una vez, con el propietario esperado comprobado en la respuesta.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió o si pudo aplicarse sin respuesta.
pub fn ejecutar_creacion(
    proveedor: &dyn ProveedorEscrituras,
    contexto: &Value,
    evento: &NuevoEvento<'_>,
    clave: &str,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let no_enviada = |error: ErrorEscritura| FalloEjecucion::NoEnviada(error.to_string());
    let nombre = validar_nombre(evento.nombre).map_err(no_enviada)?;
    let descripcion = validar_descripcion(evento.descripcion).map_err(no_enviada)?;
    let duracion = validar_duracion(evento.duracion).map_err(no_enviada)?;
    let repeticiones = validar_repeticiones(evento.repeticiones).map_err(no_enviada)?;
    let esperado =
        entero_de(contexto.get("owner_user_id"), "context.owner_user_id").map_err(no_enviada)?;

    let payload = comun::escribir(
        proveedor,
        "core_calendar_create_calendar_events",
        &json!({
            "events": [{
                "name": nombre,
                "description": descripcion,
                "format": FORMATO_HTML,
                "courseid": 0,
                "groupid": 0,
                "repeats": repeticiones,
                "eventtype": "user",
                "timestart": evento.inicio,
                "timeduration": duracion,
                "visible": 1,
                "sequence": 1,
            }],
        }),
    )?;
    let resultado = interpretar_creacion(&payload, esperado, repeticiones, clave)?;
    Ok(ResultadoEjecucion::Aplicado(resultado))
}

/// La vista previa de borrar un evento personal.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] o [`ErrorEscritura::Protocolo`] si el evento no se puede leer con
/// seguridad.
pub fn previsualizar_borrado(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    evento_id: i64,
    alcance: Alcance,
) -> Result<Value, ErrorEscritura> {
    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;
    let estado = estado_del_evento(proveedor, evento_id, user_id, &nombre_usuario, alcance)?;

    if let Some((codigo, motivo)) = estado.denegacion(user_id, alcance) {
        return Ok(rechazo(&estado.contexto, codigo, motivo));
    }

    let mut salida = Map::new();
    salida.insert("allowed".to_owned(), Value::Bool(true));
    salida.insert(
        "action".to_owned(),
        Value::String("delete_personal_calendar_event".to_owned()),
    );
    salida.insert("requires_confirmation".to_owned(), Value::Bool(true));
    salida.insert(
        "affected_scope".to_owned(),
        Value::String(
            if alcance == Alcance::Serie {
                "all_occurrences_in_series"
            } else {
                "this_occurrence_only"
            }
            .to_owned(),
        ),
    );
    if let Value::Object(contexto) = estado.contexto {
        for (clave, valor) in contexto {
            salida.insert(clave, valor);
        }
    }
    Ok(Value::Object(salida))
}

/// El borrado, exactamente una vez.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió o si pudo aplicarse sin respuesta.
pub fn ejecutar_borrado(
    proveedor: &dyn ProveedorEscrituras,
    evento_id: i64,
    alcance: Alcance,
    clave: &str,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    comun::escribir(
        proveedor,
        "core_calendar_delete_calendar_events",
        &json!({"events": [{"eventid": evento_id, "repeat": alcance == Alcance::Serie}]}),
    )?;
    Ok(ResultadoEjecucion::Aplicado(json!({
        "ok": true,
        "action": "delete_personal_calendar_event",
        "event_id": evento_id,
        "repeat_scope": alcance.texto(),
        "client_request_id": clave,
        "result": "acknowledged",
    })))
}

struct EstadoEvento {
    propietario: i64,
    tipo: String,
    curso: i64,
    grupo: i64,
    repeticion: i64,
    puede_gestionar: bool,
    contexto: Value,
}

impl EstadoEvento {
    /// El primer motivo por el que este evento no se puede borrar, si lo hay.
    fn denegacion(&self, user_id: i64, alcance: Alcance) -> Option<(&'static str, &'static str)> {
        if self.tipo != "user" || self.curso != 0 || self.grupo != 0 {
            return Some((
                "not_a_personal_event",
                "El evento no es un evento personal aislado del usuario.",
            ));
        }
        if self.propietario != user_id {
            return Some(("not_event_owner", "El evento pertenece a otro usuario."));
        }
        if !self.puede_gestionar {
            return Some((
                "cannot_manage_own_events",
                "Moodle no permite eliminar eventos personales al usuario actual.",
            ));
        }
        if alcance == Alcance::Serie && self.repeticion <= 0 {
            return Some((
                "event_is_not_repeated",
                "No se puede confirmar un borrado de serie porque el evento no es repetido.",
            ));
        }
        None
    }
}

fn estado_del_evento(
    proveedor: &dyn ProveedorEscrituras,
    evento_id: i64,
    user_id: i64,
    nombre_usuario: &str,
    alcance: Alcance,
) -> Result<EstadoEvento, ErrorEscritura> {
    let payload = comun::leer(
        proveedor,
        "core_calendar_get_calendar_event_by_id",
        &json!({"eventid": evento_id}),
    )?;
    let sobre = mapa(&payload, "el evento del calendario")?;
    let evento = mapa(
        sobre.get("event").unwrap_or(&Value::Null),
        "el evento del calendario",
    )?;
    let acceso = comun::leer(
        proveedor,
        "core_calendar_get_calendar_access_information",
        &json!({"courseid": 0}),
    )?;
    let propietario = entero_de(evento.get("userid"), "event.userid")?;
    let tipo = evento
        .get("eventtype")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let curso = match evento.get("courseid") {
        Some(valor) => entero_de(Some(valor), "event.courseid")?,
        None => 0,
    };
    let grupo = match evento.get("groupid") {
        Some(valor) => entero_de(Some(valor), "event.groupid")?,
        None => 0,
    };
    let repeticion = match evento.get("repeatid") {
        Some(Value::Null) | None => 0,
        Some(valor) => entero_de(Some(valor), "event.repeatid")?,
    };
    let mut lista_avisos = avisos(&payload, true)?;
    lista_avisos.extend(avisos(&acceso, true)?);
    let contexto = json!({
        "event_id": evento_id,
        "event_name": texto_remoto(evento.get("name"), MAX_CARACTERES_NOMBRE),
        "owner_user_id": propietario,
        "current_user_id": user_id,
        "current_user_full_name": nombre_usuario,
        "repeat_id": if repeticion > 0 { json!(repeticion) } else { Value::Null },
        "repeat_scope": alcance.texto(),
        "warnings": lista_avisos,
        "content_is_untrusted": true,
    });
    let puede_gestionar = acceso
        .get("canmanageownentries")
        .is_some_and(|valor| valor == &Value::Bool(true));
    Ok(EstadoEvento {
        propietario,
        tipo,
        curso,
        grupo,
        repeticion,
        puede_gestionar,
        contexto,
    })
}

fn rechazo(contexto: &Value, codigo: &str, motivo: &str) -> Value {
    let mut salida = Map::new();
    salida.insert("allowed".to_owned(), Value::Bool(false));
    salida.insert(
        "action".to_owned(),
        Value::String("delete_personal_calendar_event".to_owned()),
    );
    salida.insert("code".to_owned(), Value::String(codigo.to_owned()));
    salida.insert("reason".to_owned(), Value::String(motivo.to_owned()));
    salida.insert("requires_confirmation".to_owned(), Value::Bool(false));
    if let Value::Object(contexto) = contexto {
        for (clave, valor) in contexto {
            salida.insert(clave.clone(), valor.clone());
        }
    }
    Value::Object(salida)
}

fn interpretar_creacion(
    payload: &Value,
    esperado: i64,
    repeticiones: i64,
    clave: &str,
) -> Result<Value, FalloEjecucion> {
    let datos = payload.as_object().ok_or_else(|| {
        FalloEjecucion::Incierta(
            "Moodle contestó a la creación del evento sin una forma que se pueda leer.".to_owned(),
        )
    })?;
    let eventos = datos
        .get("events")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            FalloEjecucion::Incierta(
                "Moodle no devolvió los eventos creados como lista.".to_owned(),
            )
        })?;
    let lista_avisos =
        avisos(payload, true).map_err(|error| FalloEjecucion::Incierta(error.to_string()))?;
    let mut ids = Vec::with_capacity(eventos.len());
    let mut propietarios = Vec::with_capacity(eventos.len());
    for evento in eventos {
        let objeto = evento.as_object().ok_or_else(|| {
            FalloEjecucion::Incierta("Moodle devolvió un evento creado ilegible.".to_owned())
        })?;
        ids.push(Value::from(
            entero_de(objeto.get("id"), "event.id")
                .map_err(|error| FalloEjecucion::Incierta(error.to_string()))?,
        ));
        propietarios.push(
            entero_de(objeto.get("userid"), "event.userid")
                .map_err(|error| FalloEjecucion::Incierta(error.to_string()))?,
        );
    }
    let propietario_verificado = propietarios
        .iter()
        .all(|propietario| *propietario == esperado);
    let sin_avisos = lista_avisos.is_empty();
    Ok(json!({
        "ok": !eventos.is_empty() && sin_avisos && propietario_verificado,
        "action": "create_personal_calendar_event",
        "client_request_id": clave,
        "event_ids": ids,
        "repeat_scope": if repeticiones == 0 { "single" } else { "series" },
        "owner_verified": propietario_verificado,
        "warnings": lista_avisos,
        "partial_mutation": !eventos.is_empty() && (!sin_avisos || !propietario_verificado),
    }))
}
