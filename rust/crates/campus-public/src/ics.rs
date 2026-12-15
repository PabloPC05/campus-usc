//! RFC 5545 (iCalendar) en texto puro: lo que devuelve `export_calendar_ics`.
//!
//! Port de `campus_usc_core.calendar_ics`. No hay red, no hay `zoneinfo` y no hay reloj: los
//! dos desfases de Madrid (CET +1, CEST +2) salen de la regla europea —de la 01:00 UTC del
//! último domingo de marzo a la 01:00 UTC del último domingo de octubre— y **todo evento con
//! hora se escribe en UTC**, así que ningún cliente tiene que interpretar una regla de horario
//! de verano.
//!
//! Lo que se copia al byte, porque es lo que los clientes no perdonan: CRLF en cada línea,
//! líneas plegadas a 75 octetos y nunca dentro de una secuencia UTF-8, valores TEXT escapados,
//! y ningún texto que venga del Campus capaz de abrir una propiedad o un componente nuevos.
//!
//! Divergencia declarada: el oráculo guarda microsegundos y aquí el instante tiene precisión de
//! segundo (se trunca). Solo cambia el orden entre dos eventos del mismo segundo y la
//! comprobación de fin; está anotado en `docs/FUENTES-PUBLICAS.md`.

use campus_core::madrid::{civil_de_dias, desfase_madrid, dias_de_civil};
use campus_core::valores::{o, python_str, truthy};
use serde_json::Value;

use crate::sha1;
use crate::texto::{es_url_campus, plegar, titulo_curso};

/// El nombre de la zona que se anuncia en el calendario (informativo: los eventos van en UTC).
pub const ZONA: &str = "Europe/Madrid";
/// El identificador del producto que escribe el oráculo.
pub const PRODID: &str = "-//campus-usc//campus calendario//ES";
/// Octetos por línea, sin contar el salto (RFC 5545 §3.1).
pub const MAX_LINEA: usize = 75;
/// Un resumen es una línea de calendario, no un documento.
pub const MAX_TEXTO: usize = 900;

const SEGUNDOS_DIA: i64 = 86_400;

/// Un instante de reloj de pared: días desde 1970-01-01 y segundos dentro del día.
///
/// Es deliberadamente un reloj de pared y no un instante absoluto: el oráculo trabaja con
/// `datetime` sin zona y convierte a UTC solo al escribir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instante {
    dias: i64,
    segundos: i64,
}

impl Instante {
    /// Un instante de reloj de pared a partir de sus partes.
    #[must_use]
    pub fn nuevo(dias: i64, segundos_del_dia: i64) -> Self {
        Self {
            dias,
            segundos: segundos_del_dia,
        }
    }

    /// El instante de un reloj de pared UTC dado en segundos desde la época.
    #[must_use]
    pub fn de_utc(marca: i64) -> Self {
        Self {
            dias: marca.div_euclid(SEGUNDOS_DIA),
            segundos: marca.rem_euclid(SEGUNDOS_DIA),
        }
    }

    /// El instante como segundos desde la época, interpretando el reloj de pared como UTC.
    #[must_use]
    pub fn a_utc(&self) -> i64 {
        self.dias * SEGUNDOS_DIA + self.segundos
    }

    /// El día (días desde 1970-01-01).
    #[must_use]
    pub fn dia(&self) -> i64 {
        self.dias
    }

    /// La fecha civil `(año, mes, día)`.
    #[must_use]
    pub fn fecha(&self) -> (i64, i64, i64) {
        civil_de_dias(self.dias)
    }

    /// La hora `(hora, minuto, segundo)` del reloj de pared.
    #[must_use]
    pub fn hora(&self) -> (i64, i64, i64) {
        (
            self.segundos / 3_600,
            (self.segundos % 3_600) / 60,
            self.segundos % 60,
        )
    }

    /// Este instante más `segundos`.
    #[must_use]
    pub fn anadir(&self, segundos: i64) -> Self {
        Self::de_utc(self.a_utc() + segundos)
    }

