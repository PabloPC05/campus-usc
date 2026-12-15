//! Horarios lectivos públicos: de la página de titulación a las sesiones de una semana.
//!
//! Port de la parte sin red de `campus_usc_core.class_timetables`, el parser más grande de la
//! web pública. Aquí todo es texto → estructura: no se pide nada, no se escribe nada y no hay
//! reloj. El cliente que encadena las cuatro peticiones (titulación, índice del centro,
//! endpoint anual y endpoint semanal) **no** está aquí, y `discover_timetable_year_endpoint`
//! tampoco: su trabajo es validar una respuesta de red antes de seguirla.
//!
//! Cuatro cosas se copian a propósito aunque parezcan raras, porque son contrato y no estilo:
//!
//! - una especificación vacía produce una sesión sin grupo y sin aula: el oráculo publica un
//!   par `(grupo, aula)` por cada especificación y no descarta la que no trae nada;
//! - el tipo de actividad se une con `+` (`expository+seminar`) y cae a `unspecified` cuando
//!   ninguna clase CSS lo dice;
//! - el plegado convierte `º` y `ª` en `o` y `a`, y de eso depende que `(3ª edición)` se
//!   reconozca como la tercera edición, y que el texto de un día case con su tabla;
//! - una ruta `%2d` se acepta (no es `%2f`) y una ruta `%2f` se rechaza, con el texto exacto
//!   del oráculo.
//!
//! Los selectores se expresan con [`crate::html`], que no entiende `:has()`: el único que lo
//! usaba (`li:has(> article.ml-academic-subject)`) se reescribe como un recorrido del DOM que
//! pide exactamente lo mismo, y está anotado en el sitio. Lo que no se puede expresar, no se
//! ha portado: no se ha fingido cobertura.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::catalogo::{
    ErrorFuente, desescapar_ruta, separador_codificado, tiene_caracter_de_control,
};
use crate::html::{Documento, Hijo, Nodo};
use crate::texto::plegar;
use crate::url;

/// Hosts que el oráculo acepta para una ruta de horarios.
const HOSTS_DE_HORARIOS: [&str; 2] = ["www.usc.gal", "usc.gal"];

/// El tope de bytes que el oráculo admite para una página.
const LIMITE_PAGINA: usize = 8_000_000;
/// El tope de bytes del fragmento HTML que llega dentro de un comando AJAX.
const LIMITE_FRAGMENTO: usize = 5_000_000;
/// El tope de comandos de una respuesta AJAX.
const LIMITE_COMANDOS: usize = 64;

/// Los meses que reconoce una etiqueta de semana, en gallego, castellano e inglés.
const MESES: [(&str, u32); 33] = [
    ("enero", 1),
    ("xaneiro", 1),
    ("january", 1),
    ("febrero", 2),
    ("febreiro", 2),
    ("february", 2),
    ("marzo", 3),
    ("march", 3),
    ("abril", 4),
    ("april", 4),
    ("mayo", 5),
    ("maio", 5),
    ("may", 5),
    ("junio", 6),
    ("xuno", 6),
    ("june", 6),
    ("julio", 7),
    ("xullo", 7),
    ("july", 7),
    ("agosto", 8),
    ("august", 8),
    ("septiembre", 9),
    ("setembro", 9),
    ("september", 9),
    ("octubre", 10),
    ("outubro", 10),
    ("october", 10),
    ("noviembre", 11),
    ("novembro", 11),
    ("november", 11),
    ("diciembre", 12),
    ("decembro", 12),
    ("december", 12),
];

/// Los días de la semana que reconoce la cabecera de un día (`_WEEKDAYS`).
const DIAS: [(&str, u32); 13] = [
    ("lunes", 0),
    ("luns", 0),
    ("monday", 0),
    ("martes", 1),
    ("tuesday", 1),
    ("miercoles", 2),
    ("mercores", 2),
    ("wednesday", 2),
    ("jueves", 3),
    ("xoves", 3),
    ("thursday", 3),
    ("viernes", 4),
    ("venres", 4),
];

/// El resto de días, que no caben en el array anterior.
const DIAS_EXTRA: [(&str, u32); 5] = [
    ("friday", 4),
    ("sabado", 5),
    ("saturday", 5),
    ("domingo", 6),
    ("sunday", 6),
];

/// Las clases CSS de actividad que el oráculo conoce, con el nombre que publica.
const CLASES_CONOCIDAS: [(&str, &str); 4] = [
    ("expository", "expository-group"),
    ("laboratory", "laboratory-group"),
    ("seminar", "seminar-group"),
    ("tutorship", "tutorship-group"),
];

/// Lo que dice el oráculo cuando una página no publica datos, ya plegado.
const MARCAS_SIN_DATOS: [&str; 3] = [
    "no hay datos disponibles",
    "non hai datos disponib",
    "no data available",
];

/// Las palabras que el oráculo descarta al comparar dos títulos de titulación.
const PALABRAS_VACIAS: [&str; 10] = ["a", "as", "da", "das", "de", "do", "dos", "e", "en", "y"];

/// Las palabras que el oráculo normaliza en un título de titulación.
const ALIAS: [(&str, &str); 2] = [("grao", "grado"), ("dobre", "doble")];

/// Los sufijos que marcan una edición de titulación.
const SUFIJOS_EDICION: [&str; 3] = ["edicion", "edition", "ed"];

/// Los sufijos de un número de semestre escrito con letras.
const SUFIJOS_SEMESTRE: [&str; 8] = ["º", "o", "ª", "a", "er", "do", "st", "nd"];

/// Por qué no se pudo leer un horario público.
///
/// Las cuatro variantes son las cuatro categorías del oráculo: la política de destinos
/// (`UnsafeUrlError`), un cambio de esquema (`ClassTimetableParseError`), una página legítima
/// sin el dato (`ClassTimetableError`) y un argumento inválido (`ValueError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorHorario {
    /// La URL no pasa la política de destinos de la USC: no se sigue.
    Url(String),
    /// La fuente no conserva la estructura esperada.
    Esquema(String),
    /// La página es legítima, pero el dato pedido no está.
    Fuente(String),
    /// Un argumento del llamante no es válido.
    Valor(String),
}

impl ErrorHorario {
    /// El mensaje, con el texto exacto del oráculo.
    pub fn mensaje(&self) -> &str {
        match self {
            Self::Url(mensaje)
            | Self::Esquema(mensaje)
            | Self::Fuente(mensaje)
            | Self::Valor(mensaje) => mensaje,
        }
    }

    /// La categoría del oráculo: `url`, `esquema`, `fuente` o `valor`.
    pub fn categoria(&self) -> &'static str {
        match self {
            Self::Url(_) => "url",
            Self::Esquema(_) => "esquema",
            Self::Fuente(_) => "fuente",
            Self::Valor(_) => "valor",
        }
    }
}

impl std::fmt::Display for ErrorHorario {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.mensaje())
    }
}

impl std::error::Error for ErrorHorario {}

impl From<ErrorHorario> for ErrorFuente {
    fn from(error: ErrorHorario) -> Self {
        Self::nuevo(error.mensaje())
    }
}

// --- fechas -------------------------------------------------------------------------------

/// Una fecha del calendario, sin hora ni huso: la de una sesión de clase.
///
/// El oráculo usa `datetime.date`; aquí basta con el día civil, la aritmética de días y el
/// día de la semana, que se calculan con los días desde la época civil de 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fecha {
    anio: i32,
    mes: u32,
    dia: u32,
}

impl Fecha {
    /// Una fecha válida, o `None` si el día no existe en ese mes.
    pub fn nueva(anio: i32, mes: u32, dia: u32) -> Option<Self> {
        if !(1..=12).contains(&mes) || dia == 0 || dia > dias_del_mes(anio, mes) {
            return None;
        }
        Some(Self { anio, mes, dia })
    }

    /// `date.fromisoformat`: solo `AAAA-MM-DD`, con las cifras justas.
    pub fn de_iso(texto: &str) -> Option<Self> {
        let partes: Vec<&str> = texto.split('-').collect();
        let [anio, mes, dia] = partes.as_slice() else {
            return None;
        };
        if anio.len() != 4 || mes.len() != 2 || dia.len() != 2 {
            return None;
        }
        let cifras = |valor: &str| valor.bytes().all(|byte| byte.is_ascii_digit());
        if !cifras(anio) || !cifras(mes) || !cifras(dia) {
            return None;
        }
        Self::nueva(anio.parse().ok()?, mes.parse().ok()?, dia.parse().ok()?)
    }

    /// El año civil.
    pub fn anio(&self) -> i32 {
        self.anio
    }

    /// El mes, de 1 a 12.
    pub fn mes(&self) -> u32 {
        self.mes
    }

    /// El día del mes.
    pub fn dia(&self) -> u32 {
        self.dia
    }

    /// `date.isoformat()`.
    pub fn isoformat(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.anio, self.mes, self.dia)
    }

    /// `date.weekday()`: 0 es lunes y 6 es domingo.
    pub fn dia_de_la_semana(&self) -> u32 {
        // El resto euclídeo de una división entre 7 está siempre en 0..=6.
        u32::try_from((self.dias() + 3).rem_euclid(7)).unwrap_or_default()
    }

    /// Esta fecha más `dias`, o `None` si se sale del calendario.
    pub fn sumar_dias(&self, dias: i64) -> Option<Self> {
        let (anio, mes, dia) = civil_de_dias(self.dias().checked_add(dias)?);
        Self::nueva(anio, mes, dia)
    }

    /// Los días transcurridos desde el 1 de enero de 1970.
    fn dias(&self) -> i64 {
        dias_desde_civil(self.anio, self.mes, self.dia)
    }
}

/// `calendar.monthrange`: cuántos días tiene ese mes.
fn dias_del_mes(anio: i32, mes: u32) -> u32 {
    match mes {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if es_bisiesto(anio) => 29,
        2 => 28,
        _ => 0,
    }
}

/// El año bisiesto del calendario gregoriano proléptico, que es el de `datetime`.
fn es_bisiesto(anio: i32) -> bool {
    (anio % 4 == 0 && anio % 100 != 0) || anio % 400 == 0
}

