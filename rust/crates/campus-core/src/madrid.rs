//! La hora de Madrid en ISO 8601, sin tzdb y con una ventana declarada.
//!
//! Port de `_timestamp` (`datetime.fromtimestamp(valor, tz=ZoneInfo("Europe/Madrid")).isoformat()`).
//!
//! Se calcula con la regla europea vigente —último domingo de marzo y último domingo de octubre,
//! ambos a la 01:00 UTC— en vez de arrastrar una base de datos de husos horarios al binario: son
//! dos fechas por año y la regla es la que aplica desde 1996. Fuera de la ventana
//! [`DESDE`]..[`HASTA`] la función devuelve `None` en lugar de inventar un desfase; el oráculo
//! devolvería una hora con la regla histórica. Está anotado en `docs/PARITY-LEDGER.md`.

/// Primer instante con la regla europea actual: 1996-01-01T00:00:00Z.
pub const DESDE: i64 = 820_454_400;
/// Primer instante fuera de la ventana soportada: 2200-01-01T00:00:00Z.
pub const HASTA: i64 = 7_258_118_400;

const SEGUNDOS_DIA: i64 = 86_400;
const HORARIO_INVIERNO: i64 = 3_600;
const HORARIO_VERANO: i64 = 7_200;

/// `datetime.fromtimestamp(valor, tz=MADRID).isoformat()`, o `None` si el valor no se puede
/// representar con la ventana soportada.
#[must_use]
pub fn isoformat(marca: i64) -> Option<String> {
    if !(DESDE..HASTA).contains(&marca) {
        return None;
    }
    let desfase = desfase_madrid(marca)?;
    let local = marca.checked_add(desfase)?;
    let dias = local.div_euclid(SEGUNDOS_DIA);
    let resto = local.rem_euclid(SEGUNDOS_DIA);
    let (anio, mes, dia) = civil_de_dias(dias);
    let hora = resto / 3_600;
    let minuto = (resto % 3_600) / 60;
    let segundo = resto % 60;
    let signo = if desfase < 0 { '-' } else { '+' };
    let absoluto = desfase.abs();
    Some(format!(
        "{anio:04}-{mes:02}-{dia:02}T{hora:02}:{minuto:02}:{segundo:02}{signo}{:02}:{:02}",
        absoluto / 3_600,
        (absoluto % 3_600) / 60
    ))
}

/// El desfase de Madrid en ese instante: +02:00 en horario de verano, +01:00 el resto del año.
#[must_use]
pub fn desfase_madrid(marca: i64) -> Option<i64> {
    if !(DESDE..HASTA).contains(&marca) {
        return None;
    }
    let (anio, _, _) = civil_de_dias(marca.div_euclid(SEGUNDOS_DIA));
    let empieza = ultimo_domingo(anio, 3)? + 3_600;
    let termina = ultimo_domingo(anio, 10)? + 3_600;
    Some(if (empieza..termina).contains(&marca) {
        HORARIO_VERANO
    } else {
        HORARIO_INVIERNO
    })
}

/// El último domingo de `mes` (1-12) a las 00:00 UTC, en segundos desde la época.
fn ultimo_domingo(anio: i64, mes: i64) -> Option<i64> {
    let ultimo = ultimo_dia_del_mes(anio, mes);
    let dias = dias_de_civil(anio, mes, ultimo);
    // 1970-01-01 fue jueves: con lunes = 0, el jueves es 3 y el domingo es 6.
    let dia_semana = (dias + 3).rem_euclid(7);
    // Del último día del mes hay que retroceder hasta el domingo **anterior o igual**:
    // `dia_semana` cuenta desde el lunes, así que el domingo de esa semana está a
    // `dia_semana + 1` días (y ninguno si el último día ya es domingo). Restar solo
    // `dia_semana` devolvía el lunes de esa semana, seis días antes del domingo real, y con él
    // los dos cambios de hora salían desplazados una semana.
    let domingo = dias - (dia_semana + 1).rem_euclid(7);
    domingo.checked_mul(SEGUNDOS_DIA)
}

fn ultimo_dia_del_mes(anio: i64, mes: i64) -> i64 {
    let siguiente = if mes == 12 {
        dias_de_civil(anio + 1, 1, 1)
    } else {
        dias_de_civil(anio, mes + 1, 1)
    };
    siguiente - dias_de_civil(anio, mes, 1)
}

/// Algoritmo civil-from-days de Howard Hinnant, en días desde 1970-01-01.
#[must_use]
pub fn civil_de_dias(dias: i64) -> (i64, i64, i64) {
    let desplazado = dias + 719_468;
    let era = desplazado.div_euclid(146_097);
    let dia_de_era = desplazado.rem_euclid(146_097);
    let anio_de_era =
        (dia_de_era - dia_de_era / 1_460 + dia_de_era / 36_524 - dia_de_era / 146_096) / 365;
    let anio = anio_de_era + era * 400;
    let dia_del_anio = dia_de_era - (365 * anio_de_era + anio_de_era / 4 - anio_de_era / 100);
    let mes_aproximado = (5 * dia_del_anio + 2) / 153;
    let dia = dia_del_anio - (153 * mes_aproximado + 2) / 5 + 1;
    let mes = if mes_aproximado < 10 {
        mes_aproximado + 3
    } else {
        mes_aproximado - 9
    };
    let anio = if mes <= 2 { anio + 1 } else { anio };
    (anio, mes, dia)
}

