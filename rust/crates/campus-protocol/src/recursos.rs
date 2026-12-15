//! Las cuatro superficies de recurso y los cuatro prompts como datos, sin `rmcp`.
//!
//! Port de los `@mcp.resource` y los `@mcp.prompt` de `mcp_usc.server`. Aquí no se registra nada:
//! hay una tabla de recursos y otra de prompts, una función pura de `campus-core` para el contenido
//! de cada recurso y un despachador que traduce los argumentos JSON del cable a las funciones de
//! [`campus_core::experiencia`]. `campus-cli` puede servirlas con el SDK que tenga; el contrato se
//! prueba sin arrancar un servidor.
//!
//! Los textos y los mensajes de error son los del oráculo, incluidos los prefijos que pone el SDK
//! (`Unknown resource: …`, `Unknown prompt: …`, `Missing required arguments: {…}` y
//! `Error rendering prompt …: …`), porque el cliente ve ese texto y no otro.
//!
//! ## La frontera de los tipos
//!
//! Los argumentos de un prompt llegan como JSON y el oráculo los convierte con pydantic. Aquí se
//! aceptan las conversiones que hace su modo laxo —un entero como número o como texto, un booleano
//! como `true`/`"true"`/`1`— y lo que no encaja se informa en castellano con el mismo estilo que el
//! despacho (`days tiene que ser un entero`). Es la única diferencia declarada de este módulo: el
//! texto de un error de tipo es del SDK de Python, no del proyecto, y el dorado no lo cubre.
//!
//! Lo que sí se copia es qué cuenta como «argumento dado»: el SDK mira si la clave está, así que un
//! `null` es un argumento dado con el tipo equivocado y no un argumento que falte.

use campus_core::experiencia::{
    ExperienciaError, catalogo_de_flujos, compatibilidad, guia_de_seguridad,
    planificacion_de_examenes, preparacion_de_entrega, resumen_del_dia, revision_de_tareas,
};
use campus_core::proyecto::descripcion_del_proyecto;
use campus_core::valores::como_entero;
use serde_json::{Map, Value, json};

/// Un recurso del servidor: lo que se anuncia en `resources/list` y cómo se compone su contenido.
///
/// No es comparable a propósito: lleva un puntero a función y comparar direcciones de funciones no
/// dice nada.
#[derive(Debug, Clone, Copy)]
pub struct Recurso {
    /// La URI que lo identifica (`usc://about`).
    pub uri: &'static str,
    /// El nombre técnico (`mcp_usc_about`).
    pub nombre: &'static str,
    /// El título para una persona.
    pub titulo: &'static str,
    /// La descripción que ve el cliente.
    pub descripcion: &'static str,
    /// El tipo MIME del contenido, tal cual se anuncia (`mimeType`).
    pub mime_type: &'static str,
    /// La función pura que compone el contenido; no recibe nada y no toca la red.
    pub contenido: fn() -> Value,
}

/// Los cuatro recursos del oráculo, en el orden en que los anuncia.
pub const RECURSOS: [Recurso; 4] = [
    Recurso {
        uri: "usc://about",
        nombre: "mcp_usc_about",
        titulo: "Acerca de mcp-usc",
        descripcion: "Propósito, alcance, límites e inventario del servidor; contenido local sin red.",
        mime_type: "application/json",
        contenido: contenido_de_about,
    },
    Recurso {
        uri: "usc://safety",
        nombre: "mcp_usc_safety",
        titulo: "Contrato de seguridad",
        descripcion: "Reglas invariantes para lecturas, confirmaciones, secretos y contenido remoto.",
        mime_type: "text/markdown",
        contenido: contenido_de_seguridad,
    },
    Recurso {
        uri: "usc://compatibility",
        nombre: "mcp_usc_compatibility",
        titulo: "Compatibilidad",
        descripcion: "Matriz local de protocolo, Python, sistemas operativos y transportes Moodle.",
        mime_type: "application/json",
        contenido: contenido_de_compatibilidad,
    },
    Recurso {
        uri: "usc://workflows",
        nombre: "mcp_usc_workflows",
        titulo: "Flujos guiados",
        descripcion: "Catálogo local de prompts y sus efectos; no ejecuta ninguna herramienta.",
        mime_type: "application/json",
        contenido: contenido_de_flujos,
    },
];

