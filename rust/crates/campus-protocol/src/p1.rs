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

use campus_auth::lecturas;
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
    ]
}
