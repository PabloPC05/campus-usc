//! Las diecisiete lecturas P1 de la primera tanda, como [`Herramienta`]s del registro.
//!
//! Cada una es un envoltorio fino: valida los argumentos como lo hace pydantic en el oráculo (con
//! los mismos textos para los casos equivalentes), llama a `campus_auth::lecturas` y devuelve el
//! valor. La lógica —paginación, lista blanca, normalización— no está aquí, y así el despacho MCP
//! y las pruebas de paridad no duplican reglas.
//!
//! Las cuatro herramientas del piloto también viven en el registro: sus funciones siguen en
//! `despacho.rs`, que es donde estaban y donde las pruebas las conocen, y esto solo las envuelve
//! para que `tools/list` y la ejecución salgan de la misma tabla.

use std::sync::LazyLock;

use campus_auth::ficheros::{self, Referencias};
use campus_auth::{busqueda, calendario, capacidades, contenidos, lecturas, mensajeria};
use campus_core::proyecto;
use serde_json::{Value, json};

use crate::despacho;
use crate::herramientas::herramienta;
use crate::registro::{Contexto, Herramienta};

/// La entrada de `tools/list` de una herramienta implementada.
fn entrada(nombre: &str) -> &'static Value {
    herramienta(nombre).unwrap_or_else(|| {
        panic!("la herramienta {nombre} no tiene entrada de tools/list copiada del oráculo")
    })
}

/// Genera el tipo y el `impl` de una herramienta que solo delega en una función de lectura.
macro_rules! lectura {
    ($tipo:ident, $nombre:literal, $cuerpo:expr) => {
        #[derive(Debug, Clone, Copy)]
        struct $tipo;

        impl Herramienta for $tipo {
            fn nombre(&self) -> &'static str {
                $nombre
            }

            fn entrada(&self) -> &'static Value {
                entrada($nombre)
            }

            fn invocar(
                &self,
                argumentos: &Value,
                contexto: &Contexto<'_>,
            ) -> Result<Value, String> {
                #[allow(clippy::redundant_closure_call)]
                let resultado: Result<Value, String> = ($cuerpo)(argumentos, contexto);
                resultado
            }
        }
    };
}

fn texto(valor: Option<&Value>, nombre: &str) -> Result<Option<String>, String> {
    match valor {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(texto)) => Ok(Some(texto.clone())),
        Some(_) => Err(format!("{nombre} tiene que ser un texto")),
    }
}

fn requerido<'a>(argumentos: &'a Value, nombre: &str) -> Result<&'a Value, String> {
    argumentos
        .get(nombre)
        .filter(|valor| !valor.is_null())
        .ok_or_else(|| format!("{nombre} es obligatorio"))
}

fn requerido_entero(argumentos: &Value, nombre: &str) -> Result<i64, String> {
    let valor = requerido(argumentos, nombre)?;
    if matches!(valor, Value::Bool(_)) {
        return Err(format!("{nombre} tiene que ser un entero"));
    }
    campus_core::valores::como_entero(Some(valor))
        .ok_or_else(|| format!("{nombre} tiene que ser un entero"))
}

fn opcional_entero(valor: Option<&Value>, defecto: i64, nombre: &str) -> Result<i64, String> {
    match valor {
        None | Some(Value::Null) => Ok(defecto),
        Some(valor) => {
            if matches!(valor, Value::Bool(_)) {
                return Err(format!("{nombre} tiene que ser un entero"));
            }
            campus_core::valores::como_entero(Some(valor))
                .ok_or_else(|| format!("{nombre} tiene que ser un entero"))
        }
    }
}

fn opcional_booleano(valor: Option<&Value>, defecto: bool, nombre: &str) -> Result<bool, String> {
    match valor {
        None | Some(Value::Null) => Ok(defecto),
        Some(Value::Bool(valor)) => Ok(*valor),
        Some(_) => Err(format!("{nombre} tiene que ser un booleano")),
    }
}

