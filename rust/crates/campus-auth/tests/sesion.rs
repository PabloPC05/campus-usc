//! La sesión del Campus: estados, autorización local, contrato opaco, caducidad y revocación.
//!
//! Todo pasa por un flujo de acceso de mentira y un llavero de memoria. Ninguna prueba habla con la
//! USC, con Moodle, con un servidor de correo, ni usa una credencial que no se haya inventado aquí.

mod comun;

use std::sync::Arc;

use campus_auth::almacen::{CLAVE_SESION, LlaveroMemoria, Origen, Politica};
use campus_auth::contrato::{EstadoCorreo, capacidades, conexiones, sesion_json};
use campus_auth::generacion::Generaciones;
use campus_auth::reloj::{Reloj, RelojFijo};
use campus_auth::sesion::{
    Ambito, Consentimiento, Cuenta, Disponibilidad, ErrorAcceso, Estado, FlujoBloqueado,
    FlujoOficial, Gestor, MOTIVO_OLVIDO, MOTIVO_REVOCACION, Metodo, Peticion, SesionObtenida,
};
use comun::{FlujoFalso, almacen, carpeta, cuenta_sintetica, reloj, sin_credencial_de_entorno};

/// La sesión inventada de estas pruebas.
const SINTETICA: &str = "sesion-sintetica-de-prueba";

struct Escenario {
    gestor: Gestor,
    reloj: Arc<RelojFijo>,
}

/// Un gestor con llavero de memoria, carpeta temporal y reloj fijo.
fn escenario(etiqueta: &str) -> Escenario {
    sin_credencial_de_entorno();
    let casa = carpeta(etiqueta);
    let el_reloj = reloj();
    let almacen = Arc::new(almacen(
        Arc::new(LlaveroMemoria::nuevo()),
        Politica::Consistente,
        casa.join("credenciales.json"),
        Arc::clone(&el_reloj),
    ));
    let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
    let como_trait: Arc<dyn Reloj> = Arc::clone(&el_reloj) as Arc<dyn Reloj>;
    Escenario {
        gestor: Gestor::nuevo(almacen, generaciones, como_trait),
        reloj: el_reloj,
    }
}

/// Un flujo que cierra la sesión mientras trabaja: la respuesta llega tarde a propósito.
struct FlujoQueCierraSesion<'a> {
    gestor: &'a Gestor,
    sesion: &'a str,
}

impl FlujoOficial for FlujoQueCierraSesion<'_> {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad::si()
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        self.gestor.olvidar().expect("se puede cerrar la sesión");
        Ok(SesionObtenida::nueva(
            self.sesion,
            cuenta_sintetica(),
            Metodo::VentanaOficial,
            None,
        )
        .expect("la sesión sintética no está vacía"))
    }
}

/// Un consentimiento del Campus de una persona inventada.
fn consentimiento() -> Consentimiento {
    Consentimiento::local("prueba", 1_765_000_000.0, Ambito::Campus)
        .expect("un consentimiento con persona es válido")
}

#[test]
fn sin_sesion_no_hay_nada_que_usar() {
    let Escenario { gestor, .. } = escenario("sin-sesion");

    assert_eq!(gestor.estado(), Estado::SinSesion);
    assert_eq!(gestor.estado().como_texto(), "disconnected");
    let error = gestor.sesion().unwrap_err();
    assert_eq!(error.codigo(), "no_session");
    assert_eq!(error.accion(), "renew_session");
}

#[test]
fn autorizar_guarda_la_sesion_y_la_deja_lista_para_el_transporte() {
    let Escenario { gestor, .. } = escenario("autorizar");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());

    let autorizada = gestor.autorizar(&flujo, &consentimiento()).unwrap();

    assert_eq!(gestor.estado(), Estado::Conectada);
    assert_eq!(autorizada.cuenta().map(|cuenta| cuenta.user_id), Some(4242));
    assert_eq!(autorizada.metodo(), Some(Metodo::VentanaOficial));
    assert_eq!(
        gestor.almacen().donde(CLAVE_SESION),
        Origen::Llavero,
        "la sesión va al llavero, no a un archivo"
    );
    assert!(autorizada.sigue_vigente(gestor.generaciones()));
    assert_eq!(
        autorizada.con_secreto(|secreto| secreto.exponer().to_owned()),
        SINTETICA
    );
}

