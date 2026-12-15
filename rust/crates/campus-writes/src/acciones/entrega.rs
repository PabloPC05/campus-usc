//! La entrega de una tarea: el conjunto de archivos y el envío a calificación.
//!
//! Son **dos acciones** porque son dos escrituras de Moodle y cada una merece su token y su
//! aprobación:
//!
//! 1. [`Peticion::ReemplazarArchivosEntrega`](crate::acciones::Peticion::ReemplazarArchivosEntrega)
//!    sube el conjunto aprobado y guarda la entrega (`mod_assign_save_submission`). Los ficheros se
//!    aprueban **por nombre, tamaño y SHA-256**: la vista previa pide los bytes a la fuente de
//!    contenido y los mide, así que el token se liga a lo que hay. Justo antes de enviar se vuelven
//!    a pedir y se comparan con lo aprobado; si algo cambió, no sale nada.
//! 2. [`Peticion::EnviarTareaACalificacion`](crate::acciones::Peticion::EnviarTareaACalificacion)
//!    envía el borrador a calificación (`mod_assign_submit_for_grading`), que es lo que puede
//!    bloquear la edición. Exige la declaración de entrega que Moodle pide, y no la acepta sola.
//!
//! La vista previa de las dos es un **preflight sin efecto**: resuelve el curso y la tarea leyendo
//! el módulo (el esquema del oráculo no lleva `course_id` en el cable, así que el curso es el que
//! Moodle dice que es), comprueba que la entrega está habilitada y editable, qué complementos están
//! activos y si ya hay una entrega previa. En el modo de validación real se exige además que la
//! entrega sea **nueva**: si ya existe una entrega o un intento anterior, se deniega en vez de
//! sobrescribir o reabrir nada.
//!
//! Lo que este módulo no hace: no reabre una entrega cerrada, no borra archivos, no escribe texto en
//! línea y no acepta la declaración por su cuenta.

use serde_json::{Map, Value, json};

use crate::acciones::comun::{self, avisos, entero_de, mapa, texto_remoto};
use crate::acciones::{FalloEjecucion, ResultadoEjecucion};
use crate::adjuntos::{
    Adjunto, FuenteContenido, LimitesAdjuntos, desde_fuente, desde_json, verificar_con_fuente,
};
use crate::error::ErrorEscritura;
use crate::proveedor::{EntregaArchivos, IdentidadSesion, ProveedorEscrituras};

/// El complemento de entrega que esta operación sabe conservar.
pub const COMPLEMENTO_ARCHIVOS: &str = "file";

const LIMITE_NOMBRE: usize = 500;

/// Lo que Moodle dice de la entrega, ya normalizado como en el oráculo.
///
/// Los cuatro booleanos son los cuatro campos de Moodle (`canedit`, `cansubmit`,
/// `submissionsenabled`, `locked`). No se agrupan en un tipo aparte porque viajan tal cual y
/// agruparlos escondería cuál es cuál en la vista previa.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstadoEntrega {
    /// `submitted`, `draft` o nada, si no hay entrega.
    pub estado: Option<String>,
    /// El número de intento de la entrega actual.
    pub intento: i64,
    /// Si el alumno puede editar.
    pub editable: bool,
    /// Si el alumno puede enviar a calificación.
    pub puede_enviar: bool,
    /// Si las entregas están habilitadas.
    pub entregas_habilitadas: bool,
    /// Si la entrega está bloqueada.
    pub bloqueada: bool,
    /// Los complementos de entrega activos, en minúsculas y sin repetir.
    pub complementos: Vec<String>,
    /// Los avisos de Moodle, saneados.
    pub avisos: Vec<Value>,
}

impl EstadoEntrega {
    /// Si ya hay una entrega previa: enviada o con un intento anterior.
    #[must_use]
    pub fn hay_entrega_previa(&self) -> bool {
        self.estado.as_deref() == Some("submitted") || self.intento > 0
    }

    fn json(&self) -> Value {
        json!({
            "submission_status": self.estado,
            "attempt_number": self.intento,
            "editable": self.editable,
            "can_submit": self.puede_enviar,
            "submissions_enabled": self.entregas_habilitadas,
            "locked": self.bloqueada,
            "enabled_plugins": self.complementos,
            "content_is_untrusted": true,
        })
    }
}

