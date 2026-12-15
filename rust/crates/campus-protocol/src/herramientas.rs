//! Las herramientas que el piloto anuncia, copiadas del propio oráculo.
//!
//! Cada fichero de `rust/fixtures/protocol/tools/` es la entrada tal cual la devuelve
//! `tools/list` en el servidor Python: nombre, descripción, `inputSchema`, `outputSchema` y
//! anotaciones. Se copian como datos y no se reescriben a mano porque el contrato es el
//! texto, y una descripción reescrita «casi igual» ya no es el mismo contrato.
//!
//! El generador (`rust/tools/python-oracle/make_golden.py`) los reescribe desde el oráculo;
//! el test `prueba_del_manifiesto` comprueba que lo que se anuncia aquí sigue coincidiendo con
//! el manifiesto de referencia.

use std::sync::LazyLock;

use serde_json::Value;

/// Los nombres implementados, en el orden en que los anuncia el oráculo.
pub const HERRAMIENTAS_IMPLEMENTADAS: [&str; 4] = [
    "get_my_grades",
    "list_courses",
    "list_pending_work",
    "simulate_grade",
];

const GET_MY_GRADES: &str = include_str!("../../../fixtures/protocol/tools/get_my_grades.json");
const LIST_COURSES: &str = include_str!("../../../fixtures/protocol/tools/list_courses.json");
const LIST_PENDING_WORK: &str =
    include_str!("../../../fixtures/protocol/tools/list_pending_work.json");
const SIMULATE_GRADE: &str = include_str!("../../../fixtures/protocol/tools/simulate_grade.json");

static ANUNCIADAS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    [
        GET_MY_GRADES,
        LIST_COURSES,
        LIST_PENDING_WORK,
        SIMULATE_GRADE,
    ]
    .into_iter()
    .map(|texto| {
        serde_json::from_str(texto).unwrap_or_else(|error| {
            panic!("la herramienta copiada del oráculo no es JSON válido: {error}")
        })
    })
    .collect()
});

/// Las entradas de `tools/list`, en orden y con el JSON del oráculo.
#[must_use]
pub fn herramientas() -> &'static [Value] {
    &ANUNCIADAS
}

/// La entrada de `tools/list` de una herramienta, si está implementada.
#[must_use]
pub fn herramienta(nombre: &str) -> Option<&'static Value> {
    ANUNCIADAS
        .iter()
        .find(|entrada| entrada.get("name").and_then(Value::as_str) == Some(nombre))
}
