//! Finalización de actividades y de cursos propios, portado de `activity_actions.py`.
//!
//! El módulo del oráculo no acepta un `userid` en la mutación: Moodle pone la cuenta autenticada.
//! Aquí se respeta igual, y se añade una comprobación que el oráculo hace por otro camino: el
//! `userid` de `site_info` tiene que ser el de la sesión abierta antes de escribir
//! ([`comun::identidad_de_moodle`]).

use serde_json::{Map, Value, json};

use crate::acciones::comun::{self, avisos, booleano_de, entero_de, mapa, texto_remoto};
use crate::acciones::{FalloEjecucion, ResultadoEjecucion};
use crate::error::ErrorEscritura;
use crate::proveedor::{IdentidadSesion, ProveedorEscrituras};

/// Cuánto texto de nombre de módulo se devuelve.
const LIMITE_NOMBRE_MODULO: usize = 500;
/// Cuánto texto de tipo de módulo se devuelve.
const LIMITE_TIPO_MODULO: usize = 100;

/// La vista previa de marcar o desmarcar la finalización manual de un módulo propio.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] si una lectura falla y [`ErrorEscritura::Protocolo`] si un payload
/// no se puede interpretar.
pub fn previsualizar_actualizacion(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    course_id: i64,
    cmid: i64,
    completada: bool,
) -> Result<Value, ErrorEscritura> {
    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;
    let (modulo, contexto_modulo) = contexto_del_modulo(proveedor, course_id, cmid)?;
    let contexto_base = json!({
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
    });
    if !finalizacion_manual(&modulo) {
        return Ok(rechazo(
            "update_activity_completion_status_manually",
            "activity_completion_not_manual",
            "El módulo no declara finalización manual disponible.",
            &contexto_base,
            &contexto_modulo,
        ));
    }

    let estados = comun::leer(
        proveedor,
        "core_completion_get_activities_completion_status",
        &json!({"courseid": course_id, "userid": user_id}),
    )?;
    let estado = estado_del_modulo(&estados, cmid)?;
    let actual = entero_de(
        estado
            .get("state")
            .or_else(|| estado.get("completionstate")),
        "status.state",
    )?;
    if !(0..=3).contains(&actual) {
        return Err(ErrorEscritura::Protocolo(
            "Moodle devolvió un estado de finalización no válido.".to_owned(),
        ));
    }
    let mut avisos_combinados = avisos(&contexto_modulo, false)?;
    avisos_combinados.extend(avisos(&estados, false)?);

    Ok(json!({
        "allowed": true,
        "action": "update_activity_completion_status_manually",
        "requires_confirmation": true,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "course_id": course_id,
        "cmid": cmid,
        "module_name": contexto_modulo.get("module_name").cloned().unwrap_or(Value::Null),
        "module_type": contexto_modulo.get("module_type").cloned().unwrap_or(Value::Null),
        "current_state": actual,
        "completed": completada,
        "affected_scope": "authenticated_user_activity_only",
        "warnings": avisos_combinados,
        "content_is_untrusted": true,
    }))
}

/// La escritura, exactamente una vez.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió o si pudo aplicarse sin respuesta.
pub fn ejecutar_actualizacion(
    proveedor: &dyn ProveedorEscrituras,
    cmid: i64,
    completada: bool,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let payload = comun::escribir(
        proveedor,
        "core_completion_update_activity_completion_status_manually",
        &json!({"cmid": cmid, "completed": completada}),
    )?;
    let resultado = resultado_de_mutacion(
        &payload,
        "update_activity_completion_status_manually",
        &json!({"cmid": cmid, "completed": completada}),
    )?;
    Ok(ResultadoEjecucion::Aplicado(resultado))
}

