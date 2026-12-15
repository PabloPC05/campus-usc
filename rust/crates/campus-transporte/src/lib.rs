//! El transporte del correo: quién es el proveedor, por dónde se habla y qué se puede enviar.
//!
//! `campus-mail` es el motor de datos: valida el contrato y compone las órdenes, pero no tiene
//! red. Este crate es la capa de encima, y tampoco la tiene: lo que trae es el **contrato** que un
//! transporte real tendría que cumplir, escrito entero, con implementaciones sintéticas que lo
//! obedecen y que no pueden hablar con nadie.
//!
//! Seis piezas, cada una con su doc:
//!
//! - [`tls`] — el canal: TLS implícito, versión mínima, nombre del servidor y verificación de
//!   certificado obligatorios, sin `STARTTLS` y sin vuelta a claro. La costura [`tls::SesionTls`] es
//!   donde entrará una biblioteca TLS auditada; la implementación que hay aquí es sintética, **no
//!   hace criptografía** y lo dice.
//! - [`proveedor`] — la aplicación propia: identificador que registra el alumno, alcance mínimo por
//!   vía, sin secreto de cliente y sin reutilizar el cliente de Thunderbird ni el de ningún otro
//!   programa, que es lo que su consentimiento no cubre.
//! - [`token`] — la costura de acceso delegado: el token entra desde el módulo de sesión de `#45`
//!   (llavero del sistema, PKCE, consentimiento) y este crate no lo pide, no lo guarda y no lo
//!   imprime. El adaptador hacia ese módulo está descrito en la doc del módulo y no implementado:
//!   esa rama no está en este árbol.
//! - [`envio`] — la única escritura: un mensaje de prueba a una dirección propia, con aprobación
//!   humana ligada al contenido exacto y una sola vez.
//! - [`imap_tls`] — el canal IMAP sobre [`tls::SesionTls`]: etiqueta las órdenes, lee la respuesta
//!   entera —literales por bytes, también anidados— y autentica con XOAUTH2 una sola vez.
//! - [`graph_tls`] — la conexión HTTP/1.1 sobre el mismo canal, con un destino fijo, sin seguir
//!   redirecciones, y el camino de envío de Graph con su ejecutor.
//!
//! Lo que este crate **no** hace, y está contado con detalle en `docs/CORREO-TRANSPORTE.md`: no hay
//! cliente TLS real, no hay consentimiento del tenant demostrado, no hay aplicación registrada, no
//! hay llavero y no hay buzón. Un adaptador sintético no prueba un proveedor, y por eso nada de aquí
//! se anuncia como «conectado»: el registro de capacidades del motor publica `false` en todo lo que
//! toque un buzón, y esta fase no añade ninguna herramienta de lectura ni de envío.

#![forbid(unsafe_code)]

pub mod envio;
pub mod graph_tls;
pub mod imap_tls;
pub mod proveedor;
pub mod tls;
pub mod token;
