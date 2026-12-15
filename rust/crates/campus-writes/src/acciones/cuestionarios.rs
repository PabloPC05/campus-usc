//! Los cuestionarios, bloqueados por diseño.
//!
//! Abrir un intento (`inspect_quiz_attempt`, `start_quiz`) hace que Moodle procese su temporizador,
//! y finalizarlo (`finish_quiz`) es irreversible. Guardar respuestas (`save_quiz_answers`) escribe
//! dentro de un intento con tiempo. Ninguna de las cuatro se puede probar sin un Campus real, y
//! probar escrituras reales está fuera del alcance de esta fase.
//!
//! Así que no se anuncian y, si alguien las llama por su nombre, se rechazan con un código estable
//! en vez de con un «herramienta desconocida» que invite a probar otra vez. El día que haya un
//! banco de pruebas con un Moodle desechable, este módulo es el único que hay que abrir.

use serde_json::{Map, Value, json};

/// Las herramientas de cuestionario del oráculo que dependen de seguridad no probada.
pub const BLOQUEADAS: [&str; 8] = [
    "preview_inspect_quiz_attempt",
    "inspect_quiz_attempt",
    "preview_start_quiz",
    "start_quiz",
    "preview_save_quiz_answers",
    "save_quiz_answers",
    "preview_finish_quiz",
    "finish_quiz",
];

/// El código estable del rechazo.
pub const CODIGO: &str = "quiz_requires_proven_safety";

/// Si una herramienta está bloqueada.
#[must_use]
pub fn esta_bloqueada(nombre: &str) -> bool {
    BLOQUEADAS.contains(&nombre)
}

/// La razón, dicha entera.
#[must_use]
pub fn motivo() -> &'static str {
    "Las operaciones de cuestionario pueden activar o cerrar un temporizador de Moodle y finalizar un intento es irreversible. No hay seguridad probada para ellas, así que no se ejecutan."
}

/// El rechazo en JSON, para quien llame por nombre.
#[must_use]
pub fn rechazo(nombre: &str) -> Value {
    let mut salida = Map::new();
    salida.insert("blocked".to_owned(), Value::Bool(true));
    salida.insert("code".to_owned(), Value::String(CODIGO.to_owned()));
    salida.insert("tool".to_owned(), Value::String(nombre.to_owned()));
    salida.insert("executed".to_owned(), Value::Bool(false));
    salida.insert("reason".to_owned(), Value::String(motivo().to_owned()));
    salida.insert(
        "warning".to_owned(),
        Value::String(
            "No se abrió, guardó ni cerró ningún intento. Este servidor solo anuncia lecturas y las escrituras del lote aprobado."
                .to_owned(),
        ),
    );
    salida.insert("content_is_untrusted".to_owned(), Value::Bool(true));
    json!(salida)
}

#[cfg(test)]
mod pruebas {
    use super::{BLOQUEADAS, esta_bloqueada, rechazo};

    #[test]
    fn las_ocho_del_oraculo_estan_bloqueadas() {
        for nombre in BLOQUEADAS {
            assert!(esta_bloqueada(nombre));
            assert_eq!(rechazo(nombre)["code"], "quiz_requires_proven_safety");
        }
        assert!(!esta_bloqueada("mark_course_self_completed"));
    }
}