fn lista_de_cursos(valor: Option<&Value>) -> Result<Option<Vec<i64>>, String> {
    match valor {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut salida = Vec::with_capacity(items.len());
            for item in items {
                let entero = campus_core::valores::como_entero(Some(item))
                    .ok_or_else(|| "course_ids tiene que ser una lista de enteros".to_owned())?;
                salida.push(entero);
            }
            Ok(Some(salida))
        }
        Some(_) => Err("course_ids tiene que ser una lista de enteros".to_owned()),
    }
}

/// La variable con la que el oráculo fija el secreto de las referencias firmadas.
const VARIABLE_DEL_SECRETO: &str = "MCP_USC_STATE_SECRET";

/// Las referencias firmadas de este proceso.
///
/// Se construye una vez: si se construyera por llamada, una referencia emitida por
/// `list_course_resources` no valdría en la siguiente llamada. Con el secreto del entorno, la clave
/// es la misma en todos los procesos —lo que hace que una referencia se pueda compartir—, y sin él
/// se usa la clave efímera de este proceso, igual que el oráculo cuando la variable no está.
static REFERENCIAS: LazyLock<Referencias> = LazyLock::new(|| {
    Referencias::con_secreto(&std::env::var(VARIABLE_DEL_SECRETO).unwrap_or_default())
});

fn requerido_texto(argumentos: &Value, nombre: &str) -> Result<String, String> {
    Ok(texto(Some(requerido(argumentos, nombre)?), nombre)?.unwrap_or_default())
}

/// Un texto con valor por defecto **solo cuando no viene**: ausente o `null`.
///
/// La cadena vacía se pasa tal cual. No es un detalle de estilo: el oráculo valida el valor
/// —`direction` tiene que ser `received` o `sent`, `kind` tiene que ser un tipo conocido— y
/// convertir `""` en «no lo dijo» borraría un error suyo y devolvería una lectura que él no
/// devuelve. Lo encontró el agente de recursos probando el registro contra el oráculo, con
/// `category: ""` pidiendo el catálogo entero donde Python contesta que no.
fn opcional_texto(valor: Option<&Value>, nombre: &str, defecto: &str) -> Result<String, String> {
    Ok(texto(valor, nombre)?.unwrap_or_else(|| defecto.to_owned()))
}

/// Un texto que puede faltar de verdad: `None` es «no lo dijo» y `""` es un valor vacío.
fn opcional_texto_opcional(valor: Option<&Value>, nombre: &str) -> Result<Option<String>, String> {
    texto(valor, nombre)
}

/// Un entero que puede venir o no: `None` es «no lo dijo» y no «cero».
fn entero_opcional(valor: Option<&Value>, nombre: &str) -> Result<Option<i64>, String> {
    match valor {
        None | Some(Value::Null) => Ok(None),
        Some(valor) => {
            if matches!(valor, Value::Bool(_)) {
                return Err(format!("{nombre} tiene que ser un entero"));
            }
            campus_core::valores::como_entero(Some(valor))
                .map(Some)
                .ok_or_else(|| format!("{nombre} tiene que ser un entero"))
        }
    }
}

lectura!(
    AuthStatus,
    "auth_status",
    |_argumentos: &Value, contexto: &Contexto<'_>| {
        lecturas::estado(contexto.transporte).map_err(|error| error.mensaje())
    }
);

lectura!(
    GetMyProfile,
    "get_my_profile",
    |_argumentos: &Value, contexto: &Contexto<'_>| {
        lecturas::perfil(contexto.transporte).map_err(|error| error.mensaje())
    }
);

lectura!(
    GetMyPreferences,
    "get_my_preferences",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let nombre = texto(argumentos.get("name"), "name")?;
        lecturas::preferencias(contexto.transporte, nombre.as_deref())
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListCourseParticipants,
    "list_course_participants",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let curso = requerido_entero(argumentos, "course_id")?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        lecturas::participantes(contexto.transporte, curso, offset, limite)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListMyGroups,
    "list_my_groups",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let curso = requerido_entero(argumentos, "course_id")?;
        lecturas::grupos(contexto.transporte, curso).map_err(|error| error.mensaje())
    }
);