    /// `datetime.isoformat()` de un reloj de pared sin zona.
    #[must_use]
    pub fn isoformat(&self) -> String {
        let (anio, mes, dia) = self.fecha();
        let (hora, minuto, segundo) = self.hora();
        format!("{anio:04}-{mes:02}-{dia:02}T{hora:02}:{minuto:02}:{segundo:02}")
    }
}

/// Un evento del calendario, con sus horas como reloj de pared de Madrid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evento {
    /// Identidad estable: ver [`uid`].
    pub uid: String,
    /// Cuándo empieza, en reloj de pared de Madrid.
    pub inicio: Instante,
    /// Cuándo termina, si se sabe.
    pub fin: Option<Instante>,
    /// El título que se pinta.
    pub resumen: String,
    /// La descripción, si la hay.
    pub descripcion: String,
    /// El aula o el sitio.
    pub lugar: String,
    /// El enlace, solo si es del Campus.
    pub url: String,
    /// Las categorías, que el Campus usa para el nombre del curso.
    pub categorias: String,
    /// Si es un día entero y no un momento.
    pub todo_el_dia: bool,
}

// --- leer lo que dice el Campus -----------------------------------------------------------

/// `«2026-12-01T01:59:00+01:00»` → ese instante como reloj de pared de Madrid.
///
/// Un valor sin desfase ya es un reloj de pared y se deja como está. Lo que no se puede leer es
/// `None`: un calendario con una fecha inventada es peor que un calendario sin ese evento.
#[must_use]
pub fn momento(valor: Option<&Value>) -> Option<Instante> {
    if !truthy(valor) {
        return None;
    }
    momento_de_texto(&python_str(valor))
}

/// Igual que [`momento`], desde un texto ya extraído.
#[must_use]
pub fn momento_de_texto(texto: &str) -> Option<Instante> {
    let bytes = texto.as_bytes();
    let (anio, mes, dia, mut indice) = leer_fecha(bytes)?;
    let mut hora = 0_i64;
    let mut minuto = 0_i64;
    let mut segundo = 0_i64;
    let mut desfase: Option<i64> = None;
    if indice < bytes.len() {
        // El separador entre fecha y hora es un carácter cualquiera desde Python 3.11.
        if bytes[indice].is_ascii_digit() {
            return None;
        }
        indice += 1;
        let (leida_hora, leido_minuto, leido_segundo, tras_hora) = leer_hora(bytes, indice)?;
        hora = leida_hora;
        minuto = leido_minuto;
        segundo = leido_segundo;
        indice = tras_hora;
        if indice < bytes.len() {
            let (leido, tras) = leer_desfase(bytes, indice)?;
            desfase = leido;
            indice = tras;
        }
        if indice != bytes.len() {
            return None;
        }
    }
    let dias = dias_de_civil(anio, mes, dia);
    // `Instante::de_utc` normaliza las 24:00 que Python acepta y pasa al día siguiente.
    let reloj = Instante::de_utc(dias * SEGUNDOS_DIA + hora * 3_600 + minuto * 60 + segundo);
    match desfase {
        // Sin desfase ya es un reloj de pared de Madrid.
        None => Some(reloj),
        Some(desfase) => {
            let utc = reloj.a_utc() - desfase;
            let horario = desfase_madrid(utc)?;
            Some(Instante::de_utc(utc + horario))
        }
    }
}

fn leer_fecha(bytes: &[u8]) -> Option<(i64, i64, i64, usize)> {
    let digito = |indice: usize| -> Option<i64> {
        let byte = *bytes.get(indice)?;
        if byte.is_ascii_digit() {
            Some(i64::from(byte - b'0'))
        } else {
            None
        }
    };
    let numero = |inicio: usize, ancho: usize| -> Option<i64> {
        let mut valor = 0_i64;
        for posicion in inicio..inicio + ancho {
            valor = valor * 10 + digito(posicion)?;
        }
        Some(valor)
    };
    let (anio, mes, dia, indice) = if matches!(bytes.get(4), Some(b'-')) {
        (numero(0, 4)?, numero(5, 2)?, numero(8, 2)?, 10)
    } else {
        (numero(0, 4)?, numero(4, 2)?, numero(6, 2)?, 8)
    };
    if !(1..=12).contains(&mes) || dia < 1 || dia > dias_del_mes(anio, mes) {
        return None;
    }
    Some((anio, mes, dia, indice))
}

