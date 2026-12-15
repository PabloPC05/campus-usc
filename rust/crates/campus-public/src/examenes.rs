//! El calendario oficial de exámenes: lo que cuelga de `usc.gal` sin sesión.
//!
//! Port de `campus_usc_core.exam_calendar` (la parte sin red) y de las piezas puras de
//! `campus_usc_core.official_exams`, que son las que convierten una llamada del calendario o de
//! la ficha de la materia en el JSON público que consume la CLI.
//!
//! Lo que hay aquí:
//!
//! - [`parsear_calendario`]: el acordeón de materias con su tabla de convocatorias, con
//!   `rowspan`/`colspan`, filtro por plan (`is-type-NNNNN`) y por nombre exacto;
//! - [`parsear_ficha`]: la ficha de una materia (título, curso, convocatoria, código explícito y
//!   la tabla de exámenes dentro de la plantilla de Vue);
//! - [`descifrar_endpoint`], [`extraer_inserto`] y [`curso_ajax`]: la página canónica del centro
//!   y la respuesta de Drupal, sin tocar la red;
//! - [`validar_url_calendario`] y [`validar_url_ficha`]: qué URL es de qué tipo;
//! - [`serializar_llamadas`], [`llamadas_de_ficha`], [`firma_llamadas`], [`fusionar_llamadas`],
//!   [`sin_llamadas_duplicadas`], [`combinar_resultados`] y [`planes_anteriores`]: la parte pura
//!   de `official_exams`.
//!
//! Lo que **no** hay, porque no es puro: `UscExamCalendarClient` (`fetch_calendar`,
//! `fetch_subject_sheet`), `_fill_from_subject_sheets`, `_load_calendars`, `_resolve_candidate`,
//! `_sheet_candidate`, `_combine_sheet_candidates`, `fetch_official_exam_dates` y todo lo que
//! toca la caché de disco o pide algo por HTTP. Los fixtures son sintéticos: las pruebas no
//! demuestran nada sobre la web real de la USC.

use std::collections::BTreeMap;

use campus_core::madrid;
use serde_json::{Value, json};

use crate::html::{Documento, Hijo, Nodo};
use crate::texto;
use crate::url;

// --- errores ------------------------------------------------------------------------------

/// Qué clase de fallo, con los nombres de las excepciones del oráculo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoError {
    /// `ExamCalendarParseError`: la página no tiene la forma esperada.
    Esquema,
    /// `UnsafeUrlError`: la URL no es de la USC o no es del tipo pedido.
    Url,
    /// `ValueError`: un argumento no válido.
    Valor,
    /// `ExamCalendarError`: un fallo de la fuente que no es de esquema.
    Calendario,
}

/// Por qué no se pudo leer una página pública, con el mensaje del oráculo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorFuente {
    tipo: TipoError,
    mensaje: String,
}

impl ErrorFuente {
    /// Un error sin clasificar, que cuenta como fallo de la fuente.
    #[must_use]
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self::de_tipo(TipoError::Calendario, mensaje)
    }

    /// Un error de la clase indicada.
    #[must_use]
    pub fn de_tipo(tipo: TipoError, mensaje: impl Into<String>) -> Self {
        Self {
            tipo,
            mensaje: mensaje.into(),
        }
    }

    /// La clase del fallo.
    #[must_use]
    pub fn tipo(&self) -> TipoError {
        self.tipo
    }

    /// El mensaje, sin adornos.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.mensaje
    }
}

impl std::fmt::Display for ErrorFuente {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.mensaje)
    }
}

impl std::error::Error for ErrorFuente {}

fn error_de_esquema(mensaje: impl Into<String>) -> ErrorFuente {
    ErrorFuente::de_tipo(TipoError::Esquema, mensaje)
}

fn error_de_url(mensaje: impl Into<String>) -> ErrorFuente {
    ErrorFuente::de_tipo(TipoError::Url, mensaje)
}

fn error_de_valor(mensaje: impl Into<String>) -> ErrorFuente {
    ErrorFuente::de_tipo(TipoError::Valor, mensaje)
}

fn error_de_fuente(mensaje: impl Into<String>) -> ErrorFuente {
    ErrorFuente::de_tipo(TipoError::Calendario, mensaje)
}

// --- tipos públicos -----------------------------------------------------------------------

/// Una convocatoria de una materia en el calendario del centro (`ExamCall`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlamadaExamen {
    /// Cuadrimestre tal y como lo escribe la USC («1º semestre»).
    pub semestre: String,
    /// Oportunidad tal y como la escribe la USC («1ª Oportunidade»).
    pub oportunidad: String,
    /// Fecha y hora de inicio, literal («15.12.2025 - 09:30»).
    pub fecha_hora: String,
    /// Aulas, en el orden en que aparecen y sin repetir.
    pub aulas: Vec<String>,
    /// Grupos, en el orden en que aparecen y sin repetir.
    pub grupos: Vec<String>,
}

impl LlamadaExamen {
    /// El `public_dict` del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "semester": self.semestre,
            "opportunity": self.oportunidad,
            "date_time": self.fecha_hora,
            "rooms": self.aulas,
            "groups": self.grupos,
        })
    }
}

/// Una materia del calendario con todas sus convocatorias (`ExamSubject`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MateriaExamen {
    /// El plan de estudios al que la materia pertenece (`is-type-<plan_id>`).
    pub plan_id: i64,
    /// El nombre tal y como lo imprime la USC.
    pub nombre: String,
    /// Las convocatorias, en el orden de la tabla.
    pub llamadas: Vec<LlamadaExamen>,
}

impl MateriaExamen {
    /// El `public_dict` del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "plan_id": self.plan_id,
            "name": self.nombre,
            "calls": self.llamadas.iter().map(LlamadaExamen::a_json).collect::<Vec<_>>(),
        })
    }
}

/// Un calendario ya leído (`ExamCalendar`), sin la caché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarioExamenes {
    /// El curso que declaró Drupal, si lo declaró.
    pub curso: Option<String>,
    /// El endpoint AJAX del que salió el fragmento.
    pub url_endpoint: String,
    /// Las materias, ya filtradas si se pidió filtrar.
    pub materias: Vec<MateriaExamen>,
}

impl CalendarioExamenes {
    /// El `public_dict` del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "academic_year": self.curso,
            "endpoint_url": self.url_endpoint,
            "subjects": self.materias.iter().map(MateriaExamen::a_json).collect::<Vec<_>>(),
        })
    }
}

/// Una franja de examen impresa en la ficha de la materia (`SubjectExamSlot`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FranjaExamen {
    /// La fecha tal y como la imprime la ficha («15.12.2025 09:30-12:30»).
    pub fecha_hora: String,
    /// Las aulas, sin repetir.
    pub aulas: Vec<String>,
    /// Los grupos, sin repetir.
    pub grupos: Vec<String>,
}

impl FranjaExamen {
    /// El `public_dict` del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "date_time": self.fecha_hora,
            "rooms": self.aulas,
            "groups": self.grupos,
        })
    }
}

/// La ficha oficial de una materia (`SubjectSheet`), sin la caché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FichaAsignatura {
    /// La URL de la que se leyó.
    pub url_fuente: String,
    /// El título impreso.
    pub titulo: String,
    /// El curso académico de la etiqueta, si lo hay.
    pub curso: Option<String>,
    /// La convocatoria impresa («Primeiro semestre»), si la hay.
    pub semestre: Option<String>,
    /// Las franjas de examen, en el orden de la tabla.
    pub franjas: Vec<FranjaExamen>,
    /// El código explícito. Ausente es ausente: no se adivina desde el nombre ni la URL.
    pub codigo: Option<String>,
}

impl FichaAsignatura {
    /// El `public_dict` del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "source_url": self.url_fuente,
            "title": self.titulo,
            "academic_year": self.curso,
            "semester": self.semestre,
            "exam_slots": self.franjas.iter().map(FranjaExamen::a_json).collect::<Vec<_>>(),
            "code": self.codigo,
        })
    }
}

/// Qué es una URL de calendario: la página canónica del centro o el endpoint AJAX del curso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoRecurso {
    /// La página canónica de convocatorias del centro.
    Pagina,
    /// El endpoint que Drupal rellena por AJAX.
    Ajax,
}

