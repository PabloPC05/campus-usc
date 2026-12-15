//! `campus-mcp-rs`: el servidor del piloto y sus órdenes.
//!
//! Sin argumentos arranca el servidor MCP por stdio, que es lo que un cliente lanza. Las demás
//! órdenes existen para el arnés de paridad y para comprobar a mano lo mismo que comprueban las
//! pruebas; ninguna hace red.

#![forbid(unsafe_code)]

mod acceso;
mod ordenes;
mod reloj;
mod servidor;
mod sesion;

use std::process::ExitCode;

fn main() -> ExitCode {
    ordenes::ejecutar(&std::env::args().skip(1).collect::<Vec<String>>())
}
