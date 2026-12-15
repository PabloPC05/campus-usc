//! La costura HTTP: un pedido, una respuesta, y ninguna cabecera en un registro.
//!
//! Este módulo es la **costura**: los tipos de un pedido y una respuesta, y el trait que cumple
//! quien sabe hablar con un servidor. La implementación con TLS de verdad vive en
//! [`crate::transporte::TransporteTls`], con `rustls` y las raíces dentro del binario; aquí no hay
//! ni una línea de red, para que un adaptador se pueda probar con bytes sintéticos.
//!
//! Dos reglas que están en el tipo, no en un comentario:
//!
//! 1. **`Debug` de un pedido no imprime el token.** Un `#[derive(Debug)]` en una estructura con una
//!    cabecera `Authorization` es la forma más fácil de acabar con un token en un registro de
//!    errores, así que [`PedidoHttp`] lo implementa a mano y tapa lo que parece secreto.
//! 2. **`Debug` de un token tampoco.** [`TokenAcceso`] imprime `[redactado]` siempre, y no se puede
//!    serializar: no hay `Serialize`, ni `Display`, ni forma de volcarlo sin querer.
//!
//! El token entra por el constructor y solo sale en la cabecera del pedido. No se escribe en disco,
//! ni en stdout, ni en un mensaje de error.

use std::fmt;

use serde_json::Value;

/// El método del pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metodo {
    /// Leer.
    Get,
    /// Escribir.
    Post,
    /// Actualizar.
    Patch,
    /// Borrar.
    Delete,
}

impl Metodo {
    /// Cómo se escribe en el cable.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// Un token de acceso delegado, que no se imprime nunca.
///
/// Se crea desde un `String` y no hay forma de recuperar el valor salvo para construir la cabecera
/// del pedido. Es deliberado: el motor recibe el token de la interfaz, lo usa y no lo devuelve.
#[derive(Clone)]
pub struct TokenAcceso(String);

impl TokenAcceso {
    /// Envuelve un token ya conseguido por la interfaz.
    #[must_use]
    pub fn nuevo(valor: impl Into<String>) -> Self {
        Self(valor.into())
    }

    /// Si hay token. No dice cuál.
    #[must_use]
    pub fn presente(&self) -> bool {
        !self.0.trim().is_empty()
    }

    /// La cabecera `Authorization` que corresponde.
    #[must_use]
    pub fn cabecera_autorizacion(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl fmt::Debug for TokenAcceso {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str("[redactado]")
    }
}

/// Nombres de cabecera cuyo valor no se imprime nunca.
const CABECERAS_SECRETAS: [&str; 6] = [
    "authorization",
    "cookie",
    "proxy-authorization",
    "x-api-key",
    "set-cookie",
    "www-authenticate",
];

fn es_secreta(nombre: &str) -> bool {
    CABECERAS_SECRETAS.contains(&nombre.to_ascii_lowercase().as_str())
}

/// Un pedido HTTP, con sus cabeceras.
#[derive(Clone, PartialEq, Eq)]
pub struct PedidoHttp {
    /// El método.
    pub metodo: Metodo,
    /// La URL completa.
    pub url: String,
    /// Las cabeceras, en orden.
    pub cabeceras: Vec<(String, String)>,
    /// El cuerpo, si lo hay.
    pub cuerpo: Option<String>,
}

impl PedidoHttp {
    /// Un `GET` sin cuerpo.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            metodo: Metodo::Get,
            url: url.into(),
            cabeceras: Vec::new(),
            cuerpo: None,
        }
    }

    /// Añade una cabecera.
    #[must_use]
    pub fn con_cabecera(mut self, nombre: impl Into<String>, valor: impl Into<String>) -> Self {
        self.cabeceras.push((nombre.into(), valor.into()));
        self
    }