/// La tarea, ya ligada a su curso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tarea {
    /// El curso que Moodle declara para el módulo.
    pub course_id: i64,
    /// La instancia de `mod_assign`.
    pub assignment_id: i64,
    /// El nombre del módulo, saneado.
    pub nombre: String,
}

/// La vista previa de los archivos: preflight sin efecto.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si un nombre o un tope no vale, [`ErrorEscritura::Proveedor`] si una
/// lectura falla y [`ErrorEscritura::Protocolo`] si la tarea o el estado de la entrega no se pueden
/// interpretar.
pub fn previsualizar_archivos(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    fuente: &dyn FuenteContenido,
    cmid: i64,
    assignment_id: Option<i64>,
    nombres: &[String],
    exigir_entrega_nueva: bool,
) -> Result<Value, ErrorEscritura> {
    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;
    // El curso sale del módulo, no del cable: lo que la validación comprueba es lo que Moodle dice.
    let tarea = contexto_de_tarea(proveedor, cmid, assignment_id)?;
    // Los bytes se leen una vez y se miden aquí: el token liga nombre, tamaño y digesto.
    let archivos = desde_fuente(nombres, fuente, LimitesAdjuntos::default())?;
    let estado = estado_de_entrega(proveedor, tarea.assignment_id)?;
    let total = archivos
        .iter()
        .fold(0u64, |suma, adjunto| suma.saturating_add(adjunto.tamano()));
    let base = json!({
        "course_id": tarea.course_id,
        "course_module_id": cmid,
        "assignment_id": tarea.assignment_id,
        "assignment_name": tarea.nombre,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "files": archivos.iter().map(Adjunto::json).collect::<Vec<Value>>(),
        "total_bytes": total,
        "status": estado.json(),
    });
    if estado.bloqueada || !estado.entregas_habilitadas || !estado.editable {
        return Ok(denegado(
            "replace_submission_files",
            "submission_not_editable",
            "Moodle indica que esta entrega no es editable ahora mismo.",
            &base,
        ));
    }
    if estado.complementos.is_empty() {
        return Ok(denegado(
            "replace_submission_files",
            "submission_plugins_unknown",
            "Moodle no informó qué complementos de entrega están activos; no es seguro guardar solo una parte de la entrega.",
            &base,
        ));
    }
    if estado.complementos != [COMPLEMENTO_ARCHIVOS] {
        return Ok(denegado(
            "replace_submission_files",
            "unsupported_submission_plugins",
            "La entrega activa complementos que esta operación no puede conservar de forma atómica.",
            &base,
        ));
    }
    if exigir_entrega_nueva && estado.hay_entrega_previa() {
        return Ok(denegado(
            "replace_submission_files",
            "not_new_submission",
            "La validación real solo escribe en una entrega nueva: ya hay una entrega o un intento anterior, y no se sobrescribe ni se reabre nada.",
            &base,
        ));
    }
    Ok(json!({
        "allowed": true,
        "action": "replace_submission_files",
        "requires_confirmation": true,
        "course_id": tarea.course_id,
        "course_module_id": cmid,
        "assignment_id": tarea.assignment_id,
        "assignment_name": tarea.nombre,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "files": archivos.iter().map(Adjunto::json).collect::<Vec<Value>>(),
        "total_bytes": total,
        "status": estado.json(),
        "affected_scope": "authenticated_user_submission_only",
        "new_submission_only": exigir_entrega_nueva,
        "warning": "Esta operación reemplaza el conjunto completo de archivos de la entrega. Se subirán exactamente los ficheros con estos tamaños y digestos; si alguno cambió, no se envía nada.",
        "warnings": estado.avisos,
        "content_is_untrusted": true,
    }))
}

