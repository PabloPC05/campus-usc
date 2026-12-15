//! Escrituras del Campus USC con confirmación, sin red y sin credenciales.
//!
//! Este crate es el dueño del modelo peligroso: lo que **cambia** estado en Moodle. Se apoya en
//! dos costuras que no le pertenecen —el transporte del Campus (`campus_auth::TransporteCampus`,
//! la misma que usan las lecturas) y la identidad de la cuenta, que llega como un valor opaco y
//! nunca como un token ni una cookie— y añade lo que el oráculo Python ya tenía probado:
//!
//! - [`confirmacion`] — un `preview_*` emite un token de un solo uso, ligado a la acción, a la
//!   cuenta y al payload exacto, con TTL entre 30 y 900 segundos.
//! - [`idempotencia`] — el efecto lleva clave; un resultado **desconocido** envenena la clave y
//!   no se reintenta jamás, porque no se sabe si ocurrió.
//! - [`aprobacion`] — la aprobación es humana y vive **fuera** del LLM: el crate no expone
//!   ninguna herramienta, argumento ni ruta que la conceda. Sin aprobador, no hay escrituras.
//! - [`acciones`] — el primer lote de la fase 2 de P2: finalización manual de actividad,
//!   auto-finalización de curso y eventos personales de calendario. Los cuestionarios están
//!   bloqueados por diseño ([`acciones::cuestionarios`]).
//! - [`registro`] — los descriptores `tools/list` copiados del oráculo y el despacho, para que el
//!   integrador los conecte donde decida. Este crate **no** registra nada en el servidor global.
//! - [`validacion`] — la allowlist estricta de 2025/2026 de la validación real: solo cursos
//!   identificados antes, solo ese curso académico y solo las acciones del procedimiento.
//!
//! Lo que este crate no hace, a propósito: no abre conexiones (no hay `reqwest` ni `hyper`), no
//! lee llaveros, no guarda credenciales, no toca ficheros, no habla con la USC y no ejecuta
//! ninguna escritura real. Su proveedor por defecto es simulado y su modo por defecto es
//! [`motor::Modo::SoloLectura`].
//!
//! Diseño completo, garantías y contrato de integración: `rust/docs/SAFE-WRITES.md`.

#![forbid(unsafe_code)]

pub mod acciones;
pub mod adjuntos;
pub mod aprobacion;
pub mod azar;
pub mod confirmacion;
pub mod digesto;
pub mod error;
pub mod idempotencia;
pub mod motor;
pub mod proveedor;
pub mod registro;
pub mod reloj;
pub mod validacion;

pub use error::ErrorEscritura;
