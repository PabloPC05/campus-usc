//! Una página pública, en texto y enlaces; y el emparejado de la búsqueda de fechas.
//!
//! Port de la parte sin red de `campus_usc_core.public_web`: `_html_lines`, `_normalise_search`,
//! `_matches` (con el `difflib.SequenceMatcher` que el oráculo usa para tolerar una errata),
//! `_snippets` y el patrón `_DATE` con el que se decide si una línea trae una fecha.
//!
//! Dos cosas se copian a propósito aunque parezcan erratas:
//!
//! - los términos de examen se comparan **sin** plegar (`"avaliación"` nunca casa con el texto
//!   plegado, igual que en el oráculo), y el plegado solo se aplica a la línea;
//! - el `ratio` de `difflib` no lleva la heurística `autojunk`, que en el oráculo nunca se
//!   activa porque compara palabras y no secuencias largas.

use campus_core::html::html_to_text;

use crate::html::Documento;
use crate::texto::plegar;

/// Los términos con los que el oráculo reconoce un documento de exámenes.
pub const TERMINOS_DE_EXAMEN: [&str; 6] = [
    "exame",
    "examen",
    "proba",
    "prueba",
    "avaliación",
    "evaluación",
];

/// Las palabras que no cuentan como término de búsqueda.
pub const PALABRAS_VACIAS: [&str; 8] = ["a", "de", "do", "da", "e", "el", "la", "o"];
/// El resto de palabras vacías, que no caben en el array anterior.
const PALABRAS_VACIAS_EXTRA: [&str; 1] = ["y"];

/// Los nombres de mes que reconoce el oráculo, en gallego y en castellano.
const MESES: [&str; 18] = [
    "xaneiro",
    "enero",
    "febreiro",
    "febrero",
    "marzo",
    "abril",
    "maio",
    "mayo",
    "xuño",
    "junio",
    "xullo",
    "julio",
    "agosto",
    "setembro",
    "septiembre",
    "outubro",
    "octubre",
    "novembro",
];

/// El resto de meses, que tampoco caben en el array anterior.
const MESES_EXTRA: [&str; 3] = ["noviembre", "decembro", "diciembre"];

/// Un enlace que la página ofrece y que el oráculo seguiría.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enlace {
    /// El `href` tal cual, sin resolver contra la página.
    pub href: String,
}

/// Lo que una página pública deja leer: sus líneas y sus enlaces de interés.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pagina {
    /// Los textos visibles, sin repetir y en orden.
    pub lineas: Vec<String>,
    /// Los enlaces a PDF o con pinta de exámenes.
    pub enlaces: Vec<String>,
}

/// `_html_lines`: el texto legible de una página y los enlaces que merecen seguirse.
#[must_use]
pub fn lineas_y_enlaces(contenido: &[u8]) -> Pagina {
    let texto = String::from_utf8_lossy(contenido);
    let documento = Documento::analizar(&texto);
    // El oráculo descompone estos subárboles antes de leer nada.
    let limpio = documento.sin_etiquetas(&["script", "style", "noscript", "svg", "nav", "footer"]);
    let mut lineas: Vec<String> = Vec::new();
    for nodo in limpio.seleccionar("h1, h2, h3, h4, p, li, tr") {
        let texto = html_to_text(Some(&nodo.texto(" ", true)), 2_000);
        if !texto.is_empty() && !lineas.contains(&texto) {
            lineas.push(texto);
        }
    }
    let mut enlaces: Vec<String> = Vec::new();
    for nodo in limpio.seleccionar("a[href]") {
        let href = nodo.atributo("href").unwrap_or_default();
        let etiqueta = html_to_text(Some(&nodo.texto(" ", true)), 8_000).to_lowercase();
        let es_pdf = href.to_lowercase().ends_with(".pdf");
        if es_pdf
            || TERMINOS_DE_EXAMEN
                .iter()
                .any(|termino| etiqueta.contains(termino))
        {
            enlaces.push(href.to_owned());
        }
    }
    Pagina { lineas, enlaces }
}

/// `_normalise_search`: sin tildes y sin mayúsculas.
#[must_use]
pub fn normalizar(texto: &str) -> String {
    plegar(texto)
}

/// Los términos con los que se busca: plegados, de dos letras o más y sin palabras vacías.
#[must_use]
pub fn terminos_de_busqueda(consulta: &str) -> Vec<String> {
    palabras(&normalizar(consulta))
        .into_iter()
        .filter(|palabra| palabra.chars().count() >= 2)
        .filter(|palabra| !es_palabra_vacia(palabra))
        .collect()
}