#[test]
fn el_consentimiento_del_correo_no_sirve_para_el_campus() {
    let Escenario { gestor, .. } = escenario("ambito");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());
    let del_correo = Consentimiento::local("prueba", 1_765_000_000.0, Ambito::Correo).unwrap();

    let error = gestor.autorizar(&flujo, &del_correo).unwrap_err();

    assert_eq!(error.codigo(), "wrong_scope");
    assert_eq!(gestor.estado(), Estado::SinSesion);
}

#[test]
fn sin_una_persona_no_hay_consentimiento_que_valga() {
    assert!(Consentimiento::local("", 1_765_000_000.0, Ambito::Campus).is_none());
    assert!(Consentimiento::local("   ", 1_765_000_000.0, Ambito::Campus).is_none());
    assert!(Consentimiento::local("pablo", 1_765_000_000.0, Ambito::Campus).is_some());
}

#[test]
fn el_flujo_bloqueado_lo_dice_y_no_guarda_nada() {
    let Escenario { gestor, .. } = escenario("flujo-bloqueado");

    let error = gestor
        .autorizar(&FlujoBloqueado::nuevo(), &consentimiento())
        .unwrap_err();

    assert_eq!(error.codigo(), "no_flow");
    assert!(error.to_string().contains("bloqueado a propósito"));
    assert_eq!(gestor.estado(), Estado::SinSesion);
}

#[test]
fn un_equipo_sin_ventana_lo_dice_con_su_motivo() {
    let Escenario { gestor, .. } = escenario("sin-ventana");
    let flujo = FlujoFalso::sin_ventana("no_screen");

    let error = gestor.autorizar(&flujo, &consentimiento()).unwrap_err();

    assert_eq!(error.codigo(), "no_screen");
    assert_eq!(gestor.estado(), Estado::SinSesion);
}

#[test]
fn una_sesion_caducada_no_se_usa() {
    let Escenario { gestor, reloj } = escenario("caducada");
    let flujo = FlujoFalso::que_caduca_en(SINTETICA, cuenta_sintetica(), reloj.ahora() + 60.0);

    gestor.autorizar(&flujo, &consentimiento()).unwrap();
    assert_eq!(gestor.estado(), Estado::Conectada);

    reloj.avanzar(120.0);

    assert_eq!(gestor.estado(), Estado::Caducada);
    assert_eq!(gestor.estado().como_texto(), "expired");
    assert_eq!(gestor.sesion().unwrap_err().codigo(), "session_expired");
    assert_eq!(
        gestor
            .renovar(&flujo, &consentimiento())
            .unwrap_err()
            .codigo(),
        "session_expired"
    );
}

#[test]
fn renovar_sin_sesion_no_es_entrar_de_nuevo() {
    let Escenario { gestor, .. } = escenario("renovar-vacio");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());

    let error = gestor.renovar(&flujo, &consentimiento()).unwrap_err();

    assert_eq!(error.codigo(), "no_session");
    assert_eq!(gestor.estado(), Estado::SinSesion);
}

#[test]
fn revocar_cambia_la_generacion_y_borra_todo() {
    let Escenario { gestor, .. } = escenario("revocar");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());
    let autorizada = gestor.autorizar(&flujo, &consentimiento()).unwrap();
    let capturada = autorizada.generacion().clone();

    gestor.revocar().unwrap();

    assert_eq!(gestor.estado(), Estado::Revocada);
    assert_eq!(gestor.estado().como_texto(), "disconnected");
    assert!(gestor.generaciones().cambio_desde(&capturada));
    assert_eq!(gestor.almacen().donde(CLAVE_SESION), Origen::Ninguno);
    assert!(gestor.metadatos().cuenta.is_none(), "lo viejo no se hereda");
    assert_eq!(gestor.generaciones().motivo_actual(), MOTIVO_REVOCACION);
    assert_eq!(gestor.sesion().unwrap_err().codigo(), "session_revoked");
}

