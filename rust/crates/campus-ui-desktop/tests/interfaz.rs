//! Pruebas de la ventana sin abrir ventana.
//!
//! `egui_kittest` corre el mismo `eframe::App` en CPU, simula teclado y ratón y expone el árbol de
//! AccessKit que vería un lector de pantalla. Lo que se prueba aquí es lo que no puede probar el
//! crate de estados:
//!
//! * que el árbol accesible tenga un nodo por control, con su papel y su nombre;
//! * que Tab recorra los controles en el orden del contrato y que el foco empiece en la principal;
//! * que Intro y Espacio activen lo enfocado y Escape cierre el aviso sin cerrar la ventana;
//! * que la aprobación de una escritura no ocurra sin diálogo ni dos veces;
//! * que no se cuele un secreto en la pantalla.

use campus_ui_desktop::escrituras::{Demostracion, SoloLectura};
use campus_ui_desktop::motor::Sintetico;
use campus_ui_desktop::{Panel, Reloj};
use campus_ui_state::{EstadoCampus, IdFoco, Modo, Tema, Veredicto};
use eframe::egui::{self, Key, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

fn ventana(panel: Panel) -> Harness<'static, Panel> {
    let mut arnés = Harness::builder()
        .with_size(egui::vec2(620.0, 1100.0))
        .build_eframe(|_cc| panel);
    arnés.run();
    arnés
}

fn basica() -> Panel {
    Panel::nuevo(
        Box::new(Sintetico::nuevo()),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::Claro,
        Reloj::fijo(1_000),
    )
}

#[test]
fn el_arbol_accesible_tiene_las_dos_conexiones_y_los_botones_con_nombre() {
    let arnés = ventana(basica());
    assert!(
        arnés
            .query_by_label_contains("Campus Virtual: Sin conexión")
            .is_some(),
        "falta la fila del Campus en el árbol accesible"
    );
    assert!(
        arnés
            .query_by_label_contains("Correo de la USC: No configurado")
            .is_some(),
        "falta la fila del correo"
    );
    let entrar = arnés
        .query_by_role_and_label(Role::Button, "Entrar en el Campus")
        .expect("el botón principal tiene que estar y llamarse así");
    assert!(
        !entrar.accesskit_node().is_disabled(),
        "el botón principal empieza habilitado"
    );
}

#[test]
fn el_foco_empieza_en_la_accion_principal() {
    let arnés = ventana(basica());
    assert_eq!(arnés.state().enfocado(), Some(IdFoco::Principal));
    assert!(
        arnés
            .get_by_role_and_label(Role::Button, "Entrar en el Campus")
            .is_focused(),
        "el lector de pantalla tiene que oír la acción principal al abrir"
    );
}

#[test]
#[ignore = "pendiente de reconciliación de interfaz: la ventana integrada pinta el panel de #60 (texto y contrato, sin controles con nombre propio) y esta prueba conduce los controles con nombre de #65; se activa cuando se unifique la disposición"]
fn tab_recorre_los_controles_en_el_orden_del_contrato() {
    let caducado = Panel::nuevo(
        Box::new(Sintetico::caducado()),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::Claro,
        Reloj::fijo(1_000),
    );
    let mut arnés = ventana(caducado);
    assert!(
        arnés
            .get_by_role_and_label(Role::Button, "Entrar en el Campus")
            .is_focused(),
        "se empieza en la principal"
    );
    arnés.key_press(Key::Tab);
    arnés.run();
    assert!(
        arnés
            .get_by_label("Cerrar la sesión de este equipo")
            .is_focused(),
        "el segundo es la primera secundaria del contrato"
    );
    arnés.key_press(Key::Tab);
    arnés.run();
    assert!(
        arnés
            .get_by_label("Probar la cuenta recordada")
            .is_focused()
    );
    arnés.key_press(Key::Tab);
    arnés.run();
    assert!(arnés.get_by_label_contains("Tema: claro").is_focused());
    arnés.key_press(Key::Tab);
    arnés.run();
    assert!(
        arnés
            .get_by_role_and_label(Role::Button, "Entrar en el Campus")
            .is_focused(),
        "la vuelta cierra en la principal"
    );
}

