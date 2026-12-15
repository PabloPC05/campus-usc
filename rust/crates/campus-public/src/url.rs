//! La política de destinos de la web pública: solo `https`, solo hosts de la USC, sin secretos.
//!
//! Port de `campus_usc_core.security.validate_usc_url` y de las piezas de `urllib.parse` que
//! usa (`urlparse`, `urljoin`, `parse_qsl`). Es la puerta por la que pasa **toda** URL que se
//! va a pedir: si esto se equivoca, el cliente lee un host ajeno.

use std::fmt;

/// Hosts públicos admitidos: la web institucional de la USC y sus subdominios.
pub const HOSTS_PUBLICOS: [&str; 2] = ["usc.gal", "usc.es"];

/// Hosts del Campus admitidos: solo el servidor del Campus Virtual.
pub const HOSTS_CAMPUS: [&str; 1] = ["cv.usc.es"];

/// Claves de consulta que nunca pueden viajar en una URL de fuente pública.
const CLAVES_SENSIBLES: [&str; 8] = [
    "access_token",
    "apikey",
    "auth",
    "key",
    "password",
    "sesskey",
    "token",
    "wstoken",
];

/// Una URL que la política no permite, con el texto del oráculo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlNoPermitida;

impl fmt::Display for UrlNoPermitida {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("URL no permitida por la política de destinos USC")
    }
}

impl std::error::Error for UrlNoPermitida {}

/// Las partes de una URL que esta política mira.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partes {
    /// El esquema, en minúsculas.
    pub esquema: String,
    /// El host, en minúsculas y sin el punto final.
    pub host: String,
    /// El puerto, si la URL lo escribe.
    pub puerto: Option<String>,
    /// Si la autoridad traía usuario o contraseña.
    pub con_credenciales: bool,
    /// La ruta tal cual, sin normalizar.
    pub ruta: String,
    /// La consulta, sin el `?`.
    pub consulta: String,
}

/// `urlparse`, en lo que esta política necesita.
#[must_use]
pub fn partir(url: &str) -> Partes {
    let (esquema, resto) = match url.find(':') {
        Some(dos_puntos) => (
            url[..dos_puntos].to_ascii_lowercase(),
            &url[dos_puntos + 1..],
        ),
        None => (String::new(), url),
    };
    let resto = resto.trim_start_matches("//");
    let (autoridad, tras_autoridad) = match resto.find(['/', '?', '#']) {
        Some(corte) => (&resto[..corte], &resto[corte..]),
        None => (resto, ""),
    };
    let (ruta, consulta) = match tras_autoridad.find(['?', '#']) {
        Some(corte) if tras_autoridad.as_bytes()[corte] == b'?' => {
            let tras = &tras_autoridad[corte + 1..];
            let fin = tras.find('#').unwrap_or(tras.len());
            (tras_autoridad[..corte].to_owned(), tras[..fin].to_owned())
        }
        Some(corte) => (tras_autoridad[..corte].to_owned(), String::new()),
        None => (tras_autoridad.to_owned(), String::new()),
    };
    // `urlparse` corta usuario y contraseña en el último `@` de la autoridad.
    let (credenciales, host_puerto) = match autoridad.rfind('@') {
        Some(arroba) => (true, &autoridad[arroba + 1..]),
        None => (false, autoridad),
    };
    let (host, puerto) = if let Some(cierre) = host_puerto.rfind(']') {
        // IPv6 literal: el puerto va tras el corchete.
        let tras = &host_puerto[cierre + 1..];
        (&host_puerto[..=cierre], tras.strip_prefix(':'))
    } else {
        match host_puerto.rfind(':') {
            Some(dos_puntos) => (
                &host_puerto[..dos_puntos],
                Some(&host_puerto[dos_puntos + 1..]),
            ),
            None => (host_puerto, None),
        }
    };
    Partes {
        esquema,
        host: host.trim_end_matches('.').to_ascii_lowercase(),
        puerto: puerto.map(str::to_owned),
        con_credenciales: credenciales,
        ruta,
        consulta,
    }
}

/// El host de una URL, en minúsculas y sin el punto final, o vacío.
#[must_use]
pub fn host(url: &str) -> String {
    partir(url).host
}

/// `validate_usc_url`: comprueba la URL y la devuelve tal cual.
///
/// # Errors
///
/// [`UrlNoPermitida`] si el esquema no es `https`, el host no es de la USC, hay credenciales en
/// la autoridad, el puerto no es 443 ni vacío, o la consulta lleva una clave sensible.
pub fn validar(url: &str, campus: bool) -> Result<(), UrlNoPermitida> {
    let partes = partir(url);
    let admitidos: &[&str] = if campus {
        &HOSTS_CAMPUS
    } else {
        &HOSTS_PUBLICOS
    };
    let host_admitido = admitidos
        .iter()
        .any(|sufijo| partes.host == *sufijo || partes.host.ends_with(&format!(".{sufijo}")));
    let puerto_admitido = matches!(partes.puerto.as_deref(), None | Some("443"));
    let clave_sensible = claves_de_consulta(&partes.consulta)
        .into_iter()
        .any(|clave| CLAVES_SENSIBLES.contains(&clave.as_str()));
    if partes.esquema != "https"
        || !host_admitido
        || partes.con_credenciales
        || !puerto_admitido
        || clave_sensible
    {
        return Err(UrlNoPermitida);
    }
    Ok(())
}

