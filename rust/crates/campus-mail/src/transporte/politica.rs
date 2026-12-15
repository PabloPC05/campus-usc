//! A quién se le puede hablar, por dónde y con qué token.
//!
//! Esta política no es una comodidad: es la lista cerrada de destinos del transporte de correo. Un
//! [`crate::http::PedidoHttp`] que no la cumpla no sale de la máquina, y el error dice por qué sin
//! repetir la URL —una URL rechazada puede llevar un token en la consulta y no se copia a un
//! mensaje de error—.
//!
//! Las reglas, y por qué cada una:
//!
//! - **Solo `https`, también en el bucle local**: el transporte de pruebas habla TLS contra
//!   `127.0.0.1` con una CA sintética, así que no hace falta un camino en claro ni para probar. Un
//!   `http` aquí no es una comodidad, es un fallback inseguro esperando su turno.
//! - **El host, exacto**: `graph.microsoft.com` y nada más. No hay sufijos, ni comodines, ni
//!   `ends_with`: `graph.microsoft.com.evil.test` no entra.
//! - **La ruta, por prefijo cerrado**: `/v1.0/me/messages`, `/v1.0/me/mailFolders`, `/v1.0/me/sendMail`
//!   y `/v1.0/me/mailboxSettings`. Un `nextLink` que apunte a otra ruta no se pide.
//! - **Sin segmentos que suban**: ni `..`, ni `.`, ni barras invertidas, ni `%2e`, ni `//`. Un
//!   prefijo permitido con un `..` dentro es otra ruta.
//! - **La consulta, con nombres conocidos**: los parámetros de OData que el adaptador compone
//!   (`$select`, `$filter`, `$top`, `$skip`, `$skiptoken`, `$search`, `$expand`, `$orderby`,
//!   `$count`) y ninguno que sea una credencial.
//! - **El token, de su dominio**: el transporte sabe a qué host pertenece el token que lleva, y no
//!   lo manda a otro. Es la mitad de la regla «no propagar el bearer a otro dominio»; la otra mitad
//!   es que las redirecciones no se siguen nunca (ver [`crate::transporte::tls`]).
//!
//! Lo que esta política **no** decide: si hay permiso. Que `graph.microsoft.com` sea el destino
//! correcto no dice que el tenant de una universidad haya consentido `Mail.Read`. Eso sigue sin
//! demostrarse y el registro de capacidades lo dice.

use std::fmt;

use reqwest::Url;

/// Los hosts del producto: Graph y nada más.
const HOSTS_GRAPH: [&str; 1] = ["graph.microsoft.com"];

/// Las rutas del producto, por prefijo. Las que el adaptador de Graph compone, ni una más.
const RUTAS_GRAPH: [&str; 4] = [
    "/v1.0/me/messages",
    "/v1.0/me/mailFolders",
    "/v1.0/me/sendMail",
    "/v1.0/me/mailboxSettings",
];

/// Los parámetros de consulta que el adaptador puede componer.
const PARAMETROS_ODATA: [&str; 9] = [
    "$count",
    "$expand",
    "$filter",
    "$orderby",
    "$search",
    "$select",
    "$skip",
    "$skiptoken",
    "$top",
];

/// Nombres de parámetro que convierten una URL en una credencial. No se aceptan nunca, ni siquiera
/// en la política de pruebas.
const PARAMETROS_SECRETOS: [&str; 10] = [
    "access_token",
    "api_key",
    "apikey",
    "auth",
    "client_secret",
    "code",
    "id_token",
    "refresh_token",
    "signature",
    "token",
];

/// Cuántas páginas seguidas se aceptan por transporte antes de parar.
///
/// No es un tope del proveedor: es un freno. Un `@odata.nextLink` que se persigue sin límite es un
/// bucle, y un bucle contra un proveedor real es un bloqueo de cuenta. Veinte páginas son mil
/// mensajes con el tope de la interfaz.
pub const MAX_PAGINAS: usize = 20;

/// El tope de caracteres de una URL, contando la consulta.
pub const MAX_URL: usize = 2048;