// --- texto --------------------------------------------------------------------------------

/// `_clean_text`: los espacios colapsados a uno y sin los de los extremos.
#[must_use]
pub fn limpiar_texto(valor: &str) -> String {
    valor.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `_normalise_label`: plegado sin tildes y sin mayúsculas, sin espacios ni dos puntos alrededor.
///
/// El oráculo aplica `NFKD` después de `casefold`; [`texto::plegar`] pliega y descompone en el
/// otro orden. Para las etiquetas de estas tablas el resultado es el mismo, pero no es la misma
/// función: está anotado en el informe.
fn etiqueta_de_texto(valor: &str) -> String {
    texto::plegar(&limpiar_texto(valor))
        .trim_matches(|caracter| caracter == ' ' || caracter == ':')
        .to_owned()
}

/// `get_text(" ", strip=True)` con los tipos de cadena por defecto de BeautifulSoup: el texto
/// que cuelga de un `<template>`, `<script>` o `<style>` ajeno no cuenta.
fn texto_plano(nodo: &Nodo) -> String {
    if es_contenedor_de_cadena(nodo.etiqueta()) {
        return nodo.texto(" ", true);
    }
    let mut partes = Vec::new();
    acumular_texto_plano(nodo, &mut partes);
    partes.join(" ")
}

fn acumular_texto_plano(nodo: &Nodo, salida: &mut Vec<String>) {
    for hijo in nodo.hijos() {
        match hijo {
            Hijo::Texto(texto) => {
                let recortado = texto.trim();
                if !recortado.is_empty() {
                    salida.push(recortado.to_owned());
                }
            }
            Hijo::Nodo(interno) => {
                if !es_contenedor_de_cadena(interno.etiqueta()) {
                    acumular_texto_plano(interno, salida);
                }
            }
        }
    }
}

fn es_contenedor_de_cadena(etiqueta: &str) -> bool {
    matches!(etiqueta, "template" | "script" | "style")
}

/// `_rendered_text`: todo el texto, incluido el que cuelga de un `<template>`.
fn texto_renderizado(nodo: &Nodo) -> String {
    nodo.texto(" ", true)
}

/// El primer elemento con esa etiqueta en orden de documento, ya como texto plano.
fn etiqueta_de_nodo(nodo: &Nodo) -> String {
    etiqueta_de_texto(&texto_plano(nodo))
}

/// El padre de un nodo, buscándolo desde la raíz. `html` no guarda punteros al padre.
fn padre_de<'a>(raiz: &'a Nodo, objetivo: &Nodo) -> Option<&'a Nodo> {
    for hijo in raiz.nodos() {
        if std::ptr::eq(hijo, objetivo) {
            return Some(raiz);
        }
        if let Some(encontrado) = padre_de(hijo, objetivo) {
            return Some(encontrado);
        }
    }
    None
}

/// `find_next_sibling(etiqueta)`: el primer hermano posterior con esa etiqueta.
fn hermano_siguiente<'a>(raiz: &'a Nodo, objetivo: &Nodo, etiqueta: &str) -> Option<&'a Nodo> {
    let padre = padre_de(raiz, objetivo)?;
    let hijos: Vec<&Nodo> = padre.nodos().collect();
    let posicion = hijos
        .iter()
        .position(|hijo| std::ptr::eq(*hijo, objetivo))?;
    hijos
        .get(posicion + 1..)?
        .iter()
        .find(|hijo| hijo.etiqueta() == etiqueta)
        .copied()
}

/// `link.string`: la única cadena del nodo, si el subárbol entero se reduce a una.
fn cadena_unica(nodo: &Nodo) -> Option<String> {
    let hijos = nodo.hijos();
    if hijos.len() != 1 {
        return None;
    }
    match &hijos[0] {
        Hijo::Texto(texto) => Some(texto.clone()),
        Hijo::Nodo(interno) => cadena_unica(interno),
    }
}

/// Lo que Python considera falso: `None`, `False`, `0`, `""`, `[]` y `{}`.
fn es_falso(valor: &Value) -> bool {
    match valor {
        Value::Null => true,
        Value::Bool(falso) => !falso,
        Value::Number(numero) => numero.as_f64().is_some_and(|valor| valor == 0.0),
        Value::String(texto) => texto.is_empty(),
        Value::Array(elementos) => elementos.is_empty(),
        Value::Object(objeto) => objeto.is_empty(),
    }
}

// --- curso académico ----------------------------------------------------------------------

/// `_validate_academic_year`: «2025/2026», y el segundo año tiene que ser el siguiente.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Valor`] si el curso no tiene esa forma.
pub fn validar_curso(valor: &str) -> Result<String, ErrorFuente> {
    let Some((inicio, fin)) = anios_del_curso(valor) else {
        return Err(error_de_valor(
            "academic_year debe tener el formato consecutivo 2025/2026",
        ));
    };
    if fin != inicio + 1 {
        return Err(error_de_valor(
            "academic_year debe tener el formato consecutivo 2025/2026",
        ));
    }
    Ok(valor.to_owned())
}

/// Los dos años completos de un curso «20AA/20BB», o `None` si la cadena no tiene esa forma.
fn anios_del_curso(valor: &str) -> Option<(i64, i64)> {
    let bytes = valor.as_bytes();
    let forma = bytes.len() == 9
        && valor.starts_with("20")
        && bytes[2].is_ascii_digit()
        && bytes[3].is_ascii_digit()
        && bytes[4] == b'/'
        && valor[5..].starts_with("20")
        && bytes[7].is_ascii_digit()
        && bytes[8].is_ascii_digit();
    if !forma {
        return None;
    }
    Some((valor[..4].parse().ok()?, valor[5..].parse().ok()?))
}

// --- URLs ---------------------------------------------------------------------------------

/// `_validated_calendar_url`: qué tipo de recurso de calendario es esta URL.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Url`] si la URL no pasa la política de destinos o no es
/// una página o un endpoint de calendario de la USC.
pub fn validar_url_calendario(url: &str) -> Result<TipoRecurso, ErrorFuente> {
    let ruta = ruta_segura(url)?;
    if es_ruta_ajax(&ruta) {
        return Ok(TipoRecurso::Ajax);
    }
    if es_ruta_de_calendario(&ruta) {
        return Ok(TipoRecurso::Pagina);
    }
    Err(error_de_url(
        "La URL no es una página o endpoint oficial de calendario USC",
    ))
}

/// `_validated_subject_url`: comprueba que la URL es una ficha oficial de materia.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Url`] si la URL no pasa la política de destinos o no es
/// una ficha de materia.
pub fn validar_url_ficha(url: &str) -> Result<(), ErrorFuente> {
    let ruta = ruta_segura(url)?;
    if !es_ruta_de_ficha(&ruta) {
        return Err(error_de_url(
            "La URL no es una ficha oficial de materia USC",
        ));
    }
    Ok(())
}

/// `_safe_path`: la ruta ya desescapada, o el fallo de la política de destinos.
fn ruta_segura(url: &str) -> Result<String, ErrorFuente> {
    url::validar(url, false)
        .map_err(|error| ErrorFuente::de_tipo(TipoError::Url, error.to_string()))?;
    let partes = url::partir(url);
    let decodificada = desescapar(&partes.ruta);
    let sospechosa = !partes.consulta.is_empty()
        || tiene_fragmento(url)
        || decodificada
            .chars()
            .any(|caracter| caracter.is_control() || caracter == '\u{7f}')
        || decodificada.contains('\\')
        || tiene_separador_codificado(&partes.ruta)
        || decodificada
            .split('/')
            .any(|segmento| segmento == "." || segmento == "..");
    if sospechosa {
        return Err(error_de_url(
            "URL USC no permitida para calendarios públicos",
        ));
    }
    Ok(decodificada)
}

/// `urllib.parse.unquote`: los `%XX` a bytes, leídos como UTF-8 con reemplazo.
fn desescapar(texto: &str) -> String {
    if !texto.contains('%') {
        return texto.to_owned();
    }
    let bytes = texto.as_bytes();
    let mut salida: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut indice = 0_usize;
    while indice < bytes.len() {
        if bytes[indice] == b'%' && indice + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[indice + 1..indice + 3]).unwrap_or_default();
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                salida.push(byte);
                indice += 3;
                continue;
            }
        }
        salida.push(bytes[indice]);
        indice += 1;
    }
    String::from_utf8_lossy(&salida).into_owned()
}

