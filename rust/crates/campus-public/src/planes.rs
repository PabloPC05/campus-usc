//! Planes de estudio públicos: el fragmento `#study-plan-by-course` y la página de titulación.
//!
//! Port de `campus_usc_core.study_plans` sin la mitad que descarga: `parse_study_plan_html`,
//! `parse_study_plan_page_html`, `extract_study_plan_insert`, `study_plan_academic_year` y los
//! validadores de URL, texto, curso y semestre. El cliente, `httpx`, la caché y la concurrencia
//! se quedan fuera: la costura de red es de otra línea.
//!
//! Dos piezas del oráculo no se pueden escribir con el DOM de [`crate::html`] tal cual:
//!
//! - `find_next_sibling()` —la lista de especificaciones tiene que ser el hermano siguiente del
//!   título— y `find_parent("usc-accordion-item")` —el bloque que da el curso—. El DOM solo
//!   expone descendientes, así que aquí se construye el índice de padres y hermanos que falta
//!   sobre el árbol ya analizado, sin tocar `html.rs` (que es de otra línea). El índice devuelve
//!   el hermano siguiente real, no el siguiente nodo en orden de documento;
//! - `node.string` como respaldo de `get_text` no llega a usarse: aquí no hay `TemplateString`
//!   de Vue, y con el texto vacío el respaldo también lo estaría.
//!
//! El curso y el semestre se leen, nunca se adivinan: si la cabecera del bloque no dice un
//! número del 1 al 12, o la celda no dice un semestre conocido, el campo queda nulo.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::catalogo::{
    ErrorFuente, desescapar_ruta, limpiar_texto, normalizar_codigo_asignatura,
    separador_codificado, tiene_caracter_de_control,
};
use crate::html::{Documento, Nodo};
use crate::url;

/// Las raíces de las páginas de estudios, en los tres idiomas del sitio.
const RAICES_DE_ESTUDIOS: [&str; 3] = ["/gl/estudos", "/es/estudios", "/en/studies"];

/// Los idiomas en los que la web sirve sus rutas.
const IDIOMAS: [&str; 3] = ["gl", "es", "en"];

/// Los sufijos que acompañan al número de curso en la cabecera de un bloque.
const SUFIJOS_DE_CURSO: [&str; 13] = [
    "º", "ª", "o", "ro", "do", "er", "to", "vo", "no", "th", "st", "nd", "rd",
];

/// Las palabras que nombran un curso en la cabecera de un bloque.
const NOMBRES_DE_CURSO: [&str; 3] = ["curso", "course", "year"];

/// Cómo se escribe el primer semestre en los planes.
const SEMESTRE_UNO: [&str; 5] = [
    "primeiro semestre",
    "primer semestre",
    "first semester",
    "1º semestre",
    "1o semestre",
];

/// Cómo se escribe el segundo semestre en los planes.
const SEMESTRE_DOS: [&str; 4] = [
    "segundo semestre",
    "second semester",
    "2º semestre",
    "2o semestre",
];

/// El tope de materias que el oráculo acepta en un fragmento de plan.
const MAXIMO_DE_MATERIAS: usize = 2_000;

/// Qué clase de ruta pública de estudios es una URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoRuta {
    /// Una página de estudios (`/gl/estudos/...`).
    Pagina,
    /// El endpoint AJAX `study-plan-by-course`.
    Ajax,
    /// La ficha de una asignatura, que es también una página de estudios.
    Ficha,
}

// --- validadores ---------------------------------------------------------------------------

/// `_validate_academic_year`: `20xx/20yy` con los dos años consecutivos, tal cual se escribe.
pub fn validar_curso_academico(valor: &str) -> Result<String, ErrorFuente> {
    let mensaje = "academic_year debe tener el formato consecutivo 2025/2026";
    let (inicio, fin) = valor
        .split_once('/')
        .ok_or_else(|| ErrorFuente::nuevo(mensaje))?;
    let (Some(inicio_numero), Some(fin_numero)) = (anio_consecutivo(inicio), anio_consecutivo(fin))
    else {
        return Err(ErrorFuente::nuevo(mensaje));
    };
    if fin_numero != inicio_numero + 1 {
        return Err(ErrorFuente::nuevo(mensaje));
    }
    Ok(valor.to_owned())
}

