//! La lista de destinos a los que el transporte puede hablar.
//!
//! Es el port de `security.validate_usc_url`, con una diferencia deliberada: los hosts no están
//! escritos en el código sino en la política, para que una prueba pueda apuntar a un Moodle
//! ficticio en `127.0.0.1` sin abrir la puerta de verdad. Las reglas que **no** se relajan en
//! ningún caso son las que impiden que una URL se convierta en otra cosa: sin usuario ni
//! contraseña embebidos, sin `http` cuando se habla con el Campus, sin puertos raros, y sin
//! parámetros de credencial en la consulta de una URL que venga de fuera.

use reqwest::Url;

use crate::TransporteError;

/// El destino del producto: el Campus Virtual de la USC, y nada más.
///
/// Vive aquí porque el dueño de «a quién se puede pedir» es esta política, y un binario que
/// construya el transporte no debería escribir la URL a mano en otro sitio.
pub const DESTINO_CAMPUS: &str = "https://cv.usc.es";

/// Qué puertos admite una política.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Puertos {
    /// Ninguno o el de siempre: 443 para `https`, 80 para `http`.
    Estandar,
    /// Cualquiera: lo que necesita un servidor de pruebas que escucha donde puede.
    Cualquiera,
}

/// A quién se puede pedir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoliticaDestinos {
    hosts: Vec<String>,
    solo_tls: bool,
    puertos: Puertos,
}

impl PoliticaDestinos {
    /// La política del Campus: `https` y solo `cv.usc.es` (o un subdominio suyo).
    ///
    /// Es la única que debe usar el producto. `usc.gal` y `usc.es` están fuera de esta política a
    /// propósito: son la web pública, que es la fase 4, y mezclar las dos listas borraría la
    /// frontera entre «mi cuenta» y «la web de la universidad».
    #[must_use]
    pub fn campus_usc() -> Self {
        Self {
            hosts: vec![
                DESTINO_CAMPUS
                    .trim_start_matches("https://")
                    .trim_end_matches('/')
                    .to_owned(),
            ],
            solo_tls: true,
            puertos: Puertos::Estandar,
        }
    }

    /// La política del Moodle ficticio de las pruebas: `http` y solo `127.0.0.1`, cualquier puerto.
    ///
    /// **No es una política de producto.** Existe para que las pruebas hablen con un servidor
    /// sintético en la propia máquina sin certificados ni nombres de host; abrirla en el binario
    /// sería abrir un destino HTTP en claro, y por eso las dos únicas cosas que cambia son el
    /// esquema y el host exacto, no las comprobaciones de usuario, de secreto en la consulta ni de
    /// redirecciones.
    #[must_use]
    pub fn bucle_local_de_pruebas() -> Self {
        Self {
            hosts: vec!["127.0.0.1".to_owned(), "localhost".to_owned()],
            solo_tls: false,
            puertos: Puertos::Cualquiera,
        }
    }

    /// Comprueba una URL antes de usarla.
    ///
    /// # Errors
    ///
    /// [`TransporteError::DestinoNoPermitido`] con el mensaje del oráculo, sin la URL: una URL
    /// rechazada puede llevar un token en la consulta y no se repite en el error.
    pub fn validar(&self, url: &Url) -> Result<(), TransporteError> {
        let host = url.host_str().unwrap_or_default().to_lowercase();
        let host = host.trim_end_matches('.');
        let host_permitido = self
            .hosts
            .iter()
            .any(|permitido| host == permitido || host.ends_with(&format!(".{permitido}")));
        let esquema_permitido =
            url.scheme() == "https" || (!self.solo_tls && url.scheme() == "http");
        let puerto_permitido = match (self.puertos, url.port()) {
            (Puertos::Cualquiera, _) | (Puertos::Estandar, None) => true,
            (Puertos::Estandar, Some(443)) => url.scheme() == "https",
            (Puertos::Estandar, Some(80)) => url.scheme() == "http",
            (Puertos::Estandar, Some(_)) => false,
        };
        let sin_credenciales = url.username().is_empty() && url.password().is_none();
        let sin_parametros_secretos = !url
            .query_pairs()
            .any(|(clave, _)| PARAMETROS_SECRETOS.contains(&clave.to_lowercase().as_str()));
        if !(esquema_permitido
            && host_permitido
            && puerto_permitido
            && sin_credenciales
            && sin_parametros_secretos)
        {
            return Err(TransporteError::DestinoNoPermitido);
        }
        Ok(())
    }