/// Días desde 1970-01-01 para una fecha civil (prolepsis gregoriana).
#[must_use]
pub fn dias_de_civil(anio: i64, mes: i64, dia: i64) -> i64 {
    let anio_ajustado = if mes <= 2 { anio - 1 } else { anio };
    let era = anio_ajustado.div_euclid(400);
    let anio_de_era = anio_ajustado - era * 400;
    let dia_del_anio = (153 * (if mes > 2 { mes - 3 } else { mes + 9 }) + 2) / 5 + dia - 1;
    let dia_de_era = anio_de_era * 365 + anio_de_era / 4 - anio_de_era / 100 + dia_del_anio;
    era * 146_097 + dia_de_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2024-03-31T01:00:00Z: el último domingo de marzo de 2024, a la 01:00 UTC.
    const EMPIEZA_2024: i64 = 1_711_846_800;
    /// 2024-10-27T01:00:00Z: el último domingo de octubre de 2024, a la 01:00 UTC.
    const TERMINA_2024: i64 = 1_729_990_800;

    #[test]
    fn los_cambios_de_hora_caen_en_el_ultimo_domingo_de_marzo_y_octubre() {
        assert_eq!(ultimo_domingo(2024, 3), Some(EMPIEZA_2024 - 3_600));
        assert_eq!(ultimo_domingo(2024, 10), Some(TERMINA_2024 - 3_600));
        assert_eq!(ultimo_domingo(2026, 3), Some(1_774_746_000 - 3_600));
        assert_eq!(ultimo_domingo(2026, 10), Some(1_792_890_000 - 3_600));
    }

    #[test]
    fn alrededor_del_cambio_de_marzo_el_desfase_es_el_del_oraculo() {
        // Un día antes se sigue en invierno (+01:00) y un día después ya es verano (+02:00).
        assert_eq!(desfase_madrid(EMPIEZA_2024 - 86_400), Some(3_600));
        assert_eq!(desfase_madrid(EMPIEZA_2024 - 1), Some(3_600));
        assert_eq!(desfase_madrid(EMPIEZA_2024), Some(7_200));
        assert_eq!(desfase_madrid(EMPIEZA_2024 + 86_400), Some(7_200));
    }

    #[test]
    fn alrededor_del_cambio_de_octubre_el_desfase_es_el_del_oraculo() {
        assert_eq!(desfase_madrid(TERMINA_2024 - 86_400), Some(7_200));
        assert_eq!(desfase_madrid(TERMINA_2024 - 1), Some(7_200));
        assert_eq!(desfase_madrid(TERMINA_2024), Some(3_600));
        assert_eq!(desfase_madrid(TERMINA_2024 + 86_400), Some(3_600));
    }

    #[test]
    fn el_ultimo_dia_del_mes_que_ya_es_domingo_no_retrocede_una_semana() {
        // 2024-03-31 y 2024-10-27 fueron domingo: el último domingo es ese mismo día.
        let (_, mes, dia) = civil_de_dias(EMPIEZA_2024.div_euclid(SEGUNDOS_DIA));
        assert_eq!((mes, dia), (3, 31));
        let (_, mes, dia) = civil_de_dias(TERMINA_2024.div_euclid(SEGUNDOS_DIA));
        assert_eq!((mes, dia), (10, 27));
    }

    /// Los instantes y los textos de esta prueba salen de `zoneinfo` (`Europe/Madrid`) fuera de
    /// este repositorio: es la comprobación independiente de la regla, con los años del curso que
    /// de verdad se usa (2025-26) y los dos cambios de hora de cada uno.
    #[test]
    fn la_regla_coincide_con_zoneinfo_en_los_cursos_de_2025_a_2027() {
        let casos: [(i64, &str); 8] = [
            (1_743_296_340, "2025-03-30T01:59:00+01:00"), // un minuto antes del cambio de marzo
            (1_743_296_400, "2025-03-30T03:00:00+02:00"), // el cambio de marzo, ya en verano
            (1_756_684_800, "2025-09-01T02:00:00+02:00"), // empieza el curso 2025-26
            (1_761_440_340, "2025-10-26T02:59:00+02:00"), // un minuto antes del cambio de octubre
            (1_761_440_400, "2025-10-26T02:00:00+01:00"), // el cambio de octubre, ya en invierno
            (1_765_794_400, "2025-12-15T11:26:40+01:00"), // el reloj congelado de los dorados
            (1_769_817_600, "2026-01-31T01:00:00+01:00"), // termina el primer cuatrimestre
            (1_801_440_000, "2027-02-01T01:00:00+01:00"),
        ];
        for (marca, esperado) in casos {
            assert_eq!(
                isoformat(marca).as_deref(),
                Some(esperado),
                "instante {marca}"
            );
        }
        // Los dos cambios de 2026 y 2027, donde una semana de error se vería en la hora local.
        for (cambio, antes, despues) in [
            (1_774_746_000, 3_600, 7_200),
            (1_792_890_000, 7_200, 3_600),
            (1_806_195_600, 3_600, 7_200),
            (1_824_944_400, 7_200, 3_600),
        ] {
            assert_eq!(
                desfase_madrid(cambio - 1),
                Some(antes),
                "justo antes de {cambio}"
            );
            assert_eq!(desfase_madrid(cambio), Some(despues), "justo en {cambio}");
        }
    }

    #[test]
    fn isoformat_da_el_desfase_de_madrid_y_no_el_de_utc() {
        assert_eq!(
            isoformat(EMPIEZA_2024 + 3_600).as_deref(),
            Some("2024-03-31T04:00:00+02:00")
        );
        assert_eq!(
            isoformat(TERMINA_2024 + 3_600).as_deref(),
            Some("2024-10-27T03:00:00+01:00")
        );
        assert_eq!(isoformat(DESDE - 1), None);
        assert_eq!(isoformat(HASTA), None);
    }

    /// Los cambios de hora reales de `Europe/Madrid`, en segundos UTC. Salen de la base de husos
    /// horarios, no de esta regla: si la regla se desvía, la prueba lo dice con la fecha delante.
    const CAMBIOS: [(i64, &str); 8] = [
        (1_616_893_200, "2021-03-28T01:00:00"),
        (1_635_642_000, "2021-10-31T01:00:00"),
        (1_711_846_800, "2024-03-31T01:00:00"),
        (1_729_990_800, "2024-10-27T01:00:00"),
        (1_743_296_400, "2025-03-30T01:00:00"),
        (1_761_440_400, "2025-10-26T01:00:00"),
        (1_774_746_000, "2026-03-29T01:00:00"),
        (1_792_890_000, "2026-10-25T01:00:00"),
    ];

    #[test]
    fn el_cambio_de_hora_cae_en_el_dia_que_dice_la_base_de_husos() {
        for (marca, etiqueta) in CAMBIOS {
            let mes = u32::try_from(civil_de_dias(marca.div_euclid(SEGUNDOS_DIA)).1).unwrap();
            // Marzo entra en verano (+02:00) y octubre vuelve al invierno (+01:00).
            let antes = desfase_madrid(marca - 1);
            let despues = desfase_madrid(marca);
            if mes == 3 {
                assert_eq!(antes, Some(HORARIO_INVIERNO), "{etiqueta}: antes de entrar");
                assert_eq!(despues, Some(HORARIO_VERANO), "{etiqueta}: al entrar");
            } else {
                assert_eq!(antes, Some(HORARIO_VERANO), "{etiqueta}: antes de salir");
                assert_eq!(despues, Some(HORARIO_INVIERNO), "{etiqueta}: al salir");
            }
        }
    }

    #[test]
    fn la_hora_local_del_cambio_es_la_que_publica_el_boletin() {
        // A la 01:00 UTC de Madrid el reloj de pared salta de las 02:00 a las 03:00, y en
        // octubre de las 03:00 a las 02:00.
        assert_eq!(
            isoformat(1_711_846_799).as_deref(),
            Some("2024-03-31T01:59:59+01:00")
        );
        assert_eq!(
            isoformat(1_711_846_800).as_deref(),
            Some("2024-03-31T03:00:00+02:00")
        );
        assert_eq!(
            isoformat(1_729_990_799).as_deref(),
            Some("2024-10-27T02:59:59+02:00")
        );
        assert_eq!(
            isoformat(1_729_990_800).as_deref(),
            Some("2024-10-27T02:00:00+01:00")
        );
    }

    #[test]
    fn cada_ano_de_la_ventana_tiene_su_ultimo_domingo_en_marzo_y_en_octubre() {
        for anio in 1996..2200 {
            for (mes, esperado) in [(3_i64, HORARIO_VERANO), (10, HORARIO_INVIERNO)] {
                let domingo = ultimo_domingo(anio, mes).expect("dentro de la ventana");
                let dias = domingo / SEGUNDOS_DIA;
                // Domingo, con lunes = 0.
                assert_eq!(
                    (dias + 3).rem_euclid(7),
                    6,
                    "{anio}-{mes}: el cambio no cae en domingo"
                );
                let (_, mes_del_domingo, dia) = civil_de_dias(dias);
                assert_eq!(mes_del_domingo, mes, "{anio}-{mes}: se fue de mes");
                // El último: siete días después ya es del mes siguiente.
                assert!(
                    dia + 7 > ultimo_dia_del_mes(anio, mes),
                    "{anio}-{mes}: no es el último domingo"
                );
                // Y el desfase en ese instante es el que toca después del salto.
                assert_eq!(
                    desfase_madrid(domingo + 3_600),
                    Some(esperado),
                    "{anio}-{mes}: desfase equivocado justo después del cambio"
                );
            }
        }
    }
}