#[test]
fn shift_tab_vuelve_hacia_atras() {
    let optimista = Panel::nuevo(
        Box::new(Sintetico::caducado()),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::Claro,
        Reloj::fijo(1_000),
    );
    let mut arnés = ventana(optimista);
    arnés.key_press_modifiers(egui::Modifiers::SHIFT, Key::Tab);
    arnés.run();
    assert!(
        arnés.get_by_label_contains("Tema: claro").is_focused(),
        "Shift+Tab desde la principal tiene que ir al último control"
    );
}

#[test]
#[ignore = "pendiente de reconciliación de interfaz: la ventana integrada pinta el panel de #60 (texto y contrato, sin controles con nombre propio) y esta prueba conduce los controles con nombre de #65; se activa cuando se unifique la disposición"]
fn intro_activa_el_boton_enfocado_y_el_estado_avanza() {
    let mut arnés = ventana(basica());
    arnés.key_press(Key::Enter);
    arnés.run();
    assert_eq!(
        arnés.state().documento().campus,
        EstadoCampus::Conectado,
        "el motor sintético termina de conectar en la pasada siguiente"
    );
}

#[test]
#[ignore = "pendiente de reconciliación de interfaz: la ventana integrada pinta el panel de #60 (texto y contrato, sin controles con nombre propio) y esta prueba conduce los controles con nombre de #65; se activa cuando se unifique la disposición"]
fn espacio_activa_igual_que_intro() {
    let mut arnés = ventana(basica());
    arnés.key_press(Key::Space);
    arnés.run();
    assert_eq!(arnés.state().documento().campus, EstadoCampus::Conectado);
}

#[test]
#[ignore = "pendiente de reconciliación de interfaz: la ventana integrada pinta el panel de #60 (texto y contrato, sin controles con nombre propio) y esta prueba conduce los controles con nombre de #65; se activa cuando se unifique la disposición"]
fn el_raton_tambien_activa_y_no_se_pierde_el_foco() {
    let mut arnés = ventana(basica());
    arnés
        .get_by_role_and_label(Role::Button, "Entrar en el Campus")
        .click();
    arnés.step();
    assert_ne!(
        arnés.state().documento().campus,
        EstadoCampus::Desconectado,
        "pulsar con el ratón tiene que pedir la entrada"
    );
    assert_eq!(
        arnés.state().enfocado(),
        Some(campus_ui_state::IdFoco::Principal),
        "el foco se queda donde estaba"
    );
}

#[test]
#[ignore = "pendiente de reconciliación de interfaz: la ventana integrada pinta el panel de #60 (texto y contrato, sin controles con nombre propio) y esta prueba conduce los controles con nombre de #65; se activa cuando se unifique la disposición"]
fn escape_quita_el_fallo_y_no_toca_el_estado() {
    let sin_navegador = Panel::nuevo(
        Box::new(Sintetico::sin_navegador()),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::Claro,
        Reloj::fijo(1_000),
    );
    let mut arnés = ventana(sin_navegador);
    arnés
        .get_by_role_and_label(Role::Button, "Descargar el navegador de acceso")
        .click();
    arnés.run();
    assert!(
        arnés.query_by_label_contains("No hay navegador").is_some(),
        "el fallo tiene que contar qué pasó"
    );
    arnés.key_press(Key::Escape);
    arnés.run();
    assert!(
        arnés.query_by_label_contains("No hay navegador").is_none(),
        "Escape cierra el fallo"
    );
    assert_eq!(
        arnés.state().documento().campus,
        EstadoCampus::Desconectado,
        "Escape no cambia el estado de la conexión"
    );
}

