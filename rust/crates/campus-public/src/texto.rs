//! Texto compartido: plegado sin tildes, título de curso y la política de enlaces del Campus.
//!
//! Port de las piezas de `campus_usc_core.campus_text` que usan las fuentes públicas y el
//! calendario. `campus_core::decimal::clave` hace casi lo mismo, pero colapsa espacios porque
//! compara nombres; [`plegar`] no los toca porque el identificador estable de un evento se
//! calcula sobre el nombre plegado tal cual, y colapsarlo cambiaría los UID.

use unicode_normalization::UnicodeNormalization;

/// La raíz del Campus: lo único que un evento puede enlazar.
pub const URL_CAMPUS: &str = "https://cv.usc.es";

/// Los demás nombres con los que el Campus se sirve a sí mismo: el mismo sitio, sin TLS.
const OTROS_CAMPUS: [&str; 1] = ["http://cv.usc.es/"];

/// `campus_text.fold`: sin tildes y sin mayúsculas, con *case folding* completo.
#[must_use]
pub fn plegar(valor: &str) -> String {
    let descompuesto: String = valor.nfkd().collect();
    let sin_tildes: String = descompuesto
        .chars()
        .filter(|caracter| !es_combinante(*caracter))
        .collect();
    caseless::default_case_fold_str(&sin_tildes)
}

/// El subconjunto de `unicodedata.combining` que aparece al descomponer texto latino, griego y
/// cirílico. Es la misma tabla que `campus_core::decimal`, copiada para no tocar el crate del
/// piloto.
fn es_combinante(caracter: char) -> bool {
    matches!(
        u32::from(caracter),
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06ED
            | 0x0900..=0x0903
            | 0x093A..=0x094F
            | 0x0E31..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20F0
            | 0xFE20..=0xFE2F
    )
}

/// `campus_text.course_title`: «Redes [G4012224] [2026/2027]» → «Redes».
///
/// El oráculo lo hace con una expresión regular; aquí se recorre el texto porque el crate no
/// depende de `regex`. Son dos formas: `[G` + 4 dígitos + 3 alfanuméricos + letra opcional, o
/// `[2026/2027]`; en los dos casos se come el espacio anterior.
#[must_use]
pub fn titulo_curso(nombre: &str) -> String {
    let mut salida = String::with_capacity(nombre.len());
    let mut indice = 0_usize;
    while indice < nombre.len() {
        let resto = &nombre[indice..];
        let mut inicio = indice;
        for caracter in resto.chars() {
            if caracter.is_whitespace() {
                inicio += caracter.len_utf8();
            } else {
                break;
            }
        }
        if let Some(fin) = corchete_de_curso(nombre, inicio) {
            indice = fin;
            continue;
        }
        let Some(caracter) = resto.chars().next() else {
            break;
        };
        salida.push(caracter);
        indice += caracter.len_utf8();
    }
    salida.trim().to_owned()
}

/// Si en `inicio` empieza un corchete que Moodle añade, devuelve dónde termina.
fn corchete_de_curso(nombre: &str, inicio: usize) -> Option<usize> {
    let resto = nombre.get(inicio..)?;
    let interior = resto.strip_prefix('[')?;
    let cierre = interior.find(']')?;
    let cuerpo = &interior[..cierre];
    let vale = es_codigo_de_grado(cuerpo) || es_curso_academico(cuerpo);
    vale.then_some(inicio + 1 + cierre + 1)
}

fn es_codigo_de_grado(cuerpo: &str) -> bool {
    // `G` + 4 dígitos + 3 alfanuméricos + una letra opcional.
    let Some(resto) = cuerpo
        .strip_prefix('G')
        .or_else(|| cuerpo.strip_prefix('g'))
    else {
        return false;
    };
    let bytes = resto.as_bytes();
    if bytes.len() < 7 || bytes.len() > 8 {
        return false;
    }
    let digitos = bytes[..4].iter().all(u8::is_ascii_digit);
    let medio = bytes[4..7].iter().all(u8::is_ascii_alphanumeric);
    let ultimo = bytes.len() == 7 || bytes[7].is_ascii_alphabetic();
    digitos && medio && ultimo
}

fn es_curso_academico(cuerpo: &str) -> bool {
    let Some((inicio, fin)) = cuerpo.split_once('/') else {
        return false;
    };
    inicio.len() == 4
        && fin.len() == 4
        && inicio.bytes().all(|b| b.is_ascii_digit())
        && fin.bytes().all(|b| b.is_ascii_digit())
}

/// `campus_text.is_campus_url`: un enlace del Campus, y solo del Campus.
#[must_use]
pub fn es_url_campus(valor: &str) -> bool {
    let con_barra = valor.starts_with(&format!("{URL_CAMPUS}/"));
    con_barra || OTROS_CAMPUS.iter().any(|otro| valor.starts_with(otro))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn pliega_sin_tildes_y_sin_mayusculas() {
        assert_eq!(plegar("Práctica"), "practica");
        assert_eq!(plegar("PRÁCTICA"), "practica");
        assert_eq!(plegar("Straße"), "strasse");
        // No colapsa espacios: es el identificador, no una comparación de nombres.
        assert_eq!(plegar("a  b"), "a  b");
    }

    #[test]
    fn quita_los_corchetes_que_anade_moodle() {
        assert_eq!(titulo_curso("Redes [G4012224] [2026/2027]"), "Redes");
        assert_eq!(titulo_curso("Cálculo I [G4011101]"), "Cálculo I");
        assert_eq!(titulo_curso("Redes"), "Redes");
        assert_eq!(titulo_curso("[2026/2027] Prácticas"), "Prácticas");
        assert_eq!(titulo_curso(""), "");
        // Un corchete que no es de curso se queda.
        assert_eq!(titulo_curso("Práctica [Grupo 3]"), "Práctica [Grupo 3]");
    }

    #[test]
    fn solo_acepta_enlaces_del_campus() {
        assert!(es_url_campus("https://cv.usc.es/mod/assign/view.php?id=1"));
        assert!(es_url_campus("http://cv.usc.es/mod/assign/view.php?id=1"));
        assert!(!es_url_campus("https://cv.usc.es"));
        assert!(!es_url_campus("https://ejemplo.test/cv.usc.es/x"));
        assert!(!es_url_campus(""));
    }
}