/// `re.findall(r"\w+", ...)`: secuencias de letras, números o guion bajo.
#[must_use]
pub fn palabras(texto: &str) -> Vec<String> {
    let mut salida = Vec::new();
    let mut actual = String::new();
    for caracter in texto.chars() {
        if caracter.is_alphanumeric() || caracter == '_' {
            actual.push(caracter);
        } else if !actual.is_empty() {
            salida.push(std::mem::take(&mut actual));
        }
    }
    if !actual.is_empty() {
        salida.push(actual);
    }
    salida
}

fn es_palabra_vacia(palabra: &str) -> bool {
    PALABRAS_VACIAS.contains(&palabra) || PALABRAS_VACIAS_EXTRA.contains(&palabra)
}

/// `difflib.SequenceMatcher(None, a, b).ratio()`, sin la heurística `autojunk`.
///
/// Se usa solo para comparar una palabra con otra, así que `autojunk` (que descarta elementos
/// frecuentes en secuencias de más de 200) nunca llegaría a activarse en el oráculo.
#[must_use]
pub fn ratio(primero: &str, segundo: &str) -> f64 {
    let a: Vec<char> = primero.chars().collect();
    let b: Vec<char> = segundo.chars().collect();
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let coincidencias = bloques_coincidentes(&a, &b);
    #[allow(
        clippy::cast_precision_loss,
        reason = "son longitudes de palabra: muy por debajo de 2^53"
    )]
    let resultado = 2.0 * coincidencias as f64 / total as f64;
    resultado
}

fn bloques_coincidentes(a: &[char], b: &[char]) -> usize {
    let mut total = 0_usize;
    let mut pendientes = vec![(0_usize, a.len(), 0_usize, b.len())];
    while let Some((alo, ahi, blo, bhi)) = pendientes.pop() {
        let (i, j, tamano) = bloque_mas_largo(a, b, alo, ahi, blo, bhi);
        if tamano == 0 {
            continue;
        }
        total += tamano;
        if alo < i && blo < j {
            pendientes.push((alo, i, blo, j));
        }
        if i + tamano < ahi && j + tamano < bhi {
            pendientes.push((i + tamano, ahi, j + tamano, bhi));
        }
    }
    total
}

fn bloque_mas_largo(
    a: &[char],
    b: &[char],
    alo: usize,
    ahi: usize,
    blo: usize,
    bhi: usize,
) -> (usize, usize, usize) {
    let mut mejor_i = alo;
    let mut mejor_j = blo;
    let mut mejor_tamano = 0_usize;
    let mut longitudes: std::collections::BTreeMap<usize, usize> =
        std::collections::BTreeMap::new();
    for (i, valor_a) in a.iter().enumerate().take(ahi).skip(alo) {
        let mut nuevas: std::collections::BTreeMap<usize, usize> =
            std::collections::BTreeMap::new();
        for (j, valor_b) in b.iter().enumerate().take(bhi).skip(blo) {
            if valor_a != valor_b {
                continue;
            }
            let previa = if j == 0 {
                0
            } else {
                longitudes.get(&(j - 1)).copied().unwrap_or(0)
            };
            let tamano = previa + 1;
            nuevas.insert(j, tamano);
            if tamano > mejor_tamano {
                mejor_i = i + 1 - tamano;
                mejor_j = j + 1 - tamano;
                mejor_tamano = tamano;
            }
        }
        longitudes = nuevas;
    }
    while mejor_i > alo && mejor_j > blo && a[mejor_i - 1] == b[mejor_j - 1] {
        mejor_i -= 1;
        mejor_j -= 1;
        mejor_tamano += 1;
    }
    while mejor_i + mejor_tamano < ahi
        && mejor_j + mejor_tamano < bhi
        && a[mejor_i + mejor_tamano] == b[mejor_j + mejor_tamano]
    {
        mejor_tamano += 1;
    }
    (mejor_i, mejor_j, mejor_tamano)
}

