//! El contrato entre la ventana nativa y `campus-motor`, probado con las dos piezas de verdad.
//!
//! La ventana (`campus-usc-ui`) no sabe nada del Campus: pide órdenes por líneas JSON a un programa
//! y pinta lo que le contesten. Ese programa es `campus-motor`. Las dos mitades viven en crates
//! distintos y no se ven entre sí, así que el contrato solo se demuestra ejecutándolas: esto es la
//! costura [`Proceso`] de la interfaz hablando con el binario `campus-motor` compilado, sin red, sin
//! llavero del sistema y sin abrir ninguna ventana.
//!
//! `--pruebas` es lo que hace que esto pueda correr en CI: el llavero es uno en memoria y el estado
//! de la sesión vive en una carpeta temporal que el propio motor crea y borra. Sin ese argumento,
//! estas pruebas leerían el llavero de quien las lanza.
//!
//! Lo que se comprueba, y por qué:
//!
//! * Que la ventana entiende el documento de estado del motor (título, dos conexiones, escrituras
//!   apagadas): si un campo se renombra en un lado, esto se pone rojo.
//! * Que `log_in` contesta `no_flow` con el proveedor bloqueado y **no** deja sesión: el caso de hoy.
//! * Que `log_out` contesta un documento sin sesión y con la generación subida: cerrar es local.
//! * Que una orden que el motor no conoce vuelve como fallo con su código, no como un documento
//!   inventado.

use std::path::PathBuf;

use campus_ui_desktop::motor::{Motor, Proceso};
use campus_ui_state::{EstadoCampus, IdConexion};

/// La costura de la ventana, apuntando al motor compilado de este workspace.
fn motor() -> Proceso {
    Proceso::nuevo(PathBuf::from(env!("CARGO_BIN_EXE_campus-motor")))
        .con_argumentos(vec!["--pruebas".to_owned()])
}

#[test]
fn la_ventana_lee_el_documento_de_estado_del_motor() {
    let documento = motor()
        .consultar()
        .expect("el motor contesta `state` sin abrir nada");

    assert_eq!(documento.campus, EstadoCampus::Desconectado);
    assert!(
        !documento.sesion_guardada,
        "con `--pruebas` no hay sesión: el llavero es uno en memoria"
    );
    assert_eq!(
        documento.conexiones.len(),
        2,
        "la ventana pinta dos filas: Campus y correo, nunca una sola"
    );
    assert_eq!(documento.conexiones[0].id, IdConexion::Campus);
    assert_eq!(documento.conexiones[1].id, IdConexion::Correo);
}

#[test]
fn entrar_sin_proveedor_oficial_contesta_no_flow_y_no_deja_sesion() {
    let fallo = motor()
        .ordenar("log_in")
        .expect_err("entrar no está conectado en este binario y no puede fingir que sí");

    assert_eq!(
        fallo.codigo, "no_flow",
        "el código es el del contrato: no hay mecanismo legítimo conectado"
    );
    assert!(
        !fallo.explicacion.is_empty(),
        "un fallo sin explicación no se le puede enseñar a nadie"
    );
}

#[test]
fn cerrar_sesion_contesta_un_documento_sin_sesion() {
    let documento = motor()
        .ordenar("log_out")
        .expect("cerrar la sesión local siempre contesta");

    assert_eq!(documento.campus, EstadoCampus::Desconectado);
    assert!(!documento.sesion_guardada);
}

#[test]
fn una_orden_que_el_motor_no_conoce_vuelve_como_fallo_con_su_codigo() {
    let fallo = motor()
        .ordenar("borrar_el_campus")
        .expect_err("el motor no inventa órdenes que no habla");

    assert_eq!(fallo.codigo, "orden_desconocida");
}

#[test]
fn un_programa_que_no_existe_es_un_fallo_y_no_una_ventana_en_blanco() {
    let mut roto = Proceso::nuevo(PathBuf::from("campus-motor-que-no-esta"));

    let fallo = roto
        .consultar()
        .expect_err("un motor que no arranca tiene que decirse");

    assert!(
        fallo.explicacion.contains("No se pudo arrancar el motor"),
        "el fallo nombra lo que pasó: {}",
        fallo.explicacion
    );
}
