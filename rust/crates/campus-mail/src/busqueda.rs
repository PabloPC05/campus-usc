//! La búsqueda: de una consulta escrita por una persona a criterios de servidor.
//!
//! La tabla viene de la auditoría de `#39` (`interpretarConsulta` y `criteriosImap`): una sintaxis
//! de correo de toda la vida, con las palabras en inglés y en castellano,
//!
//! ```text
//! de:coordinacion@usc.test acta has:attachment after:2026-01-01
//! asunto:"reunión de coordinación" is:unread
//! ```
//!
//! y una traducción a lo que cada servidor entiende. Dos cosas que se dicen en voz alta porque son
//! la diferencia entre portar y aparentar:
//!
//! - **`has:attachment` no existe en IMAP.** No hay criterio estándar, así que se aplica en local
//!   sobre el mensaje ya descargado (que es lo que hace el motor de referencia al contar adjuntos
//!   de verdad y no imágenes de la firma).
//! - **`older_than:` y `newer_than:` dependen de hoy.** Por eso este módulo no lee el reloj: la
//!   fecha de hoy entra como argumento. Una prueba con el reloj de dentro no prueba nada.
//!
//! Las fechas relativas se aproximan a propósito (mes = 30 días, año = 365) y está escrito aquí y
//! en la documentación: son un atajo de búsqueda, no un cálculo de calendario.

use serde_json::Value;

use crate::contrato::{ContratoIncumplido, Operacion, validar_solicitud};

/// Lo que un filtro que el servidor no sabe aplicar y se hace en local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FiltroLocal {
    /// Solo mensajes con adjunto de verdad (la firma incrustada no cuenta).
    ConAdjuntos,
}

/// Una búsqueda interpretada, antes de hablar con ningún servidor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Consulta {
    /// Palabras sueltas: se buscan en el texto del mensaje y en sus cabeceras.
    pub texto: Vec<String>,
    /// `de:` / `from:`.
    pub de: Vec<String>,
    /// `para:` / `to:`.
    pub para: Vec<String>,
    /// `asunto:` / `subject:`.
    pub asunto: Vec<String>,
    /// `after:` / `desde:` — fecha ISO `YYYY-MM-DD`, incluida.
    pub desde: Option<String>,
    /// `before:` / `hasta:` — fecha ISO `YYYY-MM-DD`, excluida.
    pub hasta: Option<String>,
    /// `is:unread` / `no leido`.
    pub solo_sin_leer: bool,
    /// `is:read` / `leido`.
    pub solo_leidos: bool,
    /// `has:attachment` / `con adjuntos`.
    pub con_adjuntos: bool,
    /// `in:` / `label:` — alias de carpeta o `r:<nombre>`.
    pub carpeta: Option<String>,
}

/// Los criterios que se le mandan al servidor y los que se aplican en local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Los criterios del servidor, ya escapados, en el orden en que se piden.
    pub criterios: Vec<String>,
    /// Lo que hay que comprobar después, porque el servidor no sabe.
    pub locales: Vec<FiltroLocal>,
}

impl Plan {
    /// Los criterios como una sola línea, que es lo que espera un `UID SEARCH`.
    #[must_use]
    pub fn linea(&self) -> String {
        self.criterios.join(" ")
    }
}

/// Interpreta una consulta escrita a mano.
#[must_use]
pub fn interpretar(entrada: &str) -> Consulta {
    interpretar_con_hoy(entrada, None)
}