/// Un año `20xx` de cuatro cifras.
fn anio_consecutivo(texto: &str) -> Option<u32> {
    let bytes = texto.as_bytes();
    if bytes.len() != 4 || !bytes.starts_with(b"20") || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    texto.parse().ok()
}

/// `_safe_path` de los planes: la ruta desescapada de una URL que la política permite.
pub fn ruta_segura_estudios(url: &str) -> Result<String, ErrorFuente> {
    url::validar(url, false).map_err(|error| ErrorFuente::nuevo(error.to_string()))?;
    if !matches!(url::host(url).as_str(), "www.usc.gal" | "usc.gal") {
        return Err(ErrorFuente::nuevo(
            "Host no permitido para planes de estudios públicos",
        ));
    }
    let partes = url::partir(url);
    let ruta = desescapar_ruta(&partes.ruta);
    if !partes.consulta.is_empty()
        || url
            .split_once('#')
            .is_some_and(|(_, fragmento)| !fragmento.is_empty())
        || tiene_caracter_de_control(&ruta)
        || ruta.contains('\\')
        || separador_codificado(&partes.ruta)
        || ruta
            .split('/')
            .any(|segmento| segmento == "." || segmento == "..")
    {
        return Err(ErrorFuente::nuevo(
            "URL USC no permitida para planes de estudios públicos",
        ));
    }
    Ok(ruta)
}

/// `_AJAX_PATH`: `/gl|es|en/course/<n>/study-plan-by-course/<n>`.
#[must_use]
pub fn es_ruta_ajax(ruta: &str) -> bool {
    let Some(resto) = idioma_y_resto(ruta) else {
        return false;
    };
    let Some(resto) = resto.strip_prefix("course/") else {
        return false;
    };
    let Some((curso, resto)) = resto.split_once('/') else {
        return false;
    };
    let Some(resto) = resto.strip_prefix("study-plan-by-course/") else {
        return false;
    };
    let plan = resto.strip_suffix('/').unwrap_or(resto);
    es_serie_de_digitos(curso) && es_serie_de_digitos(plan)
}

/// `_STUDIES_PATH`: `/gl|es|en/(estudos|estudios|studies)` y al menos un segmento más.
#[must_use]
pub fn es_ruta_de_estudios(ruta: &str) -> bool {
    let resto = RAICES_DE_ESTUDIOS
        .iter()
        .find_map(|raiz| ruta.strip_prefix(raiz))
        .filter(|resto| resto.starts_with('/'));
    let Some(resto) = resto else {
        return false;
    };
    let cuerpo = resto.strip_suffix('/').unwrap_or(resto);
    let mut segmentos = cuerpo.split('/');
    // El primero es el hueco anterior a la primera barra.
    if segmentos.next() != Some("") {
        return false;
    }
    let mut cuantos = 0_usize;
    for segmento in segmentos {
        if segmento.is_empty() {
            return false;
        }
        cuantos += 1;
    }
    cuantos > 0
}

/// El idioma de la ruta y lo que queda tras `/<idioma>/`.
fn idioma_y_resto(ruta: &str) -> Option<&str> {
    IDIOMAS.iter().find_map(|idioma| {
        ruta.strip_prefix('/')?
            .strip_prefix(*idioma)?
            .strip_prefix('/')
    })
}

fn es_serie_de_digitos(texto: &str) -> bool {
    !texto.is_empty() && texto.bytes().all(|byte| byte.is_ascii_digit())
}

/// `_validated_ajax_or_page`: qué clase de ruta es, o por qué no vale.
pub fn clasificar_url_estudios(url: &str) -> Result<TipoRuta, ErrorFuente> {
    let ruta = ruta_segura_estudios(url)?;
    if es_ruta_ajax(&ruta) {
        return Ok(TipoRuta::Ajax);
    }
    if es_ruta_de_estudios(&ruta) {
        return Ok(TipoRuta::Pagina);
    }
    Err(ErrorFuente::nuevo(
        "La URL no es una página o endpoint oficial de plan USC",
    ))
}

/// `_validated_url`: la URL pasa el filtro de la clase pedida y se devuelve tal cual.
pub fn url_estudios_validada(url: &str, tipo: TipoRuta) -> Result<String, ErrorFuente> {
    let ruta = ruta_segura_estudios(url)?;
    let vale = if tipo == TipoRuta::Ajax {
        es_ruta_ajax(&ruta)
    } else {
        es_ruta_de_estudios(&ruta)
    };
    if !vale {
        return Err(ErrorFuente::nuevo(
            "La URL no es una ruta pública de estudios USC permitida",
        ));
    }
    Ok(url.to_owned())
}