/// La escritura de los archivos: una sola llamada del motor al proveedor.
///
/// Los archivos que se envían son los del **contexto aprobado**, no los de la petición actual: si la
/// persona aprobó dos ficheros, se mandan esos dos, y si sus bytes ya no coinciden no se manda nada.
///
/// # Errors
///
/// [`FalloEjecucion`] si los bytes ya no son los aprobados (no se envió nada), si la subida no salió,
/// o si pudo aplicarse sin respuesta interpretable.
pub fn ejecutar_archivos(
    proveedor: &dyn ProveedorEscrituras,
    fuente: &dyn FuenteContenido,
    contexto: &Value,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let assignment_id = entero_de(contexto.get("assignment_id"), "assignment_id")
        .map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    comun::entero_positivo(assignment_id, "assignment_id")
        .map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let archivos = archivos_aprobados(contexto)
        .map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let verificados = verificar_con_fuente(&archivos, fuente, LimitesAdjuntos::default())
        .map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let entrega = EntregaArchivos::nuevo(assignment_id, verificados);
    let payload = proveedor.entregar(&entrega).map_err(|fallo| {
        if fallo.clase.pudo_aplicarse() {
            FalloEjecucion::Incierta(fallo.detalle)
        } else {
            FalloEjecucion::NoEnviada(fallo.detalle)
        }
    })?;
    Ok(ResultadoEjecucion::Aplicado(resultado_de_mutacion(
        &payload,
        "replace_submission_files",
        &json!({
            "assignment_id": assignment_id,
            "files": archivos.iter().map(Adjunto::json).collect::<Vec<Value>>(),
        }),
    )?))
}

/// La vista previa del envío a calificación: preflight sin efecto.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] si una lectura falla y [`ErrorEscritura::Protocolo`] si la tarea o
/// el estado de la entrega no se pueden interpretar.
pub fn previsualizar_envio(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    cmid: i64,
    assignment_id: Option<i64>,
    acepta_declaracion: bool,
    exigir_entrega_nueva: bool,
) -> Result<Value, ErrorEscritura> {
    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;
    let tarea = contexto_de_tarea(proveedor, cmid, assignment_id)?;
    let estado = estado_de_entrega(proveedor, tarea.assignment_id)?;
    let base = json!({
        "course_id": tarea.course_id,
        "course_module_id": cmid,
        "assignment_id": tarea.assignment_id,
        "assignment_name": tarea.nombre,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "accept_submission_statement": acepta_declaracion,
        "status": estado.json(),
    });
    if estado.bloqueada || !estado.entregas_habilitadas || !estado.puede_enviar {
        return Ok(denegado(
            "submit_assignment",
            "cannot_submit",
            "Moodle no permite enviar esta entrega para calificación.",
            &base,
        ));
    }
    if estado.estado.as_deref() == Some("submitted") {
        return Ok(denegado(
            "submit_assignment",
            "already_submitted",
            "Esta entrega ya estaba enviada para calificación; no se reenvía.",
            &base,
        ));
    }
    if !acepta_declaracion {
        return Ok(denegado(
            "submit_assignment",
            "submission_statement_not_accepted",
            "Moodle exige aceptar la declaración de entrega antes de enviar, y no se acepta por ti.",
            &base,
        ));
    }
    if exigir_entrega_nueva && estado.hay_entrega_previa() {
        return Ok(denegado(
            "submit_assignment",
            "not_new_submission",
            "La validación real solo envía una entrega nueva: ya hay un intento anterior.",
            &base,
        ));
    }
    Ok(json!({
        "allowed": true,
        "action": "submit_assignment",
        "requires_confirmation": true,
        "course_id": tarea.course_id,
        "course_module_id": cmid,
        "assignment_id": tarea.assignment_id,
        "assignment_name": tarea.nombre,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "accept_submission_statement": true,
        "status": estado.json(),
        "affected_scope": "authenticated_user_submission_only",
        "warning": "Enviar para calificación puede bloquear futuras modificaciones. Revisa antes todos los archivos y el texto.",
        "warnings": estado.avisos,
        "content_is_untrusted": true,
    }))
}

/// La escritura del envío a calificación, exactamente una vez.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió o si pudo aplicarse sin respuesta interpretable.
pub fn ejecutar_envio(
    proveedor: &dyn ProveedorEscrituras,
    contexto: &Value,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let assignment_id = entero_de(contexto.get("assignment_id"), "assignment_id")
        .map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    comun::entero_positivo(assignment_id, "assignment_id")
        .map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let payload = comun::escribir(
        proveedor,
        "mod_assign_submit_for_grading",
        &json!({
            "assignmentid": assignment_id,
            "acceptsubmissionstatement": true,
        }),
    )?;
    Ok(ResultadoEjecucion::Aplicado(resultado_de_mutacion(
        &payload,
        "submit_assignment",
        &json!({"assignment_id": assignment_id}),
    )?))
}