/// Un argumento de un prompt, como lo anuncia `prompts/list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArgumentoDePrompt {
    /// El nombre del argumento.
    pub nombre: &'static str,
    /// Si hay que darlo siempre.
    pub obligatorio: bool,
}

/// Un prompt guiado: lo que se anuncia en `prompts/list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prompt {
    /// El nombre con el que se pide.
    pub nombre: &'static str,
    /// El título para una persona.
    pub titulo: &'static str,
    /// La descripción que ve el cliente.
    pub descripcion: &'static str,
    /// Sus argumentos, en el orden de la firma del oráculo.
    pub argumentos: &'static [ArgumentoDePrompt],
}

/// Los cuatro prompts del oráculo, en el orden en que los anuncia.
pub const PROMPTS: [Prompt; 4] = [
    Prompt {
        nombre: "daily_briefing",
        titulo: "Resumen académico",
        descripcion: "Prioriza pendientes, calendario, avisos y notificaciones mediante lecturas puras.",
        argumentos: &[
            ArgumentoDePrompt {
                nombre: "days",
                obligatorio: false,
            },
            ArgumentoDePrompt {
                nombre: "include_archived",
                obligatorio: false,
            },
        ],
    },
    Prompt {
        nombre: "exam_planning",
        titulo: "Planificar exámenes",
        descripcion: "Construye un calendario de exámenes con curso y fuentes oficiales explícitos.",
        argumentos: &[ArgumentoDePrompt {
            nombre: "academic_year",
            obligatorio: true,
        }],
    },
    Prompt {
        nombre: "assignment_review",
        titulo: "Revisar tareas",
        descripcion: "Resume tareas y entregas sin abrir páginas potencialmente stateful.",
        argumentos: &[
            ArgumentoDePrompt {
                nombre: "course_query",
                obligatorio: false,
            },
            ArgumentoDePrompt {
                nombre: "days",
                obligatorio: false,
            },
        ],
    },
    Prompt {
        nombre: "prepare_assignment_submission",
        titulo: "Preparar una entrega",
        descripcion: "Guía una previsualización de entrega y obliga a detenerse antes del efecto.",
        argumentos: &[
            ArgumentoDePrompt {
                nombre: "assignment_id",
                obligatorio: true,
            },
            ArgumentoDePrompt {
                nombre: "intended_change",
                obligatorio: false,
            },
        ],
    },
];

/// Por qué no se puede leer un recurso.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorRecurso {
    /// La URI no es ninguna de las cuatro.
    #[error("Unknown resource: {uri}")]
    Desconocido {
        /// La URI pedida.
        uri: String,
    },
}

impl ErrorRecurso {
    /// El texto que el cliente ve cuando pide un recurso que no existe.
    #[must_use]
    pub fn texto_wire(&self) -> String {
        self.to_string()
    }
}

/// Por qué no se puede componer un prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorPrompt {
    /// El nombre no es ninguno de los cuatro.
    Desconocido {
        /// El nombre pedido.
        nombre: String,
    },
    /// Falta un argumento obligatorio; el texto es el del SDK.
    FaltanArgumentos {
        /// Los argumentos obligatorios que no llegaron.
        nombres: Vec<&'static str>,
    },
    /// El prompt existe y falló al componerse.
    Fallo {
        /// El prompt que falló.
        nombre: String,
        /// El mensaje sin el prefijo del SDK.
        mensaje: String,
    },
}

impl std::fmt::Display for ErrorPrompt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.texto_wire())
    }
}

impl std::error::Error for ErrorPrompt {}

impl ErrorPrompt {
    /// El mensaje del oráculo, sin el prefijo que añade el servidor.
    #[must_use]
    pub fn mensaje(&self) -> String {
        match self {
            Self::Desconocido { nombre } => format!("Unknown prompt: {nombre}"),
            Self::FaltanArgumentos { nombres } => texto_de_faltantes(nombres),
            Self::Fallo { mensaje, .. } => mensaje.clone(),
        }
    }

    /// El texto completo que el cliente ve en `content[0].text`.
    #[must_use]
    pub fn texto_wire(&self) -> String {
        match self {
            Self::Desconocido { nombre } => format!("Unknown prompt: {nombre}"),
            Self::FaltanArgumentos { nombres } => texto_de_faltantes(nombres),
            Self::Fallo { nombre, mensaje } => {
                format!("Error rendering prompt {nombre}: {mensaje}")
            }
        }
    }
}