fn dias_del_mes(anio: i64, mes: i64) -> i64 {
    let siguiente = if mes == 12 {
        dias_de_civil(anio + 1, 1, 1)
    } else {
        dias_de_civil(anio, mes + 1, 1)
    };
    siguiente - dias_de_civil(anio, mes, 1)
}

fn leer_hora(bytes: &[u8], inicio: usize) -> Option<(i64, i64, i64, usize)> {
    let numero = |posicion: usize| -> Option<i64> {
        let alto = *bytes.get(posicion)?;
        let bajo = *bytes.get(posicion + 1)?;
        if !alto.is_ascii_digit() || !bajo.is_ascii_digit() {
            return None;
        }
        Some(i64::from(alto - b'0') * 10 + i64::from(bajo - b'0'))
    };
    let hora = numero(inicio)?;
    let mut indice = inicio + 2;
    let mut minuto = 0;
    let mut segundo = 0;
    if bytes.get(indice) == Some(&b':') {
        minuto = numero(indice + 1)?;
        indice += 3;
        if bytes.get(indice) == Some(&b':') {
            segundo = numero(indice + 1)?;
            indice += 3;
        }
    } else if bytes.get(indice).is_some_and(u8::is_ascii_digit) {
        // Formato básico: `HHMM` y `HHMMSS`, que `fromisoformat` también acepta.
        minuto = numero(indice)?;
        indice += 2;
        if bytes.get(indice).is_some_and(u8::is_ascii_digit) {
            segundo = numero(indice)?;
            indice += 2;
        }
    }
    if bytes.get(indice) == Some(&b'.') {
        indice += 1;
        let desde = indice;
        while bytes.get(indice).is_some_and(u8::is_ascii_digit) {
            indice += 1;
        }
        if indice == desde {
            return None;
        }
    }
    if minuto > 59 || segundo > 59 {
        return None;
    }
    if hora > 24 || (hora == 24 && (minuto != 0 || segundo != 0)) {
        return None;
    }
    Some((hora, minuto, segundo, indice))
}

fn leer_desfase(bytes: &[u8], inicio: usize) -> Option<(Option<i64>, usize)> {
    if matches!(bytes.get(inicio), Some(b'Z' | b'z')) {
        return Some((Some(0), inicio + 1));
    }
    let signo = match bytes.get(inicio) {
        Some(b'+') => 1_i64,
        Some(b'-') => -1_i64,
        _ => return None,
    };
    let mut indice = inicio + 1;
    let dos = |posicion: usize| -> Option<i64> {
        let alto = *bytes.get(posicion)?;
        let bajo = *bytes.get(posicion + 1)?;
        if !alto.is_ascii_digit() || !bajo.is_ascii_digit() {
            return None;
        }
        Some(i64::from(alto - b'0') * 10 + i64::from(bajo - b'0'))
    };
    let horas = dos(indice)?;
    indice += 2;
    let mut minutos = 0;
    if bytes.get(indice) == Some(&b':') {
        minutos = dos(indice + 1)?;
        indice += 3;
    } else if bytes.get(indice).is_some_and(u8::is_ascii_digit) {
        minutos = dos(indice)?;
        indice += 2;
    }
    if horas > 23 || minutos > 59 {
        return None;
    }
    Some((Some(signo * (horas * 3_600 + minutos * 60)), indice))
}