/// `_matches`: si una línea responde a la búsqueda.
#[must_use]
pub fn coincide(linea: &str, terminos: &[String], exigir_fecha: bool) -> bool {
    let plegada = normalizar(linea);
    let palabras_de_linea = palabras(&plegada);

    let coincide_termino = |termino: &str| -> bool {
        let buscado = normalizar(termino);
        buscado.is_empty()
            || plegada.contains(&buscado)
            || palabras_de_linea
                .iter()
                .any(|candidata| ratio(&buscado, candidata) >= 0.84)
    };

    if !terminos.is_empty() {
        return terminos.iter().all(|termino| coincide_termino(termino));
    }
    if exigir_fecha {
        return buscar_fecha(linea);
    }
    TERMINOS_DE_EXAMEN
        .iter()
        .any(|termino| plegada.contains(termino))
}

/// `_snippets`: la línea que casa con su contexto, sin repetir y con tope.
#[must_use]
pub fn fragmentos(
    lineas: &[String],
    terminos: &[String],
    max_fragmentos: usize,
    exigir_fecha: bool,
) -> Vec<String> {
    if max_fragmentos == 0 {
        return Vec::new();
    }
    let mut seleccionados: Vec<String> = Vec::new();
    for (indice, linea) in lineas.iter().enumerate() {
        if !coincide(linea, terminos, exigir_fecha) {
            continue;
        }
        let desde = indice.saturating_sub(1);
        let hasta = (indice + 2).min(lineas.len());
        let mut trozo = lineas[desde..hasta].join(" | ");
        if trozo.chars().count() > 2_500 {
            trozo = trozo.chars().take(2_500).collect();
        }
        if !seleccionados.contains(&trozo) {
            seleccionados.push(trozo);
        }
        if seleccionados.len() >= max_fragmentos {
            break;
        }
    }
    seleccionados
}

/// `_DATE`: si la línea trae una fecha en alguno de los formatos del oráculo.
#[must_use]
pub fn buscar_fecha(linea: &str) -> bool {
    let caracteres: Vec<char> = linea.chars().collect();
    for inicio in 0..caracteres.len() {
        if !frontera_izquierda(&caracteres, inicio) {
            continue;
        }
        for fin in finales_de_fecha(&caracteres, inicio) {
            if frontera_derecha(&caracteres, fin) {
                return true;
            }
        }
    }
    false
}

/// `\b` antes del número: el carácter anterior no puede ser de palabra.
fn frontera_izquierda(caracteres: &[char], inicio: usize) -> bool {
    inicio == 0 || !es_de_palabra(caracteres[inicio - 1])
}

/// `\b` después de la fecha: el carácter siguiente no puede ser de palabra.
fn frontera_derecha(caracteres: &[char], fin: usize) -> bool {
    fin >= caracteres.len() || !es_de_palabra(caracteres[fin])
}

fn es_de_palabra(caracter: char) -> bool {
    caracter.is_alphanumeric() || caracter == '_'
}

/// Los finales posibles de una fecha que empieza en `inicio`, del más largo al más corto.
fn finales_de_fecha(caracteres: &[char], inicio: usize) -> Vec<usize> {
    let mut finales = Vec::new();
    // 1) `d[d][./]m[m][[./](20)?aa]`
    if let Some(fin_mes) = dia_y_mes(caracteres, inicio) {
        if let Some(fin_anio) = anio_corto(caracteres, fin_mes) {
            finales.push(fin_anio);
        }
        finales.push(fin_mes);
    }
    // 2) `d[d]-m[m]-(20)?aa`
    if let Some(fin_mes) = guion_guion(caracteres, inicio) {
        finales.push(fin_mes);
    }
    // 3) `d[d] [de ]MES[ de 20aa]`
    for fin in con_mes(caracteres, inicio) {
        finales.push(fin);
    }
    finales
}

/// `[0-3]?\d[./][01]?\d` → dónde termina el par, que es donde empieza el año opcional.
fn dia_y_mes(caracteres: &[char], inicio: usize) -> Option<usize> {
    let fin_dia = dos_digitos(caracteres, inicio, '3')?;
    let separador = *caracteres.get(fin_dia)?;
    if separador != '.' && separador != '/' {
        return None;
    }
    // El mes es `[01]?\d`: su decena no puede pasar de 1.
    dos_digitos(caracteres, fin_dia + 1, '1')
}

/// `[0-3]?\d-[01]?\d-(20)?\d{2}`.
fn guion_guion(caracteres: &[char], inicio: usize) -> Option<usize> {
    let fin_dia = dos_digitos(caracteres, inicio, '3')?;
    if *caracteres.get(fin_dia)? != '-' {
        return None;
    }
    let fin_mes = dos_digitos(caracteres, fin_dia + 1, '1')?;
    if *caracteres.get(fin_mes)? != '-' {
        return None;
    }
    anio_corto(caracteres, fin_mes + 1)
}