/// Interpreta una consulta, con la fecha de hoy para las formas relativas.
///
/// `hoy` es ISO `YYYY-MM-DD`; si falta, `older_than:` y `newer_than:` se ignoran (no se inventa la
/// fecha de la máquina).
#[must_use]
pub fn interpretar_con_hoy(entrada: &str, hoy: Option<&str>) -> Consulta {
    let mut consulta = Consulta::default();
    let trozos = trocear(entrada);
    let mut indice = 0;
    while indice < trozos.len() {
        let trozo = &trozos[indice];
        indice += 1;
        // Dos frases van en dos palabras: «no leido» y «con adjuntos».
        if let Some(siguiente) = trozos.get(indice) {
            let siguiente_minusculas = siguiente.to_ascii_lowercase();
            if trozo.eq_ignore_ascii_case("no")
                && matches!(siguiente_minusculas.as_str(), "leido" | "leidos")
            {
                consulta.solo_sin_leer = true;
                indice += 1;
                continue;
            }
            if trozo.eq_ignore_ascii_case("con") && siguiente_minusculas.starts_with("adjunto") {
                consulta.con_adjuntos = true;
                indice += 1;
                continue;
            }
        }
        let minusculas = trozo.to_ascii_lowercase();
        if let Some((clave, valor)) = partir(trozo, &minusculas) {
            let valor = valor.trim();
            match clave.as_str() {
                "de" | "from" => empujar(&mut consulta.de, valor),
                "para" | "to" => empujar(&mut consulta.para, valor),
                "asunto" | "subject" => empujar(&mut consulta.asunto, valor),
                "in" | "label" | "en" | "carpeta" => {
                    let carpeta = valor.trim_matches('"').trim();
                    if !carpeta.is_empty() {
                        consulta.carpeta = Some(if carpeta.contains('/') {
                            format!("r:{carpeta}")
                        } else {
                            carpeta.to_owned()
                        });
                    }
                }
                "after" | "desde" => consulta.desde = fecha_iso(valor),
                "before" | "hasta" => consulta.hasta = fecha_iso(valor),
                "older_than" | "mas_antiguo_que" => {
                    consulta.hasta = hoy.and_then(|hoy| {
                        desplazar(valor, -1).and_then(|dias| sumar_dias(hoy, dias))
                    });
                }
                "newer_than" | "mas_nuevo_que" => {
                    consulta.desde = hoy.and_then(|hoy| {
                        desplazar(valor, -1).and_then(|dias| sumar_dias(hoy, dias))
                    });
                }
                "has" if valor.eq_ignore_ascii_case("attachment") => consulta.con_adjuntos = true,
                "is" if valor.eq_ignore_ascii_case("unread") => consulta.solo_sin_leer = true,
                "is" if valor.eq_ignore_ascii_case("read") => consulta.solo_leidos = true,
                _ => {
                    // Una clave que no se conoce no se tira: se busca como texto. Es preferible
                    // encontrar de más a que una consulta bien escrita no devuelva nada.
                    if !trozo.trim().is_empty() {
                        consulta.texto.push(trozo.trim().to_owned());
                    }
                }
            }
            continue;
        }
        if minusculas == "unread" {
            consulta.solo_sin_leer = true;
        } else if minusculas == "leido" || minusculas == "leidos" || minusculas == "read" {
            consulta.solo_leidos = true;
        } else if !trozo.trim().is_empty() {
            consulta.texto.push(trozo.trim().to_owned());
        }
    }
    consulta
}

/// Interpreta la solicitud del contrato (`buscar`), cuyos campos ya vienen separados.
///
/// # Errors
///
/// [`ContratoIncumplido`] si la solicitud no cumple el contrato.
pub fn desde_solicitud(solicitud: &Value) -> Result<Consulta, ContratoIncumplido> {
    validar_solicitud(Operacion::Buscar, solicitud)?;
    let texto = |nombre: &str| {
        solicitud
            .get(nombre)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|valor| !valor.is_empty())
            .map(str::to_owned)
    };
    let mut consulta = Consulta {
        desde: texto("desde"),
        hasta: texto("hasta"),
        carpeta: texto("carpeta"),
        ..Consulta::default()
    };
    if let Some(valor) = texto("texto") {
        // El texto libre también admite la sintaxis: `de:x acta` en un solo campo.
        let interpretada = interpretar(&valor);
        consulta.texto = interpretada.texto;
        consulta.de = interpretada.de;
        consulta.para = interpretada.para;
        consulta.asunto = interpretada.asunto;
        consulta.con_adjuntos = interpretada.con_adjuntos;
        consulta.solo_sin_leer = interpretada.solo_sin_leer;
        consulta.solo_leidos = interpretada.solo_leidos;
        consulta.desde = consulta.desde.or(interpretada.desde);
        consulta.hasta = consulta.hasta.or(interpretada.hasta);
        consulta.carpeta = consulta.carpeta.or(interpretada.carpeta);
    }
    consulta.de.extend(texto("de"));
    consulta.para.extend(texto("para"));
    consulta.asunto.extend(texto("asunto"));
    match solicitud.get("leido").and_then(Value::as_i64) {
        Some(0) => consulta.solo_sin_leer = true,
        Some(_) => consulta.solo_leidos = true,
        None => {}
    }
    Ok(consulta)
}

