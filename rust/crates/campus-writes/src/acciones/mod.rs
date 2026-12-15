//! Los dos lotes de la fase 2 de P2: lo que ya se puede escribir con seguridad probada.
//!
//! Módulos del oráculo, enteros y con sus mismas comprobaciones:
//!
//! - [`finalizacion`] — `activity_actions.py`: finalización manual de un módulo propio y
//!   auto-finalización de un curso propio.
//! - [`calendario`] — `contextual_actions.py`: crear y borrar eventos **personales** del calendario.
//! - [`foro`] — `contextual_actions.py`: abrir una discusión sin adjuntos en un foro, con la
//!   audiencia resuelta y sin avisar a nadie más de lo que Moodle avisa solo.
//! - [`mensajes`] — `service.py`: un mensaje directo a un destinatario verificado antes, sin copia
//!   ni copia oculta y sin leer nada del buzón.
//! - [`entrega`] — `assignments.py` y `local_files.py`: el conjunto de archivos de una entrega, por
//!   digesto, y el envío a calificación, cada uno con su token y su aprobación.
//!
//! Los cuestionarios ([`cuestionarios`]) están **bloqueados**: abrir un intento procesa el
//! temporizador de Moodle y finalizarlo es irreversible, y aquí no hay forma de probar eso contra
//! un Campus real. Se quedan fuera del anuncio y, si alguien llama a su nombre, se responde con un
//! rechazo explícito en vez de con un «no existe».
//!
//! Cada `Peticion` sabe su nombre de herramienta, el nombre de su vista previa y la clave de
//! confirmación, para que el token quede ligado exactamente a lo que el oráculo liga.

pub mod calendario;
pub mod comun;
pub mod cuestionarios;
pub mod entrega;
pub mod finalizacion;
pub mod foro;
pub mod mensajes;

use serde_json::{Value, json};

use crate::adjuntos::LimitesAdjuntos;
use crate::error::ErrorEscritura;

/// Si un borrado afecta a una ocurrencia o a la serie entera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alcance {
    /// Solo la ocurrencia indicada.
    Unica,
    /// Todas las ocurrencias de la serie.
    Serie,
}

impl Alcance {
    /// El texto que espera el oráculo (`single` o `series`).
    #[must_use]
    pub fn texto(self) -> &'static str {
        match self {
            Self::Unica => "single",
            Self::Serie => "series",
        }
    }

    /// El alcance a partir del texto de la herramienta.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si no es `single` ni `series`.
    pub fn desde_texto(texto: &str) -> Result<Self, ErrorEscritura> {
        match texto {
            "single" => Ok(Self::Unica),
            "series" => Ok(Self::Serie),
            _ => Err(ErrorEscritura::Peticion(
                "scope debe ser 'single' o 'series'".to_owned(),
            )),
        }
    }
}

