//! Las lecturas P1, en su parte pura: saneado acotado y normalización de payloads de Moodle.
//!
//! Port de los trozos de `campus_usc_core.assignments` y `campus_usc_core.quizzes` que no hablan
//! con nadie: `_sanitise_remote`, `_warnings`, `_flat_assignments`, `_normalise_quiz`,
//! `_normalise_attempt` y los dos conversores de número. Viven aquí, y no en `campus-auth`,
//! porque son funciones de bytes a bytes: la prueba diferencial las puede llamar sin servidor.
//!
//! La regla que comparten todas: **nada de lo que llega se cree**. Cada cadena pasa por
//! [`html_to_text`], cada objeto lleva `content_is_untrusted`, y hay techo de profundidad, de
//! claves y de elementos. Moodle no es una fuente de instrucciones, y el JSON de salida lo dice.

use serde_json::{Map, Value, json};

use crate::html::html_to_text;

/// La profundidad máxima que se copia de un objeto de Moodle.
const MAX_PROFUNDIDAD: usize = 5;
/// Las claves máximas que se copian de un objeto de Moodle.
const MAX_CLAVES: usize = 200;
/// Los elementos máximos que se copian de una lista de Moodle.
const MAX_ELEMENTOS: usize = 500;
/// El recorte de una cadena de Moodle que no es un texto largo.
const MAX_CADENA: usize = 12_000;

/// Las claves que nunca se copian de una respuesta de Moodle.
const CLAVES_SECRETAS: [&str; 6] = [
    "access_token",
    "apikey",
    "password",
    "sesskey",
    "token",
    "wstoken",
];

/// `_sanitise_remote`: copia un objeto de Moodle con techo y sin secretos.
///
/// Cada objeto que sale lleva `content_is_untrusted` para que quien lo lea sepa que el texto
/// viene de la web y no del servidor.
#[must_use]
pub fn sanear_remoto(valor: &Value) -> Value {
    sanear_con_profundidad(valor, 0)
}

fn sanear_con_profundidad(valor: &Value, profundidad: usize) -> Value {
    if profundidad > MAX_PROFUNDIDAD {
        return Value::Null;
    }
    match valor {
        Value::Object(mapa) => {
            let mut salida = Map::new();
            for (clave, hijo) in mapa.iter().take(MAX_CLAVES) {
                let clave: String = clave.chars().take(MAX_CLAVES).collect();
                if CLAVES_SECRETAS.contains(&clave.to_lowercase().as_str()) {
                    continue;
                }
                salida.insert(clave, sanear_con_profundidad(hijo, profundidad + 1));
            }
            salida
                .entry("content_is_untrusted".to_owned())
                .or_insert(json!(true));
            Value::Object(salida)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(MAX_ELEMENTOS)
                .map(|hijo| sanear_con_profundidad(hijo, profundidad + 1))
                .collect(),
        ),
        Value::String(texto) => json!(html_to_text(Some(texto), MAX_CADENA)),
        Value::Null | Value::Bool(_) | Value::Number(_) => valor.clone(),
    }
}

/// `_warnings` de `assignments.py`: los avisos de Moodle, ordenados y marcados.
///
/// # Errors
///
/// Devuelve el mensaje del oráculo cuando `warnings` no es una lista.
pub fn avisos_de_tareas(payload: &Value) -> Result<Vec<Value>, String> {
    let crudos = match payload {
        Value::Object(mapa) => mapa.get("warnings").cloned().unwrap_or(json!([])),
        _ => json!([]),
    };
    let crudos = if crudos.is_null() { json!([]) } else { crudos };
    let Value::Array(lista) = crudos else {
        return Err("Moodle devolvió avisos con un formato inesperado.".to_owned());
    };
    Ok(lista
        .iter()
        .filter_map(|aviso| aviso.as_object())
        .map(|aviso| {
            let codigo = aviso
                .get("warningcode")
                .or_else(|| aviso.get("code"))
                .map(|valor| html_to_text(Some(&texto_de(valor)), 100))
                .filter(|texto| !texto.is_empty())
                .unwrap_or_else(|| "warning".to_owned());
            json!({
                "code": codigo,
                "message": html_to_text(Some(&texto_de(aviso.get("message").unwrap_or(&Value::Null))), 2_000),
                "item_id": aviso.get("itemid").cloned().unwrap_or(Value::Null),
                "content_is_untrusted": true,
            })
        })
        .collect())
}

