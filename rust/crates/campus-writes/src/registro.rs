//! El módulo de registro: qué se anuncia y cómo se despacha, sin tocar el servidor global.
//!
//! Este crate **no** añade herramientas al servidor Rust del piloto. Entrega dos piezas y el
//! integrador decide dónde van:
//!
//! - [`descriptores`] y [`anuncio`] devuelven las entradas de `tools/list` copiadas literalmente del
//!   oráculo (`fixtures/herramientas.json`, extraído de `tools/list` de #34). No se inventan
//!   esquemas ni descripciones: si el oráculo cambia una firma, la copia se regenera.
//! - [`despachar`] traduce los argumentos del cable a [`Peticion`] y llama al [`Motor`].
//!
//! En [`Modo::SoloLectura`] el anuncio deja fuera las ocho herramientas que escriben, que es el
//! modo por defecto. En [`Modo::Validacion`] solo salen las cuatro que el procedimiento de
//! validación permite (archivos de entrega y finalización manual), ni una más. Los cuestionarios no
//! aparecen en ninguna lista y, si alguien los llama por su nombre, [`despachar`] responde con un
//! rechazo explícito (`blocked`, `quiz_requires_proven_safety`).

use std::sync::OnceLock;

use serde_json::{Map, Value, json};

use crate::acciones::{Alcance, Peticion, cuestionarios};
use crate::error::ErrorEscritura;
use crate::motor::{Modo, Motor};

/// Las dieciséis herramientas de los dos lotes, tal y como las anuncia el oráculo.
pub const CATALOGO: &str = include_str!("../fixtures/herramientas.json");

/// Lo que la validación real puede anunciar: archivos de entrega y finalización manual.
pub const HERRAMIENTAS_DE_VALIDACION: [&str; 6] = [
    "preview_replace_submission_files",
    "replace_submission_files",
    "preview_submit_assignment",
    "submit_assignment",
    "preview_update_activity_completion_status_manually",
    "update_activity_completion_status_manually",
];

/// El catálogo parseado, una sola vez.
fn catalogo() -> &'static Value {
    static CATALOGO_JSON: OnceLock<Value> = OnceLock::new();
    CATALOGO_JSON.get_or_init(|| {
        serde_json::from_str(CATALOGO)
            .expect("el catálogo de herramientas empaquetado es JSON válido")
    })
}

/// Las herramientas del lote, en el orden del oráculo.
#[must_use]
pub fn todas() -> Vec<Value> {
    catalogo()
        .get("herramientas")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Las herramientas que se anuncian en un modo.
///
/// En [`Modo::SoloLectura`] solo las que declaran `readOnlyHint: true`, que son las ocho vistas
/// previas: el cliente no ve ninguna herramienta que escriba. En [`Modo::Validacion`] solo las del
/// procedimiento, que son las de entrega y finalización manual.
#[must_use]
pub fn descriptores(modo: Modo) -> Vec<Value> {
    todas()
        .into_iter()
        .filter(|herramienta| match modo {
            Modo::EscriturasConAprobacion => true,
            Modo::SoloLectura => lectura(herramienta),
            Modo::Validacion => herramienta
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|nombre| HERRAMIENTAS_DE_VALIDACION.contains(&nombre)),
        })
        .collect()
}

/// El `tools/list` de este lote en un modo.
#[must_use]
pub fn anuncio(modo: Modo) -> Value {
    json!({ "tools": descriptores(modo) })
}

