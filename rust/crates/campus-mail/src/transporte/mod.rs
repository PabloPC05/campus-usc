//! El transporte: a quién se le habla, cómo se habla y qué no se hace nunca.
//!
//! Dos piezas y una frontera:
//!
//! 1. [`politica`] — la lista cerrada de hosts, rutas y parámetros. No depende de TLS ni de
//!    `reqwest` más allá de su tipo de URL, así que se puede probar sola.
//! 2. [`tls`] — el cliente que de verdad abre la conexión: `rustls` con las raíces de
//!    `webpki-roots`, `https_only`, sin seguir redirecciones, con tope de bytes y con el token
//!    atado a su dominio.
//!
//! La frontera: **este módulo no autentica**. No hay flujo OAuth, ni llavero, ni navegador, ni
//! `client_id`. El token entra ya conseguido, por la cabecera que compone el adaptador, y aquí solo
//! se comprueba que no salga de su dominio. Es lo que hace que el transporte se pueda probar entero
//! contra un servidor de laboratorio y que, sin consentimiento del proveedor, no haya ninguna ruta a
//! un buzón real.

pub mod politica;
pub mod tls;

pub use politica::{DestinoRechazado, MAX_PAGINAS, PoliticaCorreo};
pub use tls::{Configuracion, TransporteTls};
