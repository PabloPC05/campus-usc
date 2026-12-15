//! El transporte HTTP de la fase 2: `reqwest` con TLS, política de destinos y techo de bytes.
//!
//! Tres piezas, en el orden en que se usan:
//!
//! 1. [`politica::PoliticaDestinos`] — a quién se puede pedir. `https://cv.usc.es` y nada más en
//!    el producto; el bucle local solo con la política de pruebas.
//! 2. [`cliente::ClienteHttp`] — el motor `async`: REST con token o AJAX con sesión, tiempos de
//!    espera, cuerpo leído por trozos con techo, un reintento cuando el servidor dice
//!    `Retry-After`, y errores con los textos del oráculo.
//! 3. [`sincrono::TransporteHttp`] — la cara síncrona de [`crate::TransporteCampus`], con su
//!    runtime en un hilo aparte, para que el dominio no sepa que hay `async` debajo.
//!
//! Lo que no hay aquí: cookies persistidas, llaveros, `login` ni cabeceras impresas. Un `302` a
//! `/login/` significa «la sesión caducó» y se trata como tal. La única operación que sigue
//! redirecciones es [`ClienteHttp::descargar`], y las valida una a una con la misma política.

pub mod cliente;
pub mod politica;
pub mod sincrono;

pub use cliente::{
    AvisoDeRotacion, BytesDescargados, ClienteHttp, Configuracion, MAX_BYTES_RESPUESTA,
    MAX_REDIRECCIONES,
};
pub use politica::{PoliticaDestinos, Puertos};
pub use sincrono::TransporteHttp;
