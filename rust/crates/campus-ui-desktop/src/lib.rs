//! La ventana nativa del Campus USC: un binario aparte que se abre a demanda.
//!
//! Qué es: una ventana portable (macOS, Windows, Linux) escrita en Rust con `egui`/`eframe`, que
//! enseña el estado de las dos conexiones —Campus Virtual y correo de la USC—, deja entrar,
//! reconectar y salir pidiendo la orden al motor, y pide aprobación humana antes de cualquier
//! escritura. No hay WebView, no hay daemon y no se abre sola: la lanza una persona, y cuando se
//! cierra no queda ningún proceso.
//!
//! Qué **no** es: no entra en el Campus. No tiene cliente HTTP, ni llavero, ni lector de cookies,
//! ni flujo de autenticación. Los estados, los textos, los permisos, los plazos de aprobación, el
//! orden de tabulación y el contraste están en [`campus_ui_state`], donde se prueban sin pantalla;
//! aquí solo se pintan y se recogen las teclas. Quien entra de verdad es el motor, por el contrato
//! de líneas JSON de #40 (`docs/ONBOARDING-ESCRITORIO.md`), y quien escribe es el modelo de
//! confirmación de `campus-writes`.
//!
//! ```sh
//! cargo run -p campus-ui-desktop -- --resumen            # la pantalla como texto, sin ventana
//! cargo run -p campus-ui-desktop -- --modo fixtures      # datos inventados, ninguna red
//! ```

#![forbid(unsafe_code)]

pub mod app;
pub mod escrituras;
pub mod motor;
pub mod pintura;

pub use app::{Panel, Reloj};
pub use escrituras::{Demostracion, Escrituras, SoloLectura};
pub use motor::{Motor, Proceso, Sintetico};