lectura!(
    GetMyCompletion,
    "get_my_completion",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let curso = requerido_entero(argumentos, "course_id")?;
        lecturas::completitud(contexto.transporte, curso).map_err(|error| error.mensaje())
    }
);

lectura!(
    ListNotifications,
    "list_notifications",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let estado =
            texto(argumentos.get("status"), "status")?.unwrap_or_else(|| "unread".to_owned());
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 20, "limit")?;
        lecturas::notificaciones(contexto.transporte, &estado, offset, limite)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListMyBadges,
    "list_my_badges",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let curso = opcional_entero(argumentos.get("course_id"), 0, "course_id")?;
        let pagina = opcional_entero(argumentos.get("page"), 0, "page")?;
        let por_pagina = opcional_entero(argumentos.get("per_page"), 50, "per_page")?;
        lecturas::insignias(contexto.transporte, curso, pagina, por_pagina)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    GetPrivateFilesInfo,
    "get_private_files_info",
    |_argumentos: &Value, contexto: &Contexto<'_>| {
        lecturas::archivos_privados(contexto.transporte).map_err(|error| error.mensaje())
    }
);

lectura!(
    GetQuizAttemptReview,
    "get_quiz_attempt_review",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let intento = requerido_entero(argumentos, "attempt_id")?;
        let pagina = opcional_entero(argumentos.get("page"), -1, "page")?;
        lecturas::revision_de_intento(contexto.transporte, intento, pagina)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    GetQuizBestGrade,
    "get_quiz_best_grade",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let cuestionario = requerido_entero(argumentos, "quiz_id")?;
        lecturas::mejor_nota(contexto.transporte, cuestionario).map_err(|error| error.mensaje())
    }
);

lectura!(
    ListConversations,
    "list_conversations",
    |_argumentos: &Value, _contexto: &Contexto<'_>| {
        lecturas::conversaciones_no_disponibles().map_err(|error| error.mensaje())
    }
);

lectura!(
    ListDiscussionPosts,
    "list_discussion_posts",
    |_argumentos: &Value, _contexto: &Contexto<'_>| {
        lecturas::publicaciones_no_disponibles().map_err(|error| error.mensaje())
    }
);

lectura!(
    ListAssignments,
    "list_assignments",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        lecturas::tareas(contexto.transporte, cursos.as_deref()).map_err(|error| error.mensaje())
    }
);