/// La vista previa de marcar un curso propio como completado.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] si una lectura falla y [`ErrorEscritura::Protocolo`] si el payload
/// de finalización no se entiende.
pub fn previsualizar_curso(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    course_id: i64,
) -> Result<Value, ErrorEscritura> {
    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;
    let payload = comun::leer(
        proveedor,
        "core_completion_get_course_completion_status",
        &json!({"courseid": course_id, "userid": user_id}),
    )?;
    let envelope = mapa(&payload, "el estado de finalización del curso")?;
    let estado = mapa(
        envelope
            .get("completionstatus")
            .ok_or(Value::Null)
            .unwrap_or(&Value::Null),
        "completionstatus del curso",
    )?;
    let criterio = criterio_de_auto_finalizacion(estado)?;
    let curso_completado = booleano_de(estado.get("completed"), "course.completed")?;
    let criterio_completado = match &criterio {
        Some(criterio) => Some(booleano_de(criterio.get("complete"), "criterion.complete")?),
        None => None,
    };
    let criterio_json = criterio.as_ref().map(|criterio| {
        json!({
            "type": 1,
            "title": texto_remoto(criterio.get("title"), LIMITE_NOMBRE_MODULO),
            "complete": criterio_completado.unwrap_or(false),
        })
    });
    let contexto = json!({
        "course_id": course_id,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "course_completed": curso_completado,
        "self_completion_criterion": criterio_json,
        "affected_scope": "authenticated_user_course_only",
        "warnings": avisos(&payload, false)?,
        "content_is_untrusted": true,
    });
    if criterio.is_none() {
        return Ok(rechazo(
            "mark_course_self_completed",
            "self_completion_not_allowed",
            "Moodle no declara un criterio de auto-finalización para este curso.",
            &contexto,
            &Value::Object(Map::new()),
        ));
    }
    if criterio_completado == Some(true) {
        return Ok(rechazo(
            "mark_course_self_completed",
            "course_already_completed",
            "El criterio de auto-finalización ya está completado para la cuenta actual.",
            &contexto,
            &Value::Object(Map::new()),
        ));
    }
    Ok(json!({
        "allowed": true,
        "action": "mark_course_self_completed",
        "requires_confirmation": true,
        "course_id": course_id,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "course_completed": curso_completado,
        "self_completion_criterion": contexto["self_completion_criterion"].clone(),
        "affected_scope": "authenticated_user_course_only",
        "warnings": contexto["warnings"].clone(),
        "content_is_untrusted": true,
    }))
}

/// La escritura de auto-finalización del curso, exactamente una vez.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió o si pudo aplicarse sin respuesta.
pub fn ejecutar_curso(
    proveedor: &dyn ProveedorEscrituras,
    course_id: i64,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let payload = comun::escribir(
        proveedor,
        "core_completion_mark_course_self_completed",
        &json!({"courseid": course_id}),
    )?;
    let resultado = resultado_de_mutacion(
        &payload,
        "mark_course_self_completed",
        &json!({"course_id": course_id}),
    )?;
    Ok(ResultadoEjecucion::Aplicado(resultado))
}

fn contexto_del_modulo(
    proveedor: &dyn ProveedorEscrituras,
    course_id: i64,
    cmid: i64,
) -> Result<(Map<String, Value>, Value), ErrorEscritura> {
    let payload = comun::leer(
        proveedor,
        "core_course_get_course_module",
        &json!({"cmid": cmid}),
    )?;
    let sobre = mapa(&payload, "el módulo del curso")?;
    let modulo = match sobre.get("cm") {
        Some(Value::Object(modulo)) => modulo.clone(),
        _ => sobre.clone(),
    };
    let module_id = match modulo.get("id") {
        Some(valor) => entero_de(Some(valor), "cm.id")?,
        None => cmid,
    };
    let module_course = entero_de(modulo.get("course"), "cm.course")?;
    if module_id != cmid || module_course != course_id {
        return Err(ErrorEscritura::Protocolo(
            "El módulo no pertenece al curso solicitado.".to_owned(),
        ));
    }
    let contexto = json!({
        "course_id": course_id,
        "cmid": cmid,
        "module_id": module_id,
        "module_course_id": module_course,
        "module_name": texto_remoto(modulo.get("name"), LIMITE_NOMBRE_MODULO),
        "module_type": texto_remoto(
            modulo.get("modname").or_else(|| modulo.get("modulename")),
            LIMITE_TIPO_MODULO,
        ),
        "completion_mode": modulo.get("completion").cloned().unwrap_or(Value::Null),
        "warnings": avisos(&payload, false)?,
        "content_is_untrusted": true,
    });
    Ok((modulo, contexto))
}