/// Traduce la consulta a IMAP. Lo que IMAP no sabe se queda como filtro local, dicho.
#[must_use]
pub fn plan_imap(consulta: &Consulta) -> Plan {
    let mut criterios: Vec<String> = Vec::new();
    let mut locales: Vec<FiltroLocal> = Vec::new();
    for valor in &consulta.de {
        criterios.push(format!("FROM {}", comillas(valor)));
    }
    for valor in &consulta.para {
        criterios.push(format!("TO {}", comillas(valor)));
    }
    for valor in &consulta.asunto {
        criterios.push(format!("SUBJECT {}", comillas(valor)));
    }
    for valor in &consulta.texto {
        criterios.push(format!("TEXT {}", comillas(valor)));
    }
    if let Some(desde) = &consulta.desde
        && let Some(fecha) = fecha_imap(desde)
    {
        criterios.push(format!("SINCE {fecha}"));
    }
    if let Some(hasta) = &consulta.hasta
        && let Some(fecha) = fecha_imap(hasta)
    {
        criterios.push(format!("BEFORE {fecha}"));
    }
    if consulta.solo_sin_leer {
        criterios.push("UNSEEN".to_owned());
    } else if consulta.solo_leidos {
        criterios.push("SEEN".to_owned());
    }
    if consulta.con_adjuntos {
        // IMAP no tiene `has:attachment`: se comprueba al leer el mensaje.
        locales.push(FiltroLocal::ConAdjuntos);
    }
    if criterios.is_empty() {
        criterios.push("ALL".to_owned());
    }
    Plan { criterios, locales }
}

/// Traduce la consulta al `$filter`/`$search` de Microsoft Graph.
///
/// Graph no tiene búsqueda por subcadenas arbitrarias: `from`, `subject` y `receivedDateTime` van
/// en `$filter`, el texto libre en `$search` con comillas. La carpeta y los adjuntos son parámetros
/// aparte y no entran aquí.
#[must_use]
pub fn plan_graph(consulta: &Consulta) -> (Option<String>, Option<String>) {
    let mut filtros: Vec<String> = Vec::new();
    for valor in &consulta.de {
        filtros.push(format!(
            "from/emailAddress/address eq '{}'",
            escapar_odata(valor)
        ));
    }
    for valor in &consulta.asunto {
        filtros.push(format!("contains(subject,'{}')", escapar_odata(valor)));
    }
    if let Some(desde) = &consulta.desde {
        filtros.push(format!("receivedDateTime ge {desde}T00:00:00Z"));
    }
    if let Some(hasta) = &consulta.hasta {
        filtros.push(format!("receivedDateTime lt {hasta}T00:00:00Z"));
    }
    if consulta.solo_sin_leer {
        filtros.push("isRead eq false".to_owned());
    } else if consulta.solo_leidos {
        filtros.push("isRead eq true".to_owned());
    }
    if consulta.con_adjuntos {
        filtros.push("hasAttachments eq true".to_owned());
    }
    let mut busqueda: Vec<String> = Vec::new();
    busqueda.extend(
        consulta
            .texto
            .iter()
            .map(|valor| format!("\"{}\"", escapar_kql(valor))),
    );
    busqueda.extend(
        consulta
            .para
            .iter()
            .map(|valor| format!("to:\"{}\"", escapar_kql(valor))),
    );
    (
        if filtros.is_empty() {
            None
        } else {
            Some(filtros.join(" and "))
        },
        if busqueda.is_empty() {
            None
        } else {
            Some(busqueda.join(" "))
        },
    )
}

fn escapar_odata(valor: &str) -> String {
    valor.replace('\'', "''")
}

fn escapar_kql(valor: &str) -> String {
    valor.replace('"', "'")
}

fn empujar(lista: &mut Vec<String>, valor: &str) {
    let limpio = valor.trim_matches('"').trim();
    if !limpio.is_empty() {
        lista.push(limpio.to_owned());
    }
}

/// Trocea respetando las comillas: `asunto:"reunión de coordinación"` es un solo trozo.
fn trocear(entrada: &str) -> Vec<String> {
    let mut trozos = Vec::new();
    let mut actual = String::new();
    let mut entre_comillas = false;
    for caracter in entrada.chars() {
        match caracter {
            '"' => {
                entre_comillas = !entre_comillas;
                actual.push(caracter);
            }
            ' ' if !entre_comillas => {
                if !actual.trim().is_empty() {
                    trozos.push(actual.trim().to_owned());
                }
                actual.clear();
            }
            otro => actual.push(otro),
        }
    }
    if !actual.trim().is_empty() {
        trozos.push(actual.trim().to_owned());
    }
    trozos
}

