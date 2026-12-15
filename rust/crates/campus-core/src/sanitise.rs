//! `sanitise_result`: lo que el oráculo deja pasar de una respuesta de Moodle.
//!
//! Port de `campus_usc_core.student_capabilities.sanitise_result`. Tres cosas a la vez:
//! HTML a texto en cada cadena, un techo de tamaño y complejidad, y redacción de secretos
//! —claves concretas, sufijos sospechosos y parámetros sensibles dentro de una URL—.
//!
//! La redacción de URL es la parte con más matices: el oráculo vuelve a codificar la consulta
//! con `urlencode`, así que el valor redactado dentro de una URL sale como `%5BREDACTED%5D` y
//! fuera de ella como `[REDACTED]`. Aquí se hace igual, y hay fixtures que lo comprueban.

use serde_json::{Map, Value, json};

use crate::domain::DominioError;
use crate::html::html_to_text;

/// El máximo de texto de un argumento que el oráculo recorta.
pub const MAX_CADENA: usize = 100_000;
/// El máximo de bytes de resultado.
pub const MAX_RESULTADO: usize = 2_000_000;
const MAX_NODOS: usize = 20_000;
const MAX_PROFUNDIDAD: usize = 20;
const REDACTADO: &str = "[REDACTED]";
const REDACTADO_URL: &str = "%5BREDACTED%5D";

const CLAVES_SECRETAS: [&str; 20] = [
    "access_token",
    "api_key",
    "apikey",
    "authorization",
    "chatsid",
    "client_secret",
    "clientsecret",
    "cookie",
    "checksum",
    "guestpassword",
    "moodlesession",
    "enrolmentkey",
    "moodlewsrestformat",
    "password",
    "secret",
    "sesskey",
    "token",
    "wsfunction",
    "wstoken",
    "authorization_header",
];

const CAMPOS_SENSIBLES: [&str; 3] = ["instructorcustomparameters", "resourcekey", "servicesalt"];

const PARAMETROS_SENSIBLES: [&str; 13] = [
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
];

const SUFIJOS_SECRETOS: [&str; 5] = ["password", "secret", "sesskey", "signature", "token"];

/// `sanitise_result(payload)`: el mismo JSON, limpio, o el error del oráculo.
///
/// # Errors
///
/// Devuelve [`DominioError`] si la respuesta es demasiado grande, demasiado profunda o trae un
/// número no finito.
pub fn sanitise_result(payload: &Value) -> Result<Value, DominioError> {
    let mut contador = Contador::default();
    let limpio = visitar(payload, 0, &mut contador)?;
    let encoded =
        serde_json::to_vec(&limpio).map_err(|error| DominioError::nuevo(error.to_string()))?;
    if encoded.len() > MAX_RESULTADO {
        return Err(demasiado_grande());
    }
    Ok(limpio)
}

#[derive(Default)]
struct Contador {
    nodos: usize,
    bytes: usize,
}

fn demasiado_grande() -> DominioError {
    DominioError::nuevo("Moodle devolvió más de 2 MB; reduce filtros o paginación")
}

fn visitar(
    valor: &Value,
    profundidad: usize,
    contador: &mut Contador,
) -> Result<Value, DominioError> {
    contador.nodos += 1;
    if contador.nodos > MAX_NODOS || profundidad > MAX_PROFUNDIDAD {
        return Err(DominioError::nuevo(
            "Moodle devolvió una respuesta demasiado compleja",
        ));
    }
    match valor {
        Value::String(texto) => {
            let limpio = redactar_texto(&html_to_text(Some(texto), MAX_CADENA));
            contador.bytes += limpio.len();
            if contador.bytes > MAX_RESULTADO {
                return Err(demasiado_grande());
            }
            Ok(Value::String(limpio))
        }
        Value::Object(mapa) => {
            let mut salida = Map::new();
            for (clave, hijo) in mapa {
                let limpia: String = clave.chars().take(100).collect();
                contador.bytes += limpia.len();
                if contador.bytes > MAX_RESULTADO {
                    return Err(demasiado_grande());
                }
                if es_clave_secreta(&limpia) {
                    salida.insert(limpia, json!(REDACTADO));
                } else {
                    salida.insert(limpia, visitar(hijo, profundidad + 1, contador)?);
                }
            }
            Ok(Value::Object(salida))
        }
        Value::Array(elementos) => {
            let mut salida = Vec::with_capacity(elementos.len());
            for elemento in elementos {
                salida.push(visitar(elemento, profundidad + 1, contador)?);
            }
            Ok(Value::Array(salida))
        }
        Value::Number(numero) => {
            if numero
                .as_f64()
                .is_some_and(|flotante| !flotante.is_finite())
            {
                return Err(DominioError::nuevo("Moodle devolvió un número no finito"));
            }
            Ok(valor.clone())
        }
        Value::Null | Value::Bool(_) => Ok(valor.clone()),
    }
}

fn es_clave_secreta(clave: &str) -> bool {
    let normal = clave.to_lowercase().replace('-', "_");
    CLAVES_SECRETAS.contains(&normal.as_str())
        || CAMPOS_SENSIBLES.contains(&normal.as_str())
        || SUFIJOS_SECRETOS
            .iter()
            .any(|sufijo| normal.ends_with(sufijo))
}

/// `_redact_output_text`: tapa los parámetros de consulta que llevan credenciales.
#[must_use]
pub fn redactar_texto(texto: &str) -> String {
    let con_urls = redactar_urls(texto);
    redactar_pares(&con_urls)
}