lectura!(
    ListQuizzes,
    "list_quizzes",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        lecturas::cuestionarios(contexto.transporte, cursos.as_deref())
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListQuizAttempts,
    "list_quiz_attempts",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let estado = texto(argumentos.get("status"), "status")?.unwrap_or_else(|| "all".to_owned());
        let previas = opcional_booleano(
            argumentos.get("include_previews"),
            false,
            "include_previews",
        )?;
        let modulo = argumentos
            .get("course_module_id")
            .filter(|valor| !valor.is_null())
            .map(|valor| opcional_entero(Some(valor), 0, "course_module_id"))
            .transpose()?;
        let cuestionario = argumentos
            .get("quiz_id")
            .filter(|valor| !valor.is_null())
            .map(|valor| opcional_entero(Some(valor), 0, "quiz_id"))
            .transpose()?;
        if cuestionario.is_none() {
            if modulo.is_none() {
                return Err("Se requiere quiz_id o course_module_id".to_owned());
            }
            // El oráculo delega este camino en `invoke_course_module`, que el transporte REST no
            // implementa; su mensaje es el mismo que el de la clase base.
            return Err(
                "Esta operación requiere el identificador interno de la actividad Moodle."
                    .to_owned(),
            );
        }
        lecturas::intentos(
            contexto.transporte,
            cuestionario.unwrap_or_default(),
            &estado,
            previas,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    CallStudentRead,
    "call_student_read",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let funcion = texto(requerido(argumentos, "function").ok(), "function")?
            .ok_or_else(|| "function es obligatorio".to_owned())?;
        let vacios = json!({});
        let propios = match argumentos.get("arguments") {
            None | Some(Value::Null) => &vacios,
            Some(valor) if valor.is_object() => valor,
            Some(_) => return Err("arguments debe ser un objeto JSON".to_owned()),
        };
        lecturas::call_student_read(contexto.transporte, &funcion, propios)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListCalendarEvents,
    "list_calendar_events",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let inicio = requerido_entero(argumentos, "start")?;
        let fin = requerido_entero(argumentos, "end")?;
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        let propios = opcional_booleano(
            argumentos.get("include_user_events"),
            true,
            "include_user_events",
        )?;
        let sitio = opcional_booleano(
            argumentos.get("include_site_events"),
            true,
            "include_site_events",
        )?;
        calendario::eventos_de_calendario(
            contexto.transporte,
            inicio,
            fin,
            cursos.as_deref(),
            propios,
            sitio,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListUpcomingEvents,
    "list_upcoming_events",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let dias = opcional_entero(argumentos.get("days"), 60, "days")?;
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        calendario::eventos_proximos(
            contexto.transporte,
            contexto.ahora,
            dias,
            cursos.as_deref(),
            limite,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    GetWorkItem,
    "get_work_item",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let evento = requerido_entero(argumentos, "event_id")?;
        calendario::elemento_de_trabajo(contexto.transporte, evento)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    GetQuizAttemptSummary,
    "get_quiz_attempt_summary",
    |_argumentos: &Value, _contexto: &Contexto<'_>| {
        // El oráculo la bloquea: leer el resumen puede procesar el vencimiento de un intento, así
        // que falla cerrada con su mismo texto en vez de esconderse.
        calendario::resumen_de_intento_no_disponible().map_err(|error| error.mensaje())
    }
);

lectura!(
    ListMessages,
    "list_messages",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let direccion = opcional_texto(argumentos.get("direction"), "direction", "received")?;
        let tipo = opcional_texto(
            argumentos.get("message_type"),
            "message_type",
            "conversations",
        )?;
        let estado = opcional_texto(argumentos.get("read_status"), "read_status", "all")?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        let recientes = opcional_booleano(argumentos.get("newest"), true, "newest")?;
        mensajeria::mensajes(
            contexto.transporte,
            &direccion,
            &tipo,
            &estado,
            offset,
            limite,
            recientes,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListConversationMessages,
    "list_conversation_messages",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let conversacion = requerido_entero(argumentos, "conversation_id")?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        let recientes = opcional_booleano(argumentos.get("newest"), true, "newest")?;
        let desde = opcional_entero(argumentos.get("time_from"), 0, "time_from")?;
        mensajeria::mensajes_de_conversacion(
            contexto.transporte,
            conversacion,
            offset,
            limite,
            recientes,
            desde,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListForums,
    "list_forums",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        mensajeria::foros(contexto.transporte, cursos.as_deref(), offset, limite)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListForumDiscussions,
    "list_forum_discussions",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let foro = requerido_entero(argumentos, "forum_id")?;
        let pagina = opcional_entero(argumentos.get("page"), 0, "page")?;
        let por_pagina = opcional_entero(argumentos.get("per_page"), 20, "per_page")?;
        // El oráculo llama al servicio sin pasar estos dos, así que valen los suyos.
        mensajeria::discusiones(contexto.transporte, foro, pagina, por_pagina, -1, 0)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListAnnouncements,
    "list_announcements",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        let desde = opcional_entero(argumentos.get("since_days"), 30, "since_days")?;
        let limite = opcional_entero(argumentos.get("limit"), 30, "limit")?;
        mensajeria::anuncios(
            contexto.transporte,
            contexto.ahora,
            cursos.as_deref(),
            desde,
            limite,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    SearchMessageContacts,
    "search_message_contacts",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let consulta = requerido_texto(argumentos, "query")?;
        let limite = opcional_entero(argumentos.get("limit"), 20, "limit")?;
        mensajeria::contactos(contexto.transporte, &consulta, limite)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListCourseContents,
    "list_course_contents",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let curso = requerido_entero(argumentos, "course_id")?;
        let seccion = entero_opcional(argumentos.get("section_id"), "section_id")?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        contenidos::contenidos(
            contexto.transporte,
            curso,
            seccion,
            offset,
            limite,
            &REFERENCIAS,
            contexto.ahora,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    ListCourseResources,
    "list_course_resources",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let curso = requerido_entero(argumentos, "course_id")?;
        let seccion = entero_opcional(argumentos.get("section_id"), "section_id")?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let limite = opcional_entero(argumentos.get("limit"), 50, "limit")?;
        contenidos::recursos(
            contexto.transporte,
            curso,
            seccion,
            offset,
            limite,
            &REFERENCIAS,
            contexto.ahora,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    GetSubmissionStatus,
    "get_submission_status",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let tarea = entero_opcional(argumentos.get("assignment_id"), "assignment_id")?;
        let modulo = entero_opcional(argumentos.get("course_module_id"), "course_module_id")?;
        contenidos::estado_de_entrega(contexto.transporte, tarea, modulo)
            .map_err(|error| error.mensaje())
    }
);

lectura!(
    SearchCampusContent,
    "search_campus_content",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let consulta = requerido_texto(argumentos, "query")?;
        let cursos = lista_de_cursos(argumentos.get("course_ids"))?;
        let tipo = opcional_texto_opcional(argumentos.get("kind"), "kind")?;
        let limite = opcional_entero(argumentos.get("limit"), 20, "limit")?;
        let offset = opcional_entero(argumentos.get("offset"), 0, "offset")?;
        let max_cursos = opcional_entero(argumentos.get("max_courses"), 10, "max_courses")?;
        busqueda::buscar_contenido(
            contexto.transporte,
            &consulta,
            cursos.as_deref(),
            tipo.as_deref(),
            limite,
            offset,
            max_cursos,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    DescribeMcpUsc,
    "describe_mcp_usc",
    |_argumentos: &Value, _contexto: &Contexto<'_>| Ok(proyecto::descripcion_del_proyecto())
);

lectura!(
    ListStudentCapabilities,
    "list_student_capabilities",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let categoria = opcional_texto_opcional(argumentos.get("category"), "category")?;
        let acceso = opcional_texto_opcional(argumentos.get("access"), "access")?;
        let solo_disponibles =
            opcional_booleano(argumentos.get("available_only"), false, "available_only")?;
        capacidades::listar_capacidades(
            contexto.transporte,
            categoria.as_deref(),
            acceso.as_deref(),
            solo_disponibles,
        )
        .map_err(|error| error.mensaje())
    }
);

lectura!(
    ReadCourseResource,
    "read_course_resource",
    |argumentos: &Value, contexto: &Contexto<'_>| {
        let token = requerido_texto(argumentos, "resource_token")?;
        let limites = ficheros::Limites {
            max_bytes: opcional_entero(
                argumentos.get("max_bytes"),
                ficheros::MAX_BYTES_POR_DEFECTO,
                "max_bytes",
            )?,
            max_chars: opcional_entero(
                argumentos.get("max_chars"),
                ficheros::MAX_CARACTERES_POR_DEFECTO,
                "max_chars",
            )?,
            max_pdf_pages: opcional_entero(
                argumentos.get("max_pdf_pages"),
                ficheros::MAX_PAGINAS_PDF_POR_DEFECTO,
                "max_pdf_pages",
            )?,
        };
        // Los topes se validan antes de pedir nada: un `max_bytes` imposible no debe costar una
        // descarga. La referencia se resuelve aquí solo para saber qué URL pedir; `leer_recurso`
        // la vuelve a resolver, así que una caducada se rechaza igual que en el oráculo.
        if token.is_empty() {
            return Err("resource_token es obligatorio".to_owned());
        }
        ficheros::validar_limites(limites).map_err(|error| error.mensaje())?;
        let referencia = REFERENCIAS
            .resolver(&token, contexto.ahora)
            .map_err(|error| error.mensaje())?;
        let max_bytes = usize::try_from(limites.max_bytes).unwrap_or(usize::MAX);
        let descargado = contexto
            .transporte
            .descargar(&referencia.url, max_bytes)
            .map_err(|error| error.to_string())?;
        let descarga = ficheros::Descarga {
            contenido: &descargado.contenido,
            media_type: descargado.media_type.as_deref(),
            source_url: &descargado.url_final,
        };
        ficheros::leer_recurso(&REFERENCIAS, &token, &descarga, limites, contexto.ahora)
            .map_err(|error| error.mensaje())
    }
);

/// Envuelve una de las cuatro herramientas del piloto, que siguen viviendo en `despacho`.
macro_rules! piloto {
    ($tipo:ident, $nombre:literal) => {
        #[derive(Debug, Clone, Copy)]
        struct $tipo;

        impl Herramienta for $tipo {
            fn nombre(&self) -> &'static str {
                $nombre
            }

            fn entrada(&self) -> &'static Value {
                entrada($nombre)
            }

            fn invocar(
                &self,
                argumentos: &Value,
                contexto: &Contexto<'_>,
            ) -> Result<Value, String> {
                despacho::ejecutar_del_piloto(
                    $nombre,
                    argumentos,
                    contexto.transporte,
                    contexto.ahora,
                )
            }
        }
    };
}

piloto!(GetMyGrades, "get_my_grades");
piloto!(ListCourses, "list_courses");
piloto!(ListPendingWork, "list_pending_work");
piloto!(SimulateGrade, "simulate_grade");

/// Las herramientas que este piloto registra: las cuatro del piloto y las P1 de la tanda.
#[must_use]
pub fn registradas() -> Vec<Box<dyn Herramienta>> {
    vec![
        Box::new(AuthStatus),
        Box::new(CallStudentRead),
        Box::new(GetMyProfile),
        Box::new(GetMyPreferences),
        Box::new(ListCourseParticipants),
        Box::new(ListMyGroups),
        Box::new(GetMyGrades),
        Box::new(GetMyCompletion),
        Box::new(ListNotifications),
        Box::new(ListMyBadges),
        Box::new(GetPrivateFilesInfo),
        Box::new(GetQuizAttemptReview),
        Box::new(GetQuizBestGrade),
        Box::new(ListCourses),
        Box::new(ListPendingWork),
        Box::new(ListConversations),
        Box::new(ListDiscussionPosts),
        Box::new(ListAssignments),
        Box::new(ListQuizzes),
        Box::new(ListQuizAttempts),
        Box::new(SimulateGrade),
        // Fase 3: calendario, mensajería, contenidos, búsqueda y las dos de texto.
        Box::new(DescribeMcpUsc),
        Box::new(ListCalendarEvents),
        Box::new(ListUpcomingEvents),
        Box::new(GetWorkItem),
        Box::new(ListMessages),
        Box::new(ListConversationMessages),
        Box::new(ListForums),
        Box::new(ListForumDiscussions),
        Box::new(ListAnnouncements),
        Box::new(SearchMessageContacts),
        Box::new(ListCourseContents),
        Box::new(ListCourseResources),
        Box::new(GetSubmissionStatus),
        Box::new(SearchCampusContent),
        Box::new(ListStudentCapabilities),
        Box::new(GetQuizAttemptSummary),
        Box::new(ReadCourseResource),
    ]
}