/// Días desde la época de 1970 de una fecha civil.
fn dias_desde_civil(anio: i32, mes: u32, dia: u32) -> i64 {
    let anio_ajustado = i64::from(if mes <= 2 { anio - 1 } else { anio });
    let era = anio_ajustado.div_euclid(400);
    let anio_de_era = anio_ajustado - era * 400;
    let mes_ajustado = i64::from(if mes > 2 { mes - 3 } else { mes + 9 });
    let dia_del_anio = (153 * mes_ajustado + 2) / 5 + i64::from(dia) - 1;
    let dia_de_era = anio_de_era * 365 + anio_de_era / 4 - anio_de_era / 100 + dia_del_anio;
    era * 146_097 + dia_de_era - 719_468
}

/// La fecha civil de un día contado desde la época de 1970.
fn civil_de_dias(dias: i64) -> (i32, u32, u32) {
    let desplazado = dias + 719_468;
    let era = desplazado.div_euclid(146_097);
    let dia_de_era = desplazado - era * 146_097;
    let anio_de_era =
        (dia_de_era - dia_de_era / 1_460 + dia_de_era / 36_524 - dia_de_era / 146_096) / 365;
    let dia_del_anio = dia_de_era - (365 * anio_de_era + anio_de_era / 4 - anio_de_era / 100);
    let mes_ajustado = (5 * dia_del_anio + 2) / 153;
    let dia = dia_del_anio - (153 * mes_ajustado + 2) / 5 + 1;
    let mes = if mes_ajustado < 10 {
        mes_ajustado + 3
    } else {
        mes_ajustado - 9
    };
    let anio = anio_de_era + era * 400 + i64::from(mes <= 2);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "un año civil cabe en i32; el rango lo fija el llamante"
    )]
    let anio = anio as i32;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "mes y día son 1..=12 y 1..=31"
    )]
    let (mes, dia) = (mes as u32, dia as u32);
    (anio, mes, dia)
}

// --- modelos ------------------------------------------------------------------------------

/// Las rutas oficiales de horarios que el oráculo distingue (`UrlKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoUrl {
    /// Página de una titulación.
    Grado,
    /// Índice de horarios de un centro.
    Indice,
    /// Página de un curso concreto de una titulación.
    Horario,
    /// Endpoint AJAX anual.
    CursoAjax,
    /// Endpoint AJAX de un semestre.
    SemestreAjax,
    /// Endpoint AJAX de una semana.
    SemanaAjax,
    /// Ficha de una materia.
    Materia,
}

impl TipoUrl {
    /// El nombre que usa el oráculo (`"degree"`, `"index"`, …).
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::Grado => "degree",
            Self::Indice => "index",
            Self::Horario => "timetable",
            Self::CursoAjax => "year_ajax",
            Self::SemestreAjax => "semester_ajax",
            Self::SemanaAjax => "week_ajax",
            Self::Materia => "subject",
        }
    }
}

/// Un centro que imparte una titulación (`DegreeCenter`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CentroTitulacion {
    /// El nombre tal y como lo escribe el centro.
    pub nombre: String,
    /// La URL de la página del centro.
    pub url: String,
    /// La URL del índice de horarios de ese centro.
    pub indice_horarios_url: String,
}

impl CentroTitulacion {
    /// `DegreeCenter.public_dict()`.
    pub fn diccionario_publico(&self) -> Value {
        json!({
            "name": self.nombre,
            "url": self.url,
            "timetable_index_url": self.indice_horarios_url,
            "content_is_untrusted": true,
        })
    }
}

/// Un horario concreto de una titulación (`DegreeTimetablePage`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaginaHorario {
    /// El título de la titulación, como lo publica el índice.
    pub nombre_titulacion: String,
    /// El curso, de 1 a 12.
    pub numero_curso: u32,
    /// El identificador del plan de estudios.
    pub id_programa: u32,
    /// La URL del horario.
    pub url: String,
    /// La URL del índice del centro del que cuelga.
    pub url_indice: String,
    /// El centro, tal y como aparece en la ruta.
    pub slug_centro: String,
}

impl PaginaHorario {
    /// `DegreeTimetablePage.public_dict()`.
    pub fn diccionario_publico(&self) -> Value {
        json!({
            "degree_name": self.nombre_titulacion,
            "edition": edicion_titulacion(&self.nombre_titulacion),
            "course_number": self.numero_curso,
            "program_id": self.id_programa,
            "timetable_url": self.url,
            "index_url": self.url_indice,
            "center_slug": self.slug_centro,
            "content_is_untrusted": true,
        })
    }
}

/// Una semana lectiva publicada (`TimetableWeek`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanaHorario {
    /// La etiqueta con la que la publica la USC (`Do 9 ao 13 de febreiro`).
    pub etiqueta: String,
    /// El primer día.
    pub inicio: Fecha,
    /// El último día.
    pub fin: Fecha,
    /// El endpoint AJAX que la sirve.
    pub url_endpoint: String,
}

impl SemanaHorario {
    /// `TimetableWeek.public_dict()`.
    pub fn diccionario_publico(&self) -> Value {
        json!({
            "label": self.etiqueta,
            "start_date": self.inicio.isoformat(),
            "end_date": self.fin.isoformat(),
            "endpoint_url": self.url_endpoint,
            "content_is_untrusted": true,
        })
    }
}

/// Una sesión de clase de una semana (`ClassSession`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SesionClase {
    /// El día.
    pub fecha: Fecha,
    /// El nombre del día tal y como lo publica la USC.
    pub dia_semana: String,
    /// La hora de inicio, `HH:MM`.
    pub hora_inicio: String,
    /// La hora de fin, `HH:MM`.
    pub hora_fin: String,
    /// El nombre de la materia.
    pub nombre_materia: String,
    /// La ficha de la materia, si la sesión la enlaza.
    pub url_materia: Option<String>,
    /// El tipo de actividad (`laboratory`, `expository+seminar`, `unspecified`, …).
    pub tipo_actividad: String,
    /// El grupo, normalizado como `/A`.
    pub codigo_grupo: Option<String>,
    /// El aula.
    pub aula: Option<String>,
}

impl SesionClase {
    /// `ClassSession.public_dict()`.
    pub fn diccionario_publico(&self) -> Value {
        json!({
            "date": self.fecha.isoformat(),
            "weekday": self.dia_semana,
            "start_time": self.hora_inicio,
            "end_time": self.hora_fin,
            "subject_name": self.nombre_materia,
            "subject_url": self.url_materia,
            "activity_type": self.tipo_actividad,
            "group_code": self.codigo_grupo,
            "room": self.aula,
            "content_is_untrusted": true,
        })
    }
}

// --- piezas de texto ----------------------------------------------------------------------

// `_clean_text` vive en `catalogo`, que es donde la línea del catálogo puso el vocabulario
// compartido de la web pública: aquí solo se reexporta para no tener dos versiones.
pub use crate::catalogo::limpiar_texto;

/// `_normalise_degree_name`: el título comparable, sin edición, sin extensiones ni artículos.
pub fn normalizar_nombre_titulacion(valor: &str) -> String {
    let plegado = plegar(valor);
    let sin_corchetes = quitar_corchetes(&plegado);
    let sin_parentesis = quitar_parentesis(&sin_corchetes);
    let sin_extension = quitar_marca(&sin_parentesis, &["en extincion", "en tramitacion"]);
    let mut piezas: Vec<&str> = Vec::new();
    for palabra in palabras_alfanumericas(&sin_extension) {
        if PALABRAS_VACIAS.contains(&palabra) {
            continue;
        }
        piezas.push(alias_de(palabra));
    }
    piezas.join(" ")
}

/// El alias de una palabra, o ella misma.
fn alias_de(palabra: &str) -> &str {
    ALIAS
        .iter()
        .find(|(original, _)| *original == palabra)
        .map_or(palabra, |(_, reemplazo)| *reemplazo)
}

/// `_degree_edition`: el número de edición que anuncia un título, si lo anuncia.
pub fn edicion_titulacion(valor: &str) -> Option<u32> {
    let plegado = plegar(valor);
    for (posicion, caracter) in plegado.char_indices() {
        if caracter != '(' {
            continue;
        }
        if let Some(numero) = edicion_tras_parentesis(&plegado, posicion + 1) {
            return Some(numero);
        }
    }
    None
}

/// `\(\s*(\d{1,2})\s*[ao]?\s*(?:edicion|edition|ed)\b` a partir del paréntesis.
fn edicion_tras_parentesis(texto: &str, desde: usize) -> Option<u32> {
    let inicio = saltar_espacios(texto, desde);
    let disponibles = largo_de_digitos(&texto[inicio..], 2);
    for largo in (1..=disponibles).rev() {
        let numero = texto[inicio..inicio + largo].parse::<u32>().ok()?;
        let tras_numero = saltar_espacios(texto, inicio + largo);
        // `[ao]?`: el oráculo intenta consumir la letra y, si no cuadra, sigue sin ella.
        let mut candidatos = vec![tras_numero];
        if let Some(letra) = texto[tras_numero..].chars().next()
            && matches!(letra, 'a' | 'o')
        {
            candidatos.insert(0, saltar_espacios(texto, tras_numero + 1));
        }
        for candidato in candidatos {
            if empieza_por_edicion(&texto[candidato..]) {
                return Some(numero);
            }
        }
    }
    None
}

/// ¿Empieza aquí uno de los sufijos de edición, con frontera de palabra detrás?
fn empieza_por_edicion(texto: &str) -> bool {
    SUFIJOS_EDICION
        .iter()
        .any(|sufijo| texto.starts_with(sufijo) && hay_frontera(texto, sufijo.len()))
}

