//! El motor por líneas JSON: el bucle, las cinco órdenes, los errores y el documento sin secretos.
//!
//! Todo pasa por un llavero de memoria, un reloj fijo y flujos de mentira. Ninguna prueba habla con
//! la USC, ni abre nada, ni usa una credencial que no se haya inventado aquí.

mod comun;

use std::fmt::Write as _;
use std::io::Cursor;
use std::sync::Arc;

use campus_auth::almacen::{LlaveroMemoria, Politica};
use campus_auth::contrato::{EstadoCorreo, ProveedorCorreo, conexiones, conexiones_con};
use campus_auth::flujo::ProveedorBloqueado;
use campus_auth::generacion::Generaciones;
use campus_auth::motor::{Atender, MotorDeSesion, PROTOCOLO, atender_lineas};
use campus_auth::reloj::Reloj;
use campus_auth::sesion::{FlujoOficial, Gestor};
use serde_json::{Value, json};

/// La sesión inventada de estas pruebas.
const SINTETICA: &str = "sesion-sintetica-de-prueba";

/// Las cinco órdenes del contrato de #51.
const ORDENES: [&str; 5] = ["state", "log_in", "reconnect", "log_out", "install_browser"];

/// Un gestor con llavero de memoria, carpeta temporal y reloj fijo, y el motor que lo conduce.
///
/// El gestor se devuelve aparte porque las pruebas de las dos filas necesitan leerlas del mismo
/// gestor que el motor acaba de mover.
fn escenario(flujo: Arc<dyn FlujoOficial>, etiqueta: &str) -> (Arc<Gestor>, MotorDeSesion) {
    comun::sin_credencial_de_entorno();
    let casa = comun::carpeta(etiqueta);
    let el_reloj = comun::reloj();
    let almacen = Arc::new(comun::almacen(
        Arc::new(LlaveroMemoria::nuevo()),
        Politica::Consistente,
        casa.join("credenciales.json"),
        Arc::clone(&el_reloj),
    ));
    let como_trait: Arc<dyn Reloj> = Arc::clone(&el_reloj) as Arc<dyn Reloj>;
    let gestor = Arc::new(Gestor::nuevo(
        almacen,
        Arc::new(Generaciones::en(casa.join("session-state.json"))),
        como_trait,
    ));
    let motor = MotorDeSesion::nuevo(
        Arc::clone(&gestor),
        flujo,
        EstadoCorreo::NoDisponible,
        "prueba",
    );
    (gestor, motor)
}

/// El motor, sin el gestor.
fn motor(flujo: Arc<dyn FlujoOficial>, etiqueta: &str) -> MotorDeSesion {
    escenario(flujo, etiqueta).1
}

/// Un motor con un flujo bloqueado, que es el de esta distribución.
fn motor_bloqueado(etiqueta: &str) -> MotorDeSesion {
    motor(Arc::new(ProveedorBloqueado::nuevo()), etiqueta)
}

/// Un motor con un flujo de mentira que entrega la sesión sintética.
fn motor_que_entra(etiqueta: &str) -> MotorDeSesion {
    motor(
        Arc::new(comun::FlujoFalso::con_sesion(
            SINTETICA,
            comun::cuenta_sintetica(),
        )),
        etiqueta,
    )
}

/// Un `Atender` de mentira: apunta lo que le llega y contesta lo que se le dice.
struct Mentira {
    recibidas: Vec<String>,
}

impl Mentira {
    fn nuevo() -> Self {
        Self {
            recibidas: Vec::new(),
        }
    }
}

impl Atender for Mentira {
    fn atender(&mut self, orden: &str) -> Value {
        self.recibidas.push(orden.to_owned());
        match orden {
            "state" => json!({
                "type": "state",
                "protocol": PROTOCOLO,
                "state": { "campus_state": "disconnected" },
            }),
            otra => json!({
                "type": "error",
                "code": "orden_desconocida",
                "message": format!("no sé hacer «{otra}»"),
                "action": "",
            }),
        }
    }
}