/// Si el trozo es `clave:valor`, devuelve la clave en minúsculas y el valor.
fn partir(trozo: &str, minusculas: &str) -> Option<(String, String)> {
    let posicion = minusculas.find(':')?;
    let clave = &minusculas[..posicion];
    if clave.is_empty()
        || !clave
            .chars()
            .all(|caracter| caracter.is_ascii_alphanumeric() || caracter == '_')
    {
        return None;
    }
    Some((clave.to_owned(), trozo[posicion + 1..].to_owned()))
}

/// Una fecha `YYYY-MM-DD` que sea creíble; si no, se ignora el filtro.
fn fecha_iso(valor: &str) -> Option<String> {
    let limpio = valor.trim_matches('"').trim();
    let mut partes = limpio.split('-');
    let año = partes.next()?.parse::<i32>().ok()?;
    let mes = partes.next()?.parse::<u32>().ok()?;
    let dia = partes.next()?.parse::<u32>().ok()?;
    if partes.next().is_some() || !(1970..=2200).contains(&año) || !(1..=12).contains(&mes) {
        return None;
    }
    if dia == 0 || dia > dias_del_mes(año, mes) {
        return None;
    }
    Some(format!("{año:04}-{mes:02}-{dia:02}"))
}

/// Un `7d`, `2w`, `3m` o `1y` en días (hacia atrás). Mes = 30 días, año = 365, declarado.
fn desplazar(valor: &str, signo: i64) -> Option<i64> {
    let limpio = valor.trim_matches('"').trim().to_ascii_lowercase();
    let (numero, unidad) = limpio.split_at(limpio.len().checked_sub(1)?);
    let cantidad = numero.trim().parse::<i64>().ok()?;
    let factor = match unidad {
        "d" => 1,
        "w" => 7,
        "m" => 30,
        "y" => 365,
        _ => return None,
    };
    Some(cantidad * factor * signo)
}

/// Suma (o resta, con signo) días a una fecha ISO.
#[must_use]
pub fn sumar_dias(fecha: &str, dias: i64) -> Option<String> {
    let (año, mes, dia) = partir_iso(fecha)?;
    let total = dias_desde_epoca(año, mes, dia) + dias;
    let (año, mes, dia) = fecha_desde_dias(total);
    Some(format!("{año:04}-{mes:02}-{dia:02}"))
}

fn partir_iso(fecha: &str) -> Option<(i32, u32, u32)> {
    let limpio = fecha_iso(fecha)?;
    let mut partes = limpio.split('-');
    Some((
        partes.next()?.parse().ok()?,
        partes.next()?.parse().ok()?,
        partes.next()?.parse().ok()?,
    ))
}

fn es_bisiesto(año: i32) -> bool {
    (año % 4 == 0 && año % 100 != 0) || año % 400 == 0
}

