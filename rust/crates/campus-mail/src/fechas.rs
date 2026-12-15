//! Fechas del correo: de la cabecera `Date` al ISO 8601 del contrato, sin tabla de husos.
//!
//! La cabecera de un mensaje se escribe así desde 1982 (`Tue, 3 Feb 2026 09:15:00 +0100`) y el
//! contrato quiere `2026-02-03T09:15:00+01:00`. La conversión no necesita `chrono`: no hay husos,
//! solo un desfase numérico que viene escrito en la propia cabecera.
//!
//! Cuando la cabecera trae el nombre de un huso en vez del desfase (`EST`, `CET`) se devuelve
//! `None` **a propósito**: traducirlo exigiría una base de datos de husos, y una fecha inventada es
//! peor que una fecha ausente. El motor deja el mensaje sin fecha y la interfaz dice lo que hay.

const MESES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Convierte una fecha de cabecera RFC 5322 al ISO 8601 del contrato.
///
/// # Examples
///
/// ```
/// use campus_mail::fechas::desde_rfc5322;
/// assert_eq!(
///     desde_rfc5322("Tue, 3 Feb 2026 09:15:00 +0100").as_deref(),
///     Some("2026-02-03T09:15:00+01:00")
/// );
/// ```
#[must_use]
pub fn desde_rfc5322(cruda: &str) -> Option<String> {
    let limpia = cruda.trim();
    let sin_dia = match limpia.find(',') {
        Some(coma) => limpia[coma + 1..].trim(),
        None => limpia,
    };
    let trozos: Vec<&str> = sin_dia.split_whitespace().collect();
    if trozos.len() < 4 {
        return None;
    }
    let dia: u32 = trozos[0]
        .trim_start_matches('0')
        .parse()
        .ok()
        .filter(|dia| (1..=31).contains(dia))?;
    let mes = MESES
        .iter()
        .position(|mes| trozos[1].to_ascii_lowercase().starts_with(mes))?
        + 1;
    let año = año_de(trozos[2])?;
    let (hora, minuto, segundo) = hora_de(trozos[3])?;
    let desfase = trozos.get(4).and_then(|zona| desfase_de(zona))?;
    Some(format!(
        "{año:04}-{mes:02}-{dia:02}T{hora:02}:{minuto:02}:{segundo:02}{signo}{horas:02}:{minutos:02}",
        signo = desfase.0,
        horas = desfase.1,
        minutos = desfase.2
    ))
}

fn año_de(trozo: &str) -> Option<i32> {
    let año: i32 = trozo.parse().ok()?;
    match trozo.len() {
        4 if (1900..=2200).contains(&año) => Some(año),
        2 => Some(if año < 50 { 2000 + año } else { 1900 + año }),
        _ => None,
    }
}

fn hora_de(trozo: &str) -> Option<(u32, u32, u32)> {
    let mut partes = trozo.split(':');
    let hora: u32 = partes.next()?.parse().ok().filter(|hora| *hora <= 23)?;
    let minuto: u32 = partes.next()?.parse().ok().filter(|minuto| *minuto <= 59)?;
    let segundo: u32 = match partes.next() {
        Some(segundo) => segundo.parse().ok().filter(|segundo| *segundo <= 60)?,
        None => 0,
    };
    if partes.next().is_some() {
        return None;
    }
    Some((hora, minuto, segundo))
}

fn desfase_de(zona: &str) -> Option<(char, u32, u32)> {
    let bytes = zona.as_bytes();
    // Se mira byte a byte y no se corta la cadena: un `+€a` tiene cinco bytes y no es ASCII, y
    // cortar `zona[1..3]` ahí sería un pánico desde una cabecera que escribe quien manda el correo.
    if bytes.len() != 5 || !bytes.is_ascii() {
        return None;
    }
    let signo = match bytes[0] {
        b'+' => '+',
        b'-' => '-',
        _ => return None,
    };
    let horas = u32::from(bytes[1].checked_sub(b'0')?).checked_mul(10)?
        + u32::from(bytes[2].checked_sub(b'0')?);
    let minutos =
        u32::from(bytes[3].checked_sub(b'0')?) * 10 + u32::from(bytes[4].checked_sub(b'0')?);
    if horas > 14 || minutos > 59 {
        return None;
    }
    Some((signo, horas, minutos))
}

/// El desfase de una fecha ISO, si lo trae (`+01:00`, `Z`).
#[must_use]
pub fn desfase_iso(fecha: &str) -> Option<String> {
    let posicion = fecha.rfind(['Z', '+', '-'])?;
    let cola = &fecha[posicion..];
    if cola == "Z" {
        return Some("+00:00".to_owned());
    }
    if cola.len() == 6 && cola.contains(':') {
        return Some(cola.to_owned());
    }
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn las_fechas_de_cabecera_se_convierten_al_iso_del_contrato() {
        assert_eq!(
            desde_rfc5322("Tue, 3 Feb 2026 09:15:00 +0100").as_deref(),
            Some("2026-02-03T09:15:00+01:00")
        );
        assert_eq!(
            desde_rfc5322("  Wed, 04 Feb 2026 18:40:00 -0500  ").as_deref(),
            Some("2026-02-04T18:40:00-05:00")
        );
        // Sin segundos y sin día de la semana: se acepta y se ponen ceros.
        assert_eq!(
            desde_rfc5322("4 Feb 26 7:05 +0000").as_deref(),
            Some("2026-02-04T07:05:00+00:00")
        );
    }

    #[test]
    fn una_zona_multibyte_no_revienta_y_se_rechaza() {
        // Cinco bytes, no cinco caracteres: esto reventaba el corte por índice.
        for zona in ["+€a", "a€b", "+1€", "€"] {
            assert_eq!(
                desde_rfc5322(&format!("Mon, 1 Jan 2026 00:00:00 {zona}")),
                None,
                "{zona} no es un desfase"
            );
        }
        // Y un desfase válido sigue saliendo.
        assert_eq!(
            desde_rfc5322("Mon, 1 Jan 2026 00:00:00 +0530").as_deref(),
            Some("2026-01-01T00:00:00+05:30")
        );
    }

    #[test]
    fn un_huso_con_nombre_no_se_inventa() {
        assert_eq!(desde_rfc5322("Tue, 3 Feb 2026 09:15:00 CET"), None);
        assert_eq!(desde_rfc5322("Tue, 3 Feb 2026 09:15:00 GMT"), None);
    }

    #[test]
    fn lo_que_no_es_una_fecha_no_se_acepta() {
        assert_eq!(desde_rfc5322(""), None);
        assert_eq!(desde_rfc5322("ayer"), None);
        assert_eq!(desde_rfc5322("Tue, 32 Feb 2026 09:15:00 +0100"), None);
        assert_eq!(desde_rfc5322("Tue, 3 Feb 2026 25:15:00 +0100"), None);
        assert_eq!(desde_rfc5322("Tue, 3 Feb 2026 09:15:00 +9999"), None);
    }

    #[test]
    fn el_desfase_de_una_fecha_iso_se_lee() {
        assert_eq!(
            desfase_iso("2026-02-03T09:15:00+01:00").as_deref(),
            Some("+01:00")
        );
        assert_eq!(
            desfase_iso("2026-02-03T09:15:00Z").as_deref(),
            Some("+00:00")
        );
        assert_eq!(desfase_iso("2026-02-03T09:15:00"), None);
    }
}