fn finalizacion_manual(modulo: &Map<String, Value>) -> bool {
    match modulo.get("completion") {
        Some(Value::Number(numero)) => numero.as_i64() == Some(1),
        Some(Value::String(texto)) => texto == "1" || texto == "manual",
        _ => false,
    }
}

fn estado_del_modulo(payload: &Value, cmid: i64) -> Result<Map<String, Value>, ErrorEscritura> {
    let datos = mapa(payload, "el estado de finalización")?;
    let crudos = datos
        .get("statuses")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ErrorEscritura::Protocolo("Moodle no devolvió statuses como lista.".to_owned())
        })?;
    let mut encontrados = crudos
        .iter()
        .filter_map(Value::as_object)
        .filter(|estado| entero_de(estado.get("cmid"), "status.cmid").is_ok_and(|id| id == cmid));
    let primero = encontrados.next().cloned();
    if encontrados.next().is_some() {
        return Err(ErrorEscritura::Protocolo(
            "Moodle no identificó un estado único para el módulo.".to_owned(),
        ));
    }
    primero.ok_or_else(|| {
        ErrorEscritura::Protocolo("Moodle no identificó un estado único para el módulo.".to_owned())
    })
}

fn criterio_de_auto_finalizacion(
    estado: &Map<String, Value>,
) -> Result<Option<Map<String, Value>>, ErrorEscritura> {
    let crudos = estado
        .get("completions")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ErrorEscritura::Protocolo(
                "Moodle no devolvió los criterios de finalización.".to_owned(),
            )
        })?;
    let mut criterios = crudos
        .iter()
        .filter_map(Value::as_object)
        .filter(|criterio| {
            entero_de(criterio.get("type"), "criterion.type").is_ok_and(|tipo| tipo == 1)
        });
    let primero = criterios.next().cloned();
    if criterios.next().is_some() {
        return Err(ErrorEscritura::Protocolo(
            "Moodle devolvió varios criterios de auto-finalización.".to_owned(),
        ));
    }
    Ok(primero)
}

fn rechazo(accion: &str, codigo: &str, motivo: &str, base: &Value, extra: &Value) -> Value {
    let mut salida = Map::new();
    salida.insert("allowed".to_owned(), Value::Bool(false));
    salida.insert("action".to_owned(), Value::String(accion.to_owned()));
    salida.insert("code".to_owned(), Value::String(codigo.to_owned()));
    salida.insert("reason".to_owned(), Value::String(motivo.to_owned()));
    salida.insert("requires_confirmation".to_owned(), Value::Bool(false));
    if let Value::Object(base) = base {
        for (clave, valor) in base {
            salida.insert(clave.clone(), valor.clone());
        }
    }
    if let Value::Object(extra) = extra {
        for (clave, valor) in extra {
            salida.insert(clave.clone(), valor.clone());
        }
    }
    Value::Object(salida)
}

fn resultado_de_mutacion(
    payload: &Value,
    accion: &str,
    extra: &Value,
) -> Result<Value, FalloEjecucion> {
    let datos = payload.as_object().ok_or_else(|| {
        FalloEjecucion::Incierta(format!(
            "Moodle contestó a {accion} sin una forma que se pueda leer."
        ))
    })?;
    let status = datos
        .get("status")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            FalloEjecucion::Incierta(format!("Moodle no confirmó el resultado de {accion}."))
        })?;
    let avisos =
        avisos(payload, false).map_err(|error| FalloEjecucion::Incierta(error.to_string()))?;
    let mut salida = Map::new();
    salida.insert("ok".to_owned(), Value::Bool(status && avisos.is_empty()));
    salida.insert("action".to_owned(), Value::String(accion.to_owned()));
    if let Value::Object(extra) = extra {
        for (clave, valor) in extra {
            salida.insert(clave.clone(), valor.clone());
        }
    }
    salida.insert("warnings".to_owned(), Value::Array(avisos.clone()));
    salida.insert(
        "result".to_owned(),
        Value::String(if status { "acknowledged" } else { "rejected" }.to_owned()),
    );
    salida.insert(
        "partial_mutation".to_owned(),
        Value::Bool(!avisos.is_empty()),
    );
    Ok(Value::Object(salida))
}