/// Si la URL trae fragmento (vacío no cuenta, como en `urlparse`).
fn tiene_fragmento(url: &str) -> bool {
    url.split_once('#')
        .is_some_and(|(_, fragmento)| !fragmento.is_empty())
}

/// `_ENCODED_SEPARATOR`: un `/` o un `\` escondido en la ruta.
fn tiene_separador_codificado(ruta: &str) -> bool {
    let minusculas = ruta.to_ascii_lowercase();
    minusculas.contains("%2f") || minusculas.contains("%5c")
}

fn solo_digitos(valor: &str) -> bool {
    !valor.is_empty() && valor.bytes().all(|byte| byte.is_ascii_digit())
}

/// Lo que queda de la ruta tras el idioma (`/gl/`, `/es/`, `/en/`).
fn tras_idioma(ruta: &str) -> Option<&str> {
    ["/gl/", "/es/", "/en/"]
        .iter()
        .find_map(|idioma| ruta.strip_prefix(idioma))
}

/// `_AJAX_PATH`: `/gl/course/76/schedules-exams-calendar/5060`.
fn es_ruta_ajax(ruta: &str) -> bool {
    let Some(resto) = tras_idioma(ruta) else {
        return false;
    };
    let Some(resto) = resto.strip_prefix("course/") else {
        return false;
    };
    let Some((identificador, resto)) = resto.split_once('/') else {
        return false;
    };
    if !solo_digitos(identificador) {
        return false;
    }
    let Some(resto) = resto.strip_prefix("schedules-exams-calendar/") else {
        return false;
    };
    solo_digitos(resto.strip_suffix('/').unwrap_or(resto))
}

/// `_CALENDAR_PAGE_PATH`: la página canónica de convocatorias de un centro.
fn es_ruta_de_calendario(ruta: &str) -> bool {
    for prefijo in ["/gl/centro/", "/es/centro/"] {
        if let Some(resto) = ruta.strip_prefix(prefijo) {
            let Some((centro, resto)) = resto.split_once('/') else {
                return false;
            };
            return !centro.is_empty()
                && matches!(
                    resto,
                    "calendarios/convocatorias" | "calendarios/convocatorias/"
                );
        }
    }
    let Some(resto) = ruta.strip_prefix("/en/center/") else {
        return false;
    };
    let Some((centro, resto)) = resto.split_once('/') else {
        return false;
    };
    !centro.is_empty()
        && matches!(
            resto,
            "calendars/calls-proposals"
                | "calendars/calls-proposals/"
                | "calendars/exams"
                | "calendars/exams/"
        )
}

/// `_SUBJECT_PAGE_PATH`: `/gl/estudos/.../20252026/nome-da-materia`.
fn es_ruta_de_ficha(ruta: &str) -> bool {
    let resto = ["/gl/estudos/", "/es/estudios/", "/en/studies/"]
        .iter()
        .find_map(|prefijo| ruta.strip_prefix(prefijo));
    let Some(resto) = resto else {
        return false;
    };
    let sin_final = resto.strip_suffix('/').unwrap_or(resto);
    let Some((previo, ultimo)) = sin_final.rsplit_once('/') else {
        return false;
    };
    if ultimo.is_empty() {
        return false;
    }
    let Some((antes, curso)) = previo.rsplit_once('/') else {
        return false;
    };
    if antes.is_empty() || !solo_digitos(curso) || curso.len() != 8 {
        return false;
    }
    curso.starts_with("20")
}

// --- calendario del centro ----------------------------------------------------------------

/// `parse_exam_calendar_html`: las materias del acordeón, con sus convocatorias.
///
/// `plan_id` acepta «19955» o «is-type-19955»; `nombre_materia` filtra por nombre exacto ya
/// limpio. Un filtro ausente no filtra nada.
///
/// # Errors
///
/// [`ErrorFuente`] con el mensaje del oráculo: [`TipoError::Valor`] si los filtros no valen,
/// [`TipoError::Esquema`] si el HTML no tiene la forma esperada.
pub fn parsear_calendario(
    html: &str,
    plan_id: Option<&str>,
    nombre_materia: Option<&str>,
) -> Result<Vec<MateriaExamen>, ErrorFuente> {
    let plan = plan_normalizado(plan_id)?;
    let filtro = match nombre_materia {
        Some(valor) => {
            let limpio = limpiar_texto(valor);
            if limpio.is_empty() {
                return Err(error_de_valor("subject_name no puede estar vacío"));
            }
            Some(limpio)
        }
        None => None,
    };
    let documento = Documento::analizar(html);
    let elementos = documento.seleccionar("usc-accordion-item.subject-class");
    if elementos.len() > 1_000 {
        return Err(error_de_esquema(
            "El calendario contiene demasiadas materias",
        ));
    }
    let mut materias = Vec::new();
    for elemento in elementos {
        let planes: Vec<i64> = elemento.clases().filter_map(plan_de_clase).collect();
        if planes.len() != 1 {
            return Err(error_de_esquema(
                "Materia sin una única clase de plan is-type-*",
            ));
        }
        let plan_actual = planes[0];
        let (Some(cabecera), Some(tabla)) = (elemento.buscar("template"), elemento.buscar("table"))
        else {
            return Err(error_de_esquema("Acordeón de materia incompleto"));
        };
        let nombre = limpiar_texto(&texto_plano(cabecera));
        if nombre.is_empty() || nombre.chars().count() > 500 {
            return Err(error_de_esquema(
                "Nombre de materia ausente o demasiado largo",
            ));
        }
        if plan.is_some_and(|seleccionado| seleccionado != plan_actual) {
            continue;
        }
        if filtro.as_ref().is_some_and(|esperado| esperado != &nombre) {
            continue;
        }
        materias.push(MateriaExamen {
            plan_id: plan_actual,
            nombre,
            llamadas: llamadas_de_tabla(tabla)?,
        });
    }
    Ok(materias)
}

/// `_PLAN_CLASS`: «is-type-19955» → 19955.
fn plan_de_clase(clase: &str) -> Option<i64> {
    let resto = clase.strip_prefix("is-type-")?;
    if !solo_digitos(resto) {
        return None;
    }
    resto.parse().ok()
}

/// `_normalised_plan_filter`: el plan pedido, ya numérico.
fn plan_normalizado(plan_id: Option<&str>) -> Result<Option<i64>, ErrorFuente> {
    let Some(valor) = plan_id else {
        return Ok(None);
    };
    let limpio = valor.strip_prefix("is-type-").unwrap_or(valor);
    if !solo_digitos(limpio) {
        return Err(error_de_valor(
            "plan_id debe ser numérico o tener el formato is-type-12345",
        ));
    }
    let numero: i64 = limpio
        .parse()
        .map_err(|_| error_de_valor("plan_id está fuera de límites"))?;
    if !(1..=999_999_999).contains(&numero) {
        return Err(error_de_valor("plan_id está fuera de límites"));
    }
    Ok(Some(numero))
}

/// Las columnas que el oráculo reconoce en la cabecera de la tabla de convocatorias.
struct Columnas {
    semestre: usize,
    oportunidad: usize,
    fecha_hora: usize,
    aula: usize,
    grupo: usize,
}

/// `_table_columns`: la posición de cada columna por su etiqueta.
fn columnas(tabla: &Nodo) -> Result<Columnas, ErrorFuente> {
    let cabecera = tabla
        .buscar("thead")
        .ok_or_else(|| error_de_esquema("Tabla de convocatorias sin cabecera"))?;
    let etiquetas: Vec<String> = cabecera
        .todos(&["th", "td"], false)
        .iter()
        .map(|celda| etiqueta_de_nodo(celda))
        .collect();
    Ok(Columnas {
        semestre: columna_unica(&etiquetas, &["convocatoria", "call"], "semester")?,
        oportunidad: columna_unica(
            &etiquetas,
            &["oportunidade", "oportunidad", "opportunity"],
            "opportunity",
        )?,
        fecha_hora: columna_unica(&etiquetas, &["data", "fecha", "date"], "date_time")?,
        aula: columna_unica(&etiquetas, &["aula", "room", "classroom"], "room")?,
        grupo: columna_unica(&etiquetas, &["grupo", "group"], "group")?,
    })
}