#[test]
fn olvidar_es_cerrar_sin_decir_que_esta_revocada() {
    let Escenario { gestor, .. } = escenario("olvidar");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());
    gestor.autorizar(&flujo, &consentimiento()).unwrap();

    gestor.olvidar().unwrap();

    assert_eq!(gestor.generaciones().motivo_actual(), MOTIVO_OLVIDO);
    assert_eq!(gestor.estado(), Estado::SinSesion);
    assert_eq!(gestor.almacen().donde(CLAVE_SESION), Origen::Ninguno);
}

#[test]
fn con_sesion_descarta_la_respuesta_de_una_sesion_que_ya_no_existe() {
    let Escenario { gestor, .. } = escenario("en-vuelo");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());
    gestor.autorizar(&flujo, &consentimiento()).unwrap();

    // La petición trabaja, y mientras tanto alguien cierra sesión.
    let respuesta = gestor.con_sesion(|sesion| {
        let visto = sesion.con_secreto(|secreto| secreto.exponer().to_owned());
        gestor.revocar().expect("se puede cerrar la sesión");
        visto
    });

    assert_eq!(respuesta.unwrap_err().codigo(), "generation_changed");
}

#[test]
fn con_sesion_devuelve_la_respuesta_cuando_nada_cambio() {
    let Escenario { gestor, .. } = escenario("sin-cambios");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());
    gestor.autorizar(&flujo, &consentimiento()).unwrap();

    let respuesta = gestor
        .con_sesion(|sesion| sesion.con_secreto(|secreto| secreto.exponer().len()))
        .unwrap();

    assert_eq!(respuesta, SINTETICA.len());
}

#[test]
fn entrar_mientras_se_cierra_la_sesion_no_revive_lo_cerrado() {
    let Escenario { gestor, .. } = escenario("carrera");
    // El flujo tarda y, mientras trabaja, alguien cierra la sesión: la respuesta que trae es de
    // una sesión que ya no existe y no se guarda.
    let lento = FlujoQueCierraSesion {
        gestor: &gestor,
        sesion: SINTETICA,
    };

    let error = gestor.autorizar(&lento, &consentimiento()).unwrap_err();

    assert_eq!(error.codigo(), "generation_changed");
    assert_eq!(gestor.almacen().donde(CLAVE_SESION), Origen::Ninguno);
}

#[test]
fn la_cuenta_no_se_hereda_de_la_sesion_anterior() {
    let Escenario { gestor, .. } = escenario("cuentas");
    let primera = FlujoFalso::con_sesion("sesion-de-la-cuenta-1", cuenta_sintetica());
    gestor.autorizar(&primera, &consentimiento()).unwrap();
    assert_eq!(
        gestor
            .metadatos()
            .cuenta
            .as_ref()
            .map(|cuenta| cuenta.user_id),
        Some(4242)
    );

    gestor.revocar().unwrap();
    let otra = Cuenta::nueva(9090, "Otra persona").unwrap();
    let segunda = FlujoFalso::con_sesion("sesion-de-la-cuenta-2", otra);
    let autorizada = gestor.autorizar(&segunda, &consentimiento()).unwrap();

    assert_eq!(autorizada.cuenta().map(|cuenta| cuenta.user_id), Some(9090));
    assert_eq!(
        gestor
            .metadatos()
            .cuenta
            .as_ref()
            .map(|cuenta| cuenta.user_id),
        Some(9090)
    );
}

