//! La guarda de alcance vista desde el protocolo: qué llamada se puede atender en una validación.
//!
//! [`campus_core::alcance`] sabe qué cursos están declarados; esto decide **qué llamadas** llegan a
//! mirarlos. La regla es la misma que la del oráculo en su forma más simple y se aplica en un solo
//! sitio, antes de tocar el transporte:
//!
//! - Una herramienta de [`SIN_CURSO`] no depende de ninguna asignatura: su respuesta es la misma
//!   con un curso declarado o sin él, y pasa.
//! - Una herramienta de [`ESCAPES`] nombra la función webservice que quiere el cliente, así que
//!   ninguna lista de cursos la acota: se rechaza siempre, lleve el curso que lleve.
//! - Cualquier otra tiene que llevar el identificador de un curso declarado, en `course_id`,
//!   `course_ids`, `courseid` o dentro de los `arguments` de `call_student_read`. Si no lo lleva,
//!   se rechaza: una lectura sin curso leería la matrícula que está en marcha.
//!
//! La lista [`SIN_CURSO`] es una decisión escrita, no una heurística: si mañana se añade una
//! herramienta y no se clasifica, en modo validación se rechaza hasta que alguien la clasifique a
//! propósito. Falla cerrado, y `tests/alcance.rs` lo comprueba sobre el registro entero.

use std::collections::BTreeSet;

use campus_core::alcance::{Alcance, FueraDeAlcance};
use serde_json::Value;

/// Las herramientas cuya respuesta no depende de ninguna asignatura.
///
/// Son las que hablan de la cuenta, del propio programa o del sitio: comprobar la credencial,
/// explicar qué es este servidor, simular una media con números que escribe la persona, leer el
/// perfil y las preferencias propias, la cuota de archivos privados, la cola de notificaciones y
/// las insignias visibles de la cuenta. Ninguna devuelve contenido de una asignatura.
pub const SIN_CURSO: [&str; 10] = [
    "auth_status",
    "describe_mcp_usc",
    "export_calendar_ics",
    "get_my_preferences",
    "get_my_profile",
    "get_private_files_info",
    "list_my_badges",
    "list_notifications",
    "list_student_capabilities",
    "simulate_grade",
];

/// Las claves donde una llamada puede traer el identificador de un curso.
const CLAVES_DE_CURSO: [&str; 3] = ["course_id", "course_ids", "courseid"];

/// Las herramientas que piden una función webservice por su nombre.
///
/// `call_student_read` lleva la función que el cliente quiera en `function` y sus argumentos en
/// `arguments`, así que ninguna lista de cursos puede acotar lo que pide: el curso declarado que
/// lleve dentro es la excusa, no el alcance. En validación no se atiende, y no hay argumento que la
/// desbloquee. La lista es de código para que una herramienta nueva de este tipo se clasifique a
/// propósito y no entre por olvido.
pub const ESCAPES: [&str; 1] = ["call_student_read"];

/// Por qué una llamada no se atiende en modo validación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FueraDeAlcanceLlamada {
    /// La herramienta nombra la función webservice que quiere el cliente: es un escape del alcance.
    Escape {
        /// La herramienta que se pidió.
        herramienta: String,
    },
    /// La herramienta no dice a qué curso se refiere y leería toda la matrícula.
    SinCurso {
        /// La herramienta que se pidió.
        herramienta: String,
    },
    /// La herramienta trae cursos, pero la guarda del dominio los rechaza.
    Alcance(FueraDeAlcance),
}

