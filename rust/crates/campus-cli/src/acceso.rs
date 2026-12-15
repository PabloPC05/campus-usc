//! Qué transporte usa el binario, decidido en un solo sitio.
//!
//! El piloto tiene dos modos y **no se eligen solos**:
//!
//! | `CAMPUS_USC_RS_FIXTURES` | Transporte | Qué contesta |
//! | --- | --- | --- |
//! | encendido (`1`, `si`, `sí`, `true`, `yes`) | [`Sintetico`] | un Campus sintético compilado dentro del binario |
//! | ausente o cualquier otra cosa | [`SinCredencial`] | `SinSesion` en toda lectura del Campus |
//!
//! El modo por defecto es el cerrado. Eso es deliberado: **no hay caída a datos sintéticos**. Un
//! cliente que se conecta a un binario sin la variable no puede confundir un Campus de mentira con
//! el suyo, porque no recibe ninguno de los dos: recibe el mismo error que da el oráculo cuando no
//! hay sesión. Y al revés, quien está midiendo la paridad enciende la variable y lo dice `doctor`.

use std::sync::Arc;

use campus_auth::TransporteCampus;
use campus_auth::sin_credencial::SinCredencial;
use campus_auth::sintetico::Sintetico;

use crate::sesion;

/// La variable que enciende el Campus sintético.
pub(crate) const VARIABLE_FIXTURES: &str = "CAMPUS_USC_RS_FIXTURES";

/// Si el binario tiene que servir el Campus sintético.
#[must_use]
pub(crate) fn modo_fixtures() -> bool {
    modo_fixtures_con(std::env::var(VARIABLE_FIXTURES).ok().as_deref())
}

/// La misma decisión con el valor ya leído, para poder probar las dos ramas sin tocar el entorno.
///
/// Acepta lo mismo que el resto del proyecto y con la misma regla: `1`, `si`, `sí`, `true`, `yes`,
/// sin distinguir mayúsculas ni espacios. Ni `0` ni una variable vacía encienden nada.
#[must_use]
pub(crate) fn modo_fixtures_con(valor: Option<&str>) -> bool {
    valor.is_some_and(|valor| {
        matches!(
            valor.trim().to_lowercase().as_str(),
            "1" | "si" | "sí" | "true" | "yes"
        )
    })
}

/// El transporte del proceso, ya elegido.
#[must_use]
pub(crate) fn transporte() -> Arc<dyn TransporteCampus> {
    if modo_fixtures() {
        // En modo fixtures el Campus es inventado y la credencial también: `USC_MOODLE_TOKEN` es lo
        // que usa el arnés de paridad para dar a los dos lados **el mismo** estado de sesión, y así
        // el camino de error distingue «no hay credencial» de «el Campus la rechaza». Los tokens
        // que se aceptan son `fixture-token-…`; ninguno es real.
        Arc::new(Sintetico::con_credencial(sesion::credencial_de_entorno()))
    } else {
        // Sin fixtures no hay datos ni credencial del entorno: el binario falla cerrado.
        Arc::new(SinCredencial::nuevo())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_interruptor_acepta_lo_mismo_que_el_resto_del_proyecto() {
        for encendido in [
            "1", "si", "SI", "sí", "Sí", "sÍ", "SÍ", "true", "TRUE", " Yes ",
        ] {
            assert!(modo_fixtures_con(Some(encendido)), "{encendido} enciende");
        }
        for apagado in ["", "0", "no", "false", "quizá", "fixtures"] {
            assert!(!modo_fixtures_con(Some(apagado)), "{apagado} no enciende");
        }
        assert!(!modo_fixtures_con(None));
    }
}
