//! El alcance de la ventana: acceso y configuración, y **nada** de cliente académico.
//!
//! La decisión de Pablo para la fase 2 es estrecha a propósito: la ventana enseña el estado de las
//! dos conexiones, deja entrar cuando hay motor, explica dónde va la credencial y pide aprobación
//! antes de una escritura. No es un cliente académico: no lista cursos, ni notas, ni tareas, y no
//! tiene forma de hacerlo.
//!
//! Estas pruebas fijan eso sin abrir ventana y sin tocar la red:
//!
//! * los dos crates de la interfaz no dependen de ningún crate que sepa del Campus (ni de
//!   `reqwest`), así que no hay por dónde traer datos académicos;
//! * ninguna de las tres pantallas reales enseña vocabulario de expediente;
//! * las acciones que se ofrecen son exactamente las que el binario puede cumplir en ese modo.

use campus_ui_desktop::escrituras::{Demostracion, SoloLectura};
use campus_ui_desktop::motor::Sintetico;
use campus_ui_desktop::{Panel, Reloj};
use campus_ui_state::{Modo, RolBoton, Tema};

/// Los manifiestos de los dos crates de la interfaz, tal como están en el repositorio.
const MANIFIESTOS: [&str; 2] = [
    include_str!("../Cargo.toml"),
    include_str!("../../campus-ui-state/Cargo.toml"),
];

/// Lo que la ventana no puede ni nombrar: si aparece, es que alguien ha metido un cliente
/// académico por la puerta de atrás.
const VOCABULARIO_DE_EXPEDIENTE: [&str; 8] = [
    "Curso",
    "curso",
    "Nota",
    "nota ",
    "Tarea",
    "tarea",
    "Expediente",
    "Calificación",
];

/// Las claves de un cliente académico. Ninguna se ofrece jamás.
const ACCIONES_ACADEMICAS: [&str; 8] = [
    "list_courses",
    "get_my_grades",
    "list_pending_work",
    "simulate_grade",
    "descargar_fichero",
    "enviar_entrega",
    "list_courses_public",
    "crear_tarea",
];

/// Lo que el binario **sí** puede cumplir con las fixtures: las cuatro órdenes del contrato de #40,
/// las dos de la aprobación, la navegación y el tema. Ni una más.
const LO_QUE_EL_BINARIO_CUMPLE: [&str; 9] = [
    "log_in",
    "log_out",
    "reconnect",
    "install_browser",
    "approve",
    "reject",
    "abrir_configuracion",
    "volver",
    "cambiar_tema",
];

#[test]
fn la_interfaz_no_depende_de_ningun_crate_que_sepa_del_campus() {
    for manifiesto in MANIFIESTOS {
        for prohibido in [
            "campus-core",
            "campus-auth",
            "campus-mail",
            "campus-writes",
            "campus-public",
            "campus-protocol",
            "reqwest",
            "hyper",
            "rustls",
        ] {
            assert!(
                !manifiesto.contains(prohibido),
                "un crate de la interfaz depende de «{prohibido}»: por ahí entran datos que la \
                 ventana no pinta y una red que no tiene"
            );
        }
    }
}

#[test]
fn ninguna_pantalla_real_ensena_vocabulario_de_expediente() {
    let textos = [
        Panel::cerrado(Tema::Claro, Reloj::fijo(1_000)).resumen(),
        Panel::nuevo(
            Box::new(Sintetico::nuevo()),
            Box::new(Demostracion::nueva(2_000)),
            Modo::Fixtures,
            Tema::Claro,
            Reloj::fijo(1_500),
        )
        .resumen(),
        Panel::nuevo(
            Box::new(Sintetico::caducado()),
            Box::new(SoloLectura),
            Modo::Motor,
            Tema::Oscuro,
            Reloj::fijo(1_000),
        )
        .resumen(),
    ];
    for texto in textos {
        for palabra in VOCABULARIO_DE_EXPEDIENTE {
            assert!(
                !texto.contains(palabra),
                "la ventana no es un cliente académico y no puede decir «{palabra}»:\n{texto}"
            );
        }
    }
}

#[test]
fn en_modo_cerrado_solo_se_ofrecen_navegacion_y_tema() {
    let vista = Panel::cerrado(Tema::Claro, Reloj::fijo(1_000)).vista();
    for boton in &vista.botones {
        assert!(
            matches!(boton.rol, RolBoton::Navegacion | RolBoton::Tema),
            "en modo cerrado se ofrece «{}», que necesita un motor",
            boton.texto
        );
    }
}

#[test]
fn las_acciones_que_se_ofrecen_son_las_que_el_binario_puede_cumplir() {
    let pantallas = [
        Panel::cerrado(Tema::Claro, Reloj::fijo(1_000)).vista(),
        Panel::nuevo(
            Box::new(Sintetico::caducado()),
            Box::new(Demostracion::nueva(2_000)),
            Modo::Fixtures,
            Tema::Claro,
            Reloj::fijo(1_500),
        )
        .vista(),
        Panel::nuevo(
            Box::new(Sintetico::nuevo()),
            Box::new(SoloLectura),
            Modo::Motor,
            Tema::Claro,
            Reloj::fijo(1_000),
        )
        .vista(),
    ];
    for vista in pantallas {
        for boton in &vista.botones {
            assert!(
                !ACCIONES_ACADEMICAS.contains(&boton.clave.as_str()),
                "se ofrece «{}», que es de un cliente académico",
                boton.clave
            );
            assert!(
                LO_QUE_EL_BINARIO_CUMPLE.contains(&boton.clave.as_str()),
                "se ofrece «{}», que este binario no sabe cumplir",
                boton.clave
            );
        }
    }
}

#[test]
fn la_demostracion_no_se_confunde_con_el_modo_real() {
    let demostracion = Panel::nuevo(
        Box::new(Sintetico::nuevo()),
        Box::new(Demostracion::nueva(2_000)),
        Modo::Fixtures,
        Tema::Claro,
        Reloj::fijo(1_500),
    );
    assert!(demostracion.modo().es_demostracion());
    assert!(
        demostracion
            .resumen()
            .contains("Demostración: los datos son inventados"),
        "la demostración lleva su aviso en la cabecera de la pantalla"
    );
    // Y el modo real no lleva el aviso de demostración.
    let real = Panel::nuevo(
        Box::new(Sintetico::nuevo()),
        Box::new(SoloLectura),
        Modo::Motor,
        Tema::Claro,
        Reloj::fijo(1_000),
    );
    assert!(
        !real
            .resumen()
            .contains("Demostración: los datos son inventados")
    );
}