/// `[0-3]?\d\s+(?:de\s+)?MES(?:\s+(?:de\s+)?20\d{2})?`.
fn con_mes(caracteres: &[char], inicio: usize) -> Vec<usize> {
    let mut finales = Vec::new();
    let Some(fin_dia) = dos_digitos(caracteres, inicio, '3') else {
        return finales;
    };
    let mut indice = fin_dia;
    let espacios = contar_espacios(caracteres, indice);
    if espacios == 0 {
        return finales;
    }
    indice += espacios;
    if let Some(fin) = palabra_igual(caracteres, indice, "de") {
        let tras = contar_espacios(caracteres, fin);
        if tras == 0 {
            return finales;
        }
        indice = fin + tras;
    }
    let Some(fin_mes) = nombre_de_mes(caracteres, indice) else {
        return finales;
    };
    // Con año: primero el más largo, que es el que intenta la expresión regular.
    if let Some(fin_anio) = anyadir_anio(caracteres, fin_mes) {
        finales.push(fin_anio);
    }
    finales.push(fin_mes);
    finales
}

/// `\s+(?:de\s+)?20\d{2}` a partir del final del mes.
fn anyadir_anio(caracteres: &[char], inicio: usize) -> Option<usize> {
    let espacios = contar_espacios(caracteres, inicio);
    if espacios == 0 {
        return None;
    }
    let mut indice = inicio + espacios;
    if let Some(fin) = palabra_igual(caracteres, indice, "de") {
        let tras = contar_espacios(caracteres, fin);
        if tras == 0 {
            return None;
        }
        indice = fin + tras;
    }
    if caracteres.get(indice) != Some(&'2') || caracteres.get(indice + 1) != Some(&'0') {
        return None;
    }
    if !caracteres.get(indice + 2).is_some_and(char::is_ascii_digit)
        || !caracteres.get(indice + 3).is_some_and(char::is_ascii_digit)
    {
        return None;
    }
    Some(indice + 4)
}

fn nombre_de_mes(caracteres: &[char], inicio: usize) -> Option<usize> {
    for mes in MESES.iter().chain(MESES_EXTRA.iter()) {
        if let Some(fin) = palabra_igual(caracteres, inicio, mes) {
            return Some(fin);
        }
    }
    None
}

/// Si en `inicio` empieza `palabra`, devuelve dónde termina (sin distinguir mayúsculas).
fn palabra_igual(caracteres: &[char], inicio: usize, palabra: &str) -> Option<usize> {
    let mut indice = inicio;
    for esperado in palabra.chars() {
        let actual = *caracteres.get(indice)?;
        if !actual.to_lowercase().eq(esperado.to_lowercase()) {
            return None;
        }
        indice += 1;
    }
    Some(indice)
}

fn contar_espacios(caracteres: &[char], inicio: usize) -> usize {
    let mut indice = inicio;
    while caracteres
        .get(indice)
        .is_some_and(|caracter| caracter.is_whitespace())
    {
        indice += 1;
    }
    indice - inicio
}

/// `[max]?\d`: uno o dos dígitos, y con dos la decena no puede pasar de `decena_maxima`.
///
/// La diferencia importa: el día del patrón es `[0-3]?\d` y el mes `[01]?\d`, así que «12/20»
/// no es una fecha para el oráculo y «12/2» sí.
fn dos_digitos(caracteres: &[char], inicio: usize, decena_maxima: char) -> Option<usize> {
    let primero = *caracteres.get(inicio)?;
    if !primero.is_ascii_digit() {
        return None;
    }
    match caracteres.get(inicio + 1).copied() {
        Some(digito) if digito.is_ascii_digit() => (primero <= decena_maxima).then_some(inicio + 2),
        _ => Some(inicio + 1),
    }
}

