//! Auditoría independiente del reloj de Madrid de `campus-core`.
//!
//! La prueba del producto comprueba la regla contra sí misma: llama a `madrid::ultimo_domingo`
//! para saber cuándo cambia la hora y luego compara con lo que ella misma calcula. Esta no lo
//! hace así. El día de la semana sale del algoritmo de Sakamoto —ninguno de los dos trucos de
//! módulo que usa el producto—, el barrido encuentra las dos transiciones del año hora a hora, y
//! una tabla pequeña de instantes la calculé **fuera** de este código, con la base de husos del
//! sistema (`zoneinfo` de `Europe/Madrid`): son hechos públicos del calendario, no datos de nadie.
//!
//! Qué garantiza: que en los 204 años de la ventana declarada hay exactamente dos cambios, que
//! caen en el último domingo de marzo y de octubre a la 01:00:00 UTC, y que el desfase es +02:00
//! dentro y +01:00 fuera. Y que los dos extremos de la ventana están donde dicen estar.

use campus_core::madrid::{DESDE, HASTA, civil_de_dias, desfase_madrid, dias_de_civil, isoformat};

const SEGUNDOS_DIA: i64 = 86_400;
const SEGUNDOS_HORA: i64 = 3_600;
const VERANO: i64 = 7_200;
const INVIERNO: i64 = 3_600;

/// Domingo = 0, por Sakamoto. Independiente de `civil_de_dias` y del `(días + 3) % 7` del producto.
fn dia_de_la_semana(anio: i64, mes: i64, dia: i64) -> i64 {
    const DESPLAZAMIENTO: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let anio = if mes < 3 { anio - 1 } else { anio };
    let indice = usize::try_from(mes - 1).expect("el mes va de 1 a 12");
    let total = anio + anio / 4 - anio / 100 + anio / 400 + DESPLAZAMIENTO[indice] + dia;
    total.rem_euclid(7)
}

/// Las horas UTC en que cambia el desfase durante ese año, encontradas hora a hora.
///
/// No consulta la regla de marzo y octubre: solo mira si el desfase de una hora es distinto del
/// de la anterior, que es una propiedad observable y no una fórmula copiada.
fn transiciones(anio: i64) -> Vec<i64> {
    let mut cambios = Vec::new();
    let mut hora = dias_de_civil(anio, 1, 1) * SEGUNDOS_DIA;
    let fin = dias_de_civil(anio + 1, 1, 1) * SEGUNDOS_DIA;
    let mut anterior = desfase_madrid(hora).expect("el 1 de enero está en la ventana");
    while hora < fin {
        hora += SEGUNDOS_HORA;
        let Some(actual) = desfase_madrid(hora) else {
            // El último año de la ventana termina justo en `HASTA`: ahí ya no hay desfase.
            break;
        };
        if actual != anterior {
            cambios.push(hora);
            anterior = actual;
        }
    }
    cambios
}

#[test]
fn cada_ano_tiene_dos_cambios_en_el_ultimo_domingo_a_la_una_utc() {
    for anio in 1996..2200 {
        let cambios = transiciones(anio);
        assert_eq!(
            cambios.len(),
            2,
            "{anio} tiene {} cambios de hora, no dos",
            cambios.len()
        );
        for (marca, mes) in [(cambios[0], 3_i64), (cambios[1], 10_i64)] {
            assert_eq!(
                marca.rem_euclid(SEGUNDOS_DIA),
                SEGUNDOS_HORA,
                "{anio}-{mes:02}: el cambio no cae a la 01:00:00 UTC"
            );
            assert_ne!(
                desfase_madrid(marca - 1),
                desfase_madrid(marca),
                "{anio}-{mes:02}: el desfase no cambia en ese segundo exacto"
            );
            let dias = marca.div_euclid(SEGUNDOS_DIA);
            let (a, m, d) = civil_de_dias(dias);
            assert_eq!(
                (a, m),
                (anio, mes),
                "{anio}-{mes:02}: el cambio se fue de mes"
            );
            assert_eq!(
                dia_de_la_semana(a, m, d),
                0,
                "{anio}-{mes:02}-{d:02}: el cambio no cae en domingo"
            );
            let (_, mes_siguiente, _) = civil_de_dias(dias + 7);
            assert_ne!(
                mes_siguiente, mes,
                "{anio}-{mes:02}-{d:02}: no es el ÚLTIMO domingo del mes"
            );
        }
        assert_eq!(
            desfase_madrid(cambios[0] - 1),
            Some(INVIERNO),
            "{anio}: antes de marzo no es invierno"
        );
        assert_eq!(
            desfase_madrid(cambios[0]),
            Some(VERANO),
            "{anio}: marzo no entra en verano"
        );
        assert_eq!(
            desfase_madrid(cambios[1] - 1),
            Some(VERANO),
            "{anio}: justo antes de octubre no es verano"
        );
        assert_eq!(
            desfase_madrid(cambios[1]),
            Some(INVIERNO),
            "{anio}: octubre no vuelve al invierno"
        );
    }
}