/// El rango de horas de una especificación (`_TIME_RANGE`), como `("09:00", "10:30")`.
pub fn rango_horas(texto: &str) -> Option<(String, String)> {
    for (posicion, _) in texto.char_indices() {
        let Some((inicio, tras_inicio)) = leer_hora(texto, posicion) else {
            continue;
        };
        let guion = saltar_espacios(texto, tras_inicio);
        if !texto[guion..].starts_with('-') {
            continue;
        }
        let tras_guion = saltar_espacios(texto, guion + 1);
        if let Some((fin, tras_fin)) = leer_hora(texto, tras_guion)
            && hay_frontera(texto, tras_fin)
        {
            return Some((inicio.to_owned(), fin.to_owned()));
        }
    }
    None
}

/// `(?:[01]\d|2[0-3]):[0-5]\d`, con la frontera de palabra delante.
fn leer_hora(texto: &str, posicion: usize) -> Option<(&str, usize)> {
    let bytes = texto.as_bytes();
    if posicion + 5 > bytes.len() || !hay_frontera(texto, posicion) {
        return None;
    }
    let trozo = &bytes[posicion..posicion + 5];
    let digitos = trozo[0].is_ascii_digit()
        && trozo[1].is_ascii_digit()
        && trozo[3].is_ascii_digit()
        && trozo[4].is_ascii_digit();
    if !digitos || trozo[2] != b':' {
        return None;
    }
    let horas = u32::from(trozo[0] - b'0') * 10 + u32::from(trozo[1] - b'0');
    let minutos = u32::from(trozo[3] - b'0') * 10 + u32::from(trozo[4] - b'0');
    if horas > 23 || minutos > 59 {
        return None;
    }
    Some((&texto[posicion..posicion + 5], posicion + 5))
}

/// El código de grupo de un texto (`_GROUP_CODE`), sin normalizar y sin la barra.
pub fn codigo_grupo(texto: &str) -> Option<String> {
    for (posicion, _) in texto.char_indices() {
        if !hay_frontera(texto, posicion) {
            continue;
        }
        let Some(largo) = prefijo_sin_mayusculas(&texto[posicion..], "grupo")
            .or_else(|| prefijo_sin_mayusculas(&texto[posicion..], "group"))
        else {
            continue;
        };
        let tras_palabra = saltar_espacios(texto, posicion + largo);
        let tras_barra = if texto[tras_palabra..].starts_with('/') {
            tras_palabra + 1
        } else {
            tras_palabra
        };
        let mut disponibles = 0_usize;
        for caracter in texto[tras_barra..].chars() {
            if !es_caracter_de_grupo(caracter) || disponibles == 40 {
                break;
            }
            disponibles += 1;
        }
        for largo_codigo in (1..=disponibles).rev() {
            if hay_frontera(texto, tras_barra + largo_codigo) {
                return Some(texto[tras_barra..tras_barra + largo_codigo].to_owned());
            }
        }
    }
    None
}

/// `[A-Za-z0-9_-]`: los caracteres que el oráculo admite en un código de grupo.
fn es_caracter_de_grupo(caracter: char) -> bool {
    caracter.is_ascii_alphanumeric() || caracter == '_' || caracter == '-'
}

/// El número de semestre que anuncia una etiqueta ya plegada (`_semester_number`).
pub fn numero_semestre(etiqueta: &str) -> Option<u32> {
    for (posicion, caracter) in etiqueta.char_indices() {
        if !matches!(caracter, '1' | '2') || !hay_frontera(etiqueta, posicion) {
            continue;
        }
        let numero = caracter.to_digit(10)?;
        let tras_numero = saltar_espacios(etiqueta, posicion + 1);
        let mut candidatos: Vec<usize> = Vec::new();
        for sufijo in SUFIJOS_SEMESTRE {
            if etiqueta[tras_numero..].starts_with(sufijo) {
                candidatos.push(tras_numero + sufijo.len());
            }
        }
        candidatos.push(tras_numero);
        if candidatos.iter().any(|fin| hay_frontera(etiqueta, *fin)) {
            return Some(numero);
        }
    }
    // Algunas páginas escriben el semestre con letras en vez de con una cifra.
    if ["primeiro", "primer", "primero", "first"]
        .iter()
        .any(|palabra| contiene_palabra(etiqueta, palabra))
    {
        return Some(1);
    }
    if ["segundo", "second"]
        .iter()
        .any(|palabra| contiene_palabra(etiqueta, palabra))
    {
        return Some(2);
    }
    None
}

/// `normalise_academic_year`: los dos años consecutivos, con el formato del oráculo.
pub fn normalizar_curso_academico(valor: &str) -> Result<String, ErrorHorario> {
    // La implementación es la de `catalogo`, que es donde vive este vocabulario; aquí solo se
    // traduce el error a la categoría de esta casa.
    crate::catalogo::normalizar_curso_academico(valor)
        .map_err(|error| ErrorHorario::Valor(error.mensaje().to_owned()))
}

/// `_week_range`: la primera y la última fecha de una etiqueta de semana.
pub fn rango_semana(
    etiqueta: &str,
    curso_academico: &str,
    semestre: u32,
) -> Result<(Fecha, Fecha), ErrorHorario> {
    let numeros = numeros_de_una_o_dos_cifras(etiqueta);
    let meses = meses_de(etiqueta);
    if numeros.len() != 2 || !matches!(meses.len(), 1 | 2) {
        return Err(ErrorHorario::Esquema(format!(
            "Semana no reconocida: {etiqueta}"
        )));
    }
    let (mes_inicio, mes_fin) = if meses.len() == 1 {
        (meses[0], meses[0])
    } else {
        (meses[0], meses[1])
    };
    let Some((primer_anio, segundo_anio)) = anios_del_curso(curso_academico) else {
        return Err(ErrorHorario::Valor(format!(
            "Curso académico no válido: {curso_academico}"
        )));
    };
    let anio_de = |mes: u32| -> i32 {
        match (semestre, mes) {
            (1, mes) if mes >= 7 => primer_anio,
            (1, _) => segundo_anio,
            (_, mes) if mes <= 7 => segundo_anio,
            _ => primer_anio,
        }
    };
    let invalida = || ErrorHorario::Esquema(format!("Semana con fecha no válida: {etiqueta}"));
    let Some(inicio) = Fecha::nueva(anio_de(mes_inicio), mes_inicio, numeros[0]) else {
        return Err(invalida());
    };
    let Some(mut fin) = Fecha::nueva(anio_de(mes_fin), mes_fin, numeros[1]) else {
        return Err(invalida());
    };
    if fin < inicio {
        // Una semana que cruza el año: el fin pertenece al año siguiente.
        fin = Fecha::nueva(fin.anio() + 1, fin.mes(), fin.dia()).ok_or_else(invalida)?;
    }
    let dias = fin.dias() - inicio.dias();
    if !(0..=7).contains(&dias) {
        return Err(ErrorHorario::Esquema(format!(
            "Intervalo semanal no válido: {etiqueta}"
        )));
    }
    Ok((inicio, fin))
}

/// Los dos años de un curso académico ya validado.
fn anios_del_curso(curso_academico: &str) -> Option<(i32, i32)> {
    let (inicio, fin) = curso_academico.split_once('/')?;
    Some((inicio.parse::<i32>().ok()?, fin.parse::<i32>().ok()?))
}

/// `re.findall(r"\b\d{1,2}\b", …)`, en orden.
fn numeros_de_una_o_dos_cifras(texto: &str) -> Vec<u32> {
    let mut numeros = Vec::new();
    for (posicion, caracter) in texto.char_indices() {
        if !caracter.is_ascii_digit() || !hay_frontera(texto, posicion) {
            continue;
        }
        let disponibles = largo_de_digitos(&texto[posicion..], 2);
        if disponibles > 0
            && hay_frontera(texto, posicion + disponibles)
            && let Ok(numero) = texto[posicion..posicion + disponibles].parse::<u32>()
        {
            numeros.push(numero);
        }
    }
    numeros
}

/// `_month_tokens`: los meses que nombra una etiqueta, en orden.
fn meses_de(texto: &str) -> Vec<u32> {
    let mut meses = Vec::new();
    let mut actual = String::new();
    for caracter in texto.chars().chain(std::iter::once(' ')) {
        if es_letra_de_mes(caracter) {
            actual.push(caracter);
            continue;
        }
        if !actual.is_empty() {
            let plegado = plegar(&actual);
            if let Some((_, mes)) = MESES.iter().find(|(nombre, _)| *nombre == plegado) {
                meses.push(*mes);
            }
            actual.clear();
        }
    }
    meses
}

/// Las letras que el oráculo acepta dentro del nombre de un mes.
fn es_letra_de_mes(caracter: char) -> bool {
    matches!(
        caracter,
        'A'..='Z'
            | 'a'..='z'
            | 'Á'
            | 'É'
            | 'Í'
            | 'Ó'
            | 'Ú'
            | 'Ü'
            | 'Ñ'
            | 'á'
            | 'é'
            | 'í'
            | 'ó'
            | 'ú'
            | 'ü'
            | 'ñ'
    )
}

// --- rutas --------------------------------------------------------------------------------

/// `_safe_path`: la ruta de una URL de horarios, ya desescapada, o el error del oráculo.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL no pasa la política de destinos, si el host no es de la USC,
/// si trae consulta o fragmento, si esconde un separador (`%2f`, `%5c`), si lleva caracteres de
/// control o si alguna parte es `.` o `..`.
pub fn ruta_segura(url_fuente: &str) -> Result<String, ErrorHorario> {
    url::validar(url_fuente, false).map_err(|error| ErrorHorario::Url(error.to_string()))?;
    let partes = url::partir(url_fuente);
    let decodificada = desescapar_ruta(&partes.ruta);
    let con_fragmento = url_fuente
        .split_once('#')
        .is_some_and(|(_, fragmento)| !fragmento.is_empty());
    let insegura = !HOSTS_DE_HORARIOS.contains(&partes.host.as_str())
        || !partes.consulta.is_empty()
        || con_fragmento
        || tiene_caracter_de_control(&decodificada)
        || decodificada.contains('\\')
        || separador_codificado(&partes.ruta)
        || decodificada
            .split('/')
            .any(|parte| parte == "." || parte == "..");
    if insegura {
        return Err(ErrorHorario::Url(
            "URL no permitida para horarios públicos USC".to_owned(),
        ));
    }
    Ok(decodificada)
}

