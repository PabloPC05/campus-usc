//! El valor de una credencial, en un tipo que no se imprime solo.
//!
//! Una credencial que aparece en un log, en un `Debug` que alguien dejó puesto, en un mensaje de
//! error o en la salida de un programa ya está comprometida: no se puede «despublicar». La regla
//! del oráculo es que el valor no sale de dos sitios concretos (el llavero y el archivo privado),
//! y este tipo es lo que lo hace difícil de incumplir en Rust: no implementa `Display`, su `Debug`
//! es una palabra fija y no implementa serialización, así que un `?` o un `format!` de más no
//! filtran nada.
//!
//! La única puerta es [`Secreto::exponer`], y quien la use está escribiendo el código que habla
//! con el Campus o con el llavero, donde el valor hace falta de verdad.

use std::fmt;

/// El valor de una credencial. Se compara y se transporta, pero no se pinta.
#[derive(Clone, PartialEq, Eq)]
pub struct Secreto(String);

impl Secreto {
    /// Envuelve un valor ya obtenido.
    #[must_use]
    pub fn nuevo(valor: impl Into<String>) -> Self {
        Self(valor.into())
    }

    /// El valor, para quien de verdad lo necesita (una cabecera, el llavero).
    ///
    /// Todo lo que se haga con esto escapa del control de este crate: no se registra, no se
    /// guarda en una variable de entorno y no se devuelve en un mensaje.
    #[must_use]
    pub fn exponer(&self) -> &str {
        &self.0
    }

    /// Si está vacío. Un secreto vacío no es un secreto: es un fallo de quien lo creó.
    #[must_use]
    pub fn esta_vacio(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for Secreto {
    fn from(valor: String) -> Self {
        Self(valor)
    }
}

impl From<&str> for Secreto {
    fn from(valor: &str) -> Self {
        Self(valor.to_owned())
    }
}

impl fmt::Debug for Secreto {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str("Secreto(<redactado>)")
    }
}