// --- asignaturas y planes ------------------------------------------------------------------

/// Una asignatura tal y como la lista un plan oficial.
///
/// `url_ficha` es el enlace impreso al lado del código exacto: nunca se fabrica a partir del
/// código ni del slug. Una asignatura que aparece en varios itinerarios acumula sus fichas en
/// `urls_ficha_alternativas`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsignaturaPlan {
    /// El código exacto, normalizado.
    pub codigo: String,
    /// El nombre impreso.
    pub nombre: String,
    /// La ficha principal.
    pub url_ficha: String,
    /// Las demás fichas oficiales de la misma asignatura.
    pub urls_ficha_alternativas: Vec<String>,
    /// El curso (1..12) del bloque que la contiene, si la cabecera lo dice.
    pub curso: Option<u32>,
    /// El semestre (1 o 2) de sus especificaciones, si lo dice.
    pub semestre: Option<u32>,
}

impl AsignaturaPlan {
    /// El alias que usan los llamantes que modelan un enlace como `url`.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url_ficha
    }

    /// Todas las fichas oficiales, la principal primero.
    #[must_use]
    pub fn urls_ficha(&self) -> Vec<&str> {
        let mut urls = Vec::with_capacity(1 + self.urls_ficha_alternativas.len());
        urls.push(self.url_ficha.as_str());
        urls.extend(self.urls_ficha_alternativas.iter().map(String::as_str));
        urls
    }

    /// La asignatura en JSON, con los nombres de campo del `StudyPlanSubject` del oráculo y
    /// `sheet_urls` como la propiedad que los agrupa.
    #[must_use]
    pub fn public_dict(&self) -> Value {
        json!({
            "code": self.codigo,
            "name": self.nombre,
            "sheet_url": self.url_ficha,
            "sheet_urls": self.urls_ficha(),
            "course_number": self.curso,
            "semester": self.semestre,
        })
    }
}

/// Una instantánea del plan: el año, el endpoint y las asignaturas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEstudios {
    /// El curso anunciado, si se conoce.
    pub curso_academico: Option<String>,
    /// El endpoint AJAX del que salió el fragmento.
    pub url_endpoint: String,
    /// La página desde la que se llegó al endpoint.
    pub url_fuente: String,
    /// Las asignaturas, en el orden del plan.
    pub asignaturas: Vec<AsignaturaPlan>,
}

impl PlanEstudios {
    /// El plan en JSON, con los nombres de campo del dataclass `StudyPlan`.
    #[must_use]
    pub fn public_dict(&self) -> Value {
        json!({
            "academic_year": self.curso_academico,
            "endpoint_url": self.url_endpoint,
            "source_url": self.url_fuente,
            "subjects": self
                .asignaturas
                .iter()
                .map(AsignaturaPlan::public_dict)
                .collect::<Vec<_>>(),
        })
    }
}

/// Una página de titulación con los endpoints de plan que anuncia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginaTitulacion {
    /// La URL de la página.
    pub url_fuente: String,
    /// El título impreso en el `h1`.
    pub titulo: String,
    /// Los endpoints `study-plan-by-course` que anuncia, sin repetir.
    pub urls_endpoint: Vec<String>,
}

impl PaginaTitulacion {
    /// La página en JSON, con los nombres de campo del dataclass `StudyDegreePage`.
    #[must_use]
    pub fn public_dict(&self) -> Value {
        json!({
            "source_url": self.url_fuente,
            "title": self.titulo,
            "endpoint_urls": self.urls_endpoint,
        })
    }
}

// --- navegación que `html.rs` no expone ----------------------------------------------------

/// Índice de padres y hermanos sobre un árbol ya analizado.
///
/// El oráculo navega con `find_parent` y `find_next_sibling`; el DOM de [`crate::html`] solo
/// expone descendientes. En vez de tocar `html.rs` —que es de otra línea—, aquí se construye
/// el índice que falta con las direcciones de los nodos, estables mientras vive el árbol. Las
/// dos consultas devuelven lo mismo que BeautifulSoup: el hermano es el del mismo padre, así
/// que el último hijo no tiene siguiente.
#[derive(Debug, Default)]
struct Arbol<'a> {
    nodos: HashMap<usize, &'a Nodo>,
    padres: HashMap<usize, usize>,
    hijos: HashMap<usize, Vec<&'a Nodo>>,
}