fn columna_unica(
    etiquetas: &[String],
    aceptadas: &[&str],
    clave: &str,
) -> Result<usize, ErrorFuente> {
    let coincidencias: Vec<usize> = etiquetas
        .iter()
        .enumerate()
        .filter(|(_, etiqueta)| aceptadas.contains(&etiqueta.as_str()))
        .map(|(indice, _)| indice)
        .collect();
    if coincidencias.len() != 1 {
        return Err(error_de_esquema(format!(
            "Columna {clave} ausente o ambigua"
        )));
    }
    Ok(coincidencias[0])
}

/// `_positive_span`: el `rowspan`/`colspan` de una celda, entre 1 y 100.
fn span_positivo(celda: &Nodo, atributo: &str) -> Result<usize, ErrorFuente> {
    let crudo = celda.atributo(atributo).unwrap_or("1");
    let Ok(valor) = crudo.trim().parse::<i64>() else {
        return Err(error_de_esquema(format!(
            "{atributo} no numérico en el calendario"
        )));
    };
    if !(1..=100).contains(&valor) {
        return Err(error_de_esquema(format!(
            "{atributo} fuera de límites en el calendario"
        )));
    }
    Ok(usize::try_from(valor).unwrap_or(1))
}

/// `_expanded_body_rows`: el cuerpo con los `rowspan` y `colspan` ya repartidos.
fn filas_expandidas(tabla: &Nodo) -> Result<Vec<Vec<String>>, ErrorFuente> {
    let cuerpo = tabla
        .buscar("tbody")
        .ok_or_else(|| error_de_esquema("Tabla de convocatorias sin tbody"))?;
    let mut activas: BTreeMap<usize, (String, usize)> = BTreeMap::new();
    let mut expandidas: Vec<Vec<String>> = Vec::new();
    for fila_nodo in cuerpo.todos(&["tr"], true) {
        let mut fila: BTreeMap<usize, String> = BTreeMap::new();
        let mut siguientes: BTreeMap<usize, (String, usize)> = BTreeMap::new();
        for (columna, (texto, restante)) in &activas {
            fila.insert(*columna, texto.clone());
            if *restante > 1 {
                siguientes.insert(*columna, (texto.clone(), restante - 1));
            }
        }
        let mut columna = 0_usize;
        for celda in fila_nodo.todos(&["td", "th"], true) {
            while fila.contains_key(&columna) {
                columna += 1;
            }
            let texto = limpiar_texto(&texto_plano(celda));
            let rowspan = span_positivo(celda, "rowspan")?;
            let colspan = span_positivo(celda, "colspan")?;
            for desplazamiento in 0..colspan {
                let destino = columna + desplazamiento;
                if fila.contains_key(&destino) {
                    return Err(error_de_esquema(
                        "Solapamiento de celdas en la tabla de exámenes",
                    ));
                }
                fila.insert(destino, texto.clone());
                if rowspan > 1 {
                    siguientes.insert(destino, (texto.clone(), rowspan - 1));
                }
            }
            columna += colspan;
        }
        activas = siguientes;
        if !fila.is_empty() {
            let maximo = fila.keys().next_back().copied().unwrap_or(0);
            expandidas.push(
                (0..=maximo)
                    .map(|indice| fila.get(&indice).cloned().unwrap_or_default())
                    .collect(),
            );
        }
    }
    if !activas.is_empty() {
        return Err(error_de_esquema(
            "rowspan excede el cuerpo de la tabla de exámenes",
        ));
    }
    Ok(expandidas)
}

fn valor_en(fila: &[String], indice: usize) -> String {
    fila.get(indice).cloned().unwrap_or_default()
}

/// `_calls_from_table`: una llamada por (cuadrimestre, oportunidad, fecha), con las aulas y los
/// grupos de todas las filas que la comparten.
fn llamadas_de_tabla(tabla: &Nodo) -> Result<Vec<LlamadaExamen>, ErrorFuente> {
    let columnas = columnas(tabla)?;
    let mut claves: Vec<(String, String, String)> = Vec::new();
    let mut valores: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for fila in filas_expandidas(tabla)? {
        let semestre = valor_en(&fila, columnas.semestre);
        let oportunidad = valor_en(&fila, columnas.oportunidad);
        let fecha_hora = valor_en(&fila, columnas.fecha_hora);
        if semestre.is_empty() || oportunidad.is_empty() || fecha_hora.is_empty() {
            return Err(error_de_esquema(
                "Fila de examen sin convocatoria, oportunidad o fecha",
            ));
        }
        let clave = (semestre, oportunidad, fecha_hora);
        let posicion = if let Some(posicion) = claves.iter().position(|previa| previa == &clave) {
            posicion
        } else {
            claves.push(clave);
            valores.push((Vec::new(), Vec::new()));
            claves.len() - 1
        };
        anyadir_sin_repetir(&mut valores[posicion].0, valor_en(&fila, columnas.aula));
        anyadir_sin_repetir(&mut valores[posicion].1, valor_en(&fila, columnas.grupo));
    }
    Ok(claves
        .into_iter()
        .zip(valores)
        .map(
            |((semestre, oportunidad, fecha_hora), (aulas, grupos))| LlamadaExamen {
                semestre,
                oportunidad,
                fecha_hora,
                aulas,
                grupos,
            },
        )
        .collect())
}

fn anyadir_sin_repetir(lista: &mut Vec<String>, valor: String) {
    if !valor.is_empty() && !lista.contains(&valor) {
        lista.push(valor);
    }
}

// --- respuesta de Drupal ------------------------------------------------------------------

/// `discover_calendar_endpoint`: el enlace de curso exacto dentro de la página canónica.
///
/// # Errors
///
/// [`ErrorFuente`]: [`TipoError::Url`] si la URL o el enlace no son de la USC,
/// [`TipoError::Valor`] si el curso no vale y [`TipoError::Esquema`] si no hay un único enlace.
pub fn descifrar_endpoint(
    pagina: &str,
    url_canonica: &str,
    curso: &str,
) -> Result<String, ErrorFuente> {
    if validar_url_calendario(url_canonica)? != TipoRecurso::Pagina {
        return Err(error_de_url(
            "Se esperaba la URL canónica de un calendario USC",
        ));
    }
    let anio = validar_curso(curso)?;
    let aceptadas = [format!("Curso {anio}"), format!("Course {anio}")];
    let documento = Documento::analizar(pagina);
    let mut candidatos: Vec<String> = Vec::new();
    for enlace in documento.seleccionar("a[href]") {
        let rotulo = cadena_unica(enlace)
            .filter(|texto| !texto.is_empty())
            .or_else(|| {
                enlace
                    .atributo("aria-label")
                    .map(str::to_owned)
                    .filter(|texto| !texto.is_empty())
            })
            .map_or_else(String::new, |texto| limpiar_texto(&texto));
        if !aceptadas.contains(&rotulo) {
            continue;
        }
        let candidato = url::resolver(url_canonica, enlace.atributo("href").unwrap_or_default());
        if validar_url_calendario(&candidato)? != TipoRecurso::Ajax {
            return Err(error_de_url(
                "El enlace de curso no apunta al endpoint de calendario USC",
            ));
        }
        candidatos.push(candidato);
    }
    if candidatos.len() != 1 {
        return Err(error_de_esquema(format!(
            "Se esperaba un único enlace oficial para el curso {anio}; encontrados: {}",
            candidatos.len()
        )));
    }
    Ok(candidatos.remove(0))
}