    /// Devuelve el valor de una cabecera, sin distinguir mayúsculas.
    #[must_use]
    pub fn cabecera(&self, nombre: &str) -> Option<&str> {
        let buscado = nombre.to_ascii_lowercase();
        self.cabeceras
            .iter()
            .find(|(clave, _)| clave.to_ascii_lowercase() == buscado)
            .map(|(_, valor)| valor.as_str())
    }
}

impl fmt::Debug for PedidoHttp {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cabeceras: Vec<(String, &str)> = self
            .cabeceras
            .iter()
            .map(|(nombre, valor)| {
                if es_secreta(nombre) {
                    (nombre.clone(), "[redactado]")
                } else {
                    (nombre.clone(), valor.as_str())
                }
            })
            .collect();
        formateador
            .debug_struct("PedidoHttp")
            .field("metodo", &self.metodo)
            .field("url", &self.url)
            .field("cabeceras", &cabeceras)
            .field("cuerpo", &self.cuerpo.as_ref().map(|_| "[oculto]"))
            .finish()
    }
}

/// Una respuesta HTTP.
///
/// El `Debug` también redacta: una respuesta trae `Set-Cookie` y `WWW-Authenticate`, que son
/// credenciales, y un registro de errores con `{:?}` no es el sitio donde deben aparecer.
#[derive(Clone, PartialEq, Eq)]
pub struct RespuestaHttp {
    /// El estado.
    pub estado: u16,
    /// Las cabeceras.
    pub cabeceras: Vec<(String, String)>,
    /// El cuerpo tal cual llegó.
    pub cuerpo: String,
}

impl RespuestaHttp {
    /// Una respuesta con ese estado y ese cuerpo.
    #[must_use]
    pub fn nueva(estado: u16, cuerpo: impl Into<String>) -> Self {
        Self {
            estado,
            cabeceras: Vec::new(),
            cuerpo: cuerpo.into(),
        }
    }

    /// El valor de una cabecera, sin distinguir mayúsculas.
    #[must_use]
    pub fn cabecera(&self, nombre: &str) -> Option<&str> {
        let buscado = nombre.to_ascii_lowercase();
        self.cabeceras
            .iter()
            .find(|(clave, _)| clave.to_ascii_lowercase() == buscado)
            .map(|(_, valor)| valor.as_str())
    }

    /// Los segundos que pide esperar el proveedor, si los pide.
    ///
    /// Solo se acepta un número entero: una fecha HTTP exigiría un reloj y una tabla de formatos, y
    /// el contrato prefiere no reintentar a reintentar cuando no se sabe cuánto esperar.
    #[must_use]
    pub fn retry_after(&self) -> Option<u64> {
        self.cabecera("retry-after")?.trim().parse().ok()
    }

    /// Si el estado es de éxito.
    #[must_use]
    pub fn es_exito(&self) -> bool {
        (200..300).contains(&self.estado)
    }

    /// El cuerpo como JSON.
    ///
    /// # Errors
    ///
    /// [`HttpError::Json`] si el cuerpo no es JSON.
    pub fn json(&self) -> Result<Value, HttpError> {
        serde_json::from_str(&self.cuerpo)
            .map_err(|fallo| HttpError::Json(format!("el cuerpo no es JSON: {fallo}")))
    }
}

impl fmt::Debug for RespuestaHttp {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cabeceras: Vec<(String, &str)> = self
            .cabeceras
            .iter()
            .map(|(nombre, valor)| {
                if es_secreta(nombre) {
                    (nombre.clone(), "[redactado]")
                } else {
                    (nombre.clone(), valor.as_str())
                }
            })
            .collect();
        formateador
            .debug_struct("RespuestaHttp")
            .field("estado", &self.estado)
            .field("cabeceras", &cabeceras)
            .field("cuerpo", &self.cuerpo.len())
            .finish()
    }
}

