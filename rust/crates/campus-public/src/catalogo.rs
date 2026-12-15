//! Catálogo público de grados, los metadatos institucionales que lo indexan y el vocabulario
//! compartido de la web pública (códigos de asignatura y cursos académicos).
//!
//! Port de `campus_usc_core.degree_catalog` —solo la mitad que no descarga: el parseo del
//! catálogo y los validadores de URL y de tarjeta— y de `campus_usc_core.exam_catalog` entero,
//! que es vocabulario y metadato institucional puro. Ese vocabulario vive aquí, y no en
//! `examenes.rs`, porque es la llave de los tres parsers: un código `G` + 7 cifras y un curso
//! `20xx/20xx` son lo mismo para el catálogo, para los planes y para los exámenes.
//!
//! Lo que **no** se porta: `UscDegreeCatalogClient`, `SafePublicHttpFetcher`, `httpx` y
//! `locate_subject_codes`. Eso es red, caché y concurrencia; la costura de red es de otra
//! línea y aquí solo entran cadenas.
//!
//! Las funciones públicas devuelven [`serde_json::Value`] con la misma forma que el
//! `public_dict()` del oráculo; el catálogo completo usa `source_url` y `degrees`, los mismos
//! nombres que el dataclass `DegreeCatalog`.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::html::{Documento, Nodo};
use crate::url;

/// Los dos hosts que el catálogo y los planes aceptan: la web institucional, sin subdominios.
const HOSTS_INSTITUCIONALES: [&str; 2] = ["www.usc.gal", "usc.gal"];

/// Las raíces admitidas del catálogo de grados, en los tres idiomas del sitio.
const RAICES_DEL_CATALOGO: [&str; 3] = [
    "/gl/estudos/graos",
    "/es/estudios/grados",
    "/en/studies/degrees",
];

/// Los calendarios oficiales de exámenes que comparten los perfiles de titulación.
pub const URLS_CALENDARIO_OFICIAL: [&str; 2] = [
    "https://www.usc.gal/gl/centro/escola-tecnica-superior-enxenaria/calendarios/convocatorias",
    "https://www.usc.gal/gl/centro/facultade-matematicas/calendarios/convocatorias",
];

/// Cómo se declara el cruce entre un plan de estudios y un calendario de exámenes.
const METODO_DE_CRUCE: &str = "curated_and_live_exact_subject_match_verified";

/// Por qué no se pudo leer una página pública.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorFuente(String);

impl ErrorFuente {
    /// Un error con un mensaje para leer.
    #[must_use]
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self(mensaje.into())
    }

    /// El mensaje, sin adornos.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ErrorFuente {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ErrorFuente {}

// --- texto y rutas compartidas -------------------------------------------------------------