/// `extract_calendar_insert`: el fragmento HTML del comando `insert` de Drupal.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Esquema`] si la respuesta no es una lista de comandos
/// con una única inserción del calendario.
pub fn extraer_inserto(carga: &str) -> Result<String, ErrorFuente> {
    let Ok(comandos) = serde_json::from_str::<Value>(carga) else {
        return Err(error_de_esquema(
            "La respuesta AJAX del calendario no es JSON válido",
        ));
    };
    let Value::Array(comandos) = comandos else {
        return Err(error_de_esquema(
            "La respuesta AJAX del calendario no es una lista",
        ));
    };
    if comandos.len() > 32 {
        return Err(error_de_esquema(
            "La respuesta AJAX contiene demasiados comandos",
        ));
    }
    let insertos: Vec<&str> = comandos
        .iter()
        .filter_map(|comando| {
            let objeto = comando.as_object()?;
            if objeto.get("command")?.as_str()? != "insert" {
                return None;
            }
            if objeto.get("selector")?.as_str()? != "#schedules-exams-calendar" {
                return None;
            }
            objeto.get("data")?.as_str()
        })
        .collect();
    if insertos.len() != 1 {
        return Err(error_de_esquema(
            "La respuesta AJAX no contiene una única inserción del calendario",
        ));
    }
    if insertos[0].len() > 3_000_000 {
        return Err(error_de_esquema(
            "El fragmento HTML del calendario es demasiado grande",
        ));
    }
    Ok(insertos[0].to_owned())
}

/// `_ajax_academic_year`: el curso que declara Drupal, si declara uno.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Esquema`] si la respuesta declara dos cursos distintos.
pub fn curso_ajax(carga: &str) -> Result<Option<String>, ErrorFuente> {
    let Ok(comandos) = serde_json::from_str::<Value>(carga) else {
        return Ok(None);
    };
    let Value::Array(comandos) = comandos else {
        return Ok(None);
    };
    let mut cursos: Vec<String> = Vec::new();
    for comando in &comandos {
        let Some(objeto) = comando.as_object() else {
            continue;
        };
        if objeto.get("command").and_then(Value::as_str) != Some("UpdateAcademicCourse") {
            continue;
        }
        let valor = limpiar_texto(&texto_de_json(objeto.get("value")));
        if let Some(curso) = primer_curso_en(&valor)
            && !cursos.contains(&curso)
        {
            cursos.push(curso);
        }
    }
    if cursos.len() > 1 {
        return Err(error_de_esquema(
            "Drupal devolvió varios cursos académicos distintos",
        ));
    }
    Ok(cursos.into_iter().next())
}

/// `str(valor)` para los valores que llegan en un comando de Drupal.
fn texto_de_json(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texto)) => texto.clone(),
        Some(otro) => otro.to_string(),
    }
}

/// `re.search(r"20\d{2}/20\d{2}")`: el primer curso que aparezca en el texto.
fn primer_curso_en(valor: &str) -> Option<String> {
    let bytes = valor.as_bytes();
    for indice in 0..bytes.len().saturating_sub(8) {
        let ventana = &bytes[indice..indice + 9];
        let es_curso = ventana[0] == b'2'
            && ventana[1] == b'0'
            && ventana[2].is_ascii_digit()
            && ventana[3].is_ascii_digit()
            && ventana[4] == b'/'
            && ventana[5] == b'2'
            && ventana[6] == b'0'
            && ventana[7].is_ascii_digit()
            && ventana[8].is_ascii_digit();
        if es_curso {
            return Some(valor[indice..indice + 9].to_owned());
        }
    }
    None
}

// --- ficha de la materia ------------------------------------------------------------------

/// `parse_subject_sheet_html`: lo que la ficha imprime, sin adivinar nada.
///
/// # Errors
///
/// [`ErrorFuente`]: [`TipoError::Url`] si la URL no es una ficha, [`TipoError::Valor`] si la
/// etiqueta de curso no vale y [`TipoError::Esquema`] si la ficha está rota.
pub fn parsear_ficha(html: &str, url_fuente: &str) -> Result<FichaAsignatura, ErrorFuente> {
    validar_url_ficha(url_fuente)?;
    let documento = Documento::analizar(html);
    let Some(cabecera) = documento.buscar("h1") else {
        return Err(error_de_esquema("Ficha de materia sin título"));
    };
    let titulo = limpiar_texto(&texto_plano(cabecera));
    let mut cursos: Vec<String> = Vec::new();
    for marca in documento.seleccionar(".at-tag") {
        let valor = limpiar_texto(&texto_plano(marca));
        if anios_del_curso(&valor).is_some() && !cursos.contains(&valor) {
            validar_curso(&valor)?;
            cursos.push(valor);
        }
    }
    if cursos.len() > 1 {
        return Err(error_de_esquema("Ficha con varios cursos académicos"));
    }
    let semestre = semestre_de_ficha(&documento);
    let franjas = franjas_de_ficha(&documento)?;
    let codigo = codigo_explicito(&documento)?;
    Ok(FichaAsignatura {
        url_fuente: url_fuente.to_owned(),
        titulo,
        curso: cursos.into_iter().next(),
        semestre,
        franjas,
        codigo,
    })
}

/// `_subject_semester`: lo que sigue a la etiqueta «Convocatoria» o «Call».
fn semestre_de_ficha(documento: &Documento) -> Option<String> {
    for rotulo in documento.todos(&["b", "strong"], false) {
        if !matches!(etiqueta_de_nodo(rotulo).as_str(), "convocatoria" | "call") {
            continue;
        }
        let padre = padre_de(documento.raiz(), rotulo)?;
        let completo = limpiar_texto(&texto_plano(padre));
        let propio = limpiar_texto(&texto_plano(rotulo));
        let valor = completo
            .strip_prefix(&propio)
            .unwrap_or(&completo)
            .trim_matches(|caracter| caracter == ' ' || caracter == ':')
            .to_owned();
        if !valor.is_empty() {
            return Some(valor);
        }
    }
    None
}

/// `_subject_exam_slots`: las franjas de la tabla de exámenes, en orden y sin repetir aulas ni
/// grupos.
fn franjas_de_ficha(documento: &Documento) -> Result<Vec<FranjaExamen>, ErrorFuente> {
    let mut orden: Vec<String> = Vec::new();
    let mut valores: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    for tabla in documento.todos(&["table"], false) {
        let Some(leyenda) = tabla.buscar("caption") else {
            continue;
        };
        let rotulo = etiqueta_de_texto(&texto_renderizado(leyenda));
        if !matches!(
            rotulo.as_str(),
            "exame" | "exames" | "examen" | "examenes" | "exam" | "exams"
        ) {
            continue;
        }
        for fila in tabla.seleccionar("tbody > tr") {
            let celdas: Vec<String> = fila
                .todos(&["td", "th"], true)
                .iter()
                .map(|celda| limpiar_texto(&texto_renderizado(celda)))
                .collect();
            if celdas.len() < 3 || celdas[0].is_empty() {
                return Err(error_de_esquema(
                    "Fila de examen inválida en la ficha de materia",
                ));
            }
            let repetida = orden.iter().position(|previa| previa == &celdas[0]);
            let posicion = if let Some(posicion) = repetida {
                posicion
            } else {
                orden.push(celdas[0].clone());
                valores.push((Vec::new(), Vec::new()));
                orden.len() - 1
            };
            anyadir_sin_repetir(&mut valores[posicion].0, celdas[2].clone());
            anyadir_sin_repetir(&mut valores[posicion].1, celdas[1].clone());
        }
    }
    Ok(orden
        .into_iter()
        .zip(valores)
        .map(|(fecha_hora, (aulas, grupos))| FranjaExamen {
            fecha_hora,
            aulas,
            grupos,
        })
        .collect())
}