/// `(?:20)?\d{2}`: dos dígitos, con `20` delante opcional.
fn anio_corto(caracteres: &[char], inicio: usize) -> Option<usize> {
    if caracteres.get(inicio) == Some(&'2')
        && caracteres.get(inicio + 1) == Some(&'0')
        && caracteres.get(inicio + 2).is_some_and(char::is_ascii_digit)
        && caracteres.get(inicio + 3).is_some_and(char::is_ascii_digit)
    {
        return Some(inicio + 4);
    }
    if caracteres.get(inicio).is_some_and(char::is_ascii_digit)
        && caracteres.get(inicio + 1).is_some_and(char::is_ascii_digit)
    {
        return Some(inicio + 2);
    }
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_las_lineas_y_los_enlaces_de_una_pagina() {
        let pagina = lineas_y_enlaces(
            b"<html><body><nav>menu</nav><h1>Convocatorias</h1>\
              <p>Primeira convocatoria</p><p>Primeira convocatoria</p>\
              <ul><li>Exame de Redes</li></ul>\
              <a href=\"/pdf/calendario.pdf\">Calendario en PDF</a>\
              <a href=\"/outra\">Outra cousa</a>\
              <script>var x = 1;</script></body></html>",
        );
        // El oráculo solo lee h1..h4, p, li y tr: el texto suelto de un enlace no es línea.
        assert_eq!(
            pagina.lineas,
            vec![
                String::from("Convocatorias"),
                String::from("Primeira convocatoria"),
                String::from("Exame de Redes"),
            ]
        );
        // Y solo sigue el PDF: la otra etiqueta no habla de exámenes.
        assert_eq!(pagina.enlaces, vec![String::from("/pdf/calendario.pdf")]);
    }

    #[test]
    fn el_ratio_reproduce_a_difflib() {
        assert!((ratio("examen", "examen") - 1.0).abs() < f64::EPSILON);
        assert!((ratio("examenes", "examen") - 0.857_142_857_142_857_1).abs() < 1e-12);
        assert!((ratio("redes", "redez") - 0.8).abs() < 1e-12);
        assert!(ratio("abc", "xyz") < 0.1);
        // Dos secuencias vacías son iguales para difflib.
        assert!((ratio("", "") - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn reconoce_las_fechas_de_los_formatos_del_oraculo() {
        assert!(buscar_fecha("Exame o 15/12/2026 ás 09:00"));
        // «12/2026» no es una fecha para el patrón: el mes es `[01]?\d`.
        assert!(!buscar_fecha("aula12/2026"));
        assert!(buscar_fecha("Exame o 15.12.26"));
        assert!(buscar_fecha("Exame o 15-12-2026"));
        assert!(buscar_fecha("O 15 de decembro de 2026 ás 09:00"));
        assert!(buscar_fecha("O 3 xaneiro, ás 10:00"));
        assert!(!buscar_fecha("Convocatoria de decembro"));
        assert!(!buscar_fecha("O prazo remata en 2026"));
        // Una cifra pegada a otra palabra no es una fecha.
        assert!(!buscar_fecha("aula15/12/2026"));
    }

    #[test]
    fn empareja_por_terminos_y_tolera_una_errata() {
        let terminos = terminos_de_busqueda("examen redes");
        assert_eq!(
            terminos,
            vec![String::from("examen"), String::from("redes")]
        );
        assert!(coincide("Exame de Redes", &terminos, true));
        // «redez» se queda en 0.8 del ratio, por debajo del 0.84 del oráculo: no casa.
        assert!(!coincide("Examen de Redez", &terminos, true));
        assert!(!coincide("Examen de Matemáticas", &terminos, true));
        // Pero una palabra a la que solo le falta una letra sí casa por el ratio.
        assert!(coincide(
            "O 15 de decembr",
            &[String::from("decembro")],
            false
        ));
    }

    #[test]
    fn las_palabras_vacias_no_son_terminos() {
        assert_eq!(
            terminos_de_busqueda("exame de redes"),
            vec![String::from("exame"), String::from("redes")]
        );
        assert_eq!(terminos_de_busqueda("a y o"), Vec::<String>::new());
    }

    #[test]
    fn saca_fragmentos_con_contexto_y_sin_repetir() {
        let lineas: Vec<String> = [
            "Convocatoria de decembro",
            "Exame de Redes 15/12/2026",
            "Aula 2.1",
            "Exame de Redes 16/12/2026",
        ]
        .iter()
        .map(|linea| (*linea).to_owned())
        .collect();
        let encontrados = fragmentos(&lineas, &[], 2, true);
        assert_eq!(encontrados.len(), 2);
        assert!(encontrados[0].starts_with("Convocatoria de decembro | Exame de Redes"));
        assert!(encontrados[0].contains("Aula 2.1"));
        assert_eq!(fragmentos(&lineas, &[], 0, true), Vec::<String>::new());
    }
}