/// `_clean_text`: colapsa todo hueco a un espacio y recorta.
#[must_use]
pub fn limpiar_texto(valor: &str) -> String {
    valor.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `urllib.parse.unquote`, en lo que necesitan las rutas: `%XX` pasa a byte y el resto se copia.
///
/// Los bytes que no forman UTF-8 válido se sustituyen por `U+FFFD`, como el `errors="replace"`
/// de Python.
#[must_use]
pub fn desescapar_ruta(texto: &str) -> String {
    if !texto.contains('%') {
        return texto.to_owned();
    }
    let crudo = texto.as_bytes();
    let mut bytes: Vec<u8> = Vec::with_capacity(crudo.len());
    let mut indice = 0_usize;
    while indice < crudo.len() {
        if crudo[indice] == b'%'
            && indice + 2 < crudo.len()
            && let (Some(alto), Some(bajo)) =
                (valor_hex(crudo[indice + 1]), valor_hex(crudo[indice + 2]))
        {
            bytes.push(alto * 16 + bajo);
            indice += 3;
            continue;
        }
        bytes.push(crudo[indice]);
        indice += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn valor_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// `_ENCODED_SEPARATOR`: `%2f` o `%5c`, en cualquier caja, sobre la ruta sin desescapar.
#[must_use]
pub fn separador_codificado(ruta: &str) -> bool {
    ruta.as_bytes().windows(3).any(|ventana| {
        ventana[0] == b'%'
            && matches!(
                (
                    ventana[1].to_ascii_lowercase(),
                    ventana[2].to_ascii_lowercase()
                ),
                (b'2', b'f') | (b'5', b'c')
            )
    })
}

/// `_CONTROL`: los caracteres de control que nunca deberían llegar en una ruta.
#[must_use]
pub fn tiene_caracter_de_control(texto: &str) -> bool {
    texto
        .chars()
        .any(|caracter| caracter < '\u{20}' || caracter == '\u{7f}')
}

/// Si la URL trae un fragmento no vacío (`urlparse(...).fragment`).
fn con_fragmento(url: &str) -> bool {
    url.split_once('#')
        .is_some_and(|(_, fragmento)| !fragmento.is_empty())
}

/// El host es uno de los dos institucionales.
fn es_host_institucional(host: &str) -> bool {
    HOSTS_INSTITUCIONALES.contains(&host)
}

/// `_safe_path` del catálogo: la ruta desescapada de una URL que la política permite.
pub fn ruta_segura(url: &str) -> Result<String, ErrorFuente> {
    url::validar(url, false).map_err(|error| ErrorFuente::nuevo(error.to_string()))?;
    let partes = url::partir(url);
    let ruta = desescapar_ruta(&partes.ruta);
    if !es_host_institucional(&url::host(url))
        || !partes.consulta.is_empty()
        || con_fragmento(url)
        || tiene_caracter_de_control(&ruta)
        || ruta.contains('\\')
        || separador_codificado(&partes.ruta)
        || ruta
            .split('/')
            .any(|segmento| segmento == "." || segmento == "..")
    {
        return Err(ErrorFuente::nuevo(
            "URL no permitida para el catálogo público USC",
        ));
    }
    Ok(ruta)
}

/// `_CATALOG_PATH`: la portada del catálogo, con o sin barra final.
#[must_use]
pub fn es_ruta_de_catalogo(ruta: &str) -> bool {
    RAICES_DEL_CATALOGO
        .iter()
        .any(|raiz| ruta == *raiz || ruta.strip_prefix(raiz) == Some("/"))
}

/// `_DEGREE_PATH`: `<raíz>/<área>/<titulación>` y nada más. Devuelve el área.
#[must_use]
pub fn area_de_titulacion(ruta: &str) -> Option<String> {
    let resto = RAICES_DEL_CATALOGO.iter().find_map(|raiz| {
        ruta.strip_prefix(raiz)
            .and_then(|tras_raiz| tras_raiz.strip_prefix('/'))
    })?;
    let resto = resto.strip_suffix('/').unwrap_or(resto);
    let (area, resto) = resto.split_once('/')?;
    let (titulacion, sobrante) = resto.split_once('/').unwrap_or((resto, ""));
    if !sobrante.is_empty()
        || !es_segmento_de_ruta(area, 99)
        || !es_segmento_de_ruta(titulacion, 199)
    {
        return None;
    }
    Some(area.to_owned())
}

/// `[a-z0-9][a-z0-9-]{0,maximo}`: el segmento de ruta que el catálogo admite.
fn es_segmento_de_ruta(texto: &str, maximo: usize) -> bool {
    let mut caracteres = texto.chars();
    let Some(primero) = caracteres.next() else {
        return false;
    };
    (primero.is_ascii_lowercase() || primero.is_ascii_digit())
        && texto.chars().count().saturating_sub(1) <= maximo
        && caracteres.all(|caracter| {
            caracter.is_ascii_lowercase() || caracter.is_ascii_digit() || caracter == '-'
        })
}

/// `_validate_catalog_url`: la URL tiene que ser la portada oficial del catálogo.
pub fn validar_url_catalogo(url: &str) -> Result<(), ErrorFuente> {
    if es_ruta_de_catalogo(&ruta_segura(url)?) {
        Ok(())
    } else {
        Err(ErrorFuente::nuevo(
            "La URL no es el catálogo oficial de grados USC",
        ))
    }
}

// --- catálogo de grados --------------------------------------------------------------------

/// Una titulación enlazada explícitamente desde el catálogo oficial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntradaCatalogo {
    /// El nombre impreso en la tarjeta.
    pub nombre: String,
    /// La URL de la titulación, ya resuelta contra la portada.
    pub url: String,
    /// El área de conocimiento, leída de la ruta y no de la tarjeta.
    pub area: String,
    /// El campus impreso, si la tarjeta lo trae.
    pub campus: Option<String>,
}

impl EntradaCatalogo {
    /// `DegreeCatalogEntry.public_dict`.
    #[must_use]
    pub fn public_dict(&self) -> Value {
        json!({
            "name": self.nombre,
            "url": self.url,
            "area_slug": self.area,
            "campus": self.campus,
            "content_is_untrusted": true,
        })
    }
}

/// Instantánea validada de la lista oficial de titulaciones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogoGrados {
    /// La portada desde la que se leyó el catálogo.
    pub url_fuente: String,
    /// Las titulaciones, en el orden del documento.
    pub titulaciones: Vec<EntradaCatalogo>,
}

impl CatalogoGrados {
    /// La instantánea en JSON: `source_url` y `degrees`, como el dataclass del oráculo.
    #[must_use]
    pub fn public_dict(&self) -> Value {
        json!({
            "source_url": self.url_fuente,
            "degrees": self
                .titulaciones
                .iter()
                .map(EntradaCatalogo::public_dict)
                .collect::<Vec<_>>(),
        })
    }
}

/// `_tag_text`: el texto limpio de un nodo de la tarjeta.
///
/// El oráculo cae a `str(node.string or "")` porque BeautifulSoup excluye los `TemplateString`
/// —el texto de un `<template>` con marcas de Vue— de `get_text`. Aquí no existe esa clase de
/// nodo: `<template>` es un elemento normal y su texto se lee. Con `get_text` vacío, `string`
/// es vacío o un hueco, así que el respaldo no cambia el resultado.
fn texto_de_tarjeta(nodo: &Nodo) -> String {
    limpiar_texto(&nodo.texto(" ", true))
}

/// `parse_degree_catalog_html`: solo las tarjetas de titulación del filtro oficial.
///
/// Las tarjetas `is-meta` son áreas, no titulaciones. Se exige un enlace único, un título único
/// y una ruta con exactamente dos segmentos bajo el catálogo; si el esquema cambia, se falla en
/// cerrado en vez de devolver una lista vacía.
pub fn parsear_catalogo(html: &str, url_fuente: &str) -> Result<CatalogoGrados, ErrorFuente> {
    validar_url_catalogo(url_fuente)?;
    if html.len() > 8_000_000 {
        return Err(ErrorFuente::nuevo(
            "El HTML del catálogo supera el límite permitido",
        ));
    }
    let documento = Documento::analizar(html);
    let candidatos: Vec<&Nodo> = documento
        .todos(&["usc-content-filter-tier"], false)
        .into_iter()
        .filter(|componente| {
            !componente
                .seleccionar("article.ml-banner.is-studies")
                .is_empty()
        })
        .collect();
    if candidatos.len() != 1 {
        return Err(ErrorFuente::nuevo(
            "Se esperaba un único componente oficial con titulaciones",
        ));
    }
    let componente = candidatos[0];
    let anunciadas = componente.seleccionar("article.ml-banner.is-studies:not(.is-meta)");
    let articulos =
        componente.seleccionar("article.is-m.ml-banner.is-studies.is-light:not(.is-meta)");
    if articulos.len() != anunciadas.len() {
        return Err(ErrorFuente::nuevo(
            "Una tarjeta no conserva la estructura de titulación",
        ));
    }
    if articulos.is_empty() || articulos.len() > 250 {
        return Err(ErrorFuente::nuevo(
            "Número de titulaciones fuera de los límites",
        ));
    }
    let mut titulaciones: Vec<EntradaCatalogo> = Vec::new();
    for articulo in articulos {
        let enlaces: Vec<&Nodo> = articulo
            .todos(&["a"], true)
            .into_iter()
            .filter(|enlace| enlace.atributo("href").is_some())
            .collect();
        if enlaces.len() != 1 || !enlaces[0].tiene_clase("banner-link") {
            return Err(ErrorFuente::nuevo(
                "Tarjeta de titulación sin un único enlace",
            ));
        }
        let enlace = enlaces[0];
        let url_titulacion = url::resolver(url_fuente, enlace.atributo("href").unwrap_or_default());
        let area = area_de_titulacion(&ruta_segura(&url_titulacion)?)
            .ok_or_else(|| ErrorFuente::nuevo("La URL no es una titulación oficial permitida"))?;
        let titulos = enlace.todos_con_clase(&["h2"], "at-title", false);
        if titulos.len() != 1 {
            return Err(ErrorFuente::nuevo(
                "Tarjeta de titulación sin un único título",
            ));
        }
        let nombre = texto_de_tarjeta(titulos[0]);
        if nombre.is_empty() || nombre.chars().count() > 500 {
            return Err(ErrorFuente::nuevo(
                "Nombre de titulación ausente o demasiado largo",
            ));
        }
        let parrafos = enlace.seleccionar(".at-text p");
        if parrafos.len() > 1 {
            return Err(ErrorFuente::nuevo(
                "Tarjeta con información de campus ambigua",
            ));
        }
        let campus = parrafos
            .first()
            .map(|parrafo| texto_de_tarjeta(parrafo))
            .unwrap_or_default();
        if campus.chars().count() > 200 {
            return Err(ErrorFuente::nuevo("Nombre de campus demasiado largo"));
        }
        if titulaciones
            .iter()
            .any(|previa| previa.url == url_titulacion)
        {
            return Err(ErrorFuente::nuevo(
                "El catálogo contiene titulaciones duplicadas",
            ));
        }
        titulaciones.push(EntradaCatalogo {
            nombre,
            url: url_titulacion,
            area,
            campus: (!campus.is_empty()).then_some(campus),
        });
    }
    Ok(CatalogoGrados {
        url_fuente: url_fuente.to_owned(),
        titulaciones,
    })
}

/// El catálogo como JSON: la lista de titulaciones con la forma de `public_dict()`.
pub fn listar_titulaciones(html: &str, url_fuente: &str) -> Result<Value, ErrorFuente> {
    Ok(parsear_catalogo(html, url_fuente)?.public_dict())
}

// --- vocabulario de `exam_catalog` ---------------------------------------------------------

/// `normalise_subject_code`: `G` + 7 cifras y un sufijo `A-Z` opcional.
pub fn normalizar_codigo_asignatura(valor: &str) -> Result<String, ErrorFuente> {
    let codigo = valor.trim().to_uppercase();
    let bytes = codigo.as_bytes();
    let cuerpo_valido = bytes.len() >= 8
        && bytes[0] == b'G'
        && bytes[1..8].iter().all(u8::is_ascii_digit)
        && (bytes.len() == 8 || (bytes.len() == 9 && bytes[8].is_ascii_alphabetic()));
    if cuerpo_valido {
        Ok(codigo)
    } else {
        Err(ErrorFuente::nuevo(
            "El código de asignatura debe tener el formato G, 7 cifras y un sufijo A-Z opcional",
        ))
    }
}

/// `normalise_subject_title`: NFC, *case folding* completo y huecos colapsados.
///
/// `casefold` no quita tildes: «Álxebra» y «álxebra» son el mismo título; «algebra», no.
#[must_use]
pub fn normalizar_titulo_asignatura(valor: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let compuesto: String = valor.nfc().collect();
    let plegado = caseless::default_case_fold_str(&compuesto);
    limpiar_texto(&plegado)
}

/// `extract_subject_code`: el primer código exacto de la lista, con sus bordes comprobados.
///
/// El oráculo usa `(?<![A-Z0-9])G\d{7}[A-Z]?(?![A-Z0-9])`; aquí se recorre el texto porque el
/// crate no depende de `regex`. Los bordes son ASCII: una letra o cifra acentuada no pega un
/// código a la palabra anterior.
#[must_use]
pub fn extraer_codigo_asignatura(valores: &[&str]) -> Option<String> {
    valores
        .iter()
        .find_map(|valor| buscar_codigo_asignatura(valor))
}

fn buscar_codigo_asignatura(texto: &str) -> Option<String> {
    let crudo = texto.as_bytes();
    for inicio in 0..crudo.len() {
        if !matches!(crudo[inicio], b'G' | b'g') {
            continue;
        }
        if inicio > 0 && crudo[inicio - 1].is_ascii_alphanumeric() {
            continue;
        }
        let tras_codigo = inicio + 8;
        if tras_codigo > crudo.len() {
            continue;
        }
        if !crudo[inicio + 1..tras_codigo]
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let mut fin = tras_codigo;
        if fin < crudo.len() && crudo[fin].is_ascii_alphabetic() {
            fin += 1;
        }
        if fin < crudo.len() && crudo[fin].is_ascii_alphanumeric() {
            continue;
        }
        return Some(texto[inicio..fin].to_ascii_uppercase());
    }
    None
}

/// `normalise_academic_year`: `20xx/20yy` con los dos años consecutivos.
pub fn normalizar_curso_academico(valor: &str) -> Result<String, ErrorFuente> {
    let (inicio, fin) = valor
        .trim()
        .split_once('/')
        .ok_or_else(|| ErrorFuente::nuevo("academic_year debe tener el formato 2025/2026"))?;
    let inicio_numero = anio_de_cuatro_cifras(inicio)
        .ok_or_else(|| ErrorFuente::nuevo("academic_year debe tener el formato 2025/2026"))?;
    let fin_numero = anio_de_cuatro_cifras(fin)
        .ok_or_else(|| ErrorFuente::nuevo("academic_year debe tener el formato 2025/2026"))?;
    if fin_numero != inicio_numero + 1 {
        return Err(ErrorFuente::nuevo(
            "academic_year debe contener dos años consecutivos",
        ));
    }
    Ok(format!("{inicio_numero}/{fin_numero}"))
}

/// Un año `20xx` escrito con exactamente cuatro cifras.
fn anio_de_cuatro_cifras(texto: &str) -> Option<u32> {
    let bytes = texto.as_bytes();
    if bytes.len() != 4 || !bytes.iter().all(u8::is_ascii_digit) || !texto.starts_with("20") {
        return None;
    }
    texto.parse::<u32>().ok()
}

/// `extract_academic_year`: el primer curso consecutivo incrustado en alguno de los textos.
///
/// El patrón del oráculo es `(?<!\d)(20\d{2})\s*[/\-]\s*(20)?(\d{2})(?!\d)`; se recorre el texto
/// con las mismas alternativas y el mismo retroceso.
#[must_use]
pub fn extraer_curso_academico(valores: &[&str]) -> Option<String> {
    valores
        .iter()
        .find_map(|valor| buscar_curso_academico(valor))
        .map(|(inicio, fin)| format!("{inicio}/{fin}"))
}

fn buscar_curso_academico(texto: &str) -> Option<(u32, u32)> {
    let crudo = texto.as_bytes();
    for posicion in 0..crudo.len() {
        if posicion > 0 && crudo[posicion - 1].is_ascii_digit() {
            continue;
        }
        let Some(inicio) = anio_de_cuatro_cifras_en(texto, posicion) else {
            continue;
        };
        let tras_inicio = saltar_huecos(texto, posicion + 4);
        if !matches!(crudo.get(tras_inicio), Some(b'/' | b'-')) {
            continue;
        }
        let tras_separador = saltar_huecos(texto, tras_inicio + 1);
        // `(20)?(\d{2})`: primero se intenta con el prefijo y, si el año no encaja o el borde
        // no está limpio, se retrocede a las dos cifras sueltas.
        for con_prefijo in [true, false] {
            let Some(fin) = anio_corto_en(crudo, tras_separador, con_prefijo) else {
                continue;
            };
            if fin == inicio + 1 {
                return Some((inicio, fin));
            }
        }
    }
    None
}

/// `\s` del oráculo: los huecos de texto que pueden ir alrededor del separador.
fn saltar_huecos(texto: &str, desde: usize) -> usize {
    let mut indice = desde;
    for caracter in texto[desde..].chars() {
        if !caracter.is_whitespace() {
            break;
        }
        indice += caracter.len_utf8();
    }
    indice
}

/// Cuatro cifras que empiezan por `20` en esa posición del texto.
fn anio_de_cuatro_cifras_en(texto: &str, posicion: usize) -> Option<u32> {
    let trozo = texto.get(posicion..posicion + 4)?;
    anio_de_cuatro_cifras(trozo)
}

/// El año final `20yy` (con prefijo) o `yy` (sin él), y el borde posterior limpio.
fn anio_corto_en(crudo: &[u8], posicion: usize, con_prefijo: bool) -> Option<u32> {
    let cifras = if con_prefijo { 4 } else { 2 };
    let tras = posicion.checked_add(cifras)?;
    if tras > crudo.len() || (tras < crudo.len() && crudo[tras].is_ascii_digit()) {
        return None;
    }
    let trozo = &crudo[posicion..tras];
    if !trozo.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if con_prefijo && !trozo.starts_with(b"20") {
        return None;
    }
    let valor: u32 = std::str::from_utf8(trozo).ok()?.parse().ok()?;
    Some(if con_prefijo { valor } else { 2000 + valor })
}

/// Un perfil institucional de titulación para los exámenes oficiales.
///
/// Es metadato: la USC no publica una clave ajena entre el identificador del plan y el del
/// calendario, así que los dos números se guardan explícitos y se validan en ejecución contra
/// títulos exactos de asignatura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerfilExamenTitulacion {
    /// La clave con la que se indexa el perfil.
    pub clave: &'static str,
    /// El nombre de la titulación.
    pub nombre: &'static str,
    /// El plan de estudios oficial.
    pub url_del_plan: &'static str,
    /// El identificador del plan en el catálogo.
    pub id_catalogo_del_plan: u32,
    /// El identificador del plan en el calendario de exámenes.
    pub id_plan_del_calendario: u32,
    /// Los calendarios oficiales en los que aparece.
    pub urls_del_calendario: &'static [&'static str],
    /// Cómo se declara el cruce.
    pub metodo_de_cruce: &'static str,
}