/// `Missing required arguments: {'a', 'b'}`, con el formato del `set` del SDK.
fn texto_de_faltantes(nombres: &[&str]) -> String {
    let listado: Vec<String> = nombres.iter().map(|nombre| format!("'{nombre}'")).collect();
    format!("Missing required arguments: {{{}}}", listado.join(", "))
}

/// Lo que devuelve leer un recurso: su URI, su tipo MIME y el contenido ya en JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct ContenidoDeRecurso {
    /// La URI del recurso.
    pub uri: &'static str,
    /// El tipo MIME tal cual se anuncia.
    pub mime_type: &'static str,
    /// El contenido: un objeto JSON o un texto, según el recurso.
    pub valor: Value,
}

/// El recurso con esa URI, si existe.
#[must_use]
pub fn recurso(uri: &str) -> Option<&'static Recurso> {
    RECURSOS.iter().find(|recurso| recurso.uri == uri)
}

/// El prompt con ese nombre, si existe.
#[must_use]
pub fn prompt(nombre: &str) -> Option<&'static Prompt> {
    PROMPTS.iter().find(|prompt| prompt.nombre == nombre)
}

/// `resources/list`: los cuatro recursos tal y como los anuncia el oráculo.
#[must_use]
pub fn recursos() -> Vec<Value> {
    RECURSOS
        .iter()
        .map(|recurso| {
            json!({
                "name": recurso.nombre,
                "title": recurso.titulo,
                "uri": recurso.uri,
                "description": recurso.descripcion,
                "mimeType": recurso.mime_type,
            })
        })
        .collect()
}

/// `prompts/list`: los cuatro prompts con sus argumentos.
#[must_use]
pub fn prompts() -> Vec<Value> {
    PROMPTS
        .iter()
        .map(|prompt| {
            let argumentos: Vec<Value> = prompt
                .argumentos
                .iter()
                .map(|argumento| {
                    json!({
                        "name": argumento.nombre,
                        "required": argumento.obligatorio,
                    })
                })
                .collect();
            json!({
                "name": prompt.nombre,
                "title": prompt.titulo,
                "description": prompt.descripcion,
                "arguments": argumentos,
            })
        })
        .collect()
}

/// El contenido de `usc://about`: la descripción del proyecto.
#[must_use]
pub fn contenido_de_about() -> Value {
    descripcion_del_proyecto()
}

/// El contenido de `usc://safety`: el contrato de seguridad, como texto Markdown.
#[must_use]
pub fn contenido_de_seguridad() -> Value {
    Value::String(guia_de_seguridad().to_owned())
}

/// El contenido de `usc://compatibility`: la matriz de compatibilidad.
#[must_use]
pub fn contenido_de_compatibilidad() -> Value {
    compatibilidad()
}

/// El contenido de `usc://workflows`: el catálogo de flujos guiados.
#[must_use]
pub fn contenido_de_flujos() -> Value {
    catalogo_de_flujos()
}

/// `resources/read`: el contenido de una URI, o el error del SDK si no existe.
///
/// # Errors
///
/// [`ErrorRecurso::Desconocido`] si la URI no es ninguna de las cuatro.
pub fn leer_recurso(uri: &str) -> Result<ContenidoDeRecurso, ErrorRecurso> {
    let recurso = recurso(uri).ok_or_else(|| ErrorRecurso::Desconocido {
        uri: uri.to_owned(),
    })?;
    Ok(ContenidoDeRecurso {
        uri: recurso.uri,
        mime_type: recurso.mime_type,
        valor: (recurso.contenido)(),
    })
}

/// El texto que se publica de un contenido: tal cual si ya es texto, JSON si es un objeto.
///
/// Es lo que hace el SDK: un recurso Markdown viaja sin tocar y uno JSON, serializado.
#[must_use]
pub fn texto_de_contenido(valor: &Value) -> String {
    match valor {
        Value::String(texto) => texto.clone(),
        otro => serde_json::to_string_pretty(otro)
            .unwrap_or_else(|error| panic!("un contenido de recurso siempre serializa: {error}")),
    }
}