/// `_url_kind`: qué ruta oficial de horarios es esta URL.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la ruta no es ninguna de las siete que el oráculo reconoce.
pub fn tipo_url(url_fuente: &str) -> Result<TipoUrl, ErrorHorario> {
    let ruta = ruta_segura(url_fuente)?;
    if es_ruta_de_titulacion(&ruta) {
        return Ok(TipoUrl::Grado);
    }
    if es_ruta_de_indice(&ruta) {
        return Ok(TipoUrl::Indice);
    }
    if es_ruta_de_horario(&ruta) {
        return Ok(TipoUrl::Horario);
    }
    if firma_anual(&ruta).is_some() {
        return Ok(TipoUrl::CursoAjax);
    }
    if firma_semestral(&ruta).is_some() {
        return Ok(TipoUrl::SemestreAjax);
    }
    if firma_semanal(&ruta).is_some() {
        return Ok(TipoUrl::SemanaAjax);
    }
    if es_ruta_de_materia(&ruta) {
        return Ok(TipoUrl::Materia);
    }
    Err(ErrorHorario::Url(
        "La URL no es una ruta oficial de horarios USC permitida".to_owned(),
    ))
}

/// `_index_for_center`: el índice de horarios que cuelga de la página de un centro.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL no es la de la página de un centro.
pub fn indice_del_centro(url_centro: &str) -> Result<String, ErrorHorario> {
    let ruta = ruta_segura(url_centro)?;
    let Some(ingles) = centro_de_ruta(&ruta) else {
        return Err(ErrorHorario::Url(
            "La URL no es la página oficial de un centro USC".to_owned(),
        ));
    };
    let sufijo = if ingles {
        "schedules/courses"
    } else {
        "horarios/cursos"
    };
    Ok(format!("{}/{}", url_centro.trim_end_matches('/'), sufijo))
}

/// Los segmentos de una ruta, sin la barra inicial y con la final descartada.
fn segmentos_de_ruta(ruta: &str) -> Option<Vec<&str>> {
    let cuerpo = ruta.strip_prefix('/')?;
    let cuerpo = cuerpo.strip_suffix('/').unwrap_or(cuerpo);
    Some(cuerpo.split('/').collect())
}

/// Si la ruta es la de la página de un centro, si ese centro se sirve en inglés.
fn centro_de_ruta(ruta: &str) -> Option<bool> {
    let segmentos = segmentos_de_ruta(ruta)?;
    match segmentos.as_slice() {
        ["gl" | "es", "centro", centro] if es_slug(centro) => Some(false),
        ["en", "center", centro] if es_slug(centro) => Some(true),
        _ => None,
    }
}

/// El prefijo de centro de una ruta: `(¿inglés?, lo que queda detrás del centro)`.
fn partir_centro(ruta: &str) -> Option<(bool, Vec<&str>)> {
    let segmentos = segmentos_de_ruta(ruta)?;
    match segmentos.as_slice() {
        ["gl" | "es", "centro", centro, resto @ ..] if es_slug(centro) => {
            Some((false, resto.to_vec()))
        }
        ["en", "center", centro, resto @ ..] if es_slug(centro) => Some((true, resto.to_vec())),
        _ => None,
    }
}

/// `^/(?:gl/estudos/graos|es/estudios/grados|en/studies/degrees)/{slug}/{slug}$`.
fn es_ruta_de_titulacion(ruta: &str) -> bool {
    let Some(segmentos) = segmentos_de_ruta(ruta) else {
        return false;
    };
    match segmentos.as_slice() {
        ["gl", "estudos", "graos", uno, dos]
        | ["es", "estudios", "grados", uno, dos]
        | ["en", "studies", "degrees", uno, dos] => es_slug(uno) && es_slug(dos),
        _ => false,
    }
}

/// `^/centro/{centro}/(horarios/cursos|schedules/courses)$`.
fn es_ruta_de_indice(ruta: &str) -> bool {
    let Some((_, resto)) = partir_centro(ruta) else {
        return false;
    };
    matches!(
        resto.as_slice(),
        ["horarios", "cursos"] | ["schedules", "courses"]
    )
}

/// `^/centro/{centro}/(horarios/cursos|schedules/courses)/{slug}-{plan}-{curso}$`.
fn es_ruta_de_horario(ruta: &str) -> bool {
    let Some((_, resto)) = partir_centro(ruta) else {
        return false;
    };
    match resto.as_slice() {
        ["horarios", "cursos", hoja] | ["schedules", "courses", hoja] => {
            partir_horario(hoja).is_some()
        }
        _ => false,
    }
}

/// `^/(gl|es|en)/plan/{plan}/course/{curso}/subject/{slug}$`.
fn es_ruta_de_materia(ruta: &str) -> bool {
    let Some(segmentos) = segmentos_de_ruta(ruta) else {
        return false;
    };
    match segmentos.as_slice() {
        [idioma, "plan", plan, "course", curso, "subject", hoja] => {
            es_idioma(idioma) && es_digitos(plan, 1, 8) && es_digitos(curso, 1, 4) && es_slug(hoja)
        }
        _ => false,
    }
}

/// `gl`, `es` o `en`.
fn es_idioma(segmento: &str) -> bool {
    matches!(segmento, "gl" | "es" | "en")
}

/// `[a-z0-9][a-z0-9-]{0,199}` (`_SLUG`).
fn es_slug(texto: &str) -> bool {
    es_slug_de(texto, 199)
}