/// El estado de la entrega, para quien solo quiere comprobarlo sin previsualizar una escritura.
///
/// # Errors
///
/// Ver [`estado_de_entrega`].
pub fn estado(
    proveedor: &dyn ProveedorEscrituras,
    cmid: i64,
    assignment_id: Option<i64>,
) -> Result<Value, ErrorEscritura> {
    let tarea = contexto_de_tarea(proveedor, cmid, assignment_id)?;
    let estado = estado_de_entrega(proveedor, tarea.assignment_id)?;
    Ok(json!({
        "course_id": tarea.course_id,
        "course_module_id": cmid,
        "assignment_id": tarea.assignment_id,
        "assignment_name": tarea.nombre,
        "status": estado.json(),
        "new_submission": !estado.hay_entrega_previa(),
        "content_is_untrusted": true,
    }))
}

fn archivos_aprobados(contexto: &Value) -> Result<Vec<Adjunto>, ErrorEscritura> {
    let crudos = contexto
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ErrorEscritura::Peticion(
                "La vista previa no llevaba archivos; no se envía nada.".to_owned(),
            )
        })?;
    crudos.iter().map(desde_json).collect()
}

/// Comprueba que el módulo es una tarea y resuelve su curso y su instancia.
fn contexto_de_tarea(
    proveedor: &dyn ProveedorEscrituras,
    cmid: i64,
    assignment_id: Option<i64>,
) -> Result<Tarea, ErrorEscritura> {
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
    let module_id = comun::entero_positivo(entero_de(modulo.get("id"), "cm.id")?, "cm.id")?;
    let module_course =
        comun::entero_positivo(entero_de(modulo.get("course"), "cm.course")?, "cm.course")?;
    let module_type = texto_remoto(modulo.get("modname"), 100);
    let instance = comun::entero_positivo(
        entero_de(modulo.get("instance"), "cm.instance")?,
        "cm.instance",
    )?;
    if module_id != cmid {
        return Err(ErrorEscritura::Protocolo(
            "Moodle no devolvió el módulo solicitado.".to_owned(),
        ));
    }
    if module_type != "assign" {
        return Err(ErrorEscritura::Protocolo(
            "El módulo del curso no es una tarea de entrega.".to_owned(),
        ));
    }
    if let Some(declarado) = assignment_id
        && declarado != instance
    {
        return Err(ErrorEscritura::Protocolo(
            "La tarea no es la del módulo indicado.".to_owned(),
        ));
    }
    Ok(Tarea {
        course_id: module_course,
        assignment_id: instance,
        nombre: texto_remoto(modulo.get("name"), LIMITE_NOMBRE),
    })
}

