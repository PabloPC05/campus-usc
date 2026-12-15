//! Las dos copias de la regla de Madrid, comparadas en **toda** la ventana y en sus bordes.
//!
//! `campus-core` y `campus-public` escriben la regla europea por separado porque ninguno quiere
//! arrastrar una base de husos. La prueba del producto compara veinte años alrededor de los
//! cambios; esta compara los 204 años de la ventana hora a hora, y luego mira lo que pasa en los
//! dos extremos, que es donde las dos copias dejan de coincidir: la del núcleo declara la ventana
//! y devuelve `None` fuera de ella, y la del calendario no tiene guarda ninguna.

use campus_core::madrid::{DESDE, HASTA, desfase_madrid};
use campus_public::ics::{cambio_horario, desfase_horario};

const SEGUNDOS_HORA: i64 = 3_600;

#[test]
fn las_dos_copias_coinciden_hora_a_hora_en_los_204_anos_de_la_ventana() {
    let mut marca = DESDE;
    let mut discrepancias: Vec<i64> = Vec::new();
    while marca < HASTA {
        let nucleo = desfase_madrid(marca).expect("dentro de la ventana declarada");
        if nucleo != desfase_horario(marca) {
            discrepancias.push(marca);
        }
        marca += SEGUNDOS_HORA;
    }
    assert!(
        discrepancias.is_empty(),
        "las dos copias discrepan en {} instantes; los cinco primeros: {:?}",
        discrepancias.len(),
        discrepancias.iter().take(5).collect::<Vec<_>>()
    );
}

#[test]
fn el_cambio_de_hora_de_las_dos_copias_es_el_mismo_instante() {
    for anio in 1996..2200 {
        let (empieza, termina) = cambio_horario(anio);
        // La copia del calendario y la del núcleo tienen que decir lo mismo en los dos bordes.
        assert_eq!(desfase_madrid(empieza - 1), Some(3_600), "{anio}");
        assert_eq!(desfase_horario(empieza - 1), 3_600, "{anio}");
        assert_eq!(desfase_madrid(empieza), Some(7_200), "{anio}");
        assert_eq!(desfase_horario(empieza), 7_200, "{anio}");
        assert_eq!(desfase_madrid(termina - 1), Some(7_200), "{anio}");
        assert_eq!(desfase_horario(termina - 1), 7_200, "{anio}");
        assert_eq!(desfase_madrid(termina), Some(3_600), "{anio}");
        assert_eq!(desfase_horario(termina), 3_600, "{anio}");
        assert!(
            empieza < termina,
            "{anio}: el verano no empieza antes de acabar"
        );
    }
}

#[test]
fn fuera_de_la_ventana_solo_una_de_las_dos_copias_se_para() {
    // El caso límite de la ventana 1996..2200: por debajo, el núcleo dice «no lo sé» y la copia
    // del calendario sigue aplicando la regla europea como si fuera válida. Por arriba, lo mismo.
    // Es una divergencia acotada —el calendario no pinta exámenes de 1995— pero no está declarada
    // en ningún sitio ni la cubre ninguna prueba del producto.
    assert_eq!(desfase_madrid(DESDE - 1), None);
    assert_eq!(desfase_horario(DESDE - 1), 3_600);
    assert_eq!(desfase_madrid(HASTA), None);
    assert_eq!(desfase_horario(HASTA), 3_600);
    // Y no es que la copia del calendario acierte por casualidad: para 1995 la regla europea que
    // aplica no era la de 1996 (España cambió de norma ese año), así que el valor que devuelve
    // fuera de la ventana no es el del oráculo.
    let anio_1995 = -788_918_400; // 1995-01-01T00:00:00Z
    assert_eq!(desfase_madrid(anio_1995), None);
    assert_eq!(desfase_horario(anio_1995), 3_600);
}