/// Si una entrada del catálogo declara no escribir.
#[must_use]
pub fn lectura(herramienta: &Value) -> bool {
    herramienta
        .get("annotations")
        .and_then(|anotaciones| anotaciones.get("readOnlyHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Ejecuta una llamada del cable.
///
/// # Errors
///
/// - [`ErrorEscritura::Bloqueada`] para las herramientas de cuestionario.
/// - [`ErrorEscritura::Peticion`] con `Unknown tool: <nombre>` si no es de este lote, o si los
///   argumentos no tienen la forma del esquema.
/// - Cualquier error del [`Motor`].
pub fn despachar(motor: &Motor, nombre: &str, argumentos: &Value) -> Result<Value, ErrorEscritura> {
    if cuestionarios::esta_bloqueada(nombre) {
        return Err(ErrorEscritura::Bloqueada(
            cuestionarios::motivo().to_owned(),
        ));
    }
    let (peticion, token) = peticion_de(nombre, argumentos)?;
    match token {
        None => motor.previsualizar(&peticion),
        Some(token) => motor.ejecutar(&peticion, &token),
    }
}

/// Las herramientas del lote 1: finalización y calendario personal.
fn peticion_contextual(
    mapa: &Map<String, Value>,
    nombre: &str,
) -> Result<Option<Peticion>, ErrorEscritura> {
    let peticion = match nombre {
        "preview_update_activity_completion_status_manually" => {
            solo(mapa, &["course_id", "cmid", "completed"])?;
            Peticion::ActualizarFinalizacionManual {
                course_id: exigir_entero(mapa, "course_id")?,
                cmid: exigir_entero(mapa, "cmid")?,
                completada: exigir_booleano(mapa, "completed")?,
            }
        }
        "update_activity_completion_status_manually" => {
            solo(
                mapa,
                &["course_id", "cmid", "completed", "confirmation_token"],
            )?;
            Peticion::ActualizarFinalizacionManual {
                course_id: exigir_entero(mapa, "course_id")?,
                cmid: exigir_entero(mapa, "cmid")?,
                completada: exigir_booleano(mapa, "completed")?,
            }
        }
        "preview_mark_course_self_completed" => {
            solo(mapa, &["course_id"])?;
            Peticion::MarcarCursoAutoFinalizado {
                course_id: exigir_entero(mapa, "course_id")?,
            }
        }
        "mark_course_self_completed" => {
            solo(mapa, &["course_id", "confirmation_token"])?;
            Peticion::MarcarCursoAutoFinalizado {
                course_id: exigir_entero(mapa, "course_id")?,
            }
        }
        "preview_create_personal_calendar_event" => {
            solo(
                mapa,
                &["name", "timestart", "description", "duration", "repeats"],
            )?;
            Peticion::CrearEventoPersonal {
                nombre: exigir_texto(mapa, "name")?,
                inicio: exigir_entero(mapa, "timestart")?,
                descripcion: texto_opcional(mapa, "description"),
                duracion: entero_opcional(mapa, "duration")?,
                repeticiones: entero_opcional(mapa, "repeats")?,
            }
        }
        "create_personal_calendar_event" => {
            solo(
                mapa,
                &[
                    "name",
                    "timestart",
                    "confirmation_token",
                    "description",
                    "duration",
                    "repeats",
                ],
            )?;
            Peticion::CrearEventoPersonal {
                nombre: exigir_texto(mapa, "name")?,
                inicio: exigir_entero(mapa, "timestart")?,
                descripcion: texto_opcional(mapa, "description"),
                duracion: entero_opcional(mapa, "duration")?,
                repeticiones: entero_opcional(mapa, "repeats")?,
            }
        }
        "preview_delete_personal_calendar_event" => {
            solo(mapa, &["event_id", "scope"])?;
            Peticion::BorrarEventoPersonal {
                evento_id: exigir_entero(mapa, "event_id")?,
                alcance: alcance_de(mapa)?,
            }
        }
        "delete_personal_calendar_event" => {
            solo(mapa, &["event_id", "confirmation_token", "scope"])?;
            Peticion::BorrarEventoPersonal {
                evento_id: exigir_entero(mapa, "event_id")?,
                alcance: alcance_de(mapa)?,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(peticion))
}

/// Las herramientas de entrega: archivos y envío a calificación.
fn peticion_entrega(
    mapa: &Map<String, Value>,
    nombre: &str,
) -> Result<Option<Peticion>, ErrorEscritura> {
    let peticion = match nombre {
        "preview_replace_submission_files" => {
            solo(mapa, &["assignment_id", "file_paths", "course_module_id"])?;
            Peticion::ReemplazarArchivosEntrega {
                cmid: exigir_cmid(mapa)?,
                assignment_id: entero_anulable(mapa, "assignment_id")?,
                archivos: exigir_textos(mapa, "file_paths")?,
            }
        }
        "replace_submission_files" => {
            solo(
                mapa,
                &[
                    "assignment_id",
                    "file_paths",
                    "confirmation_token",
                    "course_module_id",
                ],
            )?;
            Peticion::ReemplazarArchivosEntrega {
                cmid: exigir_cmid(mapa)?,
                assignment_id: entero_anulable(mapa, "assignment_id")?,
                archivos: exigir_textos(mapa, "file_paths")?,
            }
        }
        "preview_submit_assignment" => {
            solo(
                mapa,
                &[
                    "assignment_id",
                    "accept_submission_statement",
                    "course_module_id",
                ],
            )?;
            Peticion::EnviarTareaACalificacion {
                cmid: exigir_cmid(mapa)?,
                assignment_id: entero_anulable(mapa, "assignment_id")?,
                acepta_declaracion: booleano_opcional(mapa, "accept_submission_statement")?,
            }
        }
        "submit_assignment" => {
            solo(
                mapa,
                &[
                    "assignment_id",
                    "accept_submission_statement",
                    "confirmation_token",
                    "course_module_id",
                ],
            )?;
            Peticion::EnviarTareaACalificacion {
                cmid: exigir_cmid(mapa)?,
                assignment_id: entero_anulable(mapa, "assignment_id")?,
                acepta_declaracion: booleano_opcional(mapa, "accept_submission_statement")?,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(peticion))
}

/// Las herramientas sociales: discusión de foro y mensaje directo.
fn peticion_social(
    mapa: &Map<String, Value>,
    nombre: &str,
) -> Result<Option<Peticion>, ErrorEscritura> {
    let peticion = match nombre {
        "preview_create_forum_discussion" => {
            solo(
                mapa,
                &["course_id", "forum_id", "subject", "message", "group_id"],
            )?;
            Peticion::CrearDiscusionForo {
                course_id: exigir_entero(mapa, "course_id")?,
                forum_id: exigir_entero(mapa, "forum_id")?,
                asunto: exigir_texto(mapa, "subject")?,
                mensaje: exigir_texto(mapa, "message")?,
                grupo_id: entero_opcional(mapa, "group_id")?,
            }
        }
        "create_forum_discussion" => {
            solo(
                mapa,
                &[
                    "course_id",
                    "forum_id",
                    "subject",
                    "message",
                    "confirmation_token",
                    "group_id",
                ],
            )?;
            Peticion::CrearDiscusionForo {
                course_id: exigir_entero(mapa, "course_id")?,
                forum_id: exigir_entero(mapa, "forum_id")?,
                asunto: exigir_texto(mapa, "subject")?,
                mensaje: exigir_texto(mapa, "message")?,
                grupo_id: entero_opcional(mapa, "group_id")?,
            }
        }
        "preview_message" => {
            solo(mapa, &["recipient_user_id", "text"])?;
            Peticion::EnviarMensaje {
                destinatario: exigir_entero(mapa, "recipient_user_id")?,
                texto: exigir_texto(mapa, "text")?,
            }
        }
        "send_message" => {
            solo(mapa, &["recipient_user_id", "text", "confirmation_token"])?;
            Peticion::EnviarMensaje {
                destinatario: exigir_entero(mapa, "recipient_user_id")?,
                texto: exigir_texto(mapa, "text")?,
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(peticion))
}

/// Traduce una llamada del cable a una petición tipada y, si la herramienta escribe, su token.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si la herramienta no es de este lote o los argumentos no encajan.
pub fn peticion_de(
    nombre: &str,
    argumentos: &Value,
) -> Result<(Peticion, Option<String>), ErrorEscritura> {
    let mapa = argumentos.as_object().cloned().unwrap_or_default();
    let peticion = peticion_contextual(&mapa, nombre)?
        .or(peticion_entrega(&mapa, nombre)?)
        .or(peticion_social(&mapa, nombre)?)
        .ok_or_else(|| ErrorEscritura::Peticion(format!("Unknown tool: {nombre}")))?;
    let token = if escribe(nombre) {
        Some(exigir_texto(&mapa, "confirmation_token")?)
    } else {
        None
    };
    Ok((peticion, token))
}

/// Si la herramienta gasta un token de confirmación.
fn escribe(nombre: &str) -> bool {
    matches!(
        nombre,
        "update_activity_completion_status_manually"
            | "mark_course_self_completed"
            | "create_personal_calendar_event"
            | "delete_personal_calendar_event"
            | "replace_submission_files"
            | "submit_assignment"
            | "create_forum_discussion"
            | "send_message"
    )
}

/// El módulo del curso. En este lote es obligatorio: sin módulo no se puede comprobar de qué curso
/// es la tarea, y sin eso no se escribe.
fn exigir_cmid(mapa: &Map<String, Value>) -> Result<i64, ErrorEscritura> {
    match entero_anulable(mapa, "course_module_id")? {
        Some(cmid) if cmid > 0 => Ok(cmid),
        Some(_) => Err(ErrorEscritura::Peticion(
            "course_module_id debe ser un entero positivo".to_owned(),
        )),
        None => Err(ErrorEscritura::Peticion(
            "course_module_id es obligatorio: sin el módulo no se puede comprobar el curso de la tarea."
                .to_owned(),
        )),
    }
}

fn entero_anulable(mapa: &Map<String, Value>, clave: &str) -> Result<Option<i64>, ErrorEscritura> {
    match mapa.get(clave) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => Ok(Some(exigir_entero(mapa, clave)?)),
    }
}

fn booleano_opcional(mapa: &Map<String, Value>, clave: &str) -> Result<bool, ErrorEscritura> {
    match mapa.get(clave) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(valor)) => Ok(*valor),
        Some(_) => Err(ErrorEscritura::Peticion(format!(
            "`{clave}` debe ser booleano"
        ))),
    }
}

fn exigir_textos(mapa: &Map<String, Value>, clave: &str) -> Result<Vec<String>, ErrorEscritura> {
    let Some(valor) = mapa.get(clave) else {
        return Err(ErrorEscritura::Peticion(format!(
            "Falta el argumento `{clave}`."
        )));
    };
    let lista = valor.as_array().ok_or_else(|| {
        ErrorEscritura::Peticion(format!("`{clave}` debe ser una lista de textos"))
    })?;
    lista
        .iter()
        .map(|elemento| {
            elemento.as_str().map(str::to_owned).ok_or_else(|| {
                ErrorEscritura::Peticion(format!("`{clave}` debe ser una lista de textos"))
            })
        })
        .collect()
}

fn alcance_de(mapa: &Map<String, Value>) -> Result<Alcance, ErrorEscritura> {
    match mapa.get("scope") {
        None => Ok(Alcance::Unica),
        Some(Value::String(texto)) => Alcance::desde_texto(texto),
        Some(_) => Err(ErrorEscritura::Peticion(
            "scope debe ser 'single' o 'series'".to_owned(),
        )),
    }
}

fn solo(mapa: &Map<String, Value>, permitidas: &[&str]) -> Result<(), ErrorEscritura> {
    if let Some(sobrante) = mapa
        .keys()
        .find(|clave| !permitidas.contains(&clave.as_str()))
    {
        return Err(ErrorEscritura::Peticion(format!(
            "El argumento `{sobrante}` no forma parte de esta herramienta."
        )));
    }
    Ok(())
}

fn exigir_entero(mapa: &Map<String, Value>, clave: &str) -> Result<i64, ErrorEscritura> {
    match mapa.get(clave) {
        Some(Value::Number(numero)) => numero
            .as_i64()
            .ok_or_else(|| ErrorEscritura::Peticion(format!("`{clave}` debe ser un entero"))),
        Some(_) => Err(ErrorEscritura::Peticion(format!(
            "`{clave}` debe ser un entero"
        ))),
        None => Err(ErrorEscritura::Peticion(format!(
            "Falta el argumento `{clave}`."
        ))),
    }
}

fn entero_opcional(mapa: &Map<String, Value>, clave: &str) -> Result<i64, ErrorEscritura> {
    match mapa.get(clave) {
        None | Some(Value::Null) => Ok(0),
        Some(_) => exigir_entero(mapa, clave),
    }
}

fn exigir_booleano(mapa: &Map<String, Value>, clave: &str) -> Result<bool, ErrorEscritura> {
    match mapa.get(clave) {
        Some(Value::Bool(valor)) => Ok(*valor),
        Some(_) => Err(ErrorEscritura::Peticion(format!(
            "`{clave}` debe ser booleano"
        ))),
        None => Err(ErrorEscritura::Peticion(format!(
            "Falta el argumento `{clave}`."
        ))),
    }
}

fn exigir_texto(mapa: &Map<String, Value>, clave: &str) -> Result<String, ErrorEscritura> {
    match mapa.get(clave) {
        Some(Value::String(texto)) => Ok(texto.clone()),
        Some(_) => Err(ErrorEscritura::Peticion(format!(
            "`{clave}` debe ser texto"
        ))),
        None => Err(ErrorEscritura::Peticion(format!(
            "Falta el argumento `{clave}`."
        ))),
    }
}

fn texto_opcional(mapa: &Map<String, Value>, clave: &str) -> String {
    mapa.get(clave)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod pruebas {
    use super::{HERRAMIENTAS_DE_VALIDACION, anuncio, descriptores, despachar, peticion_de, todas};
    use crate::error::ErrorEscritura;
    use crate::motor::{Modo, Motor};
    use crate::proveedor::simulado_del_crate;
    use std::sync::Arc;

    #[test]
    fn el_catalogo_son_las_dieciseis_del_oraculo() {
        let herramientas = todas();
        assert_eq!(herramientas.len(), 16);
        assert_eq!(
            herramientas[0]["name"],
            "preview_update_activity_completion_status_manually"
        );
        assert_eq!(herramientas[7]["name"], "delete_personal_calendar_event");
        assert_eq!(herramientas[8]["name"], "preview_replace_submission_files");
        assert_eq!(herramientas[15]["name"], "send_message");
    }

    #[test]
    fn en_solo_lectura_solo_se_anuncian_las_ocho_vistas_previas() {
        let anuncio = anuncio(Modo::SoloLectura);
        let herramientas = anuncio["tools"].as_array().unwrap();
        assert_eq!(herramientas.len(), 8);
        assert!(herramientas.iter().all(|herramienta| {
            herramienta["name"]
                .as_str()
                .unwrap()
                .starts_with("preview_")
        }));
        assert_eq!(descriptores(Modo::EscriturasConAprobacion).len(), 16);
    }

    #[test]
    fn en_validacion_solo_se_anuncian_las_del_procedimiento() {
        let nombres: Vec<String> = descriptores(Modo::Validacion)
            .iter()
            .map(|herramienta| {
                herramienta["name"]
                    .as_str()
                    .expect("toda herramienta tiene nombre")
                    .to_owned()
            })
            .collect();
        assert_eq!(nombres.len(), HERRAMIENTAS_DE_VALIDACION.len());
        assert!(
            nombres
                .iter()
                .all(|nombre| { HERRAMIENTAS_DE_VALIDACION.contains(&nombre.as_str()) })
        );
        for prohibida in [
            "send_message",
            "create_forum_discussion",
            "create_personal_calendar_event",
            "mark_course_self_completed",
        ] {
            assert!(!nombres.iter().any(|nombre| nombre == prohibida));
        }
    }

    #[test]
    fn los_esquemas_son_los_del_oraculo() {
        let herramientas = todas();
        let calendario = herramientas
            .iter()
            .find(|herramienta| herramienta["name"] == "preview_create_personal_calendar_event")
            .unwrap();
        assert_eq!(calendario["annotations"]["readOnlyHint"], true);
        assert_eq!(
            calendario["inputSchema"]["required"],
            serde_json::json!(["name", "timestart"])
        );
        assert_eq!(
            calendario["inputSchema"]["properties"]["repeats"]["default"],
            0
        );
    }

    #[test]
    fn los_cuestionarios_se_rechazan_por_su_nombre() {
        let motor = Motor::solo_lectura(Arc::new(simulado_del_crate())).unwrap();
        let error = despachar(&motor, "finish_quiz", &serde_json::json!({})).unwrap_err();
        assert!(matches!(error, ErrorEscritura::Bloqueada(_)));
    }

    #[test]
    fn una_herramienta_ajena_no_se_inventa() {
        let motor = Motor::solo_lectura(Arc::new(simulado_del_crate())).unwrap();
        let error = despachar(&motor, "get_my_grades", &serde_json::json!({})).unwrap_err();
        assert_eq!(error.to_string(), "Unknown tool: get_my_grades");
    }

    #[test]
    fn los_argumentos_sobrantes_se_rechazan() {
        let (_, _) = peticion_de(
            "preview_mark_course_self_completed",
            &serde_json::json!({"course_id": 101}),
        )
        .unwrap();
        let error = peticion_de(
            "preview_mark_course_self_completed",
            &serde_json::json!({"course_id": 101, "extra": 1}),
        )
        .unwrap_err();
        assert!(error.to_string().contains("extra"));
    }
}
