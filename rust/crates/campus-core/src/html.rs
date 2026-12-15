//! `html_to_text`: el texto plano que el oráculo saca con BeautifulSoup.
//!
//! Port de `campus_usc_core.security.html_to_text`, sin `scraper` ni árbol DOM: el oráculo
//! solo pide texto, así que un recorrido de etiquetas basta y no añade dependencias.
//!
//! El comportamiento que hay que copiar son **dos** cosas: se descarta el contenido de
//! `script`, `style`, `noscript` y `svg`, y el texto se desescapa dos veces —una al parsear,
//! otra en la llamada explícita a `html.unescape` del oráculo— para que `&amp;amp;` acabe en
//! `&`. Las entidades con nombre que no estén en [`ENTIDADES`] se dejan tal cual, igual que
//! hace `html.unescape` con un nombre desconocido.

use crate::valores::colapsar_espacios;

/// El límite por defecto del oráculo.
pub const LIMITE_POR_DEFECTO: usize = 8_000;

/// `html_to_text(valor, limit=limite)`.
pub fn html_to_text(valor: Option<&str>, limite: usize) -> String {
    let texto = valor.unwrap_or_default();
    if texto.is_empty() {
        return String::new();
    }
    let plano = if texto.contains('<') {
        // Con etiquetas, el oráculo desescapa dos veces: una al parsear y otra a mano.
        desescapar(&desescapar(&sin_etiquetas(texto)))
    } else {
        // Sin etiquetas, una sola: esa rama no parsea nada.
        desescapar(texto)
    };
    colapsar_espacios(&plano).chars().take(limite).collect()
}

fn sin_etiquetas(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(posicion) = resto.find('<') {
        salida.push_str(&resto[..posicion]);
        let candidato = &resto[posicion..];
        if let Some(tras_etiqueta) = saltar_comentario(candidato) {
            resto = tras_etiqueta;
            continue;
        }
        let Some(tras_etiqueta) = saltar_etiqueta(candidato) else {
            salida.push('<');
            resto = &candidato[1..];
            continue;
        };
        let nombre = nombre_etiqueta(candidato);
        salida.push(' ');
        if es_descartable(&nombre) && !candidato.starts_with("</") {
            resto = saltar_hasta_cierre(tras_etiqueta, &nombre);
        } else {
            resto = tras_etiqueta;
        }
    }
    salida.push_str(resto);
    salida
}

fn saltar_comentario(texto: &str) -> Option<&str> {
    if !texto.starts_with("<!--") {
        return None;
    }
    texto.find("-->").map(|cierre| &texto[cierre + 3..])
}

fn saltar_etiqueta(texto: &str) -> Option<&str> {
    let mut comillas: Option<char> = None;
    for (indice, caracter) in texto.char_indices().skip(1) {
        match (comillas, caracter) {
            (Some(abierta), actual) if actual == abierta => comillas = None,
            (None, '"' | '\'') => comillas = Some(caracter),
            (None, '>') => return Some(&texto[indice + 1..]),
            _ => {}
        }
    }
    None
}

fn nombre_etiqueta(texto: &str) -> String {
    let resto = &texto[1..];
    let nombre: String = resto
        .trim_start_matches('/')
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    nombre.to_ascii_lowercase()
}

fn es_descartable(nombre: &str) -> bool {
    matches!(nombre, "script" | "style" | "noscript" | "svg")
}

/// Salta el contenido hasta `</nombre>`.
///
/// `html.parser` trata el interior de `script` y `style` como texto crudo y corta en el primer
/// cierre, así que el primer cierre es también el que usa este recorrido.
fn saltar_hasta_cierre<'a>(texto: &'a str, nombre: &str) -> &'a str {
    let cierre = format!("</{nombre}");
    let Some(posicion) = texto.to_ascii_lowercase().find(&cierre) else {
        return "";
    };
    saltar_etiqueta(&texto[posicion..]).unwrap_or_default()
}

fn desescapar(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(posicion) = resto.find('&') {
        salida.push_str(&resto[..posicion]);
        let candidato = &resto[posicion..];
        if let Some((caracter, consumido)) = decodificar_entidad(candidato) {
            salida.push(caracter);
            resto = &candidato[consumido..];
        } else {
            salida.push('&');
            resto = &candidato[1..];
        }
    }
    salida.push_str(resto);
    salida
}

fn decodificar_entidad(texto: &str) -> Option<(char, usize)> {
    let cuerpo = &texto[1..];
    let punto_coma = cuerpo.find(';')?;
    if punto_coma > 32 {
        return None;
    }
    let nombre = &cuerpo[..punto_coma];
    let consumido = punto_coma + 2;
    if let Some(numero) = nombre.strip_prefix('#') {
        let codigo = if let Some(hexadecimal) = numero.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hexadecimal, 16).ok()?
        } else {
            numero.parse::<u32>().ok()?
        };
        return Some((char::from_u32(codigo).unwrap_or('\u{fffd}'), consumido));
    }
    ENTIDADES
        .iter()
        .find(|(clave, _)| *clave == nombre)
        .map(|(_, caracter)| (*caracter, consumido))
}

/// Las entidades con nombre que aparecen en el Campus: latín, puntuación tipográfica y símbolos.
/// No es la tabla HTML5 entera; lo que falte se queda como está, que es lo que hace
/// `html.unescape` con un nombre que no conoce.
const ENTIDADES: [(&str, char); 60] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("iexcl", '¡'),
    ("iquest", '¿'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("hellip", '…'),
    ("middot", '·'),
    ("bull", '•'),
    ("deg", '°'),
    ("ordf", 'ª'),
    ("ordm", 'º'),
    ("times", '×'),
    ("divide", '÷'),
    ("plusmn", '±'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("sect", '§'),
    ("para", '¶'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("sup1", '¹'),
    ("sup2", '²'),
    ("sup3", '³'),
    ("micro", 'µ'),
    ("agrave", 'à'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("atilde", 'ã'),
    ("auml", 'ä'),
    ("ccedil", 'ç'),
    ("egrave", 'è'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("euml", 'ë'),
    ("igrave", 'ì'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iuml", 'ï'),
    ("ntilde", 'ñ'),
    ("ograve", 'ò'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("otilde", 'õ'),
    ("ouml", 'ö'),
    ("ugrave", 'ù'),
    ("uacute", 'ú'),
    ("uuml", 'ü'),
];