#[test]
fn un_llavero_bloqueado_sale_con_su_codigo_y_sin_guardar_nada() {
    let casa = carpeta("llavero-caido");
    let almacen = Arc::new(almacen(
        Arc::new(LlaveroMemoria::no_disponible()),
        Politica::SoloLlavero,
        casa.join("credenciales.json"),
        reloj(),
    ));
    let el_reloj: Arc<dyn Reloj> = reloj();
    let gestor = Gestor::nuevo(
        almacen,
        Arc::new(Generaciones::en(casa.join("session-state.json"))),
        el_reloj,
    );
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());

    let error = gestor.autorizar(&flujo, &consentimiento()).unwrap_err();

    assert_eq!(error.codigo(), "keyring_unavailable");
    assert_eq!(error.accion(), "check_os_keyring");
    assert_eq!(gestor.estado(), Estado::SinSesion);
    assert!(!casa.join("credenciales.json").exists());
}

#[test]
fn ni_el_debug_ni_los_errores_llevan_el_valor_de_la_sesion() {
    let Escenario { gestor, .. } = escenario("sin-fugas");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());
    let autorizada = gestor.autorizar(&flujo, &consentimiento()).unwrap();

    let debug = format!("{autorizada:?}");
    assert!(!debug.contains(SINTETICA));
    assert!(debug.contains("redactado"));

    let json = campus_auth::contrato::sesion_autorizada_json(&autorizada);
    assert!(!json.to_string().contains(SINTETICA));

    let error = gestor.sesion().err();
    assert!(error.is_none(), "la sesión sigue viva");
    let fallo = campus_auth::contrato::error_json(&campus_auth::sesion::ErrorSesion::SinSesion);
    assert!(!fallo.to_string().contains(SINTETICA));
    assert_eq!(fallo["code"], serde_json::json!("no_session"));
    assert!(fallo["action"].is_string());
}

#[test]
fn el_contrato_de_la_interfaz_tiene_los_campos_de_siempre() {
    let Escenario { gestor, .. } = escenario("contrato");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());

    let antes = capacidades(&gestor, &flujo, false);
    assert_eq!(antes["session"]["present"], serde_json::json!(false));
    assert_eq!(antes["session"]["credential"], serde_json::json!("none"));
    assert_eq!(antes["safari_allowed"], serde_json::json!(false));
    assert!(antes["session"]["generation"]["epoch"].is_u64());
    assert_eq!(antes["state"]["state"], serde_json::json!("disconnected"));

    gestor.autorizar(&flujo, &consentimiento()).unwrap();

    let despues = capacidades(&gestor, &flujo, false);
    assert_eq!(despues["session"]["present"], serde_json::json!(true));
    assert_eq!(
        despues["session"]["credential"],
        serde_json::json!("keyring")
    );
    assert_eq!(despues["state"]["state"], serde_json::json!("connected"));
    assert!(
        despues["methods"]
            .as_array()
            .unwrap()
            .iter()
            .any(|metodo| metodo == "silent_renewal")
    );

    let durante = capacidades(&gestor, &flujo, true);
    assert_eq!(durante["state"]["state"], serde_json::json!("connecting"));

    let sesion = sesion_json(&gestor);
    assert_eq!(sesion["present"], serde_json::json!(true));
}

#[test]
fn las_dos_conexiones_son_dos_filas_y_no_se_mezclan() {
    let Escenario { gestor, .. } = escenario("conexiones");
    let flujo = FlujoFalso::con_sesion(SINTETICA, cuenta_sintetica());

    let antes = conexiones(&gestor, EstadoCorreo::NoDisponible);
    assert_eq!(antes[0]["id"], serde_json::json!("campus"));
    assert_eq!(antes[0]["state"], serde_json::json!("disconnected"));
    assert_eq!(antes[1]["id"], serde_json::json!("email"));
    assert_eq!(antes[1]["state"], serde_json::json!("unavailable"));
    assert_eq!(antes[1]["external"], serde_json::json!(true));

    gestor.autorizar(&flujo, &consentimiento()).unwrap();

    let despues = conexiones(&gestor, EstadoCorreo::NoDisponible);
    assert_eq!(despues[0]["state"], serde_json::json!("connected"));
    assert_eq!(
        despues[1]["state"],
        serde_json::json!("unavailable"),
        "conectar el Campus no conecta el correo"
    );
    assert!(
        despues[0]["value"]
            .as_str()
            .unwrap()
            .contains("Alumno de mentira")
    );
}