/// `_explicit_subject_code`: el código impreso, solo si es explícito y no se contradice.
fn codigo_explicito(documento: &Documento) -> Result<Option<String>, ErrorFuente> {
    let mut candidatos: Vec<String> = Vec::new();
    for elemento in documento.seleccionar("[data-subject-code]") {
        if matches!(elemento.etiqueta(), "script" | "style" | "template") {
            continue;
        }
        let crudo = elemento
            .atributo("data-subject-code")
            .filter(|valor| !valor.is_empty())
            .map_or_else(|| texto_plano(elemento), str::to_owned);
        let Ok(codigo) = codigo_materia(&limpiar_texto(&crudo)) else {
            continue;
        };
        if !candidatos.contains(&codigo) {
            candidatos.push(codigo);
        }
    }
    for rotulo in documento.todos(&["dt", "b", "strong"], false) {
        if !matches!(
            etiqueta_de_nodo(rotulo).as_str(),
            "codigo" | "codigo da materia" | "subject code" | "code"
        ) {
            continue;
        }
        let valor = if rotulo.etiqueta() == "dt" {
            hermano_siguiente(documento.raiz(), rotulo, "dd")
                .map(texto_plano)
                .unwrap_or_default()
        } else {
            let Some(padre) = padre_de(documento.raiz(), rotulo) else {
                continue;
            };
            let completo = texto_plano(padre);
            let propio = texto_plano(rotulo);
            completo
                .strip_prefix(&propio)
                .unwrap_or(&completo)
                .trim_matches(|caracter| caracter == ' ' || caracter == ':')
                .to_owned()
        };
        let Ok(codigo) = codigo_materia(&limpiar_texto(&valor)) else {
            continue;
        };
        if !candidatos.contains(&codigo) {
            candidatos.push(codigo);
        }
    }
    if candidatos.len() > 1 {
        return Err(error_de_esquema(
            "La ficha contiene códigos de materia contradictorios",
        ));
    }
    Ok(candidatos.into_iter().next())
}

/// `normalise_subject_code`: «G» y siete cifras, con un sufijo opcional en mayúscula.
///
/// Vive aquí porque el oráculo la importa de `exam_catalog`, que es otra rama de este mismo
/// port (`catalogo.rs`); se copia para no acoplar los dos ficheros.
fn codigo_materia(valor: &str) -> Result<String, ErrorFuente> {
    let codigo = valor.trim().to_uppercase();
    if es_codigo_de_materia(&codigo) {
        return Ok(codigo);
    }
    Err(error_de_valor(
        "El código de asignatura debe tener el formato G, 7 cifras y un sufijo A-Z opcional",
    ))
}

fn es_codigo_de_materia(codigo: &str) -> bool {
    let bytes = codigo.as_bytes();
    if bytes.len() != 8 && bytes.len() != 9 {
        return false;
    }
    bytes[0] == b'G'
        && bytes[1..8].iter().all(u8::is_ascii_digit)
        && (bytes.len() == 8 || bytes[8].is_ascii_uppercase())
}

// --- piezas puras de `official_exams` -----------------------------------------------------

/// Los dos años de un curso pedido a la fuente («2025/2026» → 2025 y 2026).
fn anios_de_curso(curso: &str) -> Result<(i64, i64), ErrorFuente> {
    let Some((inicio, fin)) = curso.split_once('/') else {
        return Err(error_de_valor(
            "academic_year debe tener el formato 2025/2026",
        ));
    };
    let inicio: i64 = inicio
        .parse()
        .map_err(|_| error_de_valor("academic_year debe tener el formato 2025/2026"))?;
    let fin: i64 = fin
        .parse()
        .map_err(|_| error_de_valor("academic_year debe tener el formato 2025/2026"))?;
    Ok((inicio, fin))
}

/// Si la fecha civil existe en el calendario gregoriano.
fn fecha_valida(anio: i64, mes: i64, dia: i64) -> bool {
    if !(1..=12).contains(&mes) || dia < 1 || anio < 1 {
        return false;
    }
    let bisiesto = (anio % 4 == 0 && anio % 100 != 0) || anio % 400 == 0;
    let ultimo = match mes {
        2 if bisiesto => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    dia <= ultimo
}

/// `datetime(...)` dentro del curso pedido: del 1 de septiembre al 31 de agosto siguiente.
///
/// Las dos cotas son hora local de Madrid, y comparar la fecha civil da el mismo resultado que
/// comparar instantes porque el orden del calendario no cambia dentro del curso.
fn dentro_del_curso(
    anio: i64,
    mes: i64,
    dia: i64,
    hora: i64,
    minuto: i64,
    inicio: i64,
    fin: i64,
) -> bool {
    let momento = (anio, mes, dia, hora, minuto);
    momento >= (inicio, 9, 1, 0, 0) && momento <= (fin, 8, 31, 23, 59)
}

/// El instante de una hora local de Madrid, tal y como lo resolvería `ZoneInfo`.
///
/// En la hora que se repite (el último domingo de octubre) el oráculo se queda con la primera,
/// que es la de verano; en la que no existe (el último domingo de marzo) también devuelve el
/// desfase de verano. Aquí se replica probando el desfase de verano primero.
fn marca_de_madrid(anio: i64, mes: i64, dia: i64, hora: i64, minuto: i64) -> Option<i64> {
    let local = madrid::dias_de_civil(anio, mes, dia) * 86_400 + hora * 3_600 + minuto * 60;
    let verano = local - 7_200;
    if madrid::desfase_madrid(verano) == Some(7_200) {
        return Some(verano);
    }
    let invierno = local - 3_600;
    if madrid::desfase_madrid(invierno) == Some(3_600) {
        return Some(invierno);
    }
    madrid::desfase_madrid(verano).map(|_| verano)
}

/// La hora de Madrid en ISO 8601, o `None` fuera de la ventana que el crate declara.
fn iso_de_madrid(anio: i64, mes: i64, dia: i64, hora: i64, minuto: i64) -> Option<String> {
    marca_de_madrid(anio, mes, dia, hora, minuto).and_then(madrid::isoformat)
}

/// `datetime.strptime(texto, "%d.%m.%Y - %H:%M")`.
///
/// `strptime` acepta una o dos cifras en el día, el mes, la hora y el minuto, un espacio delante
/// de una cifra suelta y cualquier racha de espacios donde el formato lleva uno; la fecha tiene
/// que existir. Todo eso se replica aquí, para no inventar un formato más estricto que el del
/// oráculo.
fn fecha_del_calendario(texto: &str) -> Result<(i64, i64, i64, i64, i64), ErrorFuente> {
    let inesperada =
        || error_de_fuente("La fuente oficial devolvió una fecha con formato inesperado");
    let mut lector = Lector::nuevo(texto);
    let dia = lector.numero(2).ok_or_else(inesperada)?;
    lector.literal('.').ok_or_else(inesperada)?;
    let mes = lector.numero(2).ok_or_else(inesperada)?;
    lector.literal('.').ok_or_else(inesperada)?;
    let anio = lector.digitos(4).ok_or_else(inesperada)?;
    if lector.espacios() == 0 {
        return Err(inesperada());
    }
    lector.literal('-').ok_or_else(inesperada)?;
    if lector.espacios() == 0 {
        return Err(inesperada());
    }
    let hora = lector.numero(2).ok_or_else(inesperada)?;
    lector.literal(':').ok_or_else(inesperada)?;
    let minuto = lector.numero(2).ok_or_else(inesperada)?;
    if !lector.vacio() || !fecha_valida(anio, mes, dia) || hora > 23 || minuto > 59 {
        return Err(inesperada());
    }
    Ok((anio, mes, dia, hora, minuto))
}

/// Un lector mínimo para las fechas de la ficha.
struct Lector<'a> {
    resto: &'a str,
}

impl<'a> Lector<'a> {
    fn nuevo(texto: &'a str) -> Self {
        Self { resto: texto }
    }

    fn digitos(&mut self, cuantos: usize) -> Option<i64> {
        let bytes = self.resto.as_bytes();
        if bytes.len() < cuantos || !bytes[..cuantos].iter().all(u8::is_ascii_digit) {
            return None;
        }
        let valor = self.resto[..cuantos].parse().ok()?;
        self.resto = &self.resto[cuantos..];
        Some(valor)
    }

    /// Una cifra o dos, con el espacio que `strptime` admite delante de una cifra suelta.
    fn numero(&mut self, maximo: usize) -> Option<i64> {
        if let Some(resto) = self.resto.strip_prefix(' ')
            && resto.as_bytes().first().is_some_and(u8::is_ascii_digit)
        {
            self.resto = resto;
            return self.digitos(1);
        }
        let disponibles = self
            .resto
            .bytes()
            .take(maximo)
            .take_while(u8::is_ascii_digit)
            .count();
        if disponibles == 0 {
            return None;
        }
        self.digitos(disponibles)
    }

    fn literal(&mut self, esperado: char) -> Option<()> {
        self.resto = self.resto.strip_prefix(esperado)?;
        Some(())
    }

