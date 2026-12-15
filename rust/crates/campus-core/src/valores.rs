//! Las conversiones de Python que el oráculo usa sin decirlo: `or`, `bool()`, `str()` e `int()`.
//!
//! Están aquí, en un solo sitio y con nombre propio, porque son la mitad del contrato. `a or b`
//! no es «si es nulo», es «si es falso», y `bool("0")` es `True`. Copiar la expresión sin copiar
//! esa regla es exactamente el fallo silencioso que este piloto tiene que evitar.

use serde_json::{Map, Value};

/// `True` para todo lo que Python considera verdadero. `null`, `false`, `0`, `""`, `[]` y `{}`
/// son falsos; **cualquier otra cosa, incluida la cadena `"0"`, es verdadera**.
#[must_use]
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|float| float != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// `a or b`: el primero si es verdadero, si no el segundo.
#[must_use]
pub fn o<'a>(primero: Option<&'a Value>, segundo: Option<&'a Value>) -> Option<&'a Value> {
    if truthy(primero) { primero } else { segundo }
}

/// `str(valor)` de Python para los tipos que devuelve `json.loads`.
///
/// `null` se convierte en la cadena vacía porque el oráculo escribe
/// `str(part.get("name") or "")`, y `None or ""` ya es `""`.
#[must_use]
pub fn python_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(true)) => "True".to_owned(),
        Some(Value::Bool(false)) => "False".to_owned(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

/// `int(valor)`, sin aceptar `bool` como número cuando el oráculo tampoco lo hace.
///
/// El oráculo llama `int()` a campos que Moodle manda como número o como cadena, así que
/// aceptamos los dos y nada más.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "solo se convierte cuando `fract() == 0.0` y el valor cabe en i64"
)]
pub fn como_entero(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number.as_i64().or_else(|| {
            let float = number.as_f64()?;
            // Solo se convierte lo que ya es entero: `fract() == 0.0` garantiza que no se
            // pierde nada al pasar a `i64`.
            (float.fract() == 0.0 && float.abs() < 9.2e18).then_some(float as i64)
        }),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// El campo de un objeto JSON, o `None` si el objeto no lo tiene.
#[must_use]
pub fn campo<'a>(objeto: Option<&'a Map<String, Value>>, clave: &str) -> Option<&'a Value> {
    objeto.and_then(|mapa| mapa.get(clave))
}

/// `" ".join(texto.split())`: colapsa cualquier raza de espacios y recorta extremos.
#[must_use]
pub fn colapsar_espacios(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}