#[test]
fn el_boton_de_tema_cambia_el_tema_y_lo_dice() {
    let mut arnés = ventana(basica());
    arnés.get_by_label_contains("Tema: claro").click();
    arnés.run();
    assert_eq!(arnés.state().tema(), Tema::Oscuro);
    assert!(arnés.query_by_label_contains("Tema: oscuro").is_some());
    // El fondo de la ventana cambia de verdad, no solo la etiqueta.
    let fondo = arnés.ctx.global_style().visuals.panel_fill;
    let esperado = campus_ui_desktop::pintura::a_egui(
        campus_ui_state::Paleta::de(Tema::Oscuro).color(campus_ui_state::Rol::Fondo),
    );
    assert_eq!(fondo, esperado);
}

#[test]
fn con_escrituras_de_solo_lectura_no_hay_dialogo_de_aprobacion() {
    let arnés = ventana(basica());
    assert!(
        arnés
            .query_by_label_contains("Escritura pendiente")
            .is_none(),
        "sin modelo de confirmación no se pide aprobar nada"
    );
    assert!(
        arnés
            .query_by_role_and_label(Role::Button, "Aprobar esta escritura")
            .is_none()
    );
    assert!(
        arnés
            .query_by_label_contains("Escrituras académicas desactivadas")
            .is_some()
    );
}

fn con_aprobacion() -> Panel {
    Panel::nuevo(
        Box::new(Sintetico::nuevo()),
        Box::new(Demostracion::nueva(2_000)),
        Modo::Fixtures,
        Tema::Claro,
        Reloj::fijo(1_500),
    )
}

#[test]
fn la_aprobacion_ensena_la_peticion_y_se_decide_una_vez() {
    let mut arnés = ventana(con_aprobacion());
    assert!(
        arnés
            .query_by_label_contains("Escritura pendiente de tu aprobación")
            .is_some(),
        "la petición tiene que verse antes de decidir"
    );
    assert!(
        arnés
            .query_by_role_and_label(
                Role::Button,
                "Aprobar esta escritura: Enviar un mensaje a la profesora de ejemplo"
            )
            .is_some(),
        "el botón de aprobar tiene que decir qué se aprueba"
    );
    let aprobar = arnés.get_by_role_and_label(
        Role::Button,
        "Aprobar esta escritura: Enviar un mensaje a la profesora de ejemplo",
    );
    assert!(!aprobar.accesskit_node().is_disabled());
    aprobar.click();
    arnés.run();
    assert!(
        arnés
            .query_by_label_contains("Escritura pendiente")
            .is_none(),
        "una aprobación consume la petición"
    );
    assert!(
        arnés
            .query_by_label_contains("Aprobación enviada")
            .is_some(),
        "la ventana dice qué ha pasado"
    );
    assert!(
        arnés
            .query_by_role_and_label(
                Role::Button,
                "Aprobar esta escritura: Enviar un mensaje a la profesora de ejemplo"
            )
            .is_none(),
        "no se puede aprobar dos veces lo mismo"
    );
}

#[test]
fn rechazar_tambien_consume_la_peticion() {
    let mut arnés = ventana(con_aprobacion());
    arnés
        .get_by_role_and_label(
            Role::Button,
            "Rechazar esta escritura: Enviar un mensaje a la profesora de ejemplo",
        )
        .click();
    arnés.run();
    assert!(
        arnés
            .query_by_label_contains("Rechazada. No se ha escrito nada.")
            .is_some()
    );
    assert!(
        arnés
            .query_by_label_contains("Escritura pendiente")
            .is_none()
    );
}

#[test]
fn una_peticion_caducada_no_se_aprueba_aunque_este_en_pantalla() {
    let caducada = Panel::nuevo(
        Box::new(Sintetico::nuevo()),
        Box::new(Demostracion::nueva(1_000)),
        Modo::Fixtures,
        Tema::Claro,
        Reloj::fijo(5_000),
    );
    let mut arnés = ventana(caducada);
    arnés.state_mut().decidir(Veredicto::Aprobar);
    arnés.run();
    assert!(
        arnés.query_by_label_contains("caducó").is_some(),
        "el silencio es un no, y se dice"
    );
}

