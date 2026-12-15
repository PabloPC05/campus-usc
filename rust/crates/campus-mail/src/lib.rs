//! El correo universitario como motor de datos: contrato validado y transporte inyectable.
//!
//! Este crate **no tiene red**. No hay `reqwest`, ni `hyper`, ni sockets fuera de las pruebas de
//! bucle local, ni flujo OAuth, ni llavero. Lo que hay es:
//!
//! - [`contrato`] — el port del contrato de `#39`: siete operaciones, alias de carpeta, claves de
//!   raíz cerradas, topes y siete códigos de error. Es la autoridad: un motor que no pase
//!   [`contrato::validar_respuesta`] no está implementado, está desviado.
//! - [`motor`] — el trait que un transporte tiene que cumplir, en solo lectura por defecto.
//! - [`imap`] y [`graph`] — los dos adaptadores. Cada uno habla por una costura propia
//!   ([`imap::CanalImap`], [`http::ConexionHttp`]) para que se pueda probar con bytes sintéticos.
//! - [`saneado`] y [`adjuntos`] — lo que hace falta para que el correo sea dato y no órdenes, y
//!   para que una descarga no acabe fuera del directorio que se le dice.
//! - [`capacidad`] — el registro **opt-in**: apagado, este crate no publica nada.
//!
//! Lo que **no** hay, y por qué, está en `docs/CORREO-MOTOR.md`: el permiso del proveedor no está
//! demostrado, así que ningún adaptador tiene una ruta a un buzón real. Los adaptadores se prueban
//! contra un buzón sintético y contra un HTTP de bucle local, y eso no prueba compatibilidad con
//! el tenant de ninguna universidad.
//!
//! La licencia también manda aquí: la especificación viene de la auditoría de `#39`, y la
//! implementación es nueva. No se ha copiado código del motor privado de Pablo, que no declara
//! licencia; ver `docs/CORREO-LICENCIA.md`.

#![forbid(unsafe_code)]

pub mod adjuntos;
pub mod busqueda;
pub mod capacidad;
pub mod codificacion;
pub mod contrato;
pub mod envio;
pub mod fechas;
pub mod graph;
pub mod hilo;
pub mod http;
pub mod huella;
pub mod imap;
pub mod mensaje;
pub mod mime;
pub mod motor;
pub mod saneado;
pub mod sintetico;
pub mod transporte;

pub use contrato::{ContratoIncumplido, Operacion};
pub use envio::{
    AprobacionEnvio, EnviadorGraph, EnvioError, Mensaje, PoliticaEnvio, RegistroEnvios,
};
pub use motor::{MotorCorreo, MotorError};
pub use transporte::{Configuracion, PoliticaCorreo, TransporteTls};