/// Por qué falló un pedido.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// No se pudo hablar con el servidor.
    #[error("no se pudo completar el pedido: {0}")]
    Transporte(String),
    /// El cuerpo no era lo que se esperaba.
    #[error("{0}")]
    Json(String),
    /// La política de destinos dijo que no. El pedido no llegó a salir.
    #[error("{0}")]
    Politica(String),
    /// El servidor redirigió. No se sigue: un `3xx` es un destino nuevo que nadie aprobó.
    #[error("el servidor redirigió ({estado}) a {destino}: no se siguen redirecciones")]
    Redireccion {
        /// El estado del `3xx`.
        estado: u16,
        /// El host de destino, si se pudo leer. Nunca la URL entera.
        destino: String,
    },
    /// La respuesta pasa del tope de bytes.
    #[error("{0}")]
    Limite(String),
    /// El pedido no se pudo componer.
    #[error("{0}")]
    Peticion(String),
}

/// Quien sabe mandar un pedido HTTP.
///
/// Lo implementan tres cosas: el buzón sintético, el socket de bucle local de las pruebas y
/// [`crate::transporte::TransporteTls`], que es el único que abre una conexión de verdad —con TLS
/// verificado y contra los destinos de su política—. El adaptador no distingue entre los tres: qué
/// se manda y qué se acepta se fija aquí.
pub trait ConexionHttp: Send + Sync {
    /// Manda el pedido y devuelve la respuesta.
    ///
    /// # Errors
    ///
    /// [`HttpError::Transporte`] si no hay forma de completarlo.
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError>;
}

/// Un pedido de ejemplo, con token, para usarlo en pruebas y en documentación.
#[must_use]
pub fn pedido_con_token(url: impl Into<String>, token: &TokenAcceso) -> PedidoHttp {
    PedidoHttp::get(url)
        .con_cabecera("Authorization", token.cabecera_autorizacion())
        .con_cabecera("Accept", "application/json")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_debug_de_un_token_no_dice_el_token() {
        let token = TokenAcceso::nuevo("secreto-que-no-debe-salir");
        let texto = format!("{token:?}");
        assert_eq!(texto, "[redactado]");
        assert!(!texto.contains("secreto"));
        assert!(token.presente());
    }

    #[test]
    fn el_debug_de_un_pedido_tapa_la_autorizacion() {
        let token = TokenAcceso::nuevo("AAA-token-real");
        let pedido = pedido_con_token("https://graph.test/me", &token);
        let texto = format!("{pedido:?}");
        assert!(!texto.contains("AAA-token-real"), "{texto}");
        assert!(texto.contains("[redactado]"));
        // Pero la cabecera de verdad sí lleva el token: es lo único que lo lleva.
        assert_eq!(
            pedido.cabecera("authorization"),
            Some("Bearer AAA-token-real")
        );
    }

    #[test]
    fn el_debug_de_una_respuesta_no_ensena_la_cookie_ni_el_desafio() {
        let mut respuesta = RespuestaHttp::nueva(200, "cuerpo");
        respuesta.cabeceras.push((
            "Set-Cookie".to_owned(),
            "session=SECRETO-COOKIE-123".to_owned(),
        ));
        respuesta.cabeceras.push((
            "WWW-Authenticate".to_owned(),
            "Bearer error=SECRETO-ABC".to_owned(),
        ));
        let texto = format!("{respuesta:?}");
        assert!(!texto.contains("SECRETO"), "{texto}");
        assert!(texto.contains("[redactado]"));
    }

    #[test]
    fn el_retry_after_solo_se_acepta_si_es_un_numero() {
        let mut respuesta = RespuestaHttp::nueva(429, "");
        respuesta
            .cabeceras
            .push(("Retry-After".to_owned(), "30".to_owned()));
        assert_eq!(respuesta.retry_after(), Some(30));
        let mut con_fecha = RespuestaHttp::nueva(429, "");
        con_fecha.cabeceras.push((
            "retry-after".to_owned(),
            "Wed, 21 Oct 2026 07:28:00 GMT".to_owned(),
        ));
        assert_eq!(con_fecha.retry_after(), None);
    }
}