impl<'a> Arbol<'a> {
    fn nuevo(raiz: &'a Nodo) -> Self {
        let mut arbol = Self::default();
        arbol.registrar(raiz);
        arbol
    }

    fn registrar(&mut self, nodo: &'a Nodo) {
        let clave = clave_de(nodo);
        let hijos: Vec<&'a Nodo> = nodo.nodos().collect();
        self.nodos.insert(clave, nodo);
        for hijo in &hijos {
            self.padres.insert(clave_de(hijo), clave);
            self.registrar(hijo);
        }
        self.hijos.insert(clave, hijos);
    }

    fn padre(&self, nodo: &Nodo) -> Option<&'a Nodo> {
        let clave = *self.padres.get(&clave_de(nodo))?;
        self.nodos.get(&clave).copied()
    }

    /// `find_next_sibling()`: el siguiente nodo con el mismo padre.
    fn hermano_siguiente(&self, nodo: &Nodo) -> Option<&'a Nodo> {
        let padre = self.padre(nodo)?;
        let hijos = self.hijos.get(&clave_de(padre))?;
        let posicion = hijos.iter().position(|hijo| std::ptr::eq(*hijo, nodo))?;
        hijos.get(posicion + 1).copied()
    }

    /// `find_parent(etiqueta)`: el ancestro más cercano con esa etiqueta.
    fn ancestro(&self, nodo: &Nodo, etiqueta: &str) -> Option<&'a Nodo> {
        let mut actual = self.padre(nodo);
        while let Some(candidato) = actual {
            if candidato.etiqueta() == etiqueta {
                return Some(candidato);
            }
            actual = self.padre(candidato);
        }
        None
    }
}

fn clave_de(nodo: &Nodo) -> usize {
    std::ptr::from_ref(nodo) as usize
}

// --- lectura de una materia ----------------------------------------------------------------

/// Lo que la estructura del plan dice de una materia, antes de fusionar itinerarios.
#[derive(Debug)]
struct MateriaLeida {
    codigo: String,
    nombre: String,
    url_ficha: String,
    curso: Option<u32>,
    semestre: Option<u32>,
}

/// `_COURSE_HEADER`: el curso que anuncia la cabecera de un bloque, si lo anuncia.
///
/// El oráculo lo hace con una expresión regular con dos formas —`(\d{1,2}) sufijo?
/// (curso|course|year)` y `(curso|course|year) (\d{1,2})`— y alternativas que se prueban en
/// orden. Aquí se recorre el texto con el mismo retroceso, sin `regex` en el árbol de
/// dependencias.
#[must_use]
pub fn numero_de_curso(texto: &str) -> Option<u32> {
    let limpio = limpiar_texto(&texto.to_lowercase());
    let numero = numero_antes_del_curso(&limpio).or_else(|| numero_despues_del_curso(&limpio))?;
    (1..=12).contains(&numero).then_some(numero)
}

fn numero_antes_del_curso(texto: &str) -> Option<u32> {
    // `\d{1,2}` es codicioso: primero dos cifras y, si no cuadra, una.
    for cifras in [2_usize, 1] {
        let Some((digitos, resto)) = texto.split_at_checked(cifras) else {
            continue;
        };
        if !es_serie_de_digitos(digitos) {
            continue;
        }
        let Ok(numero) = digitos.parse::<u32>() else {
            continue;
        };
        let resto = resto.trim_start();
        for sufijo in SUFIJOS_DE_CURSO.iter().copied().chain(std::iter::once("")) {
            let Some(tras_sufijo) = resto.strip_prefix(sufijo) else {
                continue;
            };
            if NOMBRES_DE_CURSO.contains(&tras_sufijo.trim()) {
                return Some(numero);
            }
        }
    }
    None
}

fn numero_despues_del_curso(texto: &str) -> Option<u32> {
    for nombre in NOMBRES_DE_CURSO {
        let Some(resto) = texto.strip_prefix(nombre) else {
            continue;
        };
        let resto = resto.trim_start();
        if resto.is_empty() || resto.len() > 2 || !es_serie_de_digitos(resto) {
            continue;
        }
        if let Ok(numero) = resto.parse::<u32>() {
            return Some(numero);
        }
    }
    None
}