/// Las claves de una consulta, desescapadas y en minúsculas (`parse_qsl`).
#[must_use]
pub fn claves_de_consulta(consulta: &str) -> Vec<String> {
    consulta
        .split('&')
        .filter(|par| !par.is_empty())
        .map(|par| {
            let clave = par.split('=').next().unwrap_or(par);
            desescapar_formulario(clave).to_lowercase()
        })
        .collect()
}

/// `urllib.parse.unquote_plus`: `%XX` y `+`.
fn desescapar_formulario(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let bytes = texto.as_bytes();
    let mut indice = 0;
    while indice < bytes.len() {
        match bytes[indice] {
            b'+' => {
                salida.push(' ');
                indice += 1;
            }
            b'%' if indice + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[indice + 1..indice + 3]).unwrap_or_default();
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    salida.push(char::from(byte));
                    indice += 3;
                } else {
                    salida.push('%');
                    indice += 1;
                }
            }
            byte => {
                salida.push(char::from(byte));
                indice += 1;
            }
        }
    }
    salida
}

/// `urljoin(base, relativa)`, para las rutas que aparecen en los enlaces de una página.
///
/// Cubre los cuatro casos que usan las fuentes públicas: URL absoluta, host-absoluta (`//h/p`),
/// ruta absoluta (`/p`) y ruta relativa. Una referencia vacía o solo con `#` devuelve la base.
#[must_use]
pub fn resolver(base: &str, relativa: &str) -> String {
    let relativa = relativa.trim();
    if relativa.is_empty() || relativa.starts_with('#') {
        return base.to_owned();
    }
    let partes_base = partir(base);
    if let Some(corte) = relativa.find(':') {
        let esquema = &relativa[..corte];
        let parece_esquema = !esquema.is_empty()
            && esquema
                .chars()
                .next()
                .is_some_and(|caracter| caracter.is_ascii_alphabetic())
            && esquema.chars().all(|caracter| {
                caracter.is_ascii_alphanumeric() || matches!(caracter, '+' | '-' | '.')
            });
        if parece_esquema {
            return relativa.to_owned();
        }
    }
    let raiz = format!("{}://{}", partes_base.esquema, partes_base.host);
    if let Some(sin_esquema) = relativa.strip_prefix("//") {
        return format!("{}://{sin_esquema}", partes_base.esquema);
    }
    if relativa.starts_with('/') {
        return format!("{raiz}{relativa}");
    }
    let directorio = match partes_base.ruta.rfind('/') {
        Some(corte) => &partes_base.ruta[..=corte],
        None => "/",
    };
    format!("{raiz}{directorio}{relativa}")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn acepta_los_hosts_de_la_usc_por_https() {
        assert!(validar("https://www.usc.gal/gl/estudos", false).is_ok());
        assert!(validar("https://usc.es/x", false).is_ok());
        assert!(validar("https://cv.usc.es/mod/x", true).is_ok());
        assert!(validar("https://a.b.usc.gal/x", false).is_ok());
    }

    #[test]
    fn rechaza_lo_que_no_es_https_o_no_es_la_usc() {
        assert!(validar("http://www.usc.gal/x", false).is_err());
        assert!(validar("https://usc.gal.ejemplo.test/x", false).is_err());
        assert!(validar("https://ejemplo.test/usc.gal", false).is_err());
        // `cv.usc.es` cuelga de `usc.es`, así que la política pública también lo admite.
        assert!(validar("https://cv.usc.es/x", false).is_ok());
        assert!(validar("https://www.usc.gal:8443/x", false).is_err());
        assert!(validar("https://usuario:clave@www.usc.gal/x", false).is_err());
    }

    #[test]
    fn rechaza_las_claves_sensibles_en_la_consulta() {
        assert!(validar("https://www.usc.gal/x?wstoken=abc", false).is_err());
        assert!(validar("https://www.usc.gal/x?sesskey=1&page=2", false).is_err());
        assert!(validar("https://www.usc.gal/x?WSTOKEN=abc", false).is_err());
        assert!(validar("https://www.usc.gal/x?page=2&lang=gl", false).is_ok());
    }

    #[test]
    fn resuelve_los_enlaces_de_una_pagina() {
        let base = "https://www.usc.gal/gl/centro/escola/calendarios/convocatorias";
        assert_eq!(
            resolver(base, "/gl/centro/outra"),
            "https://www.usc.gal/gl/centro/outra"
        );
        assert_eq!(
            resolver(base, "examenes.pdf"),
            "https://www.usc.gal/gl/centro/escola/calendarios/examenes.pdf"
        );
        assert_eq!(
            resolver(base, "https://www.usc.gal/outra"),
            "https://www.usc.gal/outra"
        );
        assert_eq!(
            resolver(base, "//www.usc.gal/outra"),
            "https://www.usc.gal/outra"
        );
        assert_eq!(resolver(base, "#seccion"), base);
    }

    #[test]
    fn el_host_se_compara_sin_punto_final_ni_mayusculas() {
        assert_eq!(host("https://WWW.USC.GAL./x"), "www.usc.gal");
        assert_eq!(host("https://cv.usc.es:443/x"), "cv.usc.es");
    }
}