/// Lo que el cliente pide escribir, ya tipado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Peticion {
    /// Marcar o desmarcar la finalización manual de un módulo propio.
    ActualizarFinalizacionManual {
        /// El curso al que pertenece el módulo.
        course_id: i64,
        /// El id del módulo del curso (`cmid`).
        cmid: i64,
        /// Si queda completado (`true`) o no (`false`).
        completada: bool,
    },
    /// Marcar como completado el curso propio, si Moodle declara auto-finalización.
    MarcarCursoAutoFinalizado {
        /// El curso.
        course_id: i64,
    },
    /// Crear un evento personal en el calendario propio.
    CrearEventoPersonal {
        /// Nombre visible del evento.
        nombre: String,
        /// Inicio, en segundos desde la época.
        inicio: i64,
        /// Descripción, puede ir vacía.
        descripcion: String,
        /// Duración en segundos.
        duracion: i64,
        /// Repeticiones adicionales de la serie (0 = evento único).
        repeticiones: i64,
    },
    /// Borrar un evento personal propio, una ocurrencia o la serie.
    BorrarEventoPersonal {
        /// El id del evento.
        evento_id: i64,
        /// Si el borrado afecta a una ocurrencia o a la serie.
        alcance: Alcance,
    },
    /// Abrir una discusión sin adjuntos en un foro de un curso.
    CrearDiscusionForo {
        /// El curso del foro.
        course_id: i64,
        /// El foro.
        forum_id: i64,
        /// El asunto, en texto plano.
        asunto: String,
        /// El cuerpo, en texto plano. El oráculo lo convierte a HTML con `<br>`.
        mensaje: String,
        /// `-1` para todos los grupos, `0` para el grupo resuelto, o un grupo concreto.
        grupo_id: i64,
    },
    /// Enviar un mensaje directo a un destinatario verificado hace poco.
    EnviarMensaje {
        /// El `userid` del destinatario.
        destinatario: i64,
        /// El texto exacto, ya recortado.
        texto: String,
    },
    /// Subir y guardar el conjunto completo de archivos de una entrega, por digesto.
    ///
    /// El curso no viene del cable: se resuelve leyendo el módulo, porque el esquema del oráculo
    /// solo lleva `course_module_id` y `assignment_id`. Así el curso que comprueba la validación es
    /// el que Moodle dice que es, no el que el cliente afirma.
    ReemplazarArchivosEntrega {
        /// El módulo del curso (`cmid`) de la tarea.
        cmid: i64,
        /// La instancia de `mod_assign`, si el cliente la dio. Si no, sale del módulo.
        assignment_id: Option<i64>,
        /// Los nombres de los archivos, tal y como llegan del cable. El tamaño y el SHA-256 los
        /// calcula la vista previa leyendo los bytes: el token se liga a lo que hay, no a lo que el
        /// cliente dice que hay.
        archivos: Vec<String>,
    },
    /// Enviar a calificación el borrador ya guardado.
    EnviarTareaACalificacion {
        /// El módulo del curso (`cmid`) de la tarea.
        cmid: i64,
        /// La instancia de `mod_assign`, si el cliente la dio. Si no, sale del módulo.
        assignment_id: Option<i64>,
        /// Si la persona acepta la declaración de entrega que Moodle exige.
        acepta_declaracion: bool,
    },
}