/// `_plan_course_number`: el curso del bloque `usc-accordion-item` que envuelve al título.
fn numero_de_curso_de_bloque(arbol: &Arbol<'_>, titulo: &Nodo) -> Option<u32> {
    let bloque = arbol.ancestro(titulo, "usc-accordion-item")?;
    let cabecera = bloque.descendientes().first().copied()?;
    // Si la cabecera ya contiene el título del bloque, no es una cabecera de curso.
    if !cabecera
        .todos_con_clase(&["h3"], "at-title", false)
        .is_empty()
    {
        return None;
    }
    numero_de_curso(&limpiar_texto(&cabecera.texto(" ", true)))
}

/// `_plan_semester`: el semestre que dice alguna celda de las especificaciones.
fn semestre_de_especificaciones(celdas: &[&Nodo]) -> Option<u32> {
    for celda in celdas.iter().skip(1) {
        let texto = caseless::default_case_fold_str(&limpiar_texto(&celda.texto(" ", true)));
        if SEMESTRE_UNO.contains(&texto.as_str()) {
            return Some(1);
        }
        if SEMESTRE_DOS.contains(&texto.as_str()) {
            return Some(2);
        }
    }
    None
}

/// Lee una materia del par `h3.at-title` + `ul.academic-subject-specs-list`.
fn leer_materia(
    arbol: &Arbol<'_>,
    titulo: &Nodo,
    url_fuente: &str,
) -> Result<MateriaLeida, ErrorFuente> {
    let enlaces: Vec<&Nodo> = titulo
        .todos(&["a"], true)
        .into_iter()
        .filter(|enlace| enlace.atributo("href").is_some())
        .collect();
    if enlaces.len() != 1 {
        return Err(ErrorFuente::nuevo(
            "Título de materia sin un único enlace oficial",
        ));
    }
    let enlace = enlaces[0];
    let nombre = limpiar_texto(&enlace.texto(" ", true));
    if nombre.is_empty() || nombre.chars().count() > 500 {
        return Err(ErrorFuente::nuevo(
            "Nombre de materia ausente o demasiado largo",
        ));
    }
    let especificaciones = arbol
        .hermano_siguiente(titulo)
        .filter(|nodo| nodo.etiqueta() == "ul" && nodo.tiene_clase("academic-subject-specs-list"));
    let Some(especificaciones) = especificaciones else {
        return Err(ErrorFuente::nuevo(
            "Materia sin lista de especificaciones adyacente",
        ));
    };
    let celdas = especificaciones.todos(&["li"], true);
    let Some(primera) = celdas.first() else {
        return Err(ErrorFuente::nuevo("Materia sin código académico"));
    };
    let crudo = limpiar_texto(&primera.texto(" ", true));
    let codigo = normalizar_codigo_asignatura(&crudo).map_err(|_| {
        ErrorFuente::nuevo(
            "Código de materia no coincide con G seguido de 7 cifras y sufijo opcional",
        )
    })?;
    let url_ficha = url::resolver(url_fuente, enlace.atributo("href").unwrap_or_default());
    let url_ficha = url_estudios_validada(&url_ficha, TipoRuta::Ficha)?;
    Ok(MateriaLeida {
        codigo,
        nombre,
        url_ficha,
        curso: numero_de_curso_de_bloque(arbol, titulo),
        semestre: semestre_de_especificaciones(&celdas),
    })
}

