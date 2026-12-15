//! El estado de sesión del piloto, con una sola puerta de entrada.
//!
//! El piloto no autentica nada: no abre un navegador, no lee un llavero y no guarda tokens.
//! Lo único que necesita es **poder fallar cerrado** cuando no hay credencial, igual que el
//! oráculo, porque el camino de error de sesión es parte del contrato y sin él una herramienta
//! conectada de verdad no sabría distinguir «caducó» de «vacío».
//!
//! La puerta es una variable de entorno, la misma que usa el servidor Python para su sesión
//! sintética: `USC_MOODLE_TOKEN`. Así el arnés de paridad da a los dos lados **el mismo**
//! estado de sesión con un solo dato, y no hay que inventar un segundo contrato. Los tokens
//! del arnés son `fixture-token-…`; nunca uno real.
//!
//! Qué **no** es esto: no es la sesión de la fase 2. El día que exista el llavero, esta función
//! será la que devuelva su estado; el resto del servidor no cambia.

use campus_auth::sintetico::Credencial;

/// La variable de entorno que dice si hay credencial, y cuál es.
pub(crate) const VARIABLE_TOKEN: &str = "USC_MOODLE_TOKEN";

/// Los tokens que el Campus sintético acepta, los mismos que declara el arnés de paridad.
///
/// No basta con un prefijo: el arnés prueba justamente un token con el prefijo correcto que el
/// Campus **no** conoce, y ese caso tiene que fallar cerrado.
pub(crate) const TOKENS_SINTETICOS: [&str; 2] =
    ["fixture-token-ada-0001", "fixture-token-piloto-0001"];

/// El estado de sesión que el entorno declara.
///
/// Una variable ausente es el modo fixtures completo (el Campus sintético de serie); una vacía es
/// «no hay sesión»; uno de los tokens que el Campus sintético conoce es una sesión válida; cualquier
/// otro es una credencial que el Campus rechazaría.
#[must_use]
pub(crate) fn credencial_de_entorno() -> Credencial {
    match std::env::var(VARIABLE_TOKEN) {
        // Sin la variable, el modo fixtures es un Campus sintético completo: es su contrato
        // documentado y el control positivo de la auditoría depende de ello. Un token vacío o uno
        // que el Campus no conoce sí son estados de sesión que hay que distinguir.
        Ok(token) if token.trim().is_empty() => Credencial::Ausente,
        Ok(token) if TOKENS_SINTETICOS.contains(&token.trim()) => Credencial::Valida,
        Err(std::env::VarError::NotPresent) => Credencial::Valida,
        // Un token que el Campus no conoce, o bytes que no son UTF-8: credencial rechazada.
        Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Credencial::Rechazada,
    }
}
