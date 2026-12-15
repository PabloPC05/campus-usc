//! El contrato MCP del piloto: qué herramientas se anuncian, con qué esquema y qué contestan.
//!
//! Aquí no hay `rmcp`. El crate habla en valores JSON —el mismo JSON que viaja por el cable— y
//! es `campus-cli` quien lo envuelve en el SDK. Así el contrato se puede probar sin arrancar un
//! servidor y sin depender de la versión del SDK.
//!
//! Solo se anuncian las cuatro herramientas implementadas. El ledger de paridad
//! (`docs/PARITY-LEDGER.md`) dice cuáles de las 100 del oráculo faltan y en qué orden.
//!
//! También vive aquí el resto de la superficie MCP que el piloto anuncia: los **recursos**
//! ([`recursos`]) y los **prompts** ([`prompts`]), con el texto del oráculo copiado tal cual. Todo
//! es dato local y constante: ningún recurso lee una sesión y ningún prompt ejecuta una
//! herramienta, así que los dos se pueden servir siempre. Lo que no se puede servir sin mentir
//! —los dos recursos que enumeran las 100 herramientas del oráculo— no se anuncia, y su motivo
//! está en [`recursos::MOTIVO_EXCLUSION`] y en `docs/RECURSOS-PROMPTS.md`.

#![forbid(unsafe_code)]

pub mod alcance;
pub mod despacho;
pub mod herramientas;
pub mod p1;
pub mod prompts;
pub mod recursos;
pub mod registro;

pub use alcance::FueraDeAlcanceLlamada;
pub use despacho::{ErrorInvocacion, Pedido, Respuesta, invocar};
pub use herramientas::{
    HERRAMIENTAS_ANUNCIADAS, HERRAMIENTAS_IMPLEMENTADAS, herramienta, herramientas,
    herramientas_con, herramientas_implementadas, herramientas_por_entorno, manifiesto,
};
pub use prompts::ErrorPrompt;
pub use recursos::Cuerpo;
pub use registro::{Contexto, ErrorRegistro, Herramienta, Registro};