    /// La URL completa de un recurso del Campus, ya validada.
    ///
    /// # Errors
    ///
    /// [`TransporteError::DestinoNoPermitido`] si la URL base no es de la política o si la ruta
    /// no se puede componer.
    pub fn unir(&self, base: &str, ruta: &str) -> Result<Url, TransporteError> {
        let base = Url::parse(base).map_err(|_| TransporteError::DestinoNoPermitido)?;
        self.validar(&base)?;
        let ruta = ruta.trim_start_matches('/');
        let url = base
            .join(ruta)
            .map_err(|_| TransporteError::DestinoNoPermitido)?;
        self.validar(&url)?;
        Ok(url)
    }
}

/// Los parámetros que convierten una URL en una credencial y que nunca se aceptan de fuera.
const PARAMETROS_SECRETOS: [&str; 14] = [
    "access_token",
    "api_key",
    "apikey",
    "auth",
    "checksum",
    "client_secret",
    "enrolmentkey",
    "key",
    "password",
    "sesskey",
    "signature",
    "token",
    "wstoken",
    "moodlesession",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn url(texto: &str) -> Url {
        Url::parse(texto).expect("URL de prueba válida")
    }

    #[test]
    fn el_campus_es_solo_cv_usc_es_por_https() {
        let politica = PoliticaDestinos::campus_usc();
        assert!(
            politica
                .validar(&url("https://cv.usc.es/webservice/rest/server.php"))
                .is_ok()
        );
        assert!(politica.validar(&url("https://sub.cv.usc.es/x")).is_ok());
        assert!(politica.validar(&url("http://cv.usc.es/x")).is_err());
        assert!(politica.validar(&url("https://usc.es/x")).is_err());
        assert!(
            politica
                .validar(&url("https://cv.usc.es.evil.example/x"))
                .is_err()
        );
        assert!(politica.validar(&url("https://cv.usc.es:8443/x")).is_err());
        assert!(
            politica
                .validar(&url("https://usuario:clave@cv.usc.es/x"))
                .is_err()
        );
    }

    #[test]
    fn una_url_con_token_en_la_consulta_se_rechaza() {
        let politica = PoliticaDestinos::campus_usc();
        let error = politica
            .validar(&url("https://cv.usc.es/x?wstoken=abc"))
            .expect_err("un token en la URL no entra");
        assert_eq!(
            error.to_string(),
            "URL no permitida por la política de destinos USC"
        );
        assert!(!error.to_string().contains("abc"));
    }

    #[test]
    fn la_politica_de_pruebas_solo_abre_el_bucle_local() {
        let politica = PoliticaDestinos::bucle_local_de_pruebas();
        assert!(
            politica
                .validar(&url("http://127.0.0.1:53321/webservice/rest/server.php"))
                .is_ok()
        );
        assert!(politica.validar(&url("http://127.0.0.1:1/")).is_ok());
        assert!(politica.validar(&url("http://cv.usc.es/")).is_err());
        assert!(
            politica
                .validar(&url("http://127.0.0.1:1/x?sesskey=abc"))
                .is_err()
        );
    }

    #[test]
    fn la_politica_del_campus_rechaza_el_bucle_local() {
        assert!(
            PoliticaDestinos::campus_usc()
                .validar(&url("http://127.0.0.1:8080/"))
                .is_err()
        );
    }

    #[test]
    fn unir_comprueba_la_ruta_final_y_no_solo_la_base() {
        let politica = PoliticaDestinos::bucle_local_de_pruebas();
        assert_eq!(
            politica
                .unir("http://127.0.0.1:1234", "/webservice/rest/server.php")
                .expect("ruta válida")
                .as_str(),
            "http://127.0.0.1:1234/webservice/rest/server.php"
        );
        assert!(
            politica
                .unir("http://127.0.0.1:1234", "http://otro.example/x")
                .is_err()
        );
    }
}