    fn espacios(&mut self) -> usize {
        let resto = self.resto.trim_start();
        let consumidos = self.resto.len() - resto.len();
        self.resto = resto;
        consumidos
    }

    fn vacio(&self) -> bool {
        self.resto.is_empty()
    }
}

/// Una franja de la ficha «dd.mm.aaaa hh:mm[-hh:mm]», ya en números.
struct FechaDeFicha {
    dia: i64,
    mes: i64,
    anio: i64,
    hora: i64,
    minuto: i64,
    fin: Option<(i64, i64)>,
}

/// `_SHEET_SLOT`: la fecha impresa en la tabla de exámenes de una ficha.
fn fecha_de_ficha(texto: &str) -> Result<FechaDeFicha, ErrorFuente> {
    let inesperada = || error_de_fuente("La ficha de la materia devolvió una fecha inesperada");
    let mut lector = Lector::nuevo(texto.trim());
    let dia = lector.digitos(2).ok_or_else(inesperada)?;
    lector.literal('.').ok_or_else(inesperada)?;
    let mes = lector.digitos(2).ok_or_else(inesperada)?;
    lector.literal('.').ok_or_else(inesperada)?;
    let anio = lector.digitos(4).ok_or_else(inesperada)?;
    if lector.espacios() == 0 {
        return Err(inesperada());
    }
    let hora = lector.digitos(2).ok_or_else(inesperada)?;
    lector.literal(':').ok_or_else(inesperada)?;
    let minuto = lector.digitos(2).ok_or_else(inesperada)?;
    let mut fin = None;
    if !lector.vacio() {
        lector.espacios();
        lector.literal('-').ok_or_else(inesperada)?;
        lector.espacios();
        let hora_fin = lector.digitos(2).ok_or_else(inesperada)?;
        lector.literal(':').ok_or_else(inesperada)?;
        let minuto_fin = lector.digitos(2).ok_or_else(inesperada)?;
        fin = Some((hora_fin, minuto_fin));
    }
    if !lector.vacio() || !fecha_valida(anio, mes, dia) || hora > 23 || minuto > 59 {
        return Err(inesperada());
    }
    Ok(FechaDeFicha {
        dia,
        mes,
        anio,
        hora,
        minuto,
        fin,
    })
}

/// `_serialise_calls`: las llamadas del calendario en el JSON público.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Calendario`] si una fecha no tiene el formato del
/// calendario o se sale del curso pedido.
pub fn serializar_llamadas(
    llamadas: &[LlamadaExamen],
    curso: &str,
) -> Result<Vec<Value>, ErrorFuente> {
    let (inicio, fin) = anios_de_curso(curso)?;
    let mut serializadas = Vec::with_capacity(llamadas.len());
    for llamada in llamadas {
        let (anio, mes, dia, hora, minuto) = fecha_del_calendario(&llamada.fecha_hora)?;
        if !dentro_del_curso(anio, mes, dia, hora, minuto, inicio, fin) {
            return Err(error_de_fuente(
                "La fuente oficial devolvió una fecha fuera del curso solicitado",
            ));
        }
        let starts_at = iso_de_madrid(anio, mes, dia, hora, minuto).ok_or_else(|| {
            error_de_fuente("La fecha de la fuente queda fuera de la ventana de husos soportada")
        })?;
        serializadas.push(json!({
            "semester": llamada.semestre,
            "opportunity": llamada.oportunidad,
            "date_time": llamada.fecha_hora,
            "starts_at": starts_at,
            "rooms": llamada.aulas,
            "groups": llamada.grupos,
            "timezone": "Europe/Madrid",
        }));
    }
    Ok(serializadas)
}

/// `_sheet_calls`: las franjas de la ficha en el mismo JSON, sin oportunidad.
///
/// La ficha no nombra la oportunidad, así que se deja ausente en vez de adivinarla.
///
/// # Errors
///
/// [`ErrorFuente`] de tipo [`TipoError::Calendario`] si una franja no tiene el formato de la
/// ficha o se sale del curso pedido.
pub fn llamadas_de_ficha(ficha: &FichaAsignatura, curso: &str) -> Result<Vec<Value>, ErrorFuente> {
    let (inicio, fin) = anios_de_curso(curso)?;
    let mut llamadas = Vec::with_capacity(ficha.franjas.len());
    for franja in &ficha.franjas {
        let momento = fecha_de_ficha(&franja.fecha_hora)?;
        if !dentro_del_curso(
            momento.anio,
            momento.mes,
            momento.dia,
            momento.hora,
            momento.minuto,
            inicio,
            fin,
        ) {
            return Err(error_de_fuente(
                "La ficha de la materia tiene una fecha fuera del curso",
            ));
        }
        let starts_at = iso_de_madrid(
            momento.anio,
            momento.mes,
            momento.dia,
            momento.hora,
            momento.minuto,
        )
        .ok_or_else(|| {
            error_de_fuente("La fecha de la ficha queda fuera de la ventana de husos soportada")
        })?;
        let mut llamada = json!({
            "semester": ficha.semestre,
            "opportunity": Value::Null,
            "date_time": format!(
                "{:02}.{:02}.{:04} - {:02}:{:02}",
                momento.dia, momento.mes, momento.anio, momento.hora, momento.minuto
            ),
            "starts_at": starts_at,
            "rooms": franja.aulas,
            "groups": franja.grupos,
            "timezone": "Europe/Madrid",
        });
        if let Some((hora_fin, minuto_fin)) = momento.fin
            && let Some(ends_at) =
                iso_de_madrid(momento.anio, momento.mes, momento.dia, hora_fin, minuto_fin)
        {
            llamada["ends_at"] = Value::String(ends_at);
        }
        llamadas.push(llamada);
    }
    Ok(llamadas)
}

fn estado_de(candidato: &Value) -> String {
    candidato["status"].as_str().unwrap_or_default().to_owned()
}

/// `_call_signature`: lo que identifica una llamada, ordenado.
///
/// El oráculo ordena tuplas de `(str, str|None, str)`; si una mezcla `None` y `str` en la misma
/// posición, Python lanza `TypeError` y aquí el `None` va primero. Con oportunidades
/// homogéneas —lo que devuelve el calendario y lo que devuelve la ficha— el orden es el mismo.
pub fn firma_llamadas(llamadas: &[Value]) -> Vec<Vec<Value>> {
    let mut firmas: Vec<Vec<Value>> = llamadas
        .iter()
        .map(|llamada| {
            vec![
                llamada["semester"].clone(),
                llamada["opportunity"].clone(),
                llamada["date_time"].clone(),
            ]
        })
        .collect();
    firmas.sort_by(|izquierda, derecha| comparar_tripletas(izquierda, derecha));
    firmas
}

fn comparar_tripletas(izquierda: &[Value], derecha: &[Value]) -> std::cmp::Ordering {
    for (uno, otro) in izquierda.iter().zip(derecha) {
        let orden = comparar_valor(uno, otro);
        if orden != std::cmp::Ordering::Equal {
            return orden;
        }
    }
    izquierda.len().cmp(&derecha.len())
}

fn comparar_valor(uno: &Value, otro: &Value) -> std::cmp::Ordering {
    match (uno, otro) {
        (Value::Null, Value::Null) => std::cmp::Ordering::Equal,
        (Value::Null, _) => std::cmp::Ordering::Less,
        (_, Value::Null) => std::cmp::Ordering::Greater,
        (Value::String(izquierda), Value::String(derecha)) => izquierda.cmp(derecha),
        (izquierda, derecha) => izquierda.to_string().cmp(&derecha.to_string()),
    }
}

/// `_merge_calls`: una llamada por firma, con las aulas y los grupos de todas las fuentes.
pub fn fusionar_llamadas(conjuntos: &[Vec<Value>]) -> Vec<Value> {
    let mut claves: Vec<(Value, Value, Value)> = Vec::new();
    let mut fusionadas: Vec<Value> = Vec::new();
    for llamadas in conjuntos {
        for llamada in llamadas {
            let clave = (
                llamada["semester"].clone(),
                llamada["opportunity"].clone(),
                llamada["date_time"].clone(),
            );
            let posicion = if let Some(posicion) = claves.iter().position(|previa| previa == &clave)
            {
                posicion
            } else {
                let mut copia = llamada.clone();
                copia["rooms"] = json!([]);
                copia["groups"] = json!([]);
                claves.push(clave);
                fusionadas.push(copia);
                fusionadas.len() - 1
            };
            for campo in ["rooms", "groups"] {
                anyadir_valores(&mut fusionadas[posicion], campo, llamada);
            }
        }
    }
    fusionadas
}