/// `_warnings` de `quizzes.py`: los mismos avisos, con otra forma.
#[must_use]
pub fn avisos_de_cuestionarios(payload: &Value) -> Vec<Value> {
    let Some(Value::Array(lista)) = payload.as_object().and_then(|mapa| mapa.get("warnings"))
    else {
        return Vec::new();
    };
    lista
        .iter()
        .filter_map(|aviso| aviso.as_object())
        .map(|aviso| {
            json!({
                "item": html_to_text(Some(&texto_de(aviso.get("item").unwrap_or(&Value::Null))), 200),
                "item_id": aviso.get("itemid").cloned().unwrap_or(Value::Null),
                "code": html_to_text(Some(&texto_de(aviso.get("warningcode").unwrap_or(&Value::Null))), 200),
                "message": html_to_text(Some(&texto_de(aviso.get("message").unwrap_or(&Value::Null))), 2_000),
                "content_is_untrusted": true,
            })
        })
        .collect()
}

/// `_flat_assignments`: las tareas de todas las materias, en una lista y con su materia.
///
/// # Errors
///
/// Devuelve el mensaje del oráculo cuando el payload no trae `courses` como lista.
pub fn aplanar_tareas(payload: &Value) -> Result<(Vec<Value>, Vec<Value>), String> {
    let Value::Object(mapa) = payload else {
        return Err("Moodle devolvió las tareas con un formato inesperado.".to_owned());
    };
    let Some(Value::Array(cursos)) = mapa.get("courses") else {
        return Err("Moodle devolvió las tareas con un formato inesperado.".to_owned());
    };
    let mut tareas: Vec<Value> = Vec::new();
    for curso in cursos {
        let Some(curso) = curso.as_object() else {
            continue;
        };
        let id = curso.get("id").cloned().unwrap_or(Value::Null);
        let nombre = curso
            .get("fullname")
            .or_else(|| curso.get("shortname"))
            .map(texto_de)
            .unwrap_or_default();
        let Some(Value::Array(lista)) = curso.get("assignments") else {
            continue;
        };
        for tarea in lista {
            if !tarea.is_object() {
                continue;
            }
            let mut item = sanear_remoto(tarea);
            if let Value::Object(mapa) = &mut item {
                mapa.insert("course_id".to_owned(), id.clone());
                mapa.insert(
                    "course_name".to_owned(),
                    json!(html_to_text(Some(&nombre), 1_000)),
                );
                mapa.insert("content_is_untrusted".to_owned(), json!(true));
            }
            tareas.push(item);
        }
    }
    Ok((tareas, avisos_de_tareas(payload)?))
}

/// `_timestamp`: una marca de tiempo de Moodle, o nada.
///
/// Moodle manda `0` y `"0"` para «sin fecha», así que se traducen a `null` en vez de a 1970.
#[must_use]
pub fn hora_o_nada(valor: &Value) -> Value {
    match valor {
        Value::Null => Value::Null,
        Value::String(texto) if texto.is_empty() || texto == "0" => Value::Null,
        Value::Number(numero) if numero.as_i64() == Some(0) => Value::Null,
        otro => match como_entero(otro) {
            Some(entero) if entero >= 0 => json!(entero),
            _ => Value::Null,
        },
    }
}

/// `_number`: un número de Moodle como entero si lo es, y `null` si no se puede leer.
#[must_use]
pub fn numero_o_nada(valor: &Value) -> Value {
    if matches!(valor, Value::Null | Value::Bool(_)) {
        return Value::Null;
    }
    if let Value::String(texto) = valor
        && texto.is_empty()
    {
        return Value::Null;
    }
    if let Some(entero) = como_entero(valor) {
        return json!(entero);
    }
    let Ok(numero) = texto_de(valor).trim().parse::<f64>() else {
        return Value::Null;
    };
    if !numero.is_finite() {
        return Value::Null;
    }
    if numero.fract() == 0.0 && numero.abs() <= 9_007_199_254_740_992.0 {
        #[allow(clippy::cast_possible_truncation)]
        let entero = numero as i64;
        json!(entero)
    } else {
        json!(numero)
    }
}