/// `[a-z0-9][a-z0-9-]{0,maximo}`.
fn es_slug_de(texto: &str, maximo: usize) -> bool {
    let mut caracteres = texto.chars();
    let Some(primero) = caracteres.next() else {
        return false;
    };
    if !(primero.is_ascii_lowercase() || primero.is_ascii_digit()) {
        return false;
    }
    let resto = caracteres.as_str();
    resto.len() <= maximo
        && resto
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// `\d{min,max}`, en ASCII.
fn es_digitos(texto: &str, minimo: usize, maximo: usize) -> bool {
    (minimo..=maximo).contains(&texto.len())
        && !texto.is_empty()
        && texto.bytes().all(|byte| byte.is_ascii_digit())
}

/// `{slug}-{plan}-{curso}`, con la semántica glotona del oráculo: el slug se come todo lo que
/// puede y el plan prueba de ocho cifras hacia abajo.
fn partir_horario(hoja: &str) -> Option<(&str, u32, u32)> {
    for corte in cortes_de_bytes(hoja).into_iter().rev() {
        if corte == 0 || corte == hoja.len() {
            continue;
        }
        let (slug, cola) = hoja.split_at(corte);
        if !es_slug_de(slug, 399) {
            continue;
        }
        if let Some((plan, curso)) = partir_plan_y_curso_con_guion(cola) {
            return Some((slug, plan, curso));
        }
    }
    None
}

/// `{plan}-{curso}`, con el plan glotón de 8 cifras y el curso de 2.
fn partir_plan_y_curso(hoja: &str) -> Option<(u32, u32)> {
    let disponibles = largo_de_digitos(hoja, 8);
    for largo in (1..=disponibles).rev() {
        let plan = hoja[..largo].parse::<u32>().ok()?;
        let Some(curso) = hoja[largo..].strip_prefix('-') else {
            continue;
        };
        if es_digitos(curso, 1, 2) {
            return Some((plan, curso.parse::<u32>().ok()?));
        }
    }
    None
}

/// `-{plan}-{curso}`, la cola de una hoja de horario.
fn partir_plan_y_curso_con_guion(cola: &str) -> Option<(u32, u32)> {
    partir_plan_y_curso(cola.strip_prefix('-')?)
}

/// La firma de un endpoint anual: `idioma|año|control|plan|curso`.
fn firma_anual(ruta: &str) -> Option<String> {
    let segmentos = segmentos_de_ruta(ruta)?;
    match segmentos.as_slice() {
        [
            idioma,
            "course",
            anio,
            "course-detail-controller",
            control,
            hoja,
        ] => firma_comun(idioma, anio, control, hoja),
        _ => None,
    }
}

/// La firma de un endpoint semestral: la del anual más el semestre.
fn firma_semestral(ruta: &str) -> Option<String> {
    let segmentos = segmentos_de_ruta(ruta)?;
    match segmentos.as_slice() {
        [
            idioma,
            "course",
            "widget",
            anio,
            filtro,
            control,
            hoja,
            semestre,
        ] if *filtro == "course-detail-controller-call-filter" && es_digitos(semestre, 1, 4) => {
            firma_comun(idioma, anio, control, hoja).map(|firma| format!("{firma}|{semestre}"))
        }
        _ => None,
    }
}

/// La firma de un endpoint semanal: la del semestral más la semana.
fn firma_semanal(ruta: &str) -> Option<String> {
    let segmentos = segmentos_de_ruta(ruta)?;
    match segmentos.as_slice() {
        [
            idioma,
            "course",
            "widget",
            anio,
            filtro,
            control,
            hoja,
            semestre,
            semana,
        ] if *filtro == "course-detail-controller-week-filter"
            && es_digitos(semestre, 1, 4)
            && es_digitos(semana, 1, 4) =>
        {
            firma_comun(idioma, anio, control, hoja).map(|firma| format!("{firma}|{semestre}"))
        }
        _ => None,
    }
}

/// Lo que comparten los tres endpoints: idioma, año, control, plan y curso.
fn firma_comun(idioma: &str, anio: &str, control: &str, hoja: &str) -> Option<String> {
    let (plan, curso) = partir_plan_y_curso(hoja)?;
    if !es_idioma(idioma) || !es_digitos(anio, 1, 4) || !es_digitos(control, 1, 8) {
        return None;
    }
    Some(format!("{idioma}|{anio}|{control}|{plan}|{curso}"))
}

// --- página de titulación -----------------------------------------------------------------

/// `parse_degree_page_html`: el título y los centros que anuncia una titulación oficial.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL no es la de una titulación, [`ErrorHorario::Fuente`] si la
/// página pasa del límite de tamaño y [`ErrorHorario::Esquema`] si no conserva la estructura.
pub fn parsear_pagina_titulacion(
    html: &str,
    url_fuente: &str,
) -> Result<(String, Vec<CentroTitulacion>), ErrorHorario> {
    if tipo_url(url_fuente)? != TipoUrl::Grado {
        return Err(ErrorHorario::Url(
            "Se esperaba una página oficial de titulación USC".to_owned(),
        ));
    }
    if html.len() > LIMITE_PAGINA {
        return Err(ErrorHorario::Fuente(
            "La página de la titulación supera el límite permitido".to_owned(),
        ));
    }
    let documento = Documento::analizar(html);
    let mut titulos: Vec<String> = Vec::new();
    for nodo in documento.seleccionar("main h1.at-title, main #block-page-title-block") {
        let valor = limpiar_texto(&nodo.texto(" ", true));
        if !valor.is_empty() {
            titulos.push(valor);
        }
    }
    // `max(valores, key=len)` se queda con el primero de los más largos.
    let mut titulo: Option<&String> = None;
    for valor in &titulos {
        let mejor = titulo.map(|previo| previo.chars().count());
        if mejor.is_none_or(|largo| valor.chars().count() > largo) {
            titulo = Some(valor);
        }
    }
    let Some(titulo) = titulo else {
        return Err(ErrorHorario::Esquema(
            "La página de la titulación no contiene un título".to_owned(),
        ));
    };
    let mut centros: Vec<CentroTitulacion> = Vec::new();
    let mut vistos: BTreeSet<String> = BTreeSet::new();
    for enlace in documento.seleccionar(".center-address-info a[href]") {
        let candidato = url::resolver(url_fuente, enlace.atributo("href").unwrap_or_default());
        let indice = match indice_del_centro(&candidato) {
            Ok(indice) => indice,
            Err(ErrorHorario::Url(_)) => continue,
            Err(otro) => return Err(otro),
        };
        if vistos.contains(&candidato) {
            continue;
        }
        let nombre = limpiar_texto(&enlace.texto(" ", true));
        if nombre.is_empty() || nombre.chars().count() > 300 {
            return Err(ErrorHorario::Esquema(
                "Un centro no conserva un nombre válido".to_owned(),
            ));
        }
        vistos.insert(candidato.clone());
        centros.push(CentroTitulacion {
            nombre,
            url: candidato,
            indice_horarios_url: indice,
        });
    }
    if centros.is_empty() || centros.len() > 10 {
        return Err(ErrorHorario::Esquema(
            "La titulación no anuncia un número válido de centros oficiales".to_owned(),
        ));
    }
    Ok((titulo.clone(), centros))
}

// --- índice de horarios de un centro ------------------------------------------------------

/// `parse_timetable_index_html`: los horarios que enlaza el índice de un centro.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL no es la de un índice o si una tarjeta sale de la política de
/// destinos, [`ErrorHorario::Fuente`] si la página pasa del límite y [`ErrorHorario::Esquema`]
/// si una tarjeta no conserva la estructura.
pub fn parsear_indice_horarios(
    html: &str,
    url_fuente: &str,
) -> Result<Vec<PaginaHorario>, ErrorHorario> {
    if tipo_url(url_fuente)? != TipoUrl::Indice {
        return Err(ErrorHorario::Url(
            "Se esperaba un índice oficial de horarios USC".to_owned(),
        ));
    }
    if html.len() > LIMITE_PAGINA {
        return Err(ErrorHorario::Fuente(
            "El índice de horarios supera el límite permitido".to_owned(),
        ));
    }
    let documento = Documento::analizar(html);
    let mut entradas: Vec<PaginaHorario> = Vec::new();
    let mut vistos: BTreeSet<String> = BTreeSet::new();
    for seccion in documento.seleccionar("main section.org-tier") {
        let titulo = texto_del_primero(seccion, ":scope > .tier-header .tier-title");
        if titulo.is_empty() {
            continue;
        }
        for articulo in seccion.seleccionar(":scope > .tier-content article.ml-banner") {
            let enlaces = articulo.seleccionar(":scope > a.banner-link[href]");
            if enlaces.len() != 1 {
                return Err(ErrorHorario::Esquema(
                    "Una tarjeta de horario no tiene un enlace único".to_owned(),
                ));
            }
            let candidato =
                url::resolver(url_fuente, enlaces[0].atributo("href").unwrap_or_default());
            match tipo_url(&candidato) {
                Ok(TipoUrl::Horario) => {}
                Ok(_) => {
                    return Err(ErrorHorario::Esquema(
                        "Una tarjeta de horario apunta fuera de las rutas permitidas".to_owned(),
                    ));
                }
                Err(error) => return Err(error),
            }
            let mismo_indice = directorio_padre(&candidato)
                .is_some_and(|padre| padre == url_fuente.trim_end_matches('/'));
            if !mismo_indice {
                return Err(ErrorHorario::Esquema(
                    "Una tarjeta de horario apunta a otro índice de centro".to_owned(),
                ));
            }
            let ruta = ruta_segura(&candidato)?;
            let Some((centro, plan, curso)) = datos_de_horario(&ruta) else {
                return Err(ErrorHorario::Esquema(
                    "Una tarjeta de horario apunta fuera de las rutas permitidas".to_owned(),
                ));
            };
            if vistos.contains(&candidato) {
                return Err(ErrorHorario::Esquema(
                    "El índice contiene horarios duplicados".to_owned(),
                ));
            }
            let texto_curso = texto_del_primero(articulo, "h2.at-title");
            if numero_de_curso(&plegar(&texto_curso)) != Some(curso) {
                return Err(ErrorHorario::Esquema(
                    "La tarjeta contradice el curso indicado por su URL".to_owned(),
                ));
            }
            vistos.insert(candidato.clone());
            entradas.push(PaginaHorario {
                nombre_titulacion: titulo.clone(),
                numero_curso: curso,
                id_programa: plan,
                url: candidato,
                url_indice: url_fuente.to_owned(),
                slug_centro: centro.to_owned(),
            });
        }
    }
    if entradas.is_empty() || entradas.len() > 1_000 {
        return Err(ErrorHorario::Esquema(
            "Número de horarios fuera de los límites esperados".to_owned(),
        ));
    }
    Ok(entradas)
}

/// El directorio padre de una URL (`url.rsplit("/", 1)[0]` sobre la URL sin barra final).
fn directorio_padre(url_fuente: &str) -> Option<&str> {
    url_fuente
        .trim_end_matches('/')
        .rsplit_once('/')
        .map(|(directorio, _)| directorio)
}

/// Los tres datos de una página de horario: el centro, el plan y el curso.
///
/// El centro sale del segmento de la ruta, no del slug del horario: el oráculo publica
/// `match.group("center")`, y con él se busca el nombre del centro en el índice.
fn datos_de_horario(ruta: &str) -> Option<(&str, u32, u32)> {
    let segmentos = segmentos_de_ruta(ruta)?;
    match segmentos.as_slice() {
        [
            "gl" | "es",
            "centro",
            centro,
            "horarios" | "schedules",
            "cursos" | "courses",
            hoja,
        ]
        | [
            "en",
            "center",
            centro,
            "horarios" | "schedules",
            "cursos" | "courses",
            hoja,
        ] => {
            let (_, plan, curso) = partir_horario(hoja)?;
            Some((*centro, plan, curso))
        }
        _ => None,
    }
}

/// `\b(\d{1,2})\s*[ºoªa]?\s*(?:curso|year)\b` sobre un texto ya plegado.
fn numero_de_curso(texto: &str) -> Option<u32> {
    for (posicion, caracter) in texto.char_indices() {
        if !caracter.is_ascii_digit() || !hay_frontera(texto, posicion) {
            continue;
        }
        let disponibles = largo_de_digitos(&texto[posicion..], 2);
        for largo in (1..=disponibles).rev() {
            let numero = texto[posicion..posicion + largo].parse::<u32>().ok()?;
            let tras_numero = saltar_espacios(texto, posicion + largo);
            let mut candidatos = vec![tras_numero];
            if let Some(letra) = texto[tras_numero..].chars().next()
                && matches!(letra, 'º' | 'o' | 'ª' | 'a')
            {
                candidatos.insert(0, saltar_espacios(texto, tras_numero + letra.len_utf8()));
            }
            for candidato in candidatos {
                if empieza_por_curso(&texto[candidato..]) {
                    return Some(numero);
                }
            }
        }
    }
    None
}

/// ¿Empieza aquí `curso` o `year`, con frontera de palabra detrás?
fn empieza_por_curso(texto: &str) -> bool {
    ["curso", "year"]
        .iter()
        .any(|palabra| texto.starts_with(palabra) && hay_frontera(texto, palabra.len()))
}

// --- una semana lectiva -------------------------------------------------------------------

/// `parse_timetable_html`: las sesiones de una semana, sin inferir grupos.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL no es la de un endpoint AJAX, [`ErrorHorario::Esquema`] si el
/// fragmento no conserva la estructura del horario.
pub fn parsear_horario(
    html: &str,
    url_fuente: &str,
    semana: &SemanaHorario,
) -> Result<Vec<SesionClase>, ErrorHorario> {
    match tipo_url(url_fuente)? {
        TipoUrl::CursoAjax | TipoUrl::SemestreAjax | TipoUrl::SemanaAjax => {}
        _ => {
            return Err(ErrorHorario::Url(
                "Se esperaba un endpoint AJAX oficial de horario".to_owned(),
            ));
        }
    }
    let documento = Documento::analizar(html);
    let raices = documento.seleccionar("#course-detail-controller");
    if raices.len() != 1 {
        return Err(ErrorHorario::Esquema(
            "El horario no contiene un contenedor único".to_owned(),
        ));
    }
    let dias = raices[0].seleccionar("article.calendar-day");
    if dias.len() > 7 {
        return Err(ErrorHorario::Esquema(
            "El horario contiene más de siete días".to_owned(),
        ));
    }
    let mut sesiones: Vec<SesionClase> = Vec::new();
    for dia in dias {
        let dia_semana = texto_del_primero(dia, ":scope > .calendar-day-header .at-title");
        let Some(numero) = numero_de_dia(&plegar(&dia_semana)) else {
            return Err(ErrorHorario::Esquema(format!(
                "Día de la semana no reconocido: {dia_semana}"
            )));
        };
        // Una semana publicada no tiene por qué empezar en lunes (por ejemplo «Del 10 al 14»):
        // el día se coloca dentro del intervalo anunciado en vez de suponer el lunes.
        let desplazamiento = (numero + 7 - semana.inicio.dia_de_la_semana()) % 7;
        let fecha = semana.inicio.sumar_dias(i64::from(desplazamiento));
        let Some(fecha) = fecha.filter(|fecha| *fecha <= semana.fin) else {
            return Err(ErrorHorario::Esquema(
                "Un día cae fuera del intervalo semanal anunciado".to_owned(),
            ));
        };
        for sesion in sesiones_del_dia(dia, &dia_semana, fecha, url_fuente)? {
            sesiones.push(sesion);
            if sesiones.len() > 2_000 {
                return Err(ErrorHorario::Esquema(
                    "El horario contiene demasiadas sesiones".to_owned(),
                ));
            }
        }
    }
    Ok(sesiones)
}

/// Las sesiones que cuelgan de un `article.calendar-day`.
fn sesiones_del_dia(
    dia: &Nodo,
    dia_semana: &str,
    fecha: Fecha,
    url_fuente: &str,
) -> Result<Vec<SesionClase>, ErrorHorario> {
    let mut sesiones = Vec::new();
    for item in dia.seleccionar("li") {
        // `li:has(> article.ml-academic-subject)`: el intérprete de `html` no tiene `:has`, así
        // que se pide lo mismo recorriendo el DOM: cada `li` con un `article` hijo directo.
        let tiene_materia = item
            .nodos()
            .any(|hijo| hijo.etiqueta() == "article" && hijo.tiene_clase("ml-academic-subject"));
        if !tiene_materia {
            continue;
        }
        let Some(articulo) = item
            .seleccionar(":scope > article.ml-academic-subject")
            .first()
            .copied()
        else {
            continue;
        };
        let titulo = articulo.seleccionar("h3.at-title").first().copied();
        let nombre_materia =
            titulo.map_or_else(String::new, |nodo| limpiar_texto(&nodo.texto(" ", true)));
        if nombre_materia.is_empty() || nombre_materia.chars().count() > 500 {
            return Err(ErrorHorario::Esquema(
                "Una sesión no contiene una materia válida".to_owned(),
            ));
        }
        let enlaces = titulo.map_or_else(Vec::new, |nodo| nodo.seleccionar("a[href]"));
        let url_materia = match enlaces.first() {
            Some(enlace) => Some(url_de_materia(
                enlace.atributo("href").unwrap_or_default(),
                url_fuente,
            )?),
            None => None,
        };
        sesiones.extend(sesion_de_materia(
            item,
            articulo,
            dia_semana,
            fecha,
            &nombre_materia,
            url_materia.as_deref(),
        )?);
    }
    Ok(sesiones)
}

/// Las sesiones que publica una materia: una por cada par `(grupo, aula)`.
fn sesion_de_materia(
    item: &Nodo,
    articulo: &Nodo,
    dia_semana: &str,
    fecha: Fecha,
    nombre_materia: &str,
    url_materia: Option<&str>,
) -> Result<Vec<SesionClase>, ErrorHorario> {
    let especificaciones = articulo.seleccionar("ul.academic-subject-specs-list > li");
    let mut reloj: Option<usize> = None;
    for (indice, nodo) in especificaciones.iter().enumerate() {
        if rango_horas(&nodo.texto(" ", true)).is_some() {
            if reloj.is_some() {
                return Err(ErrorHorario::Esquema(
                    "Una sesión no contiene un horario único".to_owned(),
                ));
            }
            reloj = Some(indice);
        }
    }
    let Some(indice_reloj) = reloj else {
        return Err(ErrorHorario::Esquema(
            "Una sesión no contiene un horario único".to_owned(),
        ));
    };
    let texto_reloj = especificaciones[indice_reloj].texto(" ", true);
    let Some((hora_inicio, hora_fin)) = rango_horas(&texto_reloj) else {
        return Err(ErrorHorario::Esquema(
            "Una sesión no contiene un horario único".to_owned(),
        ));
    };
    let mut pares: Vec<(Option<String>, Option<String>)> = especificaciones
        .iter()
        .enumerate()
        .filter(|(indice, _)| *indice != indice_reloj)
        .map(|(_, nodo)| grupo_y_aula(nodo))
        .collect();
    if pares.is_empty() {
        pares.push((None, None));
    }
    let tipo_actividad = tipo_actividad(item);
    Ok(pares
        .into_iter()
        .map(|(codigo_grupo, aula)| SesionClase {
            fecha,
            dia_semana: dia_semana.to_owned(),
            hora_inicio: hora_inicio.clone(),
            hora_fin: hora_fin.clone(),
            nombre_materia: nombre_materia.to_owned(),
            url_materia: url_materia.map(str::to_owned),
            tipo_actividad: tipo_actividad.clone(),
            codigo_grupo,
            aula,
        })
        .collect())
}

/// `_subject_url`: la ficha de una materia, solo si es una ficha oficial.
fn url_de_materia(valor: &str, url_fuente: &str) -> Result<String, ErrorHorario> {
    let candidato = url::resolver(url_fuente, valor);
    match tipo_url(&candidato) {
        Ok(TipoUrl::Materia) => Ok(candidato),
        Ok(_) => Err(ErrorHorario::Esquema(
            "Una materia enlaza fuera de las fichas USC permitidas".to_owned(),
        )),
        Err(error) => Err(error),
    }
}

/// `_activity_type`: el tipo (o los tipos) de actividad que anuncian las clases del `li`.
fn tipo_actividad(item: &Nodo) -> String {
    let clases: Vec<&str> = item.clases().collect();
    let mut encontrados: Vec<&str> = CLASES_CONOCIDAS
        .iter()
        .filter(|(_, clase)| clases.contains(clase))
        .map(|(nombre, _)| *nombre)
        .collect();
    if encontrados.is_empty() {
        // Un tipo que este parser aún no conoce se publica por su nombre en vez de tirar el
        // horario entero; `is-group-*` es la clase de agrupación, no el tipo.
        for clase in &clases {
            if clase.starts_with("is-group-") {
                continue;
            }
            if let Some(nombre) = clase_de_actividad(clase) {
                encontrados.push(nombre);
            }
        }
    }
    if encontrados.is_empty() {
        String::from("unspecified")
    } else {
        encontrados.join("+")
    }
}

/// `([a-z][a-z0-9]{1,30})-group`: el nombre del tipo, si la clase tiene esa forma.
fn clase_de_actividad(clase: &str) -> Option<&str> {
    let nombre = clase.strip_suffix("-group")?;
    let mut caracteres = nombre.chars();
    let primero = caracteres.next()?;
    if !primero.is_ascii_lowercase() {
        return None;
    }
    let resto = caracteres.as_str();
    if resto.is_empty() || resto.len() > 30 {
        return None;
    }
    let valido = resto
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    valido.then_some(nombre)
}

/// `_group_and_room`: el grupo y el aula de una especificación.
///
/// La USC los publica en la misma línea (`Grupo A · Aula 2.4`) o en dos (`<span>Grupo A</span>`
/// y `<span>Aula 2.4</span>`); el oráculo separa por líneas, busca el grupo en todas y se queda
/// el resto como aula.
fn grupo_y_aula(especificacion: &Nodo) -> (Option<String>, Option<String>) {
    let lineas: Vec<String> = especificacion
        .texto("\n", true)
        .split('\n')
        .map(limpiar_texto)
        .filter(|linea| !linea.is_empty())
        .collect();
    let texto = lineas.join(" ");
    let grupo = codigo_grupo(&texto).map(|codigo| format!("/{}", codigo.to_uppercase()));
    let restantes: Vec<&str> = lineas
        .iter()
        .map(String::as_str)
        .filter(|linea| codigo_grupo(linea).is_none())
        .collect();
    let aula = limpiar_texto(&restantes.join(" "));
    (grupo, (!aula.is_empty()).then_some(aula))
}

/// El número de un día de la semana (`_WEEKDAYS`).
fn numero_de_dia(dia: &str) -> Option<u32> {
    DIAS.iter()
        .chain(DIAS_EXTRA.iter())
        .find(|(nombre, _)| *nombre == dia)
        .map(|(_, numero)| *numero)
}

// --- respuestas AJAX ----------------------------------------------------------------------

/// `_decode_commands`: los comandos de una respuesta AJAX de Drupal.
///
/// Acepta `str` y `bytes` del oráculo por la vía de pedir bytes: un JSON válido es UTF-8.
///
/// # Errors
///
/// [`ErrorHorario::Esquema`] si la respuesta no es una lista de objetos con un tamaño sensato.
pub fn decodificar_comandos(payload: &[u8]) -> Result<Vec<Map<String, Value>>, ErrorHorario> {
    let Ok(valor) = serde_json::from_slice::<Value>(payload) else {
        return Err(ErrorHorario::Esquema(
            "La respuesta AJAX del horario no es JSON válido".to_owned(),
        ));
    };
    let Value::Array(items) = valor else {
        return Err(ErrorHorario::Esquema(
            "La respuesta AJAX no contiene una lista válida".to_owned(),
        ));
    };
    if items.len() > LIMITE_COMANDOS {
        return Err(ErrorHorario::Esquema(
            "La respuesta AJAX no contiene una lista válida".to_owned(),
        ));
    }
    let mut comandos = Vec::with_capacity(items.len());
    for item in items {
        let Value::Object(comando) = item else {
            return Err(ErrorHorario::Esquema(
                "La respuesta AJAX contiene comandos no válidos".to_owned(),
            ));
        };
        comandos.push(comando);
    }
    Ok(comandos)
}

/// `_extract_insert`: el HTML de la única inserción que casa con el selector.
///
/// # Errors
///
/// [`ErrorHorario::Esquema`] si no hay exactamente una inserción y [`ErrorHorario::Fuente`] si el
/// fragmento pasa del límite de tamaño.
pub fn extraer_insercion(payload: &[u8], selector: &str) -> Result<String, ErrorHorario> {
    let mut insertados: Vec<String> = Vec::new();
    for comando in decodificar_comandos(payload)? {
        if texto_de(&comando, "command") == Some("insert")
            && texto_de(&comando, "method") == Some("replaceWith")
            && texto_de(&comando, "selector") == Some(selector)
            && let Some(Value::String(datos)) = comando.get("data")
        {
            insertados.push(datos.clone());
        }
    }
    if insertados.len() != 1 {
        return Err(ErrorHorario::Esquema(format!(
            "La respuesta AJAX no contiene una única inserción {selector}"
        )));
    }
    let fragmento = insertados.remove(0);
    if fragmento.len() > LIMITE_FRAGMENTO {
        return Err(ErrorHorario::Fuente(
            "El fragmento HTML del horario es demasiado grande".to_owned(),
        ));
    }
    Ok(fragmento)
}

/// `extract_timetable_insert`: el fragmento del contenedor del horario.
///
/// # Errors
///
/// Las mismas de [`extraer_insercion`].
pub fn extraer_insercion_horario(payload: &[u8]) -> Result<String, ErrorHorario> {
    extraer_insercion(payload, "#course-detail-controller")
}

/// `_ajax_academic_year`: el curso académico que Drupal anuncia, si lo anuncia.
///
/// # Errors
///
/// [`ErrorHorario::Esquema`] si anuncia más de uno distinto.
pub fn curso_academico_ajax(payload: &[u8]) -> Result<Option<String>, ErrorHorario> {
    let mut anios: BTreeSet<String> = BTreeSet::new();
    for comando in decodificar_comandos(payload)? {
        if texto_de(&comando, "command") != Some("UpdateAcademicCourse") {
            continue;
        }
        let valor = limpiar_texto(&texto_de_python(comando.get("value")));
        if let Some(encontrado) = primer_curso_academico(&valor) {
            anios.insert(normalizar_curso_academico(&encontrado)?);
        }
    }
    if anios.len() > 1 {
        return Err(ErrorHorario::Esquema(
            "Drupal devolvió varios cursos académicos".to_owned(),
        ));
    }
    Ok(anios.into_iter().next())
}

/// `20\d{2}/20\d{2}`, tal cual aparece en un texto.
fn primer_curso_academico(texto: &str) -> Option<String> {
    let bytes = texto.as_bytes();
    if bytes.len() < 9 {
        return None;
    }
    for indice in 0..=bytes.len() - 9 {
        let trozo = &bytes[indice..indice + 9];
        let vale = trozo[0] == b'2'
            && trozo[1] == b'0'
            && trozo[2].is_ascii_digit()
            && trozo[3].is_ascii_digit()
            && trozo[4] == b'/'
            && trozo[5] == b'2'
            && trozo[6] == b'0'
            && trozo[7].is_ascii_digit()
            && trozo[8].is_ascii_digit();
        if vale {
            return Some(texto[indice..indice + 9].to_owned());
        }
    }
    None
}

/// `_is_explicit_no_data`: ¿dice la fuente, con todas las letras, que no hay datos?
///
/// # Errors
///
/// Las mismas de [`extraer_insercion_horario`].
pub fn es_ausencia_explicita(payload: &[u8]) -> Result<bool, ErrorHorario> {
    let fragmento = extraer_insercion_horario(payload)?;
    let documento = Documento::analizar(&fragmento);
    let raices = documento.seleccionar("#course-detail-controller");
    if raices.len() != 1 || !raices[0].seleccionar("article.calendar-day").is_empty() {
        return Ok(false);
    }
    let texto = plegar(&limpiar_texto(&raices[0].texto(" ", true)));
    Ok(MARCAS_SIN_DATOS.iter().any(|marca| texto.contains(marca)))
}

/// `_semester_links`: los semestres que anuncia el endpoint anual.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL base no es la de un endpoint anual y
/// [`ErrorHorario::Esquema`] si el filtro de semestres no es legible o es ambiguo.
pub fn enlaces_semestres(
    payload: &[u8],
    url_base: &str,
) -> Result<BTreeMap<u32, (String, String)>, ErrorHorario> {
    let Some(firma_base) = firma_anual(&ruta_segura(url_base)?) else {
        return Err(ErrorHorario::Url(
            "Se esperaba un endpoint anual de horario".to_owned(),
        ));
    };
    let enlaces = enlaces_de_filtro(
        payload,
        "#course-detail-controller-call-filter",
        TipoUrl::SemestreAjax,
        url_base,
    )?;
    let mut resultado: BTreeMap<u32, (String, String)> = BTreeMap::new();
    let mut sin_nombre: Vec<(String, String)> = Vec::new();
    for (etiqueta, endpoint) in enlaces {
        let firma = firma_semestral(&ruta_segura(&endpoint)?)
            .filter(|firma| firma.starts_with(&format!("{firma_base}|")));
        if firma.is_none() {
            return Err(ErrorHorario::Esquema(
                "Un filtro de semestre pertenece a otro horario".to_owned(),
            ));
        }
        let plegada = plegar(&etiqueta);
        if !contiene_palabra_de_semestre(&plegada) {
            // «Anual», «Traballos Fin de Grao…» y «Prácticas en Empresas…» conviven con
            // los semestres en la web real y no son semestres.
            if !plegada.chars().any(|letra| letra.is_ascii_lowercase()) {
                sin_nombre.push((etiqueta, endpoint));
            }
            continue;
        }
        let Some(numero) = numero_semestre(&plegada) else {
            return Err(ErrorHorario::Esquema(
                "El filtro de semestres es ambiguo".to_owned(),
            ));
        };
        if resultado.contains_key(&numero) {
            return Err(ErrorHorario::Esquema(
                "El filtro de semestres es ambiguo".to_owned(),
            ));
        }
        resultado.insert(numero, (etiqueta, endpoint));
    }
    if resultado.is_empty() && !sin_nombre.is_empty() {
        // Páginas antiguas con opciones sin etiqueta: se conserva el orden publicado.
        if sin_nombre.len() > 2 {
            return Err(ErrorHorario::Esquema(
                "El filtro de semestres es ambiguo".to_owned(),
            ));
        }
        for (posicion, enlace) in sin_nombre.into_iter().enumerate() {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "el oráculo numera desde 1 y ya ha limitado la lista a dos opciones"
            )]
            let numero = posicion as u32 + 1;
            resultado.insert(numero, enlace);
        }
    }
    Ok(resultado)
}