/// `parse_study_plan_html`: las asignaturas del fragmento, en el orden del plan.
///
/// Exige la relación del marcado actual de Drupal —título con su único enlace y, justo
/// detrás, la lista de especificaciones— y rechaza duplicados ambiguos y cambios de esquema.
/// Ningún código se recupera del slug de la URL.
pub fn parsear_plan_estudios(
    html: &str,
    url_fuente: &str,
    curso_academico: Option<&str>,
) -> Result<Vec<AsignaturaPlan>, ErrorFuente> {
    let ruta = ruta_segura_estudios(url_fuente)?;
    if !es_ruta_ajax(&ruta) && !es_ruta_de_estudios(&ruta) {
        return Err(ErrorFuente::nuevo(
            "La fuente del fragmento no es una ruta pública de estudios USC",
        ));
    }
    if let Some(curso) = curso_academico {
        validar_curso_academico(curso)?;
    }
    let documento = Documento::analizar(html);
    let contenedor = documento
        .seleccionar("#study-plan-by-course")
        .first()
        .copied()
        .ok_or_else(|| {
            ErrorFuente::nuevo("El fragmento del plan no contiene #study-plan-by-course")
        })?;
    let arbol = Arbol::nuevo(documento.raiz());
    let titulos = contenedor.seleccionar("h3.at-title");
    if titulos.is_empty() || titulos.len() > MAXIMO_DE_MATERIAS {
        return Err(ErrorFuente::nuevo(
            "El plan no contiene un número válido de materias",
        ));
    }
    let mut asignaturas: Vec<AsignaturaPlan> = Vec::new();
    let mut posiciones: HashMap<String, usize> = HashMap::new();
    let mut duenyos_de_ficha: HashMap<String, String> = HashMap::new();
    for titulo in &titulos {
        let materia = leer_materia(&arbol, titulo, url_fuente)?;
        let Some(posicion) = posiciones.get(&materia.codigo).copied() else {
            if let Some(duenyo) = duenyos_de_ficha.get(&materia.url_ficha)
                && duenyo != &materia.codigo
            {
                return Err(ErrorFuente::nuevo(
                    "Una ficha aparece asociada a varios códigos",
                ));
            }
            posiciones.insert(materia.codigo.clone(), asignaturas.len());
            duenyos_de_ficha.insert(materia.url_ficha.clone(), materia.codigo.clone());
            asignaturas.push(AsignaturaPlan {
                codigo: materia.codigo,
                nombre: materia.nombre,
                url_ficha: materia.url_ficha,
                urls_ficha_alternativas: Vec::new(),
                curso: materia.curso,
                semestre: materia.semestre,
            });
            continue;
        };
        let existente = &mut asignaturas[posicion];
        if materia.nombre != existente.nombre {
            return Err(ErrorFuente::nuevo(format!(
                "El plan asigna títulos contradictorios al código {}",
                materia.codigo
            )));
        }
        if let Some(duenyo) = duenyos_de_ficha.get(&materia.url_ficha)
            && duenyo != &materia.codigo
        {
            return Err(ErrorFuente::nuevo(
                "Una ficha aparece asociada a varios códigos",
            ));
        }
        if !existente.urls_ficha().contains(&materia.url_ficha.as_str()) {
            existente
                .urls_ficha_alternativas
                .push(materia.url_ficha.clone());
            duenyos_de_ficha.insert(materia.url_ficha, materia.codigo);
        }
    }
    Ok(asignaturas)
}

/// `parse_study_plan_page_html`: el título de la página y los endpoints que anuncia.
pub fn parsear_pagina_titulacion(
    html: &str,
    url_fuente: &str,
) -> Result<PaginaTitulacion, ErrorFuente> {
    url_estudios_validada(url_fuente, TipoRuta::Pagina)?;
    let documento = Documento::analizar(html);
    let cabecera = documento
        .buscar("h1")
        .ok_or_else(|| ErrorFuente::nuevo("Página de titulación sin título"))?;
    let titulo = limpiar_texto(&cabecera.texto(" ", true));
    if titulo.is_empty() || titulo.chars().count() > 500 {
        return Err(ErrorFuente::nuevo(
            "Título de titulación ausente o demasiado largo",
        ));
    }
    let mut urls_endpoint: Vec<String> = Vec::new();
    for enlace in documento.seleccionar("a[href]") {
        let candidato = url::resolver(url_fuente, enlace.atributo("href").unwrap_or_default());
        let Ok(tipo) = clasificar_url_estudios(&candidato) else {
            continue;
        };
        if tipo == TipoRuta::Ajax && !urls_endpoint.contains(&candidato) {
            urls_endpoint.push(candidato);
            if urls_endpoint.len() > 20 {
                return Err(ErrorFuente::nuevo(
                    "La página anuncia demasiados endpoints de planes",
                ));
            }
        }
    }
    Ok(PaginaTitulacion {
        url_fuente: url_fuente.to_owned(),
        titulo,
        urls_endpoint,
    })
}

// --- respuestas AJAX de Drupal ------------------------------------------------------------

/// `_decode_json`: los comandos de Drupal, o el error de siempre.
fn decodificar_json(payload: &str) -> Result<Vec<Value>, ErrorFuente> {
    let valor: Value = serde_json::from_str(payload)
        .map_err(|_| ErrorFuente::nuevo("La respuesta AJAX del plan no es JSON válido"))?;
    match valor {
        Value::Array(comandos) => Ok(comandos),
        _ => Err(ErrorFuente::nuevo(
            "La respuesta AJAX del plan no es una lista",
        )),
    }
}