/// Las líneas de una salida, sin la última vacía.
fn lineas(salida: &[u8]) -> Vec<Value> {
    String::from_utf8(salida.to_vec())
        .expect("la salida es UTF-8")
        .lines()
        .map(|linea| serde_json::from_str(linea).expect("cada línea es JSON válido"))
        .collect()
}

#[test]
fn una_respuesta_por_orden_y_ni_una_mas() {
    let mut mentira = Mentira::nuevo();
    let mut entrada = String::new();
    for orden in ORDENES {
        let _ = writeln!(entrada, "{{\"command\": \"{orden}\"}}");
    }
    let mut salida: Vec<u8> = Vec::new();

    atender_lineas(&mut mentira, Cursor::new(entrada), &mut salida).expect("el bucle termina solo");

    let lineas = lineas(&salida);
    assert_eq!(lineas.len(), ORDENES.len());
    assert_eq!(mentira.recibidas, ORDENES);
    assert_eq!(lineas[0]["type"], json!("state"));
    assert_eq!(lineas[0]["protocol"], json!(PROTOCOLO));
    assert_eq!(lineas[1]["code"], json!("orden_desconocida"));
}

#[test]
fn una_linea_que_no_es_json_se_contesta_y_el_bucle_sigue() {
    let mut mentira = Mentira::nuevo();
    let entrada = "esto no es json\n{\"command\": \"state\"}\n".to_owned();
    let mut salida: Vec<u8> = Vec::new();

    atender_lineas(&mut mentira, Cursor::new(entrada), &mut salida).expect("el bucle no se cae");

    let lineas = lineas(&salida);
    assert_eq!(lineas.len(), 2);
    assert_eq!(lineas[0]["type"], json!("error"));
    assert_eq!(lineas[0]["code"], json!("orden_invalida"));
    assert_eq!(lineas[1]["type"], json!("state"));
    assert_eq!(mentira.recibidas, vec!["state".to_owned()]);
}

#[test]
fn un_json_sin_command_o_una_linea_en_blanco_son_orden_invalida() {
    let mut mentira = Mentira::nuevo();
    let entrada = "{\"orden\": \"state\"}\n\n{\"command\": 3}\n".to_owned();
    let mut salida: Vec<u8> = Vec::new();

    atender_lineas(&mut mentira, Cursor::new(entrada), &mut salida).expect("el bucle no se cae");

    let lineas = lineas(&salida);
    assert_eq!(lineas.len(), 3);
    for linea in &lineas {
        assert_eq!(linea["code"], json!("orden_invalida"));
    }
    assert!(mentira.recibidas.is_empty(), "ninguna llegó al motor");
}

#[test]
fn el_fin_de_la_entrada_termina_el_bucle_sin_una_respuesta_de_mas() {
    let mut mentira = Mentira::nuevo();
    let mut salida: Vec<u8> = Vec::new();

    atender_lineas(&mut mentira, Cursor::new(String::new()), &mut salida).expect("termina");

    assert!(salida.is_empty(), "no hay nada que contestar: {salida:?}");
    assert_eq!(mentira.recibidas, Vec::<String>::new());
}

#[test]
fn una_linea_sin_salto_final_se_atiende_igual() {
    let mut mentira = Mentira::nuevo();
    let mut salida: Vec<u8> = Vec::new();

    atender_lineas(
        &mut mentira,
        Cursor::new("{\"command\": \"state\"}"),
        &mut salida,
    )
    .expect("el fin de la entrada es el fin del bucle");

    assert_eq!(lineas(&salida).len(), 1);
    assert_eq!(mentira.recibidas, vec!["state".to_owned()]);
}