/// `_week_links`: las semanas que anuncia un endpoint semestral.
///
/// # Errors
///
/// [`ErrorHorario::Url`] si la URL base no es la de un endpoint semestral y
/// [`ErrorHorario::Esquema`] si una semana pertenece a otro horario o no está ordenada.
pub fn semanas_horario(
    payload: &[u8],
    url_base: &str,
    curso_academico: &str,
    semestre: u32,
) -> Result<Vec<SemanaHorario>, ErrorHorario> {
    let Some(firma_base) = firma_semestral(&ruta_segura(url_base)?) else {
        return Err(ErrorHorario::Url(
            "Se esperaba un endpoint semestral de horario".to_owned(),
        ));
    };
    // Un semestre sin docencia (solo trabajos de fin de grado o prácticas, titulaciones
    // virtuales) publica un filtro de semanas vacío: eso es «no hay datos», no un cambio.
    let enlaces = enlaces_de_filtro(
        payload,
        "#course-detail-controller-week-filter",
        TipoUrl::SemanaAjax,
        url_base,
    )?;
    let mut semanas: Vec<SemanaHorario> = Vec::new();
    for (etiqueta, endpoint) in enlaces {
        if firma_semanal(&ruta_segura(&endpoint)?).as_deref() != Some(firma_base.as_str()) {
            return Err(ErrorHorario::Esquema(
                "Una semana pertenece a otro horario".to_owned(),
            ));
        }
        let (inicio, fin) = rango_semana(&etiqueta, curso_academico, semestre)?;
        semanas.push(SemanaHorario {
            etiqueta,
            inicio,
            fin,
            url_endpoint: endpoint,
        });
    }
    for pareja in semanas.windows(2) {
        if pareja[0].inicio >= pareja[1].inicio {
            return Err(ErrorHorario::Esquema(
                "Las semanas del horario no están ordenadas".to_owned(),
            ));
        }
    }
    Ok(semanas)
}

