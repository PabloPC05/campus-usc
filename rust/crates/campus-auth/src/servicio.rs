//! La capa que sabe *cómo* se pide: paginación del timeline, clasificaciones del curso,
//! envoltorio de una lectura genérica.
//!
//! Port de las partes correspondientes de `campus_usc_core.campus` y `campus_usc_core.service`.
//! Vive aquí y no en `campus-protocol` porque no tiene nada que ver con MCP: si mañana hay una
//! CLI propia o una ventana, las dos piden lo mismo por este camino.

use std::collections::BTreeSet;

use campus_core::domain::{normalise_course, normalise_event};
use campus_core::madrid::{desfase_madrid, dias_de_civil};
use campus_core::sanitise::sanitise_result;
use serde_json::{Map, Value, json};

use crate::{TransporteCampus, TransporteError};

/// El máximo de caracteres de descripción en un listado, antes de recortar.
pub const MAX_DESCRIPCION_LISTA: usize = 400;
/// El máximo de días que admite un listado.
pub const MAX_DIAS: i64 = 366;
/// El máximo de elementos que admite un listado.
pub const MAX_ELEMENTOS: i64 = 200;
/// La categoría de la superficie genérica para las calificaciones.
pub const CATEGORIA_NOTAS: &str = "grades_and_completion";