#[test]
fn el_documento_desconectado_lleva_las_dos_filas_y_ninguna_credencial() {
    let motor = motor_bloqueado("documento-desconectado");

    let documento = motor.documento();

    assert_eq!(documento["campus_state"], json!("disconnected"));
    assert_eq!(documento["session"]["present"], json!(false));
    assert_eq!(documento["session"]["credential"], json!("none"));
    assert_eq!(documento["writes"]["enabled"], json!(false));
    assert_eq!(documento["primary"]["action"], json!("log_in"));
    assert_eq!(documento["state"], json!("ready"));
    let filas = documento["connections"]
        .as_array()
        .expect("las conexiones son una lista");
    assert_eq!(filas.len(), 2);
    assert_eq!(filas[0]["id"], json!("campus"));
    assert_eq!(filas[1]["id"], json!("email"));
}

#[test]
fn state_envuelve_el_documento_con_el_protocolo() {
    let mut motor = motor_bloqueado("state-envuelto");

    let respuesta = motor.atender("state");

    assert_eq!(respuesta["type"], json!("state"));
    assert_eq!(respuesta["protocol"], json!(PROTOCOLO));
    assert_eq!(respuesta["state"]["campus_state"], json!("disconnected"));
}

#[test]
fn entrar_con_el_flujo_bloqueado_no_conecta_y_lo_dice() {
    let mut motor = motor_bloqueado("entrar-bloqueado");

    let respuesta = motor.atender("log_in");

    assert_eq!(respuesta["type"], json!("error"));
    assert_eq!(respuesta["code"], json!("no_flow"));
    assert_eq!(respuesta["action"], json!(""));
    assert!(
        respuesta["message"]
            .as_str()
            .is_some_and(|texto| !texto.is_empty()),
        "un error se lee"
    );
    let despues = motor.atender("state");
    assert_eq!(despues["state"]["campus_state"], json!("disconnected"));
    assert_eq!(despues["state"]["session"]["present"], json!(false));
}

#[test]
fn entrar_con_un_flujo_que_entrega_sesion_conecta() {
    let mut motor = motor_que_entra("entrar-conecta");

    let respuesta = motor.atender("log_in");

    assert_eq!(respuesta["type"], json!("state"));
    assert_eq!(respuesta["state"]["campus_state"], json!("connected"));
    assert_eq!(respuesta["state"]["session"]["present"], json!(true));
    assert_eq!(
        respuesta["state"]["session"]["credential"],
        json!("keyring")
    );
    assert_eq!(respuesta["state"]["primary"]["action"], json!("log_out"));
}

#[test]
fn salir_desconecta_sin_mandar_nada_a_ninguna_parte() {
    let mut motor = motor_que_entra("salir");
    assert_eq!(
        motor.atender("log_in")["state"]["campus_state"],
        json!("connected")
    );

    let respuesta = motor.atender("log_out");

    assert_eq!(respuesta["type"], json!("state"));
    assert_eq!(respuesta["state"]["campus_state"], json!("disconnected"));
    assert_eq!(respuesta["state"]["session"]["present"], json!(false));
    assert!(
        respuesta["state"]["explanation"]
            .as_str()
            .is_some_and(|texto| texto.contains("no se envía nada al Campus")),
        "el texto dice que cerrar sesión aquí es local"
    );
}

#[test]
fn reconectar_sin_sesion_es_un_error_y_no_una_entrada_nueva() {
    let mut motor = motor_bloqueado("reconectar-sin-sesion");

    let respuesta = motor.atender("reconnect");

    assert_eq!(respuesta["type"], json!("error"));
    assert_eq!(respuesta["code"], json!("no_session"));
    assert_eq!(respuesta["action"], json!("renew_session"));
}

#[test]
fn instalar_el_navegador_dice_que_esta_distribucion_no_descarga_nada() {
    let mut motor = motor_bloqueado("instalar-navegador");

    let respuesta = motor.atender("install_browser");

    assert_eq!(respuesta["type"], json!("error"));
    assert_eq!(respuesta["code"], json!("no_browser"));
    assert!(
        respuesta["message"]
            .as_str()
            .is_some_and(|texto| texto.contains("no descarga navegadores")),
        "el mensaje lo dice"
    );
}