/// El nombre de la actividad sin el «está pendiente» que Moodle añade a una entrega.
#[must_use]
pub fn nombre_actividad(valor: Option<&Value>) -> String {
    let nombre = python_str(valor);
    let minusculas = plegar(&nombre);
    // El oráculo usa una alternancia anclada al final; se elige la que empieza antes, que es
    // lo que hace el motor de expresiones regulares.
    let sufijos = [
        "pendente de entrega",
        "está pendiente",
        "is due",
        "vence",
        "debe entregarse",
        "péchase",
        "closes",
    ];
    for sufijo in sufijos {
        let sufijo_plegado = plegar(sufijo);
        if let Some(inicio) = minusculas.strip_suffix(&sufijo_plegado) {
            let posicion = inicio.len();
            let antes_es_espacio = minusculas[..posicion]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace);
            if antes_es_espacio {
                // Se recorta por caracteres de `minusculas`, que puede tener otra longitud en
                // bytes que el original: se usa el número de caracteres, no de bytes.
                let corte_caracteres = minusculas[..posicion].chars().count();
                let recortado: String = nombre.chars().take(corte_caracteres).collect();
                return recortado.trim().to_owned();
            }
        }
    }
    nombre.trim().to_owned()
}

/// Los eventos del propio Campus (entregas, cuestionarios…) dentro de `[primero, ultimo]`.
///
/// Un momento a medianoche es un día, no una hora: se escribe como día completo en vez de
/// inventar una hora. Cada evento conserva el id de Moodle como identidad, así que mover una
/// entrega actualiza el evento en vez de duplicarlo. `limite` corta una lista desbocada.
#[must_use]
pub fn eventos_de_entrega(
    items: Option<&[Value]>,
    primero: i64,
    ultimo: i64,
    limite: usize,
) -> Vec<Evento> {
    let mut encontrados = Vec::new();
    for item in items.unwrap_or_default() {
        if encontrados.len() >= limite {
            break;
        }
        let Some(mapa) = item.as_object() else {
            continue;
        };
        let inicio = momento(o(mapa.get("sort_at"), mapa.get("starts_at")));
        let Some(inicio) = inicio else {
            continue;
        };
        if !(primero <= inicio.dia() && inicio.dia() <= ultimo) {
            continue;
        }
        let nombre = nombre_actividad(mapa.get("name"));
        let segundos = segundos_de(mapa.get("duration_seconds"));
        let (hora, minuto, segundo) = inicio.hora();
        let todo_el_dia = (hora, minuto, segundo) == (0, 0, 0) && segundos == 0;
        let identidad = match o(mapa.get("event_id"), None) {
            Some(valor) if truthy(Some(valor)) => python_str(Some(valor)),
            _ => inicio.isoformat(),
        };
        let curso = o(mapa.get("course_id"), None)
            .filter(|valor| truthy(Some(valor)))
            .map_or_else(String::new, |valor| python_str(Some(valor)));
        let titulo = titulo_curso(&python_str(o(mapa.get("course_name"), None)));
        encontrados.push(Evento {
            uid: uid("entrega", &[&identidad, &curso, &plegar(&nombre)]),
            inicio,
            fin: (segundos > 0).then(|| inicio.anadir(segundos)),
            resumen: format!("Entrega: {nombre}"),
            descripcion: titulo.clone(),
            lugar: String::new(),
            url: o(mapa.get("url"), None)
                .filter(|valor| truthy(Some(valor)))
                .map_or_else(String::new, |valor| python_str(Some(valor))),
            categorias: titulo,
            todo_el_dia,
        });
    }
    encontrados
}

/// `max(0, int(float(valor or 0)))`, con `0` cuando no se puede leer.
fn segundos_de(valor: Option<&Value>) -> i64 {
    let texto = python_str(valor);
    let limpio = texto.trim();
    if limpio.is_empty() {
        return 0;
    }
    let Ok(flotante) = limpio.parse::<f64>() else {
        return 0;
    };
    if !flotante.is_finite() {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "el oráculo hace int(float(x)); se trunca a propósito y lo que no cabe da 0"
    )]
    let entero = if flotante.abs() < 9.2e18 {
        flotante as i64
    } else {
        0
    };
    entero.max(0)
}

// --- texto ------------------------------------------------------------------------------