/// `extract_study_plan_insert`: exactamente la orden `#study-plan-by-course` de Drupal.
pub fn extraer_insercion_plan(payload: &str) -> Result<String, ErrorFuente> {
    let comandos = decodificar_json(payload)?;
    if comandos.len() > 64 {
        return Err(ErrorFuente::nuevo(
            "La respuesta AJAX contiene demasiados comandos",
        ));
    }
    let mut inserciones: Vec<String> = Vec::new();
    for comando in &comandos {
        let Value::Object(campos) = comando else {
            continue;
        };
        let es_insercion = campos.get("command").and_then(Value::as_str) == Some("insert")
            && campos.get("method").and_then(Value::as_str) == Some("replaceWith")
            && campos.get("selector").and_then(Value::as_str) == Some("#study-plan-by-course");
        if !es_insercion {
            continue;
        }
        if let Some(Value::String(datos)) = campos.get("data") {
            inserciones.push(datos.clone());
        }
    }
    if inserciones.len() != 1 {
        return Err(ErrorFuente::nuevo(
            "La respuesta AJAX no contiene una única inserción del plan de estudios",
        ));
    }
    let fragmento = inserciones.remove(0);
    if fragmento.len() > 5_000_000 {
        return Err(ErrorFuente::nuevo(
            "El fragmento HTML del plan es demasiado grande",
        ));
    }
    Ok(fragmento)
}

/// `study_plan_academic_year`: el curso que declara Drupal, rechazando contradicciones.
pub fn curso_academico_del_plan(payload: &str) -> Result<Option<String>, ErrorFuente> {
    let comandos = decodificar_json(payload)?;
    let mut anios: Vec<String> = Vec::new();
    for comando in &comandos {
        let Value::Object(campos) = comando else {
            continue;
        };
        if campos.get("command").and_then(Value::as_str) != Some("UpdateAcademicCourse") {
            continue;
        }
        if campos.get("selector").and_then(Value::as_str) != Some("study-plan-by-course") {
            continue;
        }
        let valor = limpiar_texto(&texto_de_valor(campos.get("value")));
        let Some(curso) = buscar_curso_en_texto(&valor) else {
            return Err(ErrorFuente::nuevo(
                "Drupal devolvió un curso académico no válido",
            ));
        };
        let curso = validar_curso_academico(curso)?;
        if !anios.contains(&curso) {
            anios.push(curso);
        }
    }
    if anios.len() > 1 {
        return Err(ErrorFuente::nuevo(
            "Drupal devolvió varios cursos académicos distintos",
        ));
    }
    Ok(anios.into_iter().next())
}

/// `str(command.get("value", ""))`, para los valores que Drupal escribe.
///
/// Solo se convierte lo que el oráculo usa de verdad —texto y número—; un objeto o una lista
/// quedan como texto vacío. El otro camino del oráculo (`str(["2026/2027"])`) sí encontraría el
/// año dentro de la lista, y es la única divergencia conocida de esta función.
fn texto_de_valor(valor: Option<&Value>) -> String {
    match valor {
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Number(numero)) => numero.to_string(),
        Some(Value::Bool(cierto)) => (*cierto).to_string(),
        Some(Value::Null | Value::Array(_) | Value::Object(_)) | None => String::new(),
    }
}

/// `re.search(r"20\d{2}/20\d{2}", valor)`: el primer curso escrito en el texto.
fn buscar_curso_en_texto(texto: &str) -> Option<&str> {
    let crudo = texto.as_bytes();
    for inicio in 0..crudo.len() {
        let Some(fin) = inicio.checked_add(9).filter(|fin| *fin <= crudo.len()) else {
            continue;
        };
        if es_curso_de_nueve_bytes(&crudo[inicio..fin]) {
            return Some(&texto[inicio..fin]);
        }
    }
    None
}

/// `20\d{2}/20\d{2}` sobre nueve bytes ASCII.
fn es_curso_de_nueve_bytes(trozo: &[u8]) -> bool {
    trozo.starts_with(b"20")
        && trozo[2].is_ascii_digit()
        && trozo[3].is_ascii_digit()
        && trozo[4] == b'/'
        && trozo[5] == b'2'
        && trozo[6] == b'0'
        && trozo[7].is_ascii_digit()
        && trozo[8].is_ascii_digit()
}