impl Peticion {
    /// El nombre de la herramienta que escribe.
    #[must_use]
    pub fn herramienta(&self) -> &'static str {
        match self {
            Self::ActualizarFinalizacionManual { .. } => {
                "update_activity_completion_status_manually"
            }
            Self::MarcarCursoAutoFinalizado { .. } => "mark_course_self_completed",
            Self::CrearEventoPersonal { .. } => "create_personal_calendar_event",
            Self::BorrarEventoPersonal { .. } => "delete_personal_calendar_event",
            Self::CrearDiscusionForo { .. } => "create_forum_discussion",
            Self::EnviarMensaje { .. } => "send_message",
            Self::ReemplazarArchivosEntrega { .. } => "replace_submission_files",
            Self::EnviarTareaACalificacion { .. } => "submit_assignment",
        }
    }

    /// El nombre de la herramienta que previsualiza, que es la que acuña el token.
    #[must_use]
    pub fn herramienta_previa(&self) -> &'static str {
        match self {
            Self::ActualizarFinalizacionManual { .. } => {
                "preview_update_activity_completion_status_manually"
            }
            Self::MarcarCursoAutoFinalizado { .. } => "preview_mark_course_self_completed",
            Self::CrearEventoPersonal { .. } => "preview_create_personal_calendar_event",
            Self::BorrarEventoPersonal { .. } => "preview_delete_personal_calendar_event",
            Self::CrearDiscusionForo { .. } => "preview_create_forum_discussion",
            Self::EnviarMensaje { .. } => "preview_message",
            Self::ReemplazarArchivosEntrega { .. } => "preview_replace_submission_files",
            Self::EnviarTareaACalificacion { .. } => "preview_submit_assignment",
        }
    }

    /// La clave de confirmación, con el prefijo del oráculo.
    #[must_use]
    pub fn clave_confirmacion(&self) -> &'static str {
        match self {
            Self::ActualizarFinalizacionManual { .. } => {
                "contextual.update_activity_completion_status_manually"
            }
            Self::MarcarCursoAutoFinalizado { .. } => "contextual.mark_course_self_completed",
            Self::CrearEventoPersonal { .. } => "contextual.create_personal_calendar_event",
            Self::BorrarEventoPersonal { .. } => "contextual.delete_personal_calendar_event",
            Self::CrearDiscusionForo { .. } => "contextual.create_forum_discussion",
            Self::EnviarMensaje { .. } => "message.send",
            Self::ReemplazarArchivosEntrega { .. } => "assignment.replace_files",
            Self::EnviarTareaACalificacion { .. } => "assignment.submit",
        }
    }

    /// El curso al que pertenece la petición, si lo sabe.
    ///
    /// La validación real no escribe sin curso: un mensaje o un evento personal no lo tienen, y
    /// por eso quedan fuera de la allowlist de 2025/2026.
    #[must_use]
    pub fn course_id(&self) -> Option<i64> {
        match self {
            Self::ActualizarFinalizacionManual { course_id, .. }
            | Self::MarcarCursoAutoFinalizado { course_id }
            | Self::CrearDiscusionForo { course_id, .. } => Some(*course_id),
            Self::CrearEventoPersonal { .. }
            | Self::BorrarEventoPersonal { .. }
            | Self::EnviarMensaje { .. }
            | Self::ReemplazarArchivosEntrega { .. }
            | Self::EnviarTareaACalificacion { .. } => None,
        }
    }

    /// El módulo del curso, cuando la petición no trae el curso y hay que resolverlo.
    #[must_use]
    pub fn cmid(&self) -> Option<i64> {
        match self {
            Self::ReemplazarArchivosEntrega { cmid, .. }
            | Self::EnviarTareaACalificacion { cmid, .. } => Some(*cmid),
            _ => None,
        }
    }

    /// La petición como la liga el token: las mismas claves que el oráculo.
    #[must_use]
    pub fn peticion_json(&self) -> Value {
        match self {
            Self::ActualizarFinalizacionManual {
                course_id,
                cmid,
                completada,
            } => json!({
                "course_id": course_id,
                "cmid": cmid,
                "completed": completada,
            }),
            Self::MarcarCursoAutoFinalizado { course_id } => json!({ "course_id": course_id }),
            Self::CrearEventoPersonal {
                nombre,
                inicio,
                descripcion,
                duracion,
                repeticiones,
            } => json!({
                "name": nombre,
                "timestart": inicio,
                "description": descripcion,
                "duration": duracion,
                "repeats": repeticiones,
            }),
            Self::BorrarEventoPersonal { evento_id, alcance } => json!({
                "event_id": evento_id,
                "scope": alcance.texto(),
            }),
            Self::CrearDiscusionForo {
                course_id,
                forum_id,
                asunto,
                mensaje,
                grupo_id,
            } => json!({
                "course_id": course_id,
                "forum_id": forum_id,
                "subject": asunto,
                "message": mensaje,
                "group_id": grupo_id,
            }),
            Self::EnviarMensaje {
                destinatario,
                texto,
            } => json!({
                "recipient_user_id": destinatario,
                "text": texto,
            }),
            Self::ReemplazarArchivosEntrega {
                cmid,
                assignment_id,
                archivos,
            } => json!({
                "course_module_id": cmid,
                "assignment_id": assignment_id,
                "files": archivos.clone(),
            }),
            Self::EnviarTareaACalificacion {
                cmid,
                assignment_id,
                acepta_declaracion,
            } => json!({
                "course_module_id": cmid,
                "assignment_id": assignment_id,
                "accept_submission_statement": acepta_declaracion,
            }),
        }
    }

    /// Valida los argumentos antes de tocar nada.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] con el texto del oráculo si un argumento no vale. La vista
    /// previa y la ejecución llaman a esto, así que nunca se liga un token a algo sin validar.
    pub fn validar(&self) -> Result<(), ErrorEscritura> {
        match self {
            Self::ActualizarFinalizacionManual {
                course_id,
                cmid,
                completada: _,
            } => {
                comun::entero_positivo(*course_id, "course_id")?;
                comun::entero_positivo(*cmid, "cmid")?;
                Ok(())
            }
            Self::MarcarCursoAutoFinalizado { course_id } => {
                comun::entero_positivo(*course_id, "course_id")?;
                Ok(())
            }
            Self::CrearEventoPersonal {
                nombre,
                inicio,
                descripcion,
                duracion,
                repeticiones,
            } => {
                calendario::validar_nombre(nombre)?;
                comun::entero_positivo(*inicio, "timestart")?;
                calendario::validar_descripcion(descripcion)?;
                calendario::validar_duracion(*duracion)?;
                calendario::validar_repeticiones(*repeticiones)?;
                Ok(())
            }
            Self::BorrarEventoPersonal { evento_id, .. } => {
                comun::entero_positivo(*evento_id, "event_id")?;
                Ok(())
            }
            Self::CrearDiscusionForo {
                course_id,
                forum_id,
                asunto,
                mensaje,
                grupo_id,
            } => {
                comun::entero_positivo(*course_id, "course_id")?;
                comun::entero_positivo(*forum_id, "forum_id")?;
                foro::validar_asunto(asunto)?;
                foro::validar_mensaje(mensaje)?;
                foro::validar_grupo(*grupo_id)?;
                Ok(())
            }
            Self::EnviarMensaje {
                destinatario,
                texto,
            } => {
                comun::entero_positivo(*destinatario, "recipient_user_id")?;
                mensajes::validar_texto(texto)?;
                Ok(())
            }
            Self::ReemplazarArchivosEntrega {
                cmid,
                assignment_id,
                archivos,
            } => {
                comun::entero_positivo(*cmid, "course_module_id")?;
                if let Some(assignment_id) = assignment_id {
                    comun::entero_positivo(*assignment_id, "assignment_id")?;
                }
                crate::adjuntos::validar_nombres(archivos, LimitesAdjuntos::default())?;
                Ok(())
            }
            Self::EnviarTareaACalificacion {
                cmid,
                assignment_id,
                acepta_declaracion: _,
            } => {
                comun::entero_positivo(*cmid, "course_module_id")?;
                if let Some(assignment_id) = assignment_id {
                    comun::entero_positivo(*assignment_id, "assignment_id")?;
                }
                Ok(())
            }
        }
    }
}

/// Qué salió de la escritura.
#[derive(Debug, Clone)]
pub enum ResultadoEjecucion {
    /// El Campus contestó y la interpretación es inequívoca.
    Aplicado(Value),
    /// Se envió y no se sabe si ocurrió. El motor devuelve `outcome: unknown`.
    Desconocido,
}

/// Por qué la ejecución no produjo resultado.
#[derive(Debug, Clone)]
pub enum FalloEjecucion {
    /// Nada salió de aquí: se puede volver a previsualizar y pedir otro token.
    NoEnviada(String),
    /// Pudo aplicarse: no se reintenta y la clave queda envenenada.
    Incierta(String),
}

/// El resultado del oráculo cuando no se sabe si la escritura ocurrió.
#[must_use]
pub fn resultado_desconocido(accion: &str) -> Value {
    json!({
        "request_may_have_been_sent": true,
        "outcome": "unknown",
        "do_not_retry": true,
        "action": accion,
        "warning": "No se pudo verificar el resultado. Moodle puede haber aplicado la acción; comprueba su estado mediante una lectura antes de tomar otra decisión.",
    })
}