/// Por qué una URL no vale.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DestinoRechazado {
    /// No es una URL absoluta y válida.
    #[error("la dirección no es una URL válida")]
    Invalida,
    /// El esquema no es `https`.
    #[error("solo se habla https con el correo: {0}")]
    SinTls(&'static str),
    /// El host no está en la lista.
    #[error("el host no está en la lista de destinos permitidos")]
    HostNoPermitido,
    /// El puerto no es el de siempre.
    #[error("el puerto no es el de siempre")]
    PuertoNoPermitido,
    /// La URL lleva usuario o contraseña dentro.
    #[error("la URL lleva credenciales dentro")]
    ConCredenciales,
    /// La ruta no está en la lista, o lleva un segmento que sube.
    #[error("la ruta no está permitida")]
    RutaNoPermitida,
    /// La URL lleva fragmento, que no es parte de un pedido y aquí no pinta nada.
    #[error("la dirección lleva fragmento")]
    ConFragmento,
    /// La consulta lleva un nombre que no se acepta.
    #[error("la consulta lleva un parámetro que no se acepta: {0}")]
    ParametroNoAceptado(String),
    /// La URL es más larga que el tope.
    #[error("la dirección pasa del tope de {MAX_URL} caracteres")]
    DemasiadoLarga,
    /// Se acabaron las páginas.
    #[error("se pasó del tope de {MAX_PAGINAS} páginas seguidas")]
    DemasiadasPaginas,
}

/// A quién se le puede pedir y por dónde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoliticaCorreo {
    hosts: Vec<String>,
    rutas: Vec<String>,
    puerto_libre: bool,
    pruebas: bool,
}

impl PoliticaCorreo {
    /// La política del producto: Graph por `https` y nada más.
    #[must_use]
    pub fn graph() -> Self {
        Self {
            hosts: HOSTS_GRAPH.iter().map(|host| (*host).to_owned()).collect(),
            rutas: RUTAS_GRAPH.iter().map(|ruta| (*ruta).to_owned()).collect(),
            puerto_libre: false,
            pruebas: false,
        }
    }

    /// La política del servidor TLS de laboratorio: `https` contra `127.0.0.1` o `localhost`, en el
    /// puerto que sea.
    ///
    /// **No es una política de producto.** Cambia el host y el puerto, no el esquema: incluso aquí
    /// se exige TLS, porque el servidor de pruebas presenta un certificado de una CA sintética y el
    /// transporte lo verifica. Abrir `http` «solo para las pruebas» sería dejar el atajo escrito.
    #[must_use]
    pub fn bucle_local_de_pruebas() -> Self {
        Self {
            hosts: vec!["127.0.0.1".to_owned(), "localhost".to_owned()],
            rutas: RUTAS_GRAPH.iter().map(|ruta| (*ruta).to_owned()).collect(),
            puerto_libre: true,
            pruebas: true,
        }
    }

    /// Si es la política de pruebas. Es lo que permite añadir una raíz sintética al almacén del
    /// cliente: con la política del producto, añadir una raíz es un error, no una opción.
    #[must_use]
    pub const fn es_de_pruebas(&self) -> bool {
        self.pruebas
    }

    /// Los hosts permitidos, como se escriben.
    #[must_use]
    pub fn hosts(&self) -> &[String] {
        &self.hosts
    }

