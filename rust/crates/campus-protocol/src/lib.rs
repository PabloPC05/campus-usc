//! El contrato MCP del piloto: qué herramientas se anuncian, con qué esquema y qué contestan.
//!
//! Aquí no hay `rmcp`. El crate habla en valores JSON —el mismo JSON que viaja por el cable— y
//! es `campus-cli` quien lo envuelve en el SDK. Así el contrato se puede probar sin arrancar un
//! servidor y sin depender de la versión del SDK.
//!
//! Solo se anuncian las cuatro herramientas implementadas. El ledger de paridad
//! (`docs/PARITY-LEDGER.md`) dice cuáles de las 100 del oráculo faltan y en qué orden.

#![forbid(unsafe_code)]

pub mod alcance;
pub mod despacho;
pub mod herramientas;
pub mod p1;
pub mod recursos;
pub mod registro;

pub use alcance::FueraDeAlcanceLlamada;
pub use despacho::{ErrorInvocacion, Pedido, Respuesta, invocar};
pub use herramientas::{
    HERRAMIENTAS_ANUNCIADAS, HERRAMIENTAS_IMPLEMENTADAS, herramienta, herramientas,
    herramientas_con, herramientas_implementadas, herramientas_por_entorno, manifiesto,
};
pub use registro::{Contexto, ErrorRegistro, Herramienta, Registro};