/// Instantes de cambio calculados **fuera** de este repositorio, con `zoneinfo` (`Europe/Madrid`).
///
/// Es la tabla que hace que el barrido de arriba no sea solo coherente consigo mismo: si la regla
/// se desviara una semana —como ya pasó una vez—, el barrido seguiría siendo interno y estos
/// cinco años lo delatarían.
const TABLA_DE_HUSOS: [(i64, i64, i64); 5] = [
    (1996, 828_234_000, 846_378_000),
    (2000, 954_032_400, 972_781_200),
    (2038, 2_153_350_800, 2_172_099_600),
    (2100, 4_109_878_800, 4_128_627_600),
    (2199, 7_234_275_600, 7_252_419_600),
];

#[test]
fn las_transiciones_coinciden_con_la_base_de_husos_del_sistema() {
    for (anio, marzo, octubre) in TABLA_DE_HUSOS {
        assert_eq!(
            transiciones(anio),
            vec![marzo, octubre],
            "{anio}: los cambios de hora no son los de Europe/Madrid"
        );
    }
}

#[test]
fn la_ventana_es_cerrada_por_abajo_y_abierta_por_arriba() {
    assert_eq!(desfase_madrid(DESDE - 1), None, "1995 queda fuera");
    assert_eq!(desfase_madrid(DESDE), Some(INVIERNO), "1996 ya entra");
    assert_eq!(
        desfase_madrid(HASTA - 1),
        Some(INVIERNO),
        "2199 sigue dentro"
    );
    assert_eq!(desfase_madrid(HASTA), None, "2200 queda fuera");
    assert_eq!(isoformat(DESDE - 1), None);
    assert_eq!(isoformat(HASTA), None);
    // El borde del borde: el último instante admitido se pinta ya con fecha de 2200, porque la
    // ventana se declara sobre el instante de entrada y no sobre el reloj de pared de salida.
    // Es lo mismo que contesta `zoneinfo` para ese segundo, así que no es una divergencia.
    assert_eq!(
        isoformat(HASTA - 1).as_deref(),
        Some("2200-01-01T00:59:59+01:00"),
        "el último segundo admitido no se pinta como lo pinta el oráculo"
    );
    assert_eq!(
        isoformat(DESDE).as_deref(),
        Some("1996-01-01T01:00:00+01:00")
    );
}

#[test]
fn el_calendario_civil_vuelve_al_mismo_dia_en_toda_la_ventana() {
    let mut marca = DESDE;
    while marca < HASTA {
        let dias = marca.div_euclid(SEGUNDOS_DIA);
        let (anio, mes, dia) = civil_de_dias(dias);
        assert_eq!(
            dias_de_civil(anio, mes, dia),
            dias,
            "{marca} no vuelve al mismo día"
        );
        // 97 es primo con 24: el barrido no repite siempre la misma hora del día.
        marca += 97 * SEGUNDOS_HORA;
    }
}

#[test]
fn isoformat_lleva_el_desfase_que_dice_desfase_madrid_y_la_fecha_local() {
    for marca in [
        820_454_400,
        1_000_000_000,
        1_711_846_800,
        1_729_990_800,
        1_765_000_000,
        HASTA - 1,
    ] {
        let texto = isoformat(marca).expect("dentro de la ventana");
        let desfase = desfase_madrid(marca).expect("dentro de la ventana");
        let sufijo = match desfase {
            VERANO => "+02:00",
            INVIERNO => "+01:00",
            otro => panic!("desfase inesperado: {otro}"),
        };
        assert!(
            texto.ends_with(sufijo),
            "{texto} no acaba en {sufijo} para el desfase {desfase}"
        );
        let local = marca + desfase;
        let (anio, mes, dia) = civil_de_dias(local.div_euclid(SEGUNDOS_DIA));
        let prefijo = format!("{anio:04}-{mes:02}-{dia:02}T");
        assert!(
            texto.starts_with(&prefijo),
            "{texto} no empieza por {prefijo}"
        );
        let resto = local.rem_euclid(SEGUNDOS_DIA);
        let reloj = format!(
            "{:02}:{:02}:{:02}",
            resto / SEGUNDOS_HORA,
            (resto % SEGUNDOS_HORA) / 60,
            resto % 60
        );
        assert_eq!(&texto[prefijo.len()..prefijo.len() + 8], reloj);
    }
}

#[test]
fn ningun_instante_de_la_ventana_se_queda_sin_desfase() {
    let mut marca = DESDE;
    let mut sin_desfase = 0_usize;
    while marca < HASTA {
        if desfase_madrid(marca).is_none() {
            sin_desfase += 1;
        }
        marca += 13 * SEGUNDOS_HORA;
    }
    assert_eq!(sin_desfase, 0, "hay huecos dentro de la ventana declarada");
}
