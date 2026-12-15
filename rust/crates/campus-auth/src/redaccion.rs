//! Un tipo para los secretos que **no** se pueden imprimir.
//!
//! El oráculo silencia `httpx`/`httpcore` justo para que ningún `repr` de una petición acabe con
//! un token en un log. Aquí se resuelve en el tipo: un secreto solo se puede leer pidiéndolo con
//! nombre y apellido ([`Secreto::exponer`], visible solo dentro del crate), y su `Debug` imprime
//! `[REDACTED]`. Así el compilador impide el log accidental, no la disciplina del que escribe.

use std::fmt;

/// Un token, una cookie o una `sesskey`: cualquier cosa que no debe salir de aquí.
#[derive(Clone, PartialEq, Eq)]
pub struct Secreto(String);

impl Secreto {
    /// Envuelve un valor que no se puede imprimir.
    pub fn nuevo(valor: impl Into<String>) -> Self {
        Self(valor.into())
    }

    /// El valor, para ponerlo en una cabecera o en un formulario.
    ///
    /// Es `pub(crate)` a propósito: fuera de este crate no hay ninguna razón para leer un secreto,
    /// y quien lo necesite para autenticarse escribe su propio transporte.
    pub(crate) fn exponer(&self) -> &str {
        &self.0
    }

    /// Si está vacío. Un secreto vacío es una sesión ausente, no un secreto.
    #[must_use]
    pub fn esta_vacio(&self) -> bool {
        self.0.is_empty()
    }

    /// Una huella estable de 64 bits del secreto, para usar como clave de caché sin guardarlo.
    ///
    /// El oráculo usa `sha256` hexadecimal; aquí basta un `u64` porque la clave no sale del
    /// proceso ni se compara con nada externo. La diferencia está anotada en el ledger.
    #[must_use]
    pub fn huella(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.0.hash(&mut hasher);
        hasher.finish()
    }
}

impl fmt::Debug for Secreto {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secreto([REDACTED])")
    }
}

impl fmt::Display for Secreto {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

/// `redact_secret`: quita de un mensaje cualquier secreto que se le pase.
///
/// Se aplica a todo texto que pueda acabar delante de una persona: el mensaje de un error, el de
/// un aviso, la descripción de una excepción de la red. Un mensaje que nombra un token es un
/// mensaje que ya se filtró.
#[must_use]
pub fn redactar(mensaje: &str, secretos: &[&Secreto]) -> String {
    let mut limpio = mensaje.to_owned();
    for secreto in secretos {
        let valor = secreto.exponer();
        if !valor.is_empty() && limpio.contains(valor) {
            limpio = limpio.replace(valor, "[REDACTED]");
        }
    }
    limpio
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_secreto_no_se_imprime_ni_con_debug_ni_con_display() {
        let secreto = Secreto::nuevo("wstoken-de-verdad");
        assert_eq!(format!("{secreto:?}"), "Secreto([REDACTED])");
        assert_eq!(format!("{secreto}"), "[REDACTED]");
        assert!(!format!("{secreto:?}").contains("verdad"));
    }

    #[test]
    fn el_mensaje_pierde_el_secreto_y_lo_dice() {
        let secreto = Secreto::nuevo("abc123");
        let limpio = redactar("el servidor rechazó abc123 al conectar", &[&secreto]);
        assert_eq!(limpio, "el servidor rechazó [REDACTED] al conectar");
    }

    #[test]
    fn la_huella_no_revela_el_valor() {
        let uno = Secreto::nuevo("uno").huella();
        assert_eq!(uno, Secreto::nuevo("uno").huella());
        assert_ne!(uno, Secreto::nuevo("otro").huella());
    }
}