impl PerfilExamenTitulacion {
    /// `DegreeExamProfile.public_dict`, que en el oráculo es un `asdict`.
    #[must_use]
    pub fn public_dict(&self) -> Value {
        json!({
            "key": self.clave,
            "name": self.nombre,
            "study_plan_url": self.url_del_plan,
            "study_plan_catalog_id": self.id_catalogo_del_plan,
            "calendar_plan_id": self.id_plan_del_calendario,
            "calendar_urls": self.urls_del_calendario,
            "crosswalk_method": self.metodo_de_cruce,
        })
    }
}

/// `DEGREE_EXAM_PROFILES`: los perfiles, en el orden del oráculo.
pub const PERFILES_EXAMEN: [PerfilExamenTitulacion; 2] = [
    PerfilExamenTitulacion {
        clave: "double_degree_current",
        nombre: "Dobre Grao en Enxeñaría Informática e en Matemáticas",
        url_del_plan: concat!(
            "https://www.usc.gal/gl/estudos/graos/enxenaria-arquitectura/",
            "dobre-grao-enxenaria-informatica-matematicas-0"
        ),
        id_catalogo_del_plan: 20_872,
        id_plan_del_calendario: 19_955,
        urls_del_calendario: &URLS_CALENDARIO_OFICIAL,
        metodo_de_cruce: METODO_DE_CRUCE,
    },
    PerfilExamenTitulacion {
        clave: "double_degree_second_edition",
        nombre: "Dobre Grao en Enxeñaría Informática e en Matemáticas (2ª edición)",
        url_del_plan: concat!(
            "https://www.usc.gal/gl/estudos/graos/enxenaria-arquitectura/",
            "dobre-grao-enxenaria-informatica-matematicas-2a-edicion"
        ),
        id_catalogo_del_plan: 18_399,
        id_plan_del_calendario: 17_573,
        urls_del_calendario: &URLS_CALENDARIO_OFICIAL,
        metodo_de_cruce: METODO_DE_CRUCE,
    },
];

/// El perfil de una clave, o nada si la clave no es oficial.
#[must_use]
pub fn perfil_examen(clave: &str) -> Option<&'static PerfilExamenTitulacion> {
    PERFILES_EXAMEN.iter().find(|perfil| perfil.clave == clave)
}

/// El diccionario de perfiles indexado por clave, como el `DEGREE_EXAM_PROFILES` del oráculo.
#[must_use]
pub fn perfiles_examen_indexados() -> BTreeMap<&'static str, &'static PerfilExamenTitulacion> {
    PERFILES_EXAMEN
        .iter()
        .map(|perfil| (perfil.clave, perfil))
        .collect()
}

/// `list_official_exam_degrees`: los perfiles oficiales de titulación, en JSON.
#[must_use]
pub fn list_official_exam_degrees() -> Value {
    Value::Array(
        PERFILES_EXAMEN
            .iter()
            .map(PerfilExamenTitulacion::public_dict)
            .collect(),
    )
}
