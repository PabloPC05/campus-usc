//! La regla de Madrid es una sola, aunque viva en dos sitios.
//!
//! `campus-core` la necesita para `_timestamp` y `campus-public` para el calendario ICS, y cada uno
//! la tiene escrita a mano porque ninguno quiere arrastrar una base de datos de husos. Que estén
//! duplicadas es una decisión; que **discrepen** es un fallo, y ya ocurrió una vez: el cálculo del
//! último domingo de marzo y octubre se equivocaba en seis días y los dos cambios de hora salían
//! desplazados una semana, mientras la copia del calendario los daba bien.
//!
//! Esta prueba no comprueba la regla: comprueba que las dos copias dicen lo mismo en los instantes
//! que importan —alrededor de cada cambio, en los dos sentidos— durante veinte años.

use campus_core::madrid::{civil_de_dias, desfase_madrid};
use campus_public::ics::{cambio_horario, desfase_horario};

/// Siete días a cada lado de la transición, hora a hora, para cada año de la ventana.
fn instantes_alrededor_de_los_cambios() -> Vec<i64> {
    let mut instantes = Vec::new();
    for anio in 2000..2020 {
        let (empieza, termina) = cambio_horario(anio);
        for centro in [empieza, termina] {
            for desplazamiento in -7 * 24..=7 * 24 {
                instantes.push(centro + desplazamiento * 3_600);
            }
        }
    }
    instantes
}

#[test]
fn las_dos_copias_de_la_regla_de_madrid_dicen_lo_mismo() {
    for instante in instantes_alrededor_de_los_cambios() {
        let core = desfase_madrid(instante).expect("dentro de la ventana soportada");
        let publico = desfase_horario(instante);
        assert_eq!(
            core,
            publico,
            "discrepan en {instante} ({} UTC)",
            fecha_utc(instante)
        );
    }
}

#[test]
fn el_cambio_de_hora_es_el_ultimo_domingo_a_la_una_utc() {
    for anio in 2000..2020 {
        for (cambio, mes_esperado) in [(cambio_horario(anio).0, 3), (cambio_horario(anio).1, 10)] {
            let (_, mes, dia) = civil_de_dias((cambio - 3_600).div_euclid(86_400));
            assert_eq!(
                (mes, dia, cambio.rem_euclid(86_400)),
                (mes_esperado, dia, 3_600),
                "el cambio de {anio}-{mes:02} no cae a la 01:00 UTC"
            );
            // Y el día del cambio es domingo: con lunes = 0, el domingo es 6.
            let dia_semana = (cambio - 3_600).div_euclid(86_400);
            assert_eq!(
                (dia_semana + 3).rem_euclid(7),
                6,
                "el cambio no cae en domingo"
            );
        }
    }
}

#[test]
fn el_verano_empieza_mas_tarde_que_el_invierno_y_al_reves() {
    let (empieza, termina) = cambio_horario(2024);
    assert_eq!(desfase_madrid(empieza - 1), Some(3_600));
    assert_eq!(desfase_madrid(empieza), Some(7_200));
    assert_eq!(desfase_madrid(termina - 1), Some(7_200));
    assert_eq!(desfase_madrid(termina), Some(3_600));
}

fn fecha_utc(marca: i64) -> String {
    let (anio, mes, dia) = civil_de_dias(marca.div_euclid(86_400));
    let resto = marca.rem_euclid(86_400);
    format!(
        "{anio:04}-{mes:02}-{dia:02}T{:02}:{:02}:{:02}",
        resto / 3_600,
        (resto % 3_600) / 60,
        resto % 60
    )
}