impl std::fmt::Display for FueraDeAlcanceLlamada {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Escape { herramienta } => write!(
                formatter,
                "en modo validación, {herramienta} no se atiende: nombra la función webservice que \
                 quiere el cliente, así que ninguna lista de cursos acota lo que pide; usa la \
                 herramienta de la lectura que necesites"
            ),
            Self::SinCurso { herramienta } => write!(
                formatter,
                "en modo validación, {herramienta} necesita el identificador de un curso \
                 declarado; sin él leería cursos que no están autorizados"
            ),
            Self::Alcance(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for FueraDeAlcanceLlamada {}

/// Si la herramienta es de las que no dependen de ninguna asignatura.
#[must_use]
pub fn no_depende_de_curso(herramienta: &str) -> bool {
    SIN_CURSO.contains(&herramienta)
}

/// Recoge los identificadores de curso que aparecen en `valor`, mire donde mire.
fn cursos_en(valor: &Value, salida: &mut BTreeSet<i64>) {
    match valor {
        Value::Object(mapa) => {
            for (clave, contenido) in mapa {
                if CLAVES_DE_CURSO.contains(&clave.as_str()) {
                    match contenido {
                        Value::Array(items) => {
                            for item in items {
                                if let Some(numero) = item.as_i64() {
                                    salida.insert(numero);
                                }
                            }
                        }
                        Value::Number(_) => {
                            if let Some(numero) = contenido.as_i64() {
                                salida.insert(numero);
                            }
                        }
                        _ => {}
                    }
                }
                cursos_en(contenido, salida);
            }
        }
        Value::Array(items) => {
            for item in items {
                cursos_en(item, salida);
            }
        }
        _ => {}
    }
}

/// Los cursos que menciona una llamada, en orden.
#[must_use]
pub fn cursos_de_la_llamada(argumentos: &Value) -> Vec<i64> {
    let mut salida = BTreeSet::new();
    cursos_en(argumentos, &mut salida);
    salida.into_iter().collect()
}

/// Decide si una llamada se puede atender con este alcance.
///
/// # Errors
///
/// [`FueraDeAlcanceLlamada::Escape`] si la herramienta pide una función webservice por su nombre,
/// [`FueraDeAlcanceLlamada::SinCurso`] si la herramienta no es de [`SIN_CURSO`] y no trae ningún
/// curso, y [`FueraDeAlcanceLlamada::Alcance`] si trae alguno que no esté declarado.
pub fn comprobar(
    herramienta: &str,
    argumentos: &Value,
    alcance: &Alcance,
) -> Result<(), FueraDeAlcanceLlamada> {
    if ESCAPES.contains(&herramienta) {
        return Err(FueraDeAlcanceLlamada::Escape {
            herramienta: herramienta.to_owned(),
        });
    }
    if no_depende_de_curso(herramienta) {
        return Ok(());
    }
    let cursos = cursos_de_la_llamada(argumentos);
    if cursos.is_empty() {
        return Err(FueraDeAlcanceLlamada::SinCurso {
            herramienta: herramienta.to_owned(),
        });
    }
    alcance
        .comprobar_lista(&cursos)
        .map_err(FueraDeAlcanceLlamada::Alcance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn los_cursos_se_encuentran_en_cualquier_forma_que_los_pida_el_oraculo() {
        assert_eq!(cursos_de_la_llamada(&json!({"course_id": 9})), vec![9]);
        assert_eq!(
            cursos_de_la_llamada(&json!({"course_ids": [9, 4, 9]})),
            vec![4, 9]
        );
        assert_eq!(
            cursos_de_la_llamada(&json!({"arguments": {"courseid": 7}})),
            vec![7]
        );
        assert_eq!(
            cursos_de_la_llamada(&json!({"name": "x"})),
            Vec::<i64>::new()
        );
        // Un curso escrito como texto no se interpreta: se rechaza por no haber curso.
        assert_eq!(
            cursos_de_la_llamada(&json!({"course_id": "9"})),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn una_herramienta_de_la_cuenta_no_necesita_curso() {
        for herramienta in SIN_CURSO {
            assert!(
                comprobar(herramienta, &json!({}), &Alcance::vacio()).is_ok(),
                "{herramienta}"
            );
        }
    }

    #[test]
    fn una_lectura_de_curso_sin_curso_declarado_no_pasa() {
        let alcance = Alcance::vacio();
        let error = comprobar("list_course_contents", &json!({"course_id": 9}), &alcance)
            .expect_err("sin declaraciones no se lee");
        assert_eq!(
            error,
            FueraDeAlcanceLlamada::Alcance(FueraDeAlcance::SinDeclaraciones)
        );
        assert!(matches!(
            comprobar("list_courses", &json!({}), &alcance),
            Err(FueraDeAlcanceLlamada::SinCurso { .. })
        ));
    }

    #[test]
    fn la_herramienta_que_nombra_la_funcion_no_pasa_ni_llevando_curso() {
        // El curso declarado dentro de `arguments` no acota nada: la función la elige el cliente.
        let error = comprobar(
            "call_student_read",
            &json!({
                "function": "core_course_get_contents",
                "arguments": {"courseid": 9},
            }),
            &Alcance::vacio(),
        )
        .expect_err("un escape no se atiende");
        assert_eq!(
            error,
            FueraDeAlcanceLlamada::Escape {
                herramienta: "call_student_read".to_owned()
            }
        );
        assert!(error.to_string().contains("ninguna lista de cursos acota"));
    }
}