    /// Comprueba una URL antes de usarla.
    ///
    /// # Errors
    ///
    /// [`DestinoRechazado`] con el motivo. El mensaje nunca repite la URL ni su consulta.
    pub fn validar(&self, url: &str) -> Result<Url, DestinoRechazado> {
        if url.len() > MAX_URL {
            return Err(DestinoRechazado::DemasiadoLarga);
        }
        let url = Url::parse(url).map_err(|_| DestinoRechazado::Invalida)?;
        if url.scheme() != "https" {
            return Err(DestinoRechazado::SinTls("el esquema no es https"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(DestinoRechazado::ConCredenciales);
        }
        if url.fragment().is_some() {
            return Err(DestinoRechazado::ConFragmento);
        }
        let host = url
            .host_str()
            .ok_or(DestinoRechazado::Invalida)?
            .to_lowercase();
        let host = host.trim_end_matches('.').to_owned();
        if !self.hosts.contains(&host) {
            return Err(DestinoRechazado::HostNoPermitido);
        }
        let puerto = match (self.puerto_libre, url.port()) {
            (true, _) | (false, None | Some(443)) => true,
            (false, Some(_)) => false,
        };
        if !puerto {
            return Err(DestinoRechazado::PuertoNoPermitido);
        }
        self.validar_ruta(url.path())?;
        Self::validar_consulta(&url)?;
        Ok(url)
    }

    fn validar_ruta(&self, ruta: &str) -> Result<(), DestinoRechazado> {
        if ruta.contains("..")
            || ruta.contains("./")
            || ruta.contains('\\')
            || ruta.contains("//")
            || ruta.to_ascii_lowercase().contains("%2e")
            || ruta.to_ascii_lowercase().contains("%5c")
            || ruta.chars().any(char::is_control)
        {
            return Err(DestinoRechazado::RutaNoPermitida);
        }
        if !self
            .rutas
            .iter()
            .any(|permitida| ruta == permitida || ruta.starts_with(&format!("{permitida}/")))
        {
            return Err(DestinoRechazado::RutaNoPermitida);
        }
        Ok(())
    }

    fn validar_consulta(url: &Url) -> Result<(), DestinoRechazado> {
        for (clave, _) in url.query_pairs() {
            let clave = clave.to_lowercase();
            if PARAMETROS_SECRETOS.contains(&clave.as_str()) {
                // El nombre no se repite: un nombre de parámetro secreto puede ser media
                // credencial y no hace falta para arreglar la llamada.
                return Err(DestinoRechazado::ParametroNoAceptado(
                    "[credencial en la consulta]".to_owned(),
                ));
            }
            if !PARAMETROS_ODATA.contains(&clave.as_str()) {
                return Err(DestinoRechazado::ParametroNoAceptado(clave));
            }
        }
        Ok(())
    }

    /// Comprueba que una página más cabe en el tope.
    ///
    /// # Errors
    ///
    /// [`DestinoRechazado::DemasiadasPaginas`] cuando se llega al freno de [`MAX_PAGINAS`].
    pub fn validar_pagina(&self, vistas: usize) -> Result<(), DestinoRechazado> {
        if vistas >= MAX_PAGINAS {
            return Err(DestinoRechazado::DemasiadasPaginas);
        }
        Ok(())
    }
}

impl fmt::Display for PoliticaCorreo {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formateador,
            "política de {} host(s), {} ruta(s), {}",
            self.hosts.len(),
            self.rutas.len(),
            if self.pruebas { "pruebas" } else { "producto" }
        )
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn producto() -> PoliticaCorreo {
        PoliticaCorreo::graph()
    }

    #[test]
    fn graph_por_https_entra_y_lo_demas_no() {
        let politica = producto();
        assert!(
            politica
                .validar("https://graph.microsoft.com/v1.0/me/messages")
                .is_ok()
        );
        assert!(
            politica
                .validar("https://graph.microsoft.com/v1.0/me/messages?$select=id,subject&$top=10")
                .is_ok()
        );
        for rechazada in [
            "http://graph.microsoft.com/v1.0/me/messages",
            "https://graph.microsoft.com.evil.test/v1.0/me/messages",
            "https://evil.test/v1.0/me/messages",
            "https://graph.microsoft.com:8443/v1.0/me/messages",
            "https://usuario:clave@graph.microsoft.com/v1.0/me/messages",
            "https://graph.microsoft.com/v1.0/me/calendar/events",
            "https://graph.microsoft.com/v1.0/me/messages/../calendar",
            "https://graph.microsoft.com/v1.0/me/%2e%2e/calendar",
            "https://graph.microsoft.com/v1.0/me/messages?access_token=abc",
            "https://graph.microsoft.com/v1.0/me/messages?api-version=1",
            "https://graph.microsoft.com/v1.0/me/messages#fragmento",
        ] {
            assert!(politica.validar(rechazada).is_err(), "{rechazada} no entra");
        }
    }

    #[test]
    fn el_mensaje_del_rechazo_no_repite_el_token_de_la_consulta() {
        let politica = producto();
        let fallo = politica
            .validar("https://graph.microsoft.com/v1.0/me/messages?access_token=SECRETO-1234")
            .expect_err("un token en la consulta no entra");
        let texto = fallo.to_string();
        assert!(!texto.contains("SECRETO-1234"), "{texto}");
        assert!(texto.contains("[credencial en la consulta]"), "{texto}");
    }

    #[test]
    fn la_politica_de_pruebas_sigue_exigiendo_tls() {
        let politica = PoliticaCorreo::bucle_local_de_pruebas();
        assert!(politica.es_de_pruebas());
        assert!(
            politica
                .validar("https://127.0.0.1:51234/v1.0/me/messages")
                .is_ok()
        );
        assert!(
            politica
                .validar("http://127.0.0.1:51234/v1.0/me/messages")
                .is_err()
        );
        assert!(
            politica
                .validar("https://graph.microsoft.com/v1.0/me/messages")
                .is_err()
        );
    }

    #[test]
    fn el_host_del_producto_rechaza_el_bucle_local() {
        assert!(
            producto()
                .validar("https://127.0.0.1:51234/v1.0/me/messages")
                .is_err()
        );
    }

    #[test]
    fn la_pagina_veinte_pasa_y_la_veintiuna_no() {
        let politica = producto();
        assert!(politica.validar_pagina(0).is_ok());
        assert!(politica.validar_pagina(MAX_PAGINAS - 1).is_ok());
        assert!(politica.validar_pagina(MAX_PAGINAS).is_err());
    }

    #[test]
    fn una_url_larguisima_no_se_parsea() {
        let larga = format!(
            "https://graph.microsoft.com/v1.0/me/messages?$filter={}",
            "a".repeat(MAX_URL)
        );
        assert_eq!(
            producto().validar(&larga),
            Err(DestinoRechazado::DemasiadoLarga)
        );
    }
}
