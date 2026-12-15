//! Conversión de segundos desde la época a fecha civil, sin dependencias.
//!
//! Sale de aquí el `mtime` de las cabeceras tar, la fecha de MS-DOS del zip y la fecha legible que
//! se escribe en el LEEME. Está en un solo sitio para que las tres digan lo mismo: un artefacto
//! empaquetado con `SOURCE_DATE_EPOCH=1765000000` lleva 2025-12-06 en los tres campos.

/// Partes de una fecha UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fecha {
    /// Año.
    pub anio: i64,
    /// Mes, de 1 a 12.
    pub mes: u32,
    /// Día, de 1 a 31.
    pub dia: u32,
    /// Hora, de 0 a 23.
    pub hora: u32,
    /// Minuto, de 0 a 59.
    pub minuto: u32,
    /// Segundo, de 0 a 59.
    pub segundo: u32,
}

/// Descompone segundos desde 1970-01-01T00:00:00Z.
///
/// Usa el algoritmo de días civiles de Howard Hinnant (`civil_from_days`), que es exacto para todo
/// el rango de `i64` que tiene sentido y no necesita tablas.
#[must_use]
pub(crate) fn desde_epoch(segundos: u64) -> Fecha {
    let segundos = i64::try_from(segundos).unwrap_or(i64::MAX);
    let dias = segundos.div_euclid(86_400);
    let resto = segundos.rem_euclid(86_400);
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let dia_de_era = z.rem_euclid(146_097);
    let anio_de_era =
        (dia_de_era - dia_de_era / 1460 + dia_de_era / 36_524 - dia_de_era / 146_096) / 365;
    let anio = anio_de_era + era * 400;
    let dia_del_anio = dia_de_era - (365 * anio_de_era + anio_de_era / 4 - anio_de_era / 100);
    let mes_provisional = (5 * dia_del_anio + 2) / 153;
    let dia = dia_del_anio - (153 * mes_provisional + 2) / 5 + 1;
    let mes = if mes_provisional < 10 {
        mes_provisional + 3
    } else {
        mes_provisional - 9
    };
    Fecha {
        anio: if mes <= 2 { anio + 1 } else { anio },
        mes: u32::try_from(mes).unwrap_or(1),
        dia: u32::try_from(dia).unwrap_or(1),
        hora: u32::try_from(resto / 3600).unwrap_or(0),
        minuto: u32::try_from((resto % 3600) / 60).unwrap_or(0),
        segundo: u32::try_from(resto % 60).unwrap_or(0),
    }
}

/// La fecha en `AAAA-MM-DD`.
#[must_use]
pub(crate) fn iso_dia(segundos: u64) -> String {
    let fecha = desde_epoch(segundos);
    format!("{:04}-{:02}-{:02}", fecha.anio, fecha.mes, fecha.dia)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fechas_conocidas() {
        assert_eq!(iso_dia(0), "1970-01-01");
        assert_eq!(iso_dia(315_532_800), "1980-01-01");
        assert_eq!(iso_dia(1_765_000_000), "2025-12-06");
        assert_eq!(iso_dia(951_782_400), "2000-02-29", "año bisiesto de siglo");
        assert_eq!(iso_dia(1_709_164_800), "2024-02-29", "bisiesto normal");
        assert_eq!(iso_dia(4_102_444_800), "2100-01-01", "no bisiesto de siglo");
    }

    #[test]
    fn las_horas_cuadran() {
        let fecha = desde_epoch(1_765_000_000);
        assert_eq!((fecha.hora, fecha.minuto, fecha.segundo), (5, 46, 40));
    }

    #[test]
    fn un_dia_antes_y_despues_del_cambio_de_anio() {
        assert_eq!(iso_dia(1_735_689_599), "2024-12-31");
        assert_eq!(iso_dia(1_735_689_600), "2025-01-01");
    }
}