fn estado_de_entrega(
    proveedor: &dyn ProveedorEscrituras,
    assignment_id: i64,
) -> Result<EstadoEntrega, ErrorEscritura> {
    let payload = comun::leer(
        proveedor,
        "mod_assign_get_submission_status",
        &json!({"assignid": assignment_id, "userid": 0, "groupid": 0}),
    )?;
    let datos = mapa(&payload, "el estado de la entrega")?;
    let intento = datos
        .get("lastattempt")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let entrega = match intento
        .get("submission")
        .or_else(|| intento.get("teamsubmission"))
    {
        Some(Value::Object(entrega)) => Some(entrega.clone()),
        Some(Value::Null) | None => None,
        Some(_) => {
            return Err(ErrorEscritura::Protocolo(
                "Moodle devolvió la entrega con un formato inesperado.".to_owned(),
            ));
        }
    };
    let estado = match entrega.as_ref().and_then(|entrega| entrega.get("status")) {
        Some(Value::String(texto)) => Some(texto.clone()),
        Some(Value::Null) | None => None,
        Some(_) => {
            return Err(ErrorEscritura::Protocolo(
                "Moodle no devolvió el estado de la entrega como texto.".to_owned(),
            ));
        }
    };
    let intento_numero = match entrega
        .as_ref()
        .and_then(|entrega| entrega.get("attemptnumber"))
    {
        Some(valor) => comun::entero_de(Some(valor), "submission.attemptnumber")?,
        None => 0,
    };
    let mut complementos = Vec::new();
    if let Some(Value::Array(lista)) = entrega.as_ref().and_then(|entrega| entrega.get("plugins")) {
        for complemento in lista.iter().filter_map(Value::as_object) {
            let Some(Value::String(tipo)) = complemento.get("type") else {
                continue;
            };
            let tipo = tipo.trim().to_lowercase();
            if !tipo.is_empty() {
                complementos.push(tipo);
            }
        }
    }
    complementos.sort();
    complementos.dedup();
    let bloqueada = booleano(intento.get("locked"));
    Ok(EstadoEntrega {
        estado,
        intento: intento_numero,
        editable: booleano(intento.get("canedit")) && !bloqueada,
        puede_enviar: booleano(intento.get("cansubmit")) && !bloqueada,
        entregas_habilitadas: booleano(intento.get("submissionsenabled")),
        bloqueada,
        complementos,
        avisos: avisos(&payload, true)?,
    })
}

fn booleano(valor: Option<&Value>) -> bool {
    match valor {
        Some(Value::Bool(cierto)) => *cierto,
        Some(Value::Number(numero)) => numero.as_i64() == Some(1),
        _ => false,
    }
}

fn resultado_de_mutacion(
    payload: &Value,
    accion: &str,
    extra: &Value,
) -> Result<Value, FalloEjecucion> {
    let Some(datos) = payload.as_object() else {
        return Err(FalloEjecucion::Incierta(format!(
            "Moodle contestó a {accion} sin una forma que se pueda leer."
        )));
    };
    let avisos =
        avisos(payload, true).map_err(|error| FalloEjecucion::Incierta(error.to_string()))?;
    let mut salida = Map::new();
    salida.insert("ok".to_owned(), Value::Bool(avisos.is_empty()));
    salida.insert("action".to_owned(), Value::String(accion.to_owned()));
    if let Value::Object(extra) = extra {
        for (clave, valor) in extra {
            salida.insert(clave.clone(), valor.clone());
        }
    }
    if let Some(Value::String(estado)) = datos.get("status") {
        salida.insert("result".to_owned(), Value::String(estado.clone()));
    }
    if let Some(Value::Number(numero)) = datos.get("submissionid") {
        salida.insert("submission_id".to_owned(), Value::Number(numero.clone()));
    }
    salida.insert(
        "partial_mutation".to_owned(),
        Value::Bool(!avisos.is_empty()),
    );
    salida.insert("warnings".to_owned(), Value::Array(avisos));
    Ok(Value::Object(salida))
}

fn denegado(accion: &str, codigo: &str, motivo: &str, base: &Value) -> Value {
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
    salida.insert("content_is_untrusted".to_owned(), Value::Bool(true));
    Value::Object(salida)
}

#[cfg(test)]
mod pruebas {
    use super::EstadoEntrega;

    fn limpia() -> EstadoEntrega {
        EstadoEntrega {
            estado: Some("draft".to_owned()),
            intento: 0,
            editable: true,
            puede_enviar: true,
            entregas_habilitadas: true,
            bloqueada: false,
            complementos: vec!["file".to_owned()],
            avisos: Vec::new(),
        }
    }

    #[test]
    fn una_entrega_previa_se_reconoce_por_estado_o_por_intento() {
        assert!(!limpia().hay_entrega_previa());
        let segunda = EstadoEntrega {
            intento: 1,
            ..limpia()
        };
        assert!(segunda.hay_entrega_previa());
        let enviada = EstadoEntrega {
            estado: Some("submitted".to_owned()),
            ..limpia()
        };
        assert!(enviada.hay_entrega_previa());
    }

    #[test]
    fn sin_entrega_todavia_no_hay_entrega_previa() {
        let nueva = EstadoEntrega {
            estado: None,
            ..limpia()
        };
        assert!(!nueva.hay_entrega_previa());
    }
}
