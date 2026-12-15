//! `campus-fuentes`: la CLI de las fuentes públicas de la USC.
//!
//! Es el binario suelto de la línea de fuentes públicas. `campus-cli` puede registrar las
//! mismas órdenes con una línea (`campus_public::subcomandos::ejecutar`), sin tocar el servidor
//! MCP ni el despacho del piloto.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    campus_public::subcomandos::ejecutar(&std::env::args().skip(1).collect::<Vec<String>>())
}