fn redactar_urls(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some((inicio, esquema)) = buscar_url(resto) {
        salida.push_str(&resto[..inicio]);
        let desde = &resto[inicio..];
        let fin = desde
            .char_indices()
            .find(|(_, caracter)| {
                matches!(caracter, ' ' | '\t' | '\n' | '\r' | '<' | '>' | '"' | '\'')
            })
            .map_or(desde.len(), |(posicion, _)| posicion);
        let url = &desde[..fin];
        salida.push_str(&limpiar_url(url, esquema));
        resto = &desde[fin..];
    }
    salida.push_str(resto);
    salida
}

fn buscar_url(texto: &str) -> Option<(usize, &'static str)> {
    let minusculas = texto.to_ascii_lowercase();
    let https = minusculas.find("https://");
    let http = minusculas.find("http://");
    match (https, http) {
        (Some(a), Some(b)) => Some(if a < b {
            (a, "https://")
        } else {
            (b, "http://")
        }),
        (Some(posicion), None) => Some((posicion, "https://")),
        (None, Some(posicion)) => Some((posicion, "http://")),
        (None, None) => None,
    }
}

fn limpiar_url(url: &str, esquema: &str) -> String {
    let Some(interrogacion) = url.find('?') else {
        return url.to_owned();
    };
    let base = &url[..interrogacion];
    let _ = esquema;
    let consulta = &url[interrogacion + 1..];
    let consulta = consulta.split('#').next().unwrap_or_default();
    let mut pares: Vec<String> = Vec::new();
    for par in consulta.split('&').filter(|par| !par.is_empty()) {
        let (clave, valor) = par.split_once('=').unwrap_or((par, ""));
        let clave_decodificada = decodificar(clave);
        let valor_final =
            if PARAMETROS_SENSIBLES.contains(&clave_decodificada.to_lowercase().as_str()) {
                REDACTADO_URL.to_owned()
            } else {
                codificar(&decodificar(valor))
            };
        pares.push(format!(
            "{}={}",
            codificar(&clave_decodificada),
            valor_final
        ));
    }
    format!("{base}?{}", pares.join("&"))
}

fn redactar_pares(texto: &str) -> String {
    // El oráculo aplica `(?i)\b(alternativas)=([^&\s]+)`: una frontera de palabra antes de la
    // clave, un `=` pegado y al menos un carácter de valor.
    let mut salida = String::with_capacity(texto.len());
    let mut indice = 0;
    while indice < texto.len() {
        let desde = &texto[indice..];
        let anterior_es_palabra = texto[..indice]
            .chars()
            .next_back()
            .is_some_and(es_caracter_de_palabra);
        if !anterior_es_palabra && let Some((clave, resto)) = clave_con_valor(desde) {
            salida.push_str(clave);
            salida.push('=');
            salida.push_str(REDACTADO);
            indice = texto.len() - resto.len();
            continue;
        }
        let caracter = desde.chars().next().unwrap_or_default();
        salida.push(caracter);
        indice += caracter.len_utf8();
    }
    salida
}

fn es_caracter_de_palabra(caracter: char) -> bool {
    caracter.is_alphanumeric() || caracter == '_'
}

/// Si en `texto` empieza `clave=valor`, devuelve la clave tal cual estaba y lo que queda tras el
/// valor.
fn clave_con_valor(texto: &str) -> Option<(&str, &str)> {
    for candidata in [
        "access_token",
        "api_?key",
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
    ] {
        let Some(longitud) = longitud_de_candidata(texto, candidata) else {
            continue;
        };
        let resto = &texto[longitud..];
        let Some(valor) = resto.strip_prefix('=') else {
            continue;
        };
        let fin = valor
            .char_indices()
            .find(|(_, caracter)| *caracter == '&' || caracter.is_whitespace())
            .map_or(valor.len(), |(posicion, _)| posicion);
        if fin == 0 {
            continue;
        }
        return Some((&texto[..longitud], &valor[fin..]));
    }
    None
}

/// La longitud del prefijo de `texto` que coincide con la clave, sin distinguir mayúsculas.
fn longitud_de_candidata(texto: &str, candidata: &str) -> Option<usize> {
    let prefijo = |longitud: usize| -> Option<usize> {
        texto
            .get(..longitud)
            .filter(|trozo| trozo.eq_ignore_ascii_case(candidata))
            .map(|_| longitud)
    };
    if candidata == "api_?key" {
        for forma in ["api_key", "apikey"] {
            if texto
                .get(..forma.len())
                .is_some_and(|trozo| trozo.eq_ignore_ascii_case(forma))
            {
                return Some(forma.len());
            }
        }
        return None;
    }
    prefijo(candidata.len())
}

fn decodificar(texto: &str) -> String {
    let bytes = texto.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut indice = 0;
    while indice < bytes.len() {
        match bytes[indice] {
            b'+' => {
                salida.push(b' ');
                indice += 1;
            }
            b'%' if indice + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[indice + 1..indice + 3]).unwrap_or_default();
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    salida.push(byte);
                    indice += 3;
                } else {
                    salida.push(b'%');
                    indice += 1;
                }
            }
            byte => {
                salida.push(byte);
                indice += 1;
            }
        }
    }
    String::from_utf8_lossy(&salida).into_owned()
}

/// `urllib.parse.quote_plus` con la tabla segura por defecto.
fn codificar(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    for byte in texto.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                salida.push(char::from(*byte));
            }
            b' ' => salida.push('+'),
            otro => {
                let _ = std::fmt::Write::write_fmt(&mut salida, format_args!("%{otro:02X}"));
            }
        }
    }
    salida
}