/// `_filter_links`: los enlaces de un filtro, ya resueltos y sin repetir.
fn enlaces_de_filtro(
    payload: &[u8],
    selector: &str,
    tipo: TipoUrl,
    url_base: &str,
) -> Result<Vec<(String, String)>, ErrorHorario> {
    let fragmento = extraer_insercion(payload, selector)?;
    let documento = Documento::analizar(&fragmento);
    let mut enlaces: Vec<(String, String)> = Vec::new();
    let mut vistos: BTreeSet<String> = BTreeSet::new();
    for enlace in documento.seleccionar("a[href]") {
        let etiqueta = limpiar_texto(&texto_del_enlace(enlace));
        if etiqueta.is_empty() {
            return Err(ErrorHorario::Esquema(
                "Un filtro del horario contiene un enlace no válido".to_owned(),
            ));
        }
        let candidato = url::resolver(url_base, enlace.atributo("href").unwrap_or_default());
        match tipo_url(&candidato) {
            Ok(encontrado) if encontrado == tipo => {}
            Ok(_) => {
                return Err(ErrorHorario::Esquema(
                    "Un filtro del horario contiene un enlace no válido".to_owned(),
                ));
            }
            Err(error) => return Err(error),
        }
        if !vistos.insert(candidato.clone()) {
            return Err(ErrorHorario::Esquema(
                "Un filtro del horario contiene enlaces duplicados".to_owned(),
            ));
        }
        enlaces.push((etiqueta, candidato));
    }
    if enlaces.len() > 200 {
        return Err(ErrorHorario::Esquema(
            "Número de opciones de horario fuera de los límites".to_owned(),
        ));
    }
    Ok(enlaces)
}