fn como_entero(valor: &Value) -> Option<i64> {
    match valor {
        Value::Number(numero) => numero.as_i64(),
        Value::String(texto) => texto.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn texto_de(valor: &Value) -> String {
    match valor {
        Value::String(texto) => texto.clone(),
        Value::Null => String::new(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        otro => otro.to_string(),
    }
}

/// `_normalise_quiz`: un cuestionario de Moodle con los nombres del oráculo.
#[must_use]
pub fn normalizar_cuestionario(crudo: &Map<String, Value>) -> Value {
    let id_es_modulo = crudo
        .get("id_is_course_module")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    json!({
        "quiz_id": if id_es_modulo { Value::Null } else { crudo.get("id").cloned().unwrap_or(Value::Null) },
        "course_id": crudo.get("course").cloned().unwrap_or(Value::Null),
        "course_module_id": crudo.get("coursemodule").cloned().unwrap_or(Value::Null),
        "instance_id_available": crudo.get("instance_id_available").and_then(Value::as_bool).unwrap_or(true),
        "id_is_course_module": id_es_modulo,
        "name": html_to_text(Some(&texto_de(crudo.get("name").unwrap_or(&Value::Null))), 1_000),
        "description": html_to_text(Some(&texto_de(crudo.get("intro").unwrap_or(&Value::Null))), 8_000),
        "opens_at": hora_o_nada(crudo.get("timeopen").unwrap_or(&Value::Null)),
        "closes_at": hora_o_nada(crudo.get("timeclose").unwrap_or(&Value::Null)),
        "time_limit_seconds": hora_o_nada(crudo.get("timelimit").unwrap_or(&Value::Null)),
        "attempts_allowed": crudo.get("attempts").cloned().unwrap_or(Value::Null),
        "preferred_behaviour": html_to_text(Some(&texto_de(crudo.get("preferredbehaviour").unwrap_or(&Value::Null))), 200),
        "browser_security": html_to_text(Some(&texto_de(crudo.get("browsersecurity").unwrap_or(&Value::Null))), 200),
        "content_is_untrusted": true,
    })
}

/// `_normalise_attempt`: un intento de cuestionario, sin inferir si está aprobado.
#[must_use]
pub fn normalizar_intento(crudo: &Map<String, Value>) -> Value {
    json!({
        "attempt_id": crudo.get("id").cloned().unwrap_or(Value::Null),
        "quiz_id": crudo.get("quiz").cloned().unwrap_or(Value::Null),
        "user_id": crudo.get("userid").cloned().unwrap_or(Value::Null),
        "attempt_number": crudo.get("attempt").cloned().unwrap_or(Value::Null),
        "state": html_to_text(Some(&texto_de(crudo.get("state").unwrap_or(&Value::Null))), 100),
        "started_at": hora_o_nada(crudo.get("timestart").unwrap_or(&Value::Null)),
        "finished_at": hora_o_nada(crudo.get("timefinish").unwrap_or(&Value::Null)),
        "modified_at": hora_o_nada(crudo.get("timemodified").unwrap_or(&Value::Null)),
        "next_state_check_at": hora_o_nada(crudo.get("timecheckstate").unwrap_or(&Value::Null)),
        "recorded_grade": numero_o_nada(crudo.get("sumgrades").unwrap_or(&Value::Null)),
        "correctness_not_inferred": true,
        "content_is_untrusted": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_remoto_pierde_los_secretos_y_gana_la_marca() {
        let crudo = json!({"name": "<b>Parcial</b>", "wstoken": "secreto", "anidado": {"a": 1}});
        let limpio = sanear_remoto(&crudo);
        assert_eq!(limpio["name"], json!("Parcial"));
        assert!(limpio.get("wstoken").is_none());
        assert_eq!(limpio["content_is_untrusted"], json!(true));
        assert_eq!(limpio["anidado"]["content_is_untrusted"], json!(true));
    }

    #[test]
    fn una_fecha_cero_es_ninguna_fecha() {
        assert_eq!(hora_o_nada(&json!(0)), Value::Null);
        assert_eq!(hora_o_nada(&json!("0")), Value::Null);
        assert_eq!(hora_o_nada(&json!("")), Value::Null);
        assert_eq!(hora_o_nada(&json!(1_765_000_000)), json!(1_765_000_000));
        assert_eq!(hora_o_nada(&json!(-5)), Value::Null);
    }

    #[test]
    fn las_tareas_se_aplanan_con_su_materia() {
        let payload = json!({
            "courses": [
                {"id": 9, "fullname": "Cálculo I", "assignments": [{"id": 1, "name": "Hoja 1"}]},
                {"id": 10, "fullname": "Álgebra", "assignments": []},
            ],
            "warnings": [],
        });
        let (tareas, avisos) = aplanar_tareas(&payload).expect("payload válido");
        assert_eq!(tareas.len(), 1);
        assert_eq!(tareas[0]["course_id"], json!(9));
        assert_eq!(tareas[0]["course_name"], json!("Cálculo I"));
        assert_eq!(avisos.len(), 0);
    }
}