/// Lo que puede fallar al pedirle algo al Campus.
#[derive(Debug, thiserror::Error)]
pub enum ServicioError {
    /// Un argumento fuera de rango; el texto es el del oráculo.
    #[error("{0}")]
    Argumento(String),
    /// El Campus no contestó.
    #[error(transparent)]
    Transporte(#[from] TransporteError),
    /// El payload llegó, pero no se pudo normalizar.
    #[error("{0}")]
    Dominio(String),
    /// La cuenta o el motor no permiten esa operación; el texto es el del oráculo.
    #[error("{0}")]
    NoDisponible(String),
}

impl ServicioError {
    /// El mensaje para leer, tal y como lo imprime el oráculo.
    #[must_use]
    pub fn mensaje(&self) -> String {
        self.to_string()
    }
}

/// `list_courses`: los cursos del timeline, ya normalizados.
///
/// # Errors
///
/// Devuelve [`ServicioError`] si el transporte falla o un curso llega sin `id`.
pub fn listar_cursos(
    transporte: &dyn TransporteCampus,
    incluir_archivados: bool,
) -> Result<Vec<Map<String, Value>>, ServicioError> {
    let clasificacion = if incluir_archivados {
        "all"
    } else {
        "inprogress"
    };
    let argumentos = json!({
        "classification": clasificacion,
        "limit": 0,
        "offset": 0,
        "sort": "fullname",
        "customfieldname": "",
        "customfieldvalue": "",
    });
    let mut crudos = extraer_lista(
        &transporte.invocar(
            "core_course_get_enrolled_courses_by_timeline_classification",
            &argumentos,
        )?,
        "courses",
    );
    if incluir_archivados {
        let mut ocultos = json!(argumentos);
        ocultos["classification"] = json!("hidden");
        let segunda = extraer_lista(
            &transporte.invocar(
                "core_course_get_enrolled_courses_by_timeline_classification",
                &ocultos,
            )?,
            "courses",
        );
        crudos = fusionar(crudos, segunda);
    }
    crudos
        .iter()
        .map(|curso| {
            normalise_course(curso).map_err(|error| ServicioError::Dominio(error.to_string()))
        })
        .collect()
}

/// `list_events`: tareas, cuestionarios y acciones pendientes del timeline.
///
/// `ahora` es la marca de tiempo UTC en segundos; entra como argumento para que las pruebas
/// sean deterministas y para que el servidor no dependa del reloj del sistema al comparar.
pub fn listar_eventos(
    transporte: &dyn TransporteCampus,
    ahora: i64,
    dias: i64,
    incluir_retrasadas: bool,
    ids_de_curso: Option<&[i64]>,
    limite: i64,
) -> Result<Vec<Map<String, Value>>, ServicioError> {
    if !(1..=MAX_DIAS).contains(&dias) {
        return Err(ServicioError::Argumento(
            "days debe estar entre 1 y 366".to_owned(),
        ));
    }
    if !(1..=MAX_ELEMENTOS).contains(&limite) {
        return Err(ServicioError::Argumento(
            "limit debe estar entre 1 y 200".to_owned(),
        ));
    }
    let desde = if incluir_retrasadas {
        // Solo lo retrasado de este curso académico: Moodle guarda toda acción nunca
        // completada de años pasados, y eso enterraba lo de ahora.
        inicio_de_curso_academico(ahora)
    } else {
        ahora
    };
    let hasta = ahora
        .checked_add(dias.saturating_mul(86_400))
        .ok_or_else(|| {
            ServicioError::Argumento("El intervalo de eventos no es válido".to_owned())
        })?;
    // El oráculo escribe `set(course_ids or [])`: una lista **vacía** es falsy, así que significa
    // «sin filtro» y no «ningún curso». Si se convirtiera en un conjunto vacío, el `retain` de
    // abajo se llevaría todos los eventos y la lectura devolvería una lista vacía que el oráculo
    // no devuelve.
    let buscados: Option<BTreeSet<i64>> = ids_de_curso
        .map(|ids| ids.iter().copied().collect::<BTreeSet<i64>>())
        .filter(|cursos: &BTreeSet<i64>| !cursos.is_empty());
    let tamano = if buscados.is_some() {
        MAX_ELEMENTOS
    } else {
        limite
    };
    let eventos = paginar_eventos(transporte, desde, hasta, tamano)?;
    let tope = usize::try_from(limite.max(0)).unwrap_or(0);
    let mut normalizados: Vec<Map<String, Value>> = eventos.iter().map(normalise_event).collect();
    if let Some(buscados) = &buscados {
        normalizados.retain(|evento| {
            evento
                .get("course_id")
                .and_then(Value::as_i64)
                .is_some_and(|id| buscados.contains(&id))
        });
    }
    for evento in normalizados.iter_mut().take(tope) {
        let descripcion = evento
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if descripcion.chars().count() > MAX_DESCRIPCION_LISTA {
            let recortada: String = descripcion
                .chars()
                .take(MAX_DESCRIPCION_LISTA)
                .collect::<String>()
                .trim_end()
                .to_owned();
            evento.insert("description".to_owned(), json!(format!("{recortada}…")));
            evento.insert("description_truncated".to_owned(), json!(true));
        }
    }
    normalizados.truncate(tope);
    Ok(normalizados)
}

/// `get_my_grades`: la lectura genérica de calificaciones, con su envoltorio.
///
/// # Errors
///
/// Devuelve [`ServicioError::Argumento`] si `course_id` no es positivo y
/// [`ServicioError`] si el transporte falla o el payload es demasiado grande.
pub fn notas(
    transporte: &dyn TransporteCampus,
    curso: Option<i64>,
) -> Result<Map<String, Value>, ServicioError> {
    let identidad = transporte.identidad()?;
    let (funcion, argumentos) = match curso {
        None => (
            "gradereport_overview_get_course_grades",
            json!({ "userid": identidad.user_id }),
        ),
        Some(id) if id <= 0 => {
            return Err(ServicioError::Argumento(
                "course_id debe ser positivo".to_owned(),
            ));
        }
        Some(id) => (
            "gradereport_user_get_grade_items",
            json!({ "courseid": id, "userid": identidad.user_id, "groupid": 0 }),
        ),
    };
    let crudo = transporte.invocar(funcion, &argumentos)?;
    let limpio =
        sanitise_result(&crudo).map_err(|error| ServicioError::Dominio(error.to_string()))?;
    let mut salida = Map::new();
    salida.insert("function".to_owned(), json!(funcion));
    salida.insert("category".to_owned(), json!(CATEGORIA_NOTAS));
    salida.insert("result".to_owned(), limpio);
    salida.insert("content_is_untrusted".to_owned(), json!(true));
    Ok(salida)
}

fn inicio_de_curso_academico(ahora: i64) -> i64 {
    let desfase = desfase_madrid(ahora).unwrap_or(3_600);
    let (anio, mes, _) = campus_core::madrid::civil_de_dias((ahora + desfase).div_euclid(86_400));
    let curso = if mes >= 9 { anio } else { anio - 1 };
    let dias = dias_de_civil(curso, 9, 1);
    let medianoche_local = dias.saturating_mul(86_400);
    let desfase_inicio = desfase_madrid(medianoche_local - 3_600).unwrap_or(7_200);
    medianoche_local - desfase_inicio
}

fn paginar_eventos(
    transporte: &dyn TransporteCampus,
    desde: i64,
    hasta: i64,
    limite: i64,
) -> Result<Vec<Value>, ServicioError> {
    if desde < 0 || hasta <= desde {
        return Err(ServicioError::Argumento(
            "El intervalo de eventos no es válido".to_owned(),
        ));
    }
    let tope = usize::try_from(limite.max(0)).unwrap_or(0);
    let mut eventos: Vec<Value> = Vec::new();
    let mut despues = 0i64;
    while eventos.len() < tope {
        let tamano = 50.min(tope - eventos.len());
        let argumentos = json!({
            "timesortfrom": desde,
            "timesortto": hasta,
            "aftereventid": despues,
            "limitnum": tamano,
        });
        let pagina = extraer_lista(
            &transporte.invocar("core_calendar_get_action_events_by_timesort", &argumentos)?,
            "events",
        );
        let ultimo = pagina
            .last()
            .and_then(|evento| evento.get("id"))
            .and_then(Value::as_i64);
        let cuantos = pagina.len();
        eventos.extend(pagina);
        match ultimo {
            Some(ultimo) if cuantos >= tamano && ultimo != despues => despues = ultimo,
            _ => break,
        }
    }
    eventos.truncate(tope);
    Ok(eventos)
}

fn extraer_lista(payload: &Value, clave: &str) -> Vec<Value> {
    let candidato = match payload {
        Value::Object(mapa) => mapa.get(clave).cloned(),
        otro => Some(otro.clone()),
    };
    match candidato {
        Some(Value::Array(items)) => items
            .into_iter()
            .filter(serde_json::Value::is_object)
            .collect(),
        _ => Vec::new(),
    }
}

fn fusionar(primero: Vec<Value>, segundo: Vec<Value>) -> Vec<Value> {
    let mut vistos: BTreeSet<String> = BTreeSet::new();
    let mut salida = Vec::with_capacity(primero.len() + segundo.len());
    for grupo in [primero, segundo] {
        for curso in grupo {
            let marca = curso
                .get("id")
                .map(|id| match id {
                    Value::String(texto) => texto.clone(),
                    otro => otro.to_string(),
                })
                .unwrap_or_default();
            let marca = if marca == "0" || marca == "null" {
                String::new()
            } else {
                marca
            };
            if marca.is_empty() || !vistos.insert(marca) {
                continue;
            }
            salida.push(curso);
        }
    }
    salida
}