/// `prompts/get`: el texto de un prompt ya compuesto, o el error del SDK.
///
/// # Errors
///
/// [`ErrorPrompt::Desconocido`] si el prompt no existe, [`ErrorPrompt::FaltanArgumentos`] si falta
/// uno obligatorio y [`ErrorPrompt::Fallo`] con el texto del oráculo si los argumentos no valen.
pub fn renderizar_prompt(
    nombre: &str,
    argumentos: &Map<String, Value>,
) -> Result<String, ErrorPrompt> {
    let anunciado = prompt(nombre).ok_or_else(|| ErrorPrompt::Desconocido {
        nombre: nombre.to_owned(),
    })?;
    let faltan: Vec<&'static str> = anunciado
        .argumentos
        .iter()
        .filter(|argumento| argumento.obligatorio && !presente(argumentos, argumento.nombre))
        .map(|argumento| argumento.nombre)
        .collect();
    if !faltan.is_empty() {
        return Err(ErrorPrompt::FaltanArgumentos { nombres: faltan });
    }
    componer(nombre, argumentos).map_err(|mensaje| ErrorPrompt::Fallo {
        nombre: nombre.to_owned(),
        mensaje,
    })
}

/// La lógica de cada prompt: los argumentos ya validados, el texto o el mensaje del oráculo.
fn componer(nombre: &str, argumentos: &Map<String, Value>) -> Result<String, String> {
    let resultado = match nombre {
        "daily_briefing" => resumen_del_dia(
            entero(argumentos, "days", 7)?,
            booleano(argumentos, "include_archived", false)?,
        ),
        "exam_planning" => planificacion_de_examenes(&texto(argumentos, "academic_year", "")?),
        "assignment_review" => revision_de_tareas(
            &texto(argumentos, "course_query", "")?,
            entero(argumentos, "days", 60)?,
        ),
        "prepare_assignment_submission" => preparacion_de_entrega(
            entero(argumentos, "assignment_id", 0)?,
            &texto(argumentos, "intended_change", "revisar la entrega")?,
        ),
        otro => return Err(format!("Unknown prompt: {otro}")),
    };
    resultado.map_err(mensaje_de_experiencia)
}

/// El mensaje de [`ExperienciaError`], que es el del oráculo.
fn mensaje_de_experiencia(error: ExperienciaError) -> String {
    error.mensaje().to_owned()
}

/// Si el argumento está, que es lo que el SDK considera «dado»: un `null` cuenta como dado.
fn presente(argumentos: &Map<String, Value>, nombre: &str) -> bool {
    argumentos.contains_key(nombre)
}

/// Un argumento entero, con el defecto del oráculo cuando no llega.
fn entero(argumentos: &Map<String, Value>, nombre: &str, defecto: i64) -> Result<i64, String> {
    match argumentos.get(nombre) {
        None => Ok(defecto),
        Some(valor) => {
            como_entero(Some(valor)).ok_or_else(|| format!("{nombre} tiene que ser un entero"))
        }
    }
}

/// Un argumento booleano, aceptando las formas que acepta pydantic en modo laxo.
fn booleano(argumentos: &Map<String, Value>, nombre: &str, defecto: bool) -> Result<bool, String> {
    let Some(valor) = argumentos.get(nombre) else {
        return Ok(defecto);
    };
    match valor {
        Value::Bool(flag) => Ok(*flag),
        Value::Number(numero) => Ok(numero.as_f64().is_some_and(|valor| valor != 0.0)),
        Value::String(texto) => match texto.trim().to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" | "t" | "y" => Ok(true),
            "false" | "0" | "no" | "off" | "f" | "n" => Ok(false),
            _ => Err(format!("{nombre} tiene que ser un booleano")),
        },
        _ => Err(format!("{nombre} tiene que ser un booleano")),
    }
}

/// Un argumento de texto, con el defecto del oráculo cuando no llega.
fn texto(argumentos: &Map<String, Value>, nombre: &str, defecto: &str) -> Result<String, String> {
    match argumentos.get(nombre) {
        None => Ok(defecto.to_owned()),
        Some(Value::String(texto)) => Ok(texto.clone()),
        Some(_) => Err(format!("{nombre} tiene que ser un texto")),
    }
}