#[test]
fn una_orden_que_no_es_del_contrato_se_contesta_sin_caer() {
    let mut motor = motor_bloqueado("orden-desconocida");

    let respuesta = motor.atender("publicar_notas");

    assert_eq!(respuesta["type"], json!("error"));
    assert_eq!(respuesta["code"], json!("orden_desconocida"));
    assert!(
        respuesta["message"]
            .as_str()
            .is_some_and(|texto| texto.contains("state")),
        "el mensaje enumera las órdenes que sí existen"
    );
    assert_eq!(
        motor.atender("state")["state"]["campus_state"],
        json!("disconnected")
    );
}

#[test]
fn sin_persona_no_hay_autorizacion_local() {
    let (gestor, _motor_de_referencia) =
        escenario(Arc::new(ProveedorBloqueado::nuevo()), "sin-persona");
    let flujo: Arc<dyn FlujoOficial> = Arc::new(comun::FlujoFalso::con_sesion(
        SINTETICA,
        comun::cuenta_sintetica(),
    ));
    let mut motor = MotorDeSesion::nuevo(gestor, flujo, EstadoCorreo::NoDisponible, "  ");

    let respuesta = motor.atender("log_in");

    assert_eq!(respuesta["code"], json!("needs_person"));
    assert_eq!(
        motor.atender("state")["state"]["campus_state"],
        json!("disconnected")
    );
}

#[test]
fn el_documento_no_lleva_ni_cookie_ni_sesskey_ni_token_ni_contrasena() {
    let mut motor = motor_que_entra("sin-secretos");
    let _ = motor.atender("log_in");

    let serializado = motor.documento().to_string();

    for prohibido in ["cookie", "sesskey", "token", "password", SINTETICA] {
        assert!(
            !serializado.contains(prohibido),
            "el documento lleva «{prohibido}»: {serializado}"
        );
    }
    assert!(serializado.contains("keyring"), "la ubicación sí va");
}

#[test]
fn conectar_el_campus_no_cambia_la_fila_del_correo() {
    let (gestor_antes, _motor_antes) =
        escenario(Arc::new(ProveedorBloqueado::nuevo()), "fila-correo-sin");
    let (gestor_despues, mut motor_despues) = escenario(
        Arc::new(comun::FlujoFalso::con_sesion(
            SINTETICA,
            comun::cuenta_sintetica(),
        )),
        "fila-correo-con",
    );

    let correo_antes = conexiones_con(&gestor_antes, EstadoCorreo::Error, ProveedorCorreo::Imap);
    let _ = motor_despues.atender("log_in");
    let correo_despues =
        conexiones_con(&gestor_despues, EstadoCorreo::Error, ProveedorCorreo::Imap);

    assert_eq!(correo_antes[0]["state"], json!("disconnected"));
    assert_eq!(correo_despues[0]["state"], json!("connected"));
    assert_eq!(
        correo_antes[1], correo_despues[1],
        "la fila del correo no se movió"
    );
    assert_eq!(correo_antes[1]["provider"], json!("imap"));
    assert_eq!(correo_antes[1]["state"], json!("error"));
}

#[test]
fn el_estado_del_correo_se_cambia_sin_tocar_el_del_campus() {
    let motor = motor_bloqueado("correo-en-el-documento").con_correo(EstadoCorreo::Caducado);

    let documento = motor.documento();

    assert_eq!(documento["connections"][1]["state"], json!("expired"));
    assert_eq!(documento["campus_state"], json!("disconnected"));
    assert_eq!(documento["connections"][0]["state"], json!("disconnected"));
}

#[test]
fn sin_proveedor_la_fila_del_correo_lo_dice() {
    let (gestor, _motor) = escenario(
        Arc::new(ProveedorBloqueado::nuevo()),
        "fila-correo-sin-proveedor",
    );

    let filas = conexiones(&gestor, EstadoCorreo::Conectado);

    assert_eq!(filas[1]["provider"], json!("none"));
    assert_eq!(filas[1]["state"], json!("connected"));
    assert_eq!(filas[0]["state"], json!("disconnected"));
}