/// Un valor TEXT: `\`, `;`, `,` y saltos de línea escapados, controles fuera.
#[must_use]
pub fn escapar_texto(valor: &str) -> String {
    let texto = valor.replace("\r\n", "\n").replace('\r', "\n");
    let texto: String = texto
        .chars()
        .filter(|caracter| !es_control(*caracter))
        .collect();
    let texto = if texto.chars().count() > MAX_TEXTO {
        let recortado: String = texto.chars().take(MAX_TEXTO).collect();
        format!("{}…", recortado.trim_end())
    } else {
        texto
    };
    texto
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

fn es_control(caracter: char) -> bool {
    matches!(u32::from(caracter), 0x0000..=0x0008 | 0x000B..=0x001F | 0x007F)
}

/// El enlace del evento, solo cuando apunta al Campus; lo demás se descarta.
#[must_use]
pub fn url_segura(valor: &str) -> String {
    let texto = valor.trim();
    if es_url_campus(texto) {
        texto.to_owned()
    } else {
        String::new()
    }
}

/// Un identificador estable: el mismo evento lo conserva entre exportaciones.
#[must_use]
pub fn uid(tipo: &str, partes: &[&str]) -> String {
    let semilla = partes.join("\u{1f}");
    let digest = sha1::hex(&semilla);
    // `str.casefold()` sí, pero **sin** quitar tildes: `[^a-z0-9]` no incluye `ñ` ni `ú`, así
    // que «ñandú» da «and» y no «nandu».
    let plegado = caseless::default_case_fold_str(tipo.trim());
    let mut nombre = String::new();
    let mut ultimo_guion = false;
    for caracter in plegado.chars() {
        if caracter.is_ascii_lowercase() || caracter.is_ascii_digit() {
            nombre.push(caracter);
            ultimo_guion = false;
        } else if !ultimo_guion {
            nombre.push('-');
            ultimo_guion = true;
        }
    }
    let nombre = nombre.trim_matches('-');
    let nombre = if nombre.is_empty() { "evento" } else { nombre };
    format!("{nombre}-{}@campus-usc", &digest[..20])
}

/// Una línea de contenido como las líneas que ocupa: 75 octetos cada una, como mucho.
///
/// # Errors
///
/// Devuelve el mensaje del oráculo si la línea trae un salto de línea dentro.
pub fn plegar_linea(linea: &str) -> Result<Vec<String>, String> {
    if linea.contains('\r') || linea.contains('\n') {
        return Err(String::from(
            "un salto de línea dentro de una propiedad del calendario",
        ));
    }
    if linea.len() <= MAX_LINEA {
        return Ok(vec![linea.to_owned()]);
    }
    let mut trozos = Vec::new();
    let mut actual = String::new();
    let mut tamano = 0_usize;
    for caracter in linea.chars() {
        let ancho = caracter.len_utf8();
        if tamano + ancho > MAX_LINEA {
            trozos.push(std::mem::take(&mut actual));
            actual.push(' ');
            tamano = 1;
        }
        actual.push(caracter);
        tamano += ancho;
    }
    trozos.push(actual);
    Ok(trozos)
}

/// El fichero entero: CRLF tras cada línea, en cualquier sistema, plegado como pide la RFC.
#[must_use]
pub fn texto_de(lineas: &[String]) -> String {
    let mut cuerpo = Vec::new();
    for linea in lineas {
        match plegar_linea(linea) {
            Ok(trozos) => cuerpo.extend(trozos),
            Err(_) => cuerpo.push(linea.clone()),
        }
    }
    let mut salida = cuerpo.join("\r\n");
    salida.push_str("\r\n");
    salida
}

// --- Madrid sin la base de datos de husos ------------------------------------------------

/// Cuándo empieza y termina el horario de verano ese año, en UTC: a la 01:00.
#[must_use]
pub fn cambio_horario(anio: i64) -> (i64, i64) {
    (
        ultimo_domingo(anio, 3) * SEGUNDOS_DIA + 3_600,
        ultimo_domingo(anio, 10) * SEGUNDOS_DIA + 3_600,
    )
}

/// El desfase de Madrid en ese instante UTC: 2 horas en verano, 1 el resto del año.
#[must_use]
pub fn desfase_horario(utc: i64) -> i64 {
    let (anio, _, _) = civil_de_dias(utc.div_euclid(SEGUNDOS_DIA));
    let (empieza, termina) = cambio_horario(anio);
    if (empieza..termina).contains(&utc) {
        2 * 3_600
    } else {
        3_600
    }
}

/// El último domingo de `mes` (1-12), en días desde 1970-01-01.
fn ultimo_domingo(anio: i64, mes: i64) -> i64 {
    let siguiente = if mes == 12 {
        dias_de_civil(anio + 1, 1, 1)
    } else {
        dias_de_civil(anio, mes + 1, 1)
    };
    let ultimo = siguiente - 1;
    // 1970-01-01 fue jueves: con lunes = 0, el jueves es 3. Desde el último día hay que
    // retroceder hasta el domingo anterior, que está `weekday + 1` días atrás (y ninguno si
    // el último día ya es domingo).
    let dia_semana = (ultimo + 3).rem_euclid(7);
    ultimo - (dia_semana + 1) % 7
}

/// Un reloj de pared de Madrid como instante UTC.
///
/// En las dos noches del cambio, un reloj de pared es ambiguo (octubre: las 02:30 pasan dos
/// veces, primero en verano) o no existe (marzo). Gana la primera aparición; una hora que no
/// existe se lee con el desfase anterior al cambio.
#[must_use]
pub fn a_utc(local: Instante) -> i64 {
    for horas in [2_i64, 1] {
        let candidato = local.a_utc() - horas * 3_600;
        if desfase_horario(candidato) == horas * 3_600 {
            return candidato;
        }
    }
    local.a_utc() - 3_600
}

// --- escribir ---------------------------------------------------------------------------

/// Un instante UTC como la marca `YYYYMMDDTHHMMSSZ` de la RFC 5545.
#[must_use]
pub fn marca_utc(utc: i64) -> String {
    let instante = Instante::de_utc(utc);
    let (anio, mes, dia) = instante.fecha();
    let (hora, minuto, segundo) = instante.hora();
    format!("{anio:04}{mes:02}{dia:02}T{hora:02}{minuto:02}{segundo:02}Z")
}

fn dia_de(dias: i64) -> String {
    let (anio, mes, dia) = civil_de_dias(dias);
    format!("{anio:04}{mes:02}{dia:02}")
}

fn unir(primero: &str, segundo: &str) -> String {
    let mut partes: Vec<&str> = Vec::new();
    for parte in [primero, segundo] {
        if !parte.is_empty() && !partes.contains(&parte) {
            partes.push(parte);
        }
    }
    partes.join(" · ")
}

/// Dos copias del mismo evento: una, con todas las aulas y el tramo más largo.
#[must_use]
pub fn fusionar(primero: &Evento, segundo: &Evento) -> Evento {
    let inicio = primero.inicio.min(segundo.inicio);
    let fin = [primero.fin, segundo.fin].into_iter().flatten().max();
    Evento {
        uid: primero.uid.clone(),
        inicio,
        fin: fin.filter(|fin| *fin > inicio),
        resumen: primero.resumen.clone(),
        descripcion: unir(&primero.descripcion, &segundo.descripcion),
        lugar: unir(&primero.lugar, &segundo.lugar),
        url: if primero.url.is_empty() {
            segundo.url.clone()
        } else {
            primero.url.clone()
        },
        categorias: unir(&primero.categorias, &segundo.categorias),
        todo_el_dia: primero.todo_el_dia && segundo.todo_el_dia,
    }
}

/// Un evento por UID, en el orden en que aparecen.
#[must_use]
pub fn deduplicar(eventos: &[Evento]) -> Vec<Evento> {
    let mut unicos: Vec<Evento> = Vec::new();
    for evento in eventos {
        match unicos.iter_mut().find(|previo| previo.uid == evento.uid) {
            Some(previo) => *previo = fusionar(previo, evento),
            None => unicos.push(evento.clone()),
        }
    }
    unicos
}

/// El fichero `text/calendar` completo: duplicados colapsados y ordenados por inicio.
#[must_use]
pub fn calendario(eventos: &[Evento], nombre: &str, descripcion: &str, ahora_utc: i64) -> String {
    let sello = marca_utc(ahora_utc);
    let mut ordenados = deduplicar(eventos);
    ordenados.sort_by(|primero, segundo| {
        (
            primero.inicio,
            primero.fin.unwrap_or(primero.inicio),
            &primero.resumen,
        )
            .cmp(&(
                segundo.inicio,
                segundo.fin.unwrap_or(segundo.inicio),
                &segundo.resumen,
            ))
    });
    let mut lineas = vec![
        String::from("BEGIN:VCALENDAR"),
        String::from("VERSION:2.0"),
        format!("PRODID:{PRODID}"),
        String::from("CALSCALE:GREGORIAN"),
        String::from("METHOD:PUBLISH"),
        format!("X-WR-CALNAME:{}", escapar_texto(nombre)),
        format!("X-WR-TIMEZONE:{ZONA}"),
    ];
    if !descripcion.is_empty() {
        lineas.push(format!("X-WR-CALDESC:{}", escapar_texto(descripcion)));
    }
    for evento in &ordenados {
        lineas.extend(lineas_de_evento(evento, &sello));
    }
    lineas.push(String::from("END:VCALENDAR"));
    texto_de(&lineas)
}

fn lineas_de_evento(evento: &Evento, sello: &str) -> Vec<String> {
    let mut lineas = vec![
        String::from("BEGIN:VEVENT"),
        format!("UID:{}", evento.uid),
        format!("DTSTAMP:{sello}"),
    ];
    if evento.todo_el_dia {
        let primero = evento.inicio.dia();
        let ultimo = evento.fin.map_or(primero, |fin| fin.dia().max(primero));
        lineas.push(format!("DTSTART;VALUE=DATE:{}", dia_de(primero)));
        // El final de un evento de día completo es exclusivo (RFC 5545).
        lineas.push(format!("DTEND;VALUE=DATE:{}", dia_de(ultimo + 1)));
    } else {
        lineas.push(format!("DTSTART:{}", marca_utc(a_utc(evento.inicio))));
        if let Some(fin) = evento.fin.filter(|fin| *fin > evento.inicio) {
            lineas.push(format!("DTEND:{}", marca_utc(a_utc(fin))));
        }
    }
    lineas.push(format!("SUMMARY:{}", escapar_texto(&evento.resumen)));
    if !evento.descripcion.is_empty() {
        lineas.push(format!(
            "DESCRIPTION:{}",
            escapar_texto(&evento.descripcion)
        ));
    }
    if !evento.lugar.is_empty() {
        lineas.push(format!("LOCATION:{}", escapar_texto(&evento.lugar)));
    }
    if !evento.categorias.is_empty() {
        lineas.push(format!("CATEGORIES:{}", escapar_texto(&evento.categorias)));
    }
    let url = url_segura(&evento.url);
    if !url.is_empty() {
        lineas.push(format!("URL:{url}"));
    }
    lineas.push(String::from("END:VEVENT"));
    lineas
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_los_instantes_como_el_oraculo() {
        assert_eq!(
            momento_de_texto("2026-12-01T01:59:00+01:00").map(|i| i.isoformat()),
            Some(String::from("2026-12-01T01:59:00"))
        );
        // Con desfase +01:00 en julio, la hora de Madrid es dos horas más.
        assert_eq!(
            momento_de_texto("2026-07-01T10:00:00Z").map(|i| i.isoformat()),
            Some(String::from("2026-07-01T12:00:00"))
        );
        assert_eq!(
            momento_de_texto("2026-12-01").map(|i| i.isoformat()),
            Some(String::from("2026-12-01T00:00:00"))
        );
        assert_eq!(momento_de_texto("no es una fecha"), None);
        assert_eq!(momento_de_texto("2026-13-01T00:00:00"), None);
        assert_eq!(momento_de_texto(" 2026-12-01T01:59:00"), None);
    }

    #[test]
    fn convierte_a_utc_con_la_regla_europea() {
        // 2026-06-15 12:00 en Madrid es 10:00 UTC.
        let local = momento_de_texto("2026-06-15T12:00:00").expect("fecha válida");
        assert_eq!(marca_utc(a_utc(local)), "20260615T100000Z");
        // 2026-12-15 12:00 en Madrid es 11:00 UTC.
        let invierno = momento_de_texto("2026-12-15T12:00:00").expect("fecha válida");
        assert_eq!(marca_utc(a_utc(invierno)), "20261215T110000Z");
    }

    #[test]
    fn pliega_a_75_octetos_sin_partir_una_letra() {
        let linea = "SUMMARY:".to_owned() + &"á".repeat(80);
        let trozos = plegar_linea(&linea).expect("sin saltos");
        assert!(trozos.len() > 1);
        for trozo in &trozos {
            assert!(trozo.len() <= MAX_LINEA, "trozo demasiado largo: {trozo:?}");
        }
        // Cada continuación empieza por un espacio, que cuenta en sus 75 octetos.
        for trozo in &trozos[1..] {
            assert!(trozo.starts_with(' '));
        }
        // Al desplegar se quita el CRLF y el espacio que abre cada continuación (RFC 5545).
        let desplegado: String = trozos
            .iter()
            .enumerate()
            .map(|(indice, trozo)| {
                if indice == 0 {
                    trozo.clone()
                } else {
                    trozo.trim_start_matches(' ').to_owned()
                }
            })
            .collect();
        assert_eq!(desplegado, linea);
    }

    #[test]
    fn escapa_los_valores_text() {
        assert_eq!(escapar_texto("a;b,c\\d"), "a\\;b\\,c\\\\d");
        assert_eq!(escapar_texto("uno\rdos"), "uno\\ndos");
        assert_eq!(escapar_texto("con\u{7}control"), "concontrol");
        let largo = "x".repeat(MAX_TEXTO + 10);
        assert!(escapar_texto(&largo).ends_with('…'));
    }

    #[test]
    fn el_uid_es_estable_y_no_lleva_secretos() {
        let primero = uid("entrega", &["1234", "42", "practica 4"]);
        let segundo = uid("Entrega", &["1234", "42", "practica 4"]);
        assert_eq!(primero, segundo);
        assert!(primero.starts_with("entrega-"));
        assert!(primero.ends_with("@campus-usc"));
        assert_ne!(primero, uid("entrega", &["1234", "42", "practica 5"]));
    }

    #[test]
    fn un_evento_de_dia_completo_termina_al_dia_siguiente() {
        let inicio = momento_de_texto("2026-12-01T00:00:00").expect("fecha válida");
        let evento = Evento {
            uid: uid("entrega", &["x"]),
            inicio,
            fin: None,
            resumen: String::from("Entrega: Práctica 4"),
            descripcion: String::new(),
            lugar: String::new(),
            url: String::new(),
            categorias: String::new(),
            todo_el_dia: true,
        };
        let texto = calendario(&[evento], "Campus USC", "", 1_765_000_000);
        assert!(texto.contains("DTSTART;VALUE=DATE:20261201\r\n"));
        assert!(texto.contains("DTEND;VALUE=DATE:20261202\r\n"));
        assert!(texto.ends_with("\r\n"));
        assert!(texto.starts_with("BEGIN:VCALENDAR\r\n"));
    }

    #[test]
    fn el_nombre_quita_el_estado_que_anade_moodle() {
        assert_eq!(
            nombre_actividad(Some(&Value::from("Práctica 4 está pendiente"))),
            "Práctica 4"
        );
        assert_eq!(nombre_actividad(Some(&Value::from("Lab is due"))), "Lab");
        assert_eq!(nombre_actividad(Some(&Value::from("Examen"))), "Examen");
    }
}