fn dias_del_mes(año: i32, mes: u32) -> u32 {
    match mes {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if es_bisiesto(año) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Días desde 1970-01-01 (algoritmo de días civiles, sin tabla de husos).
fn dias_desde_epoca(año: i32, mes: u32, dia: u32) -> i64 {
    let año = if mes <= 2 { año - 1 } else { año };
    let era = if año >= 0 { año } else { año - 399 } / 400;
    let año_del_era = año - era * 400;
    let mes_del_año = i64::from(mes) - 1;
    let dia_del_año = (153 * ((mes_del_año + 10) % 12) + 2) / 5 + i64::from(dia) - 1;
    let dia_del_era = i64::from(año_del_era) * 365 + i64::from(año_del_era) / 4
        - i64::from(año_del_era) / 100
        + dia_del_año;
    i64::from(era) * 146_097 + dia_del_era - 719_468
}

fn fecha_desde_dias(dias: i64) -> (i32, u32, u32) {
    let dias = dias + 719_468;
    let era = if dias >= 0 { dias } else { dias - 146_096 } / 146_097;
    let dia_del_era = dias - era * 146_097;
    let año_del_era =
        (dia_del_era - dia_del_era / 1_460 + dia_del_era / 36_524 - dia_del_era / 146_096) / 365;
    let año = año_del_era + era * 400;
    let dia_del_año = dia_del_era - (365 * año_del_era + año_del_era / 4 - año_del_era / 100);
    let mes = (5 * dia_del_año + 2) / 153;
    let dia = dia_del_año - (153 * mes + 2) / 5 + 1;
    let mes = if mes < 10 { mes + 3 } else { mes - 9 };
    let año = if mes <= 2 { año + 1 } else { año };
    (
        i32::try_from(año).unwrap_or(1970),
        u32::try_from(mes).unwrap_or(1),
        u32::try_from(dia).unwrap_or(1),
    )
}

const MESES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Una fecha ISO como la escribe IMAP: `03-Feb-2026`.
#[must_use]
pub fn fecha_imap(fecha: &str) -> Option<String> {
    let (año, mes, dia) = partir_iso(fecha)?;
    let nombre = MESES.get(usize::try_from(mes).ok()?.checked_sub(1)?)?;
    Some(format!("{dia:02}-{nombre}-{año:04}"))
}

/// Escapa una cadena como `astring` de IMAP y la entrecomilla.
///
/// Los caracteres de control se descartan antes de escapar, y no es una precaución de estilo: una
/// cadena con CRLF cierra la orden y convierte un nombre de carpeta o un criterio de búsqueda en una
/// orden más, que el servidor ejecutaría sin que nadie la haya pedido. IMAP no tiene forma de
/// escapar un CR dentro de una cadena entrecomillada, así que la única salida segura es no dejar que
/// llegue. Se pierde el carácter, no la consulta: quien buscaba un texto con un salto de línea dentro
/// buscaba algo que un asunto o una carpeta no pueden contener.
#[must_use]
pub fn comillas(valor: &str) -> String {
    let limpio: String = valor
        .chars()
        .filter(|caracter| !caracter.is_control())
        .collect();
    let escapado = limpio.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escapado}\"")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    #[test]
    fn una_consulta_con_sintaxis_se_traduce_a_criterios_de_imap() {
        let consulta = interpretar(
            r#"de:coordinacion@usc.test asunto:"reunión de coordinación" acta after:2026-01-31 is:unread"#,
        );
        assert_eq!(consulta.de, vec!["coordinacion@usc.test"]);
        assert_eq!(consulta.asunto, vec!["reunión de coordinación"]);
        assert_eq!(consulta.texto, vec!["acta"]);
        assert_eq!(consulta.desde.as_deref(), Some("2026-01-31"));
        assert!(consulta.solo_sin_leer);
        let plan = plan_imap(&consulta);
        assert_eq!(
            plan.linea(),
            r#"FROM "coordinacion@usc.test" SUBJECT "reunión de coordinación" TEXT "acta" SINCE 31-Jan-2026 UNSEEN"#
        );
        assert_eq!(plan.locales.len(), 0);
    }

    #[test]
    fn las_palabras_en_castellano_valen_igual() {
        let consulta =
            interpretar("para:alumno@usc.test desde:2026-02-01 hasta:2026-03-01 no leido");
        assert_eq!(consulta.para, vec!["alumno@usc.test"]);
        assert_eq!(consulta.desde.as_deref(), Some("2026-02-01"));
        assert_eq!(consulta.hasta.as_deref(), Some("2026-03-01"));
        assert!(consulta.solo_sin_leer);
    }

    #[test]
    fn los_adjuntos_se_filtran_en_local_porque_imap_no_sabe() {
        let consulta = interpretar("has:attachment acta");
        assert!(consulta.con_adjuntos);
        let plan = plan_imap(&consulta);
        assert_eq!(plan.linea(), r#"TEXT "acta""#);
        assert_eq!(plan.locales, vec![FiltroLocal::ConAdjuntos]);
    }

    #[test]
    fn una_busqueda_vacia_pide_todo_y_no_filtra_nada() {
        let plan = plan_imap(&interpretar("   "));
        assert_eq!(plan.linea(), "ALL");
        assert_eq!(plan.locales.len(), 0);
    }

    #[test]
    fn una_clave_desconocida_se_busca_como_texto() {
        let consulta = interpretar("prioridad:alta acta");
        assert_eq!(consulta.texto, vec!["prioridad:alta", "acta"]);
    }

    #[test]
    fn las_comillas_se_escapan_para_no_romper_la_orden() {
        assert_eq!(comillas("di \"hola\""), r#""di \"hola\"""#);
        assert_eq!(comillas(r"a\b"), r#""a\\b""#);
    }

    #[test]
    fn un_salto_de_linea_no_puede_cerrar_la_orden() {
        // Regresión: un nombre de carpeta o un criterio con CRLF añadía una orden que el servidor
        // ejecutaba. `comillas` es el único camino por el que texto libre entra en una orden IMAP.
        let hostil = "Entrada\r\nB1 LOGOUT";
        let entrecomillado = comillas(hostil);
        assert!(!entrecomillado.contains('\r'));
        assert!(!entrecomillado.contains('\n'));
        assert_eq!(entrecomillado, "\"EntradaB1 LOGOUT\"");
        assert_eq!(entrecomillado.matches('"').count(), 2);

        // Y en el plan, que es de donde sale la orden que se manda: el texto hostil se queda dentro
        // de las comillas del criterio, así que la orden sigue siendo una sola.
        let consulta = interpretar("asunto:\"acta\r\nA1 DELETE Entrada\"");
        let plan = plan_imap(&consulta);
        let linea = plan.linea();
        assert!(!linea.contains('\r') && !linea.contains('\n'), "{linea}");
        assert_eq!(linea, r#"SUBJECT "actaA1 DELETE Entrada""#);

        // Un tabulador tampoco: cualquier control sale, y el texto que queda sigue siendo el texto.
        assert_eq!(comillas("acta\tde\tla\treunión"), "\"actadelareunión\"");
    }

    #[test]
    fn las_fechas_relativas_necesitan_el_hoy_que_se_le_pasa() {
        let sin_hoy = interpretar("older_than:7d");
        assert_eq!(sin_hoy.hasta, None);
        let con_hoy = interpretar_con_hoy("older_than:7d", Some("2026-02-10"));
        assert_eq!(con_hoy.hasta.as_deref(), Some("2026-02-03"));
        let nuevo = interpretar_con_hoy("newer_than:2m", Some("2026-02-10"));
        assert_eq!(nuevo.desde.as_deref(), Some("2025-12-12"));
    }

    #[test]
    fn las_fechas_van_y_vienen_sin_husos() {
        assert_eq!(sumar_dias("2026-02-28", 2).as_deref(), Some("2026-03-02"));
        assert_eq!(sumar_dias("2024-02-28", 1).as_deref(), Some("2024-02-29"));
        assert_eq!(sumar_dias("2026-01-01", -1).as_deref(), Some("2025-12-31"));
        assert_eq!(fecha_imap("2026-02-03").as_deref(), Some("03-Feb-2026"));
        assert_eq!(fecha_imap("2026-13-03"), None);
        assert_eq!(fecha_imap("2026-02-30"), None);
    }

    #[test]
    fn una_solicitud_del_contrato_se_interpreta_igual() {
        let consulta = desde_solicitud(&json!({
            "cuenta": "alumno@usc.test",
            "carpeta": "entrada",
            "texto": "de:avisos@usc.test acta",
            "limite": 2,
        }))
        .expect("la solicitud cumple el contrato");
        assert_eq!(consulta.carpeta.as_deref(), Some("entrada"));
        assert_eq!(consulta.de, vec!["avisos@usc.test"]);
        assert_eq!(consulta.texto, vec!["acta"]);
        assert!(desde_solicitud(&json!({"carpeta": "bandeja"})).is_err());
    }

    #[test]
    fn el_plan_de_graph_usa_filtros_de_odata() {
        let consulta =
            interpretar("de:avisos@usc.test is:unread after:2026-02-01 has:attachment acta");
        let (filtro, busqueda) = plan_graph(&consulta);
        let filtro = filtro.expect("hay filtro");
        assert!(
            filtro.contains("from/emailAddress/address eq 'avisos@usc.test'"),
            "{filtro}"
        );
        assert!(filtro.contains("isRead eq false"), "{filtro}");
        assert!(
            filtro.contains("receivedDateTime ge 2026-02-01T00:00:00Z"),
            "{filtro}"
        );
        assert!(filtro.contains("hasAttachments eq true"), "{filtro}");
        assert_eq!(busqueda.as_deref(), Some("\"acta\""));
    }

    #[test]
    fn las_comillas_simples_se_escapan_en_odata() {
        assert_eq!(escapar_odata("o'brien@usc.test"), "o''brien@usc.test");
    }
}