/// `link.string or link.get("aria-label") or ""`.
fn texto_del_enlace(enlace: &Nodo) -> String {
    let propio = texto_propio(enlace).filter(|texto| !texto.is_empty());
    propio
        .or_else(|| {
            enlace
                .atributo("aria-label")
                .map(str::to_owned)
                .filter(|valor| !valor.is_empty())
        })
        .unwrap_or_default()
}

/// El `Tag.string` de BeautifulSoup: el texto de un nodo con un único hijo, recursivo.
fn texto_propio(nodo: &Nodo) -> Option<String> {
    if nodo.hijos().len() != 1 {
        return None;
    }
    match &nodo.hijos()[0] {
        Hijo::Texto(texto) => Some(texto.clone()),
        Hijo::Nodo(interno) => texto_propio(interno),
    }
}

/// El texto limpio del primer nodo que case con el selector, o vacío.
fn texto_del_primero(nodo: &Nodo, selector: &str) -> String {
    nodo.seleccionar(selector)
        .first()
        .map_or_else(String::new, |encontrado| {
            limpiar_texto(&encontrado.texto(" ", true))
        })
}

/// `\b(?:semestre|cuadrimestre|cuatrimestre|semester)\b`.
fn contiene_palabra_de_semestre(texto: &str) -> bool {
    ["semestre", "cuadrimestre", "cuatrimestre", "semester"]
        .iter()
        .any(|palabra| contiene_palabra(texto, palabra))
}

/// ¿Aparece `palabra` con frontera de palabra a los dos lados?
fn contiene_palabra(texto: &str, palabra: &str) -> bool {
    let mut desde = 0;
    while let Some(posicion) = texto[desde..].find(palabra) {
        let inicio = desde + posicion;
        if hay_frontera(texto, inicio) && hay_frontera(texto, inicio + palabra.len()) {
            return true;
        }
        desde = inicio + palabra.len();
    }
    false
}

// --- utilidades internas ------------------------------------------------------------------

/// `str(valor)` de Python para los tipos que devuelve `json.loads`.
///
/// No se usa `campus_core::valores::python_str` porque aquel traduce `null` a `""` (el oráculo
/// escribe `x or ""`) y aquí el oráculo escribe `str(dict.get("value", ""))`, que para un `null`
/// da `"None"`.
fn texto_de_python(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => String::from("None"),
        Some(Value::String(texto)) => texto.clone(),
        Some(otro) => otro.to_string(),
    }
}

/// El texto de un campo del comando, si es una cadena.
fn texto_de<'a>(comando: &'a Map<String, Value>, clave: &str) -> Option<&'a str> {
    comando.get(clave).and_then(Value::as_str)
}

/// Todos los cortes de byte válidos de un texto: `0..=len`.
fn cortes_de_bytes(texto: &str) -> Vec<usize> {
    let mut cortes: Vec<usize> = texto.char_indices().map(|(indice, _)| indice).collect();
    cortes.push(texto.len());
    cortes
}

/// `\b`: hay frontera de palabra en esa posición.
fn hay_frontera(texto: &str, posicion: usize) -> bool {
    let antes = texto[..posicion]
        .chars()
        .next_back()
        .is_some_and(es_caracter_de_palabra);
    let despues = texto[posicion..]
        .chars()
        .next()
        .is_some_and(es_caracter_de_palabra);
    antes != despues
}

/// `\w` de Python: letras, dígitos y el guion bajo.
fn es_caracter_de_palabra(caracter: char) -> bool {
    caracter.is_alphanumeric() || caracter == '_'
}

/// `\s*` a partir de una posición: dónde acaba el blanco.
fn saltar_espacios(texto: &str, desde: usize) -> usize {
    let mut indice = desde;
    for caracter in texto[desde..].chars() {
        if !caracter.is_whitespace() {
            break;
        }
        indice += caracter.len_utf8();
    }
    indice
}

/// Cuántos dígitos ASCII hay al principio, como mucho `maximo`.
fn largo_de_digitos(texto: &str, maximo: usize) -> usize {
    texto
        .bytes()
        .take(maximo)
        .take_while(u8::is_ascii_digit)
        .count()
}

/// `s.startswith(prefijo)`, sin distinguir mayúsculas, devolviendo el largo en bytes.
fn prefijo_sin_mayusculas(texto: &str, prefijo: &str) -> Option<usize> {
    let candidato = texto.get(..prefijo.len())?;
    candidato
        .eq_ignore_ascii_case(prefijo)
        .then_some(prefijo.len())
}

/// Los trozos de `[a-z0-9]+` de un texto ya plegado.
fn palabras_alfanumericas(texto: &str) -> Vec<&str> {
    let mut palabras = Vec::new();
    let mut inicio: Option<usize> = None;
    for (posicion, caracter) in texto.char_indices() {
        let vale = caracter.is_ascii_lowercase() || caracter.is_ascii_digit();
        match (vale, inicio) {
            (true, None) => inicio = Some(posicion),
            (false, Some(desde)) => {
                palabras.push(&texto[desde..posicion]);
                inicio = None;
            }
            _ => {}
        }
    }
    if let Some(desde) = inicio {
        palabras.push(&texto[desde..]);
    }
    palabras
}

/// `\[(?:s|l)\]` y `\[[^]]*(?:extincion|tramitacion)[^]]*]`: los corchetes que no cuentan.
fn quitar_corchetes(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(apertura) = resto.find('[') {
        salida.push_str(&resto[..apertura]);
        let tras_apertura = &resto[apertura + 1..];
        let Some(cierre) = tras_apertura.find(']') else {
            salida.push_str(&resto[apertura..]);
            return salida;
        };
        let interior = &tras_apertura[..cierre];
        let descartar = matches!(interior, "s" | "l")
            || interior.contains("extincion")
            || interior.contains("tramitacion");
        if descartar {
            salida.push(' ');
        } else {
            salida.push('[');
            salida.push_str(interior);
            salida.push(']');
        }
        resto = &tras_apertura[cierre + 1..];
    }
    salida.push_str(resto);
    salida
}

/// `\((?:s|l)\)` y `\([^)]*((?:…edicion…)|adscrita)[^)]*\)`: los paréntesis que no cuentan.
fn quitar_parentesis(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(apertura) = resto.find('(') {
        salida.push_str(&resto[..apertura]);
        let tras_apertura = &resto[apertura + 1..];
        let Some(cierre) = tras_apertura.find(')') else {
            salida.push_str(&resto[apertura..]);
            return salida;
        };
        let interior = &tras_apertura[..cierre];
        let descartar = matches!(interior, "s" | "l")
            || interior.contains("adscrita")
            || menciona_edicion(interior);
        if descartar {
            salida.push(' ');
        } else {
            salida.push('(');
            salida.push_str(interior);
            salida.push(')');
        }
        resto = &tras_apertura[cierre + 1..];
    }
    salida.push_str(resto);
    salida
}

/// `(?:edicion|edition|ed)\b` en cualquier posición del texto.
fn menciona_edicion(texto: &str) -> bool {
    cortes_de_bytes(texto).into_iter().any(|inicio| {
        SUFIJOS_EDICION.iter().any(|sufijo| {
            texto[inicio..].starts_with(sufijo) && hay_frontera(texto, inicio + sufijo.len())
        })
    })
}

/// `\b(?:en extincion|en tramitacion)\b`, sustituido por un espacio.
fn quitar_marca(texto: &str, marcas: &[&str]) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut indice = 0;
    while indice < texto.len() {
        let resto = &texto[indice..];
        let encontrada = marcas.iter().find(|marca| {
            resto.starts_with(**marca)
                && hay_frontera(texto, indice)
                && hay_frontera(texto, indice + marca.len())
        });
        if let Some(marca) = encontrada {
            salida.push(' ');
            indice += marca.len();
            continue;
        }
        let Some(caracter) = resto.chars().next() else {
            break;
        };
        salida.push(caracter);
        indice += caracter.len_utf8();
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_fechas_cuentan_dias_como_el_oraculo() {
        let lunes = Fecha::nueva(2026, 2, 9).expect("hay fecha");
        assert_eq!(lunes.dia_de_la_semana(), 0);
        assert_eq!(lunes.isoformat(), "2026-02-09");
        assert_eq!(
            lunes.sumar_dias(4).expect("hay fecha").isoformat(),
            "2026-02-13"
        );
        assert_eq!(
            lunes.sumar_dias(-40).expect("hay fecha").isoformat(),
            "2025-12-31"
        );
        let epoca = Fecha::nueva(1970, 1, 1).expect("hay fecha");
        assert_eq!(epoca.dias(), 0);
        assert_eq!(epoca.dia_de_la_semana(), 3);
        assert!(Fecha::nueva(2026, 2, 29).is_none());
        assert!(Fecha::nueva(2028, 2, 29).is_some());
        assert_eq!(Fecha::de_iso("2026-02-09"), Some(lunes));
        assert_eq!(Fecha::de_iso("2026-2-9"), None);
    }

    #[test]
    fn reconoce_los_rangos_de_horas_con_su_frontera() {
        assert_eq!(
            rango_horas("09:00 - 10:30"),
            Some((String::from("09:00"), String::from("10:30")))
        );
        assert_eq!(rango_horas("24:00 - 01:00"), None);
        assert_eq!(rango_horas("10:00"), None);
    }

    #[test]
    fn el_tipo_de_actividad_desconocido_se_publica_por_su_nombre() {
        let documento = Documento::analizar(
            "<li class=\"is-group-clinical clinical-group\"><article>a</article></li>\
             <li class=\"is-group-tutorship\"><article>b</article></li>",
        );
        let items = documento.seleccionar("li");
        assert_eq!(tipo_actividad(items[0]), "clinical");
        assert_eq!(tipo_actividad(items[1]), "unspecified");
    }
}