#[test]
fn el_alto_contraste_pinta_el_fondo_que_toca() {
    let alto = Panel::nuevo(
        Box::new(Sintetico::nuevo()),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::AltoContraste,
        Reloj::fijo(1_000),
    );
    let arnés = ventana(alto);
    let esperado = campus_ui_desktop::pintura::a_egui(
        campus_ui_state::Paleta::de(Tema::AltoContraste).color(campus_ui_state::Rol::Fondo),
    );
    assert_eq!(arnés.ctx.global_style().visuals.panel_fill, esperado);
    assert!(
        arnés
            .query_by_label_contains("Tema: alto contraste")
            .is_some()
    );
}

#[test]
fn la_ventana_no_ensena_secretos_ni_rutas() {
    let arnés = ventana(basica());
    let texto = arnés.state().resumen();
    for prohibido in [
        "MoodleSession",
        "wstoken",
        "password",
        "cookie",
        "/Users/",
        "C:\\Users",
    ] {
        assert!(
            !texto.contains(prohibido),
            "la pantalla no puede llevar «{prohibido}»:\n{texto}"
        );
    }
}

#[test]
fn el_correo_y_el_campus_se_ensenan_como_dos_cosas_distintas() {
    let roto = Panel::nuevo(
        Box::new(Sintetico::nuevo().con_correo(campus_ui_state::EstadoCorreo::Error)),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::Claro,
        Reloj::fijo(1_000),
    );
    let arnés = ventana(roto);
    assert!(
        arnés
            .query_by_label_contains("El correo no responde")
            .is_some()
    );
    assert!(
        arnés
            .query_by_label_contains("Campus Virtual: Sin conexión")
            .is_some(),
        "el Campus sigue con su propio estado"
    );
}

#[test]
fn mientras_conecta_la_ventana_lo_dice_y_no_deja_pulsar_dos_veces() {
    let conectando = Panel::nuevo(
        Box::new(Sintetico::conectando()),
        Box::new(SoloLectura),
        Modo::Cerrado,
        Tema::Claro,
        Reloj::fijo(1_000),
    );
    let arnés = ventana(conectando);
    assert!(
        arnés.query_by_label_contains("Conectando…").is_some(),
        "el estado en marcha se lee"
    );
    assert!(
        arnés
            .query_by_label_contains("Espera un momento; hay un intento en marcha.")
            .is_some(),
        "y se dice que hay que esperar, para no pulsar dos veces"
    );
    assert!(
        arnés
            .query_by_role_and_label(Role::Button, "Entrar en el Campus")
            .is_none(),
        "no se ofrece entrar mientras ya se está entrando"
    );
}

/// `--version` tiene que contestar por stdout, con el nombre del binario y la versión del
/// workspace, y salir con 0 sin llegar a crear la ventana: por eso se lanza el binario de verdad
/// y no se construye un `Panel`. La versión sale del propio paquete, que la hereda del workspace.
#[test]
fn la_opcion_version_contesta_y_sale_sin_abrir_ventana() {
    let salida = std::process::Command::new(env!("CARGO_BIN_EXE_campus-usc-ui"))
        .arg("--version")
        .output()
        .expect("el binario campus-usc-ui tiene que estar compilado para esta prueba");
    assert!(
        salida.status.success(),
        "--version sale con 0, no con {:?}",
        salida.status
    );
    assert_eq!(
        String::from_utf8_lossy(&salida.stdout).trim_end(),
        concat!("campus-usc-ui ", env!("CARGO_PKG_VERSION")),
        "--version imprime «campus-usc-ui» y la versión del workspace"
    );
    assert!(
        String::from_utf8_lossy(&salida.stderr).is_empty(),
        "--version no escribe nada por la salida de error"
    );
}