/// Añade a `destino[campo]` los valores de `origen[campo]` que no estén ya.
fn anyadir_valores(destino: &mut Value, campo: &str, origen: &Value) {
    let Some(arreglo) = destino.get_mut(campo).and_then(Value::as_array_mut) else {
        return;
    };
    for valor in origen[campo]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        if !arreglo.contains(valor) {
            arreglo.push(valor.clone());
        }
    }
}

/// `_without_duplicate_calls`: quita las listas de llamadas que repiten las de arriba.
pub fn sin_llamadas_duplicadas(candidato: &Value) -> Value {
    let Some(objeto) = candidato.as_object() else {
        return candidato.clone();
    };
    let mut compacto = objeto.clone();
    compacto.remove("calls");
    let firma = match objeto.get("calls") {
        Some(valor) if !es_falso(valor) => Some(firma_llamadas(
            valor.as_array().map(Vec::as_slice).unwrap_or_default(),
        )),
        _ => None,
    };
    let evidencias: Vec<Value> = objeto
        .get("evidence")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|evidencia| {
            let repite = firma.as_ref().is_some_and(|esperada| {
                firma_llamadas(
                    evidencia
                        .get("calls")
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                ) == *esperada
            });
            match (repite, evidencia) {
                (true, Value::Object(propia)) => {
                    let mut copia = propia.clone();
                    copia.remove("calls");
                    Value::Object(copia)
                }
                _ => evidencia.clone(),
            }
        })
        .collect();
    compacto.insert(String::from("evidence"), Value::Array(evidencias));
    Value::Object(compacto)
}

/// La parte pura de `_combine_candidate_results`: el resultado público de un código.
pub fn combinar_resultados(codigo: &str, resultados: &[Value], fuentes_incompletas: bool) -> Value {
    if resultados.is_empty() {
        return json!({
            "subject_code": codigo,
            "status": if fuentes_incompletas {
                "source_changed_or_unavailable"
            } else {
                "not_found_in_study_plans"
            },
            "calls": [],
            "candidates": [],
        });
    }
    let emparejados: Vec<&Value> = resultados
        .iter()
        .filter(|candidato| estado_de(candidato).starts_with("matched"))
        .collect();
    if resultados.len() == 1 {
        let original = estado_de(&resultados[0]);
        let estado = if fuentes_incompletas {
            if original.starts_with("matched") {
                String::from("matched_partial_discovery")
            } else {
                String::from("source_changed_or_unavailable")
            }
        } else {
            original
        };
        return json!({
            "subject_code": codigo,
            "status": estado,
            "calls": resultados[0]["calls"].clone(),
            "candidates": [sin_llamadas_duplicadas(&resultados[0])],
            "content_is_untrusted": true,
        });
    }
    if emparejados.len() == resultados.len() {
        let firmas: Vec<Vec<Vec<Value>>> = emparejados
            .iter()
            .map(|candidato| {
                firma_llamadas(
                    candidato["calls"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                )
            })
            .collect();
        if firmas.iter().all(|firma| firma == &firmas[0]) {
            let conjuntos: Vec<Vec<Value>> = emparejados
                .iter()
                .map(|candidato| candidato["calls"].as_array().cloned().unwrap_or_default())
                .collect();
            let parcial = emparejados
                .iter()
                .any(|candidato| estado_de(candidato) == "matched_partial");
            return json!({
                "subject_code": codigo,
                "status": if parcial {
                    "matched_equivalent_plans_partial"
                } else {
                    "matched_equivalent_plans"
                },
                "calls": fusionar_llamadas(&conjuntos),
                "candidates": emparejados
                    .iter()
                    .map(|candidato| sin_llamadas_duplicadas(candidato))
                    .collect::<Vec<_>>(),
                "content_is_untrusted": true,
            });
        }
    }
    json!({
        "subject_code": codigo,
        "status": "ambiguous",
        "calls": [],
        "candidates": resultados,
        "content_is_untrusted": true,
    })
}

/// `_previous_plan_candidates`: los planes hermanos que el catálogo ya no anuncia.
///
/// Trabaja sobre las entradas del catálogo como JSON (`name`, `url`, `area_slug`, `campus`) en
/// vez de sobre el tipo de `catalogo.rs`: así este fichero no depende de la otra rama del port.
pub fn planes_anteriores(bases: &[Value], urls_conocidas: &[String]) -> Vec<Value> {
    let mut candidatas: Vec<Value> = Vec::new();
    let mut urls: Vec<String> = Vec::new();
    for base in bases {
        let url = base["url"].as_str().unwrap_or_default();
        let Some((prefijo, slug)) = url.rsplit_once('/') else {
            continue;
        };
        let raiz = quitar_sufijo_edicion(slug);
        for variante in [
            raiz.to_owned(),
            format!("{raiz}-0"),
            format!("{raiz}-2a-edicion"),
        ] {
            let url = format!("{prefijo}/{variante}");
            let conocida = urls_conocidas.iter().any(|previa| previa == &url);
            if conocida || urls.contains(&url) {
                continue;
            }
            let nombre = format!(
                "{} (plan anterior)",
                quitar_nombre_edicion(base["name"].as_str().unwrap_or_default())
            );
            urls.push(url.clone());
            candidatas.push(json!({
                "name": nombre,
                "url": url,
                "area_slug": base["area_slug"].clone(),
                "campus": base["campus"].clone(),
            }));
        }
    }
    candidatas.truncate(240);
    candidatas
}

/// `_EDITION_SUFFIX`: quita el sufijo de edición del último segmento de una URL.
fn quitar_sufijo_edicion(slug: &str) -> &str {
    if let Some(sin_edicion) = slug.strip_suffix("a-edicion") {
        let cifras = sin_edicion.trim_end_matches(|caracter: char| caracter.is_ascii_digit());
        if cifras.len() < sin_edicion.len()
            && let Some(recortado) = cifras.strip_suffix('-')
        {
            return recortado;
        }
    }
    let cifras = slug.trim_end_matches(|caracter: char| caracter.is_ascii_digit());
    if cifras.len() < slug.len()
        && let Some(recortado) = cifras.strip_suffix('-')
    {
        return recortado;
    }
    slug
}

/// `_EDITION_NAME`: quita el «(2ª edición)» del final de un nombre.
fn quitar_nombre_edicion(nombre: &str) -> String {
    let recortado = nombre.trim_end();
    let Some(sin_cierre) = recortado.strip_suffix(')') else {
        return nombre.to_owned();
    };
    let Some(abre) = sin_cierre.rfind('(') else {
        return nombre.to_owned();
    };
    if !es_sufijo_de_edicion(&sin_cierre[abre + 1..]) {
        return nombre.to_owned();
    }
    sin_cierre[..abre].trim_end().to_owned()
}

/// El cuerpo de `_EDITION_NAME` entre paréntesis: `\s*\d+\s*[ªa]\.?\s*edici[oó]n\s*`.
fn es_sufijo_de_edicion(cuerpo: &str) -> bool {
    let sin_espacios = cuerpo.trim_start();
    let sin_cifras = sin_espacios.trim_start_matches(|caracter: char| caracter.is_ascii_digit());
    if sin_cifras.len() == sin_espacios.len() {
        return false;
    }
    let resto = sin_cifras.trim_start();
    let Some(resto) = resto
        .strip_prefix('ª')
        .or_else(|| resto.strip_prefix('a'))
        .or_else(|| resto.strip_prefix('A'))
    else {
        return false;
    };
    let resto = resto.strip_prefix('.').unwrap_or(resto).trim_start();
    let minusculas = resto.to_lowercase();
    let Some(resto) = minusculas.strip_prefix("edici") else {
        return false;
    };
    let mut letras = resto.chars();
    if !matches!(letras.next(), Some('o' | 'ó')) || letras.next() != Some('n') {
        return false;
    }
    letras.as_str().trim().is_empty()
}
