//! La fuente de credencial: lo que #47 pregunta en cada petición, con llavero de memoria.
//!
//! Ninguna prueba habla con la USC ni con Moodle: la «sesión» es una cadena inventada, el
//! `sesskey` también y el `userid` es el sintético del piloto.

mod comun;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use campus_auth::almacen::{
    Almacen, CLAVE_SESION, Llavero, LlaveroError, LlaveroMemoria, Politica,
};
use campus_auth::fuente::{
    AvisoDeRotacion, CredencialDeSesion, ErrorCredencial, FuenteDeCredencialDeSesion,
    FuenteDelGestor, FuenteFija,
};
use campus_auth::generacion::Generaciones;
use campus_auth::reloj::{Reloj, RelojFijo};
use campus_auth::secreto::Secreto;
use campus_auth::sesion::{
    Ambito, CLAVE_SESKEY, Consentimiento, Disponibilidad, ErrorAcceso, FlujoOficial, Gestor,
    MOTIVO_REVOCACION, Metodo, Peticion, SesionObtenida,
};

/// La sesión inventada de estas pruebas.
const SINTETICA: &str = "sesion-sintetica-de-prueba";

/// El `sesskey` inventado de estas pruebas.
const SESSKEY: &str = "sesskey-sintetica";

/// Un gestor con llavero de memoria, carpeta temporal y reloj fijo.
struct Escenario {
    gestor: Arc<Gestor>,
    llavero: Arc<LlaveroMemoria>,
    reloj: Arc<RelojFijo>,
}

impl Escenario {
    /// El escenario de una prueba, con el llavero a mano para mirar qué se guardó.
    fn nuevo(etiqueta: &str) -> Self {
        comun::sin_credencial_de_entorno();
        let casa = comun::carpeta(etiqueta);
        let reloj = comun::reloj();
        let llavero = Arc::new(LlaveroMemoria::nuevo());
        let almacen = Arc::new(comun::almacen(
            Arc::clone(&llavero),
            Politica::Consistente,
            casa.join("credenciales.json"),
            Arc::clone(&reloj),
        ));
        let como_trait: Arc<dyn Reloj> = Arc::clone(&reloj) as Arc<dyn Reloj>;
        Self {
            gestor: Arc::new(Gestor::nuevo(
                almacen,
                Arc::new(Generaciones::en(casa.join("session-state.json"))),
                como_trait,
            )),
            llavero,
            reloj,
        }
    }

    /// Entra con la sesión sintética, su `sesskey` y el vencimiento que se le diga.
    fn entrar(&self, expira_en: Option<f64>) {
        let flujo = FlujoConContexto {
            secreto: SINTETICA.to_owned(),
            sesskey: SESSKEY.to_owned(),
            expira_en,
        };
        self.gestor
            .autorizar(&flujo, &consentimiento())
            .expect("la sesión sintética se guarda");
    }
}

/// Un flujo de mentira que entrega la sesión con su `sesskey`, sin abrir nada.
struct FlujoConContexto {
    secreto: String,
    sesskey: String,
    expira_en: Option<f64>,
}

impl FlujoOficial for FlujoConContexto {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad::si()
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        SesionObtenida::nueva(
            self.secreto.clone(),
            comun::cuenta_sintetica(),
            Metodo::VentanaOficial,
            self.expira_en,
        )
        .map(|sesion| sesion.con_contexto(self.sesskey.clone()))
        .ok_or_else(|| ErrorAcceso::Rechazado("sesión vacía".to_owned()))
    }
}

/// Un consentimiento del Campus de una persona inventada.
fn consentimiento() -> Consentimiento {
    Consentimiento::local("prueba", 1_765_000_000.0, Ambito::Campus)
        .expect("un consentimiento con persona es válido")
}

/// Un aviso de rotación que apunta lo que le llegan.
#[derive(Default)]
struct AvisoQueApunta {
    vistas: Mutex<Vec<String>>,
}

impl AvisoQueApunta {
    /// Lo que ha visto, en orden.
    fn vistas(&self) -> Vec<String> {
        self.vistas
            .lock()
            .expect("el aviso no está envenenado")
            .clone()
    }
}

impl AvisoDeRotacion for AvisoQueApunta {
    fn rotada(&self, nueva: &Secreto) -> Result<(), ErrorCredencial> {
        self.vistas
            .lock()
            .expect("el aviso no está envenenado")
            .push(nueva.exponer().to_owned());
        Ok(())
    }
}

/// Un llavero de memoria que, cuando se le pide el `sesskey`, sube la generación.
///
/// Reproduce —sin hilos, sin relojes y sin dormir— el caso de una sesión que se cierra justo
/// después de que la fuente capture su generación: el `Gestor` lee la cookie, captura la generación
/// y solo entonces lee el contexto, así que mover la generación en esa segunda lectura cae
/// exactamente en el hueco que la comprobación tiene que cubrir. Nace apagado, para poder preparar
/// la primera entrega con el llavero quieto.
struct LlaveroQueCambiaLaGeneracion {
    memoria: LlaveroMemoria,
    generaciones: Arc<Generaciones>,
    activo: AtomicBool,
}

impl LlaveroQueCambiaLaGeneracion {
    fn nuevo(generaciones: Arc<Generaciones>) -> Self {
        Self {
            memoria: LlaveroMemoria::nuevo(),
            generaciones,
            activo: AtomicBool::new(false),
        }
    }

    /// Que la siguiente lectura del `sesskey` cierre la sesión.
    fn activar(&self) {
        self.activo.store(true, Ordering::SeqCst);
    }

    /// Que el llavero vuelva a estar quieto.
    fn desactivar(&self) {
        self.activo.store(false, Ordering::SeqCst);
    }
}

impl Llavero for LlaveroQueCambiaLaGeneracion {
    fn plataforma(&self) -> &'static str {
        self.memoria.plataforma()
    }

    fn leer(&self, servicio: &str, nombre: &str) -> Result<Option<String>, LlaveroError> {
        let valor = self.memoria.leer(servicio, nombre)?;
        if nombre == CLAVE_SESKEY && self.activo.load(Ordering::SeqCst) {
            self.generaciones.nueva_generacion(MOTIVO_REVOCACION);
        }
        Ok(valor)
    }

    fn escribir(&self, servicio: &str, nombre: &str, valor: &str) -> Result<(), LlaveroError> {
        self.memoria.escribir(servicio, nombre, valor)
    }

    fn borrar(&self, servicio: &str, nombre: &str) -> Result<(), LlaveroError> {
        self.memoria.borrar(servicio, nombre)
    }
}

/// El valor de la cookie de una credencial de sesión.
fn cookie_de(credencial: CredencialDeSesion) -> String {
    match credencial {
        CredencialDeSesion::Sesion { cookie, .. } => cookie.exponer().to_owned(),
        CredencialDeSesion::Token(_) => panic!("se esperaba una sesión, no un token"),
    }
}

#[test]
fn la_fuente_fija_da_su_token_en_cada_llamada() {
    let fuente = FuenteFija::con_token("token-sintetico");

    for _ in 0..2 {
        match fuente.credencial().expect("siempre hay token") {
            CredencialDeSesion::Token(token) => assert_eq!(token.exponer(), "token-sintetico"),
            CredencialDeSesion::Sesion { .. } => panic!("se esperaba un token"),
        }
    }
}

#[test]
fn la_sesion_del_gestor_lleva_cookie_sesskey_y_cuenta() {
    let escenario = Escenario::nuevo("fuente-sesion");
    escenario.entrar(None);
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor));

    match fuente.credencial().expect("hay sesión") {
        CredencialDeSesion::Sesion {
            cookie,
            sesskey,
            user_id,
        } => {
            assert_eq!(cookie.exponer(), SINTETICA);
            assert_eq!(sesskey.exponer(), SESSKEY);
            assert_eq!(user_id, 4242);
        }
        CredencialDeSesion::Token(_) => panic!("se esperaba una sesión"),
    }
}

#[test]
fn sin_sesion_no_hay_nada_que_entregar() {
    let escenario = Escenario::nuevo("fuente-sin-sesion");
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor));

    assert_eq!(fuente.credencial().unwrap_err(), ErrorCredencial::SinSesion);
    assert_eq!(
        FuenteFija::sin_sesion().credencial().unwrap_err(),
        ErrorCredencial::SinSesion
    );
}

#[test]
fn una_sesion_caducada_no_se_entrega() {
    let escenario = Escenario::nuevo("fuente-caducada");
    escenario.entrar(Some(1_765_000_000.0));
    escenario.reloj.avanzar(1.0);
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor));

    assert_eq!(fuente.credencial().unwrap_err(), ErrorCredencial::Caducada);
}

#[test]
fn una_sesion_revocada_no_se_entrega() {
    let escenario = Escenario::nuevo("fuente-revocada");
    escenario.entrar(None);
    escenario
        .gestor
        .revocar()
        .expect("la sesión sintética se puede cerrar");
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor));

    assert_eq!(fuente.credencial().unwrap_err(), ErrorCredencial::Revocada);
}

#[test]
fn si_la_generacion_cambia_no_se_entrega_ni_se_avisa_de_ninguna_rotacion() {
    comun::sin_credencial_de_entorno();
    let casa = comun::carpeta("fuente-generacion");
    let reloj = comun::reloj();
    let como_reloj: Arc<dyn Reloj> = Arc::clone(&reloj) as Arc<dyn Reloj>;
    let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
    let llavero = Arc::new(LlaveroQueCambiaLaGeneracion::nuevo(Arc::clone(
        &generaciones,
    )));
    let como_llavero: Arc<dyn Llavero> = Arc::clone(&llavero) as Arc<dyn Llavero>;
    let almacen = Arc::new(Almacen::nuevo(
        como_llavero,
        Politica::Consistente,
        Some(casa.join("credenciales.json")),
        como_reloj.clone(),
    ));
    let gestor = Arc::new(Gestor::nuevo(
        almacen,
        Arc::clone(&generaciones),
        como_reloj,
    ));
    let flujo = FlujoConContexto {
        secreto: SINTETICA.to_owned(),
        sesskey: SESSKEY.to_owned(),
        expira_en: None,
    };
    gestor
        .autorizar(&flujo, &consentimiento())
        .expect("la sesión sintética se guarda");
    let aviso = Arc::new(AvisoQueApunta::default());
    let fuente = FuenteDelGestor::nueva(Arc::clone(&gestor))
        .con_rotacion(Arc::clone(&aviso) as Arc<dyn AvisoDeRotacion>);
    // La primera entrega no avisa: solo apunta la cookie que se dio.
    assert_eq!(
        cookie_de(fuente.credencial().expect("hay sesión")),
        SINTETICA
    );
    // Alguien renueva la cookie y, en la misma lectura, la sesión se cierra: el hueco exacto.
    gestor
        .almacen()
        .guardar(CLAVE_SESION, "sesion-rotada-por-otro")
        .expect("el llavero de memoria acepta la cookie nueva");
    llavero.activar();

    let error = fuente.credencial().unwrap_err();

    assert_eq!(error, ErrorCredencial::GeneracionCambiada);
    assert!(
        aviso.vistas().is_empty(),
        "no se avisa de la rotación de una sesión que ya no existe: {:?}",
        aviso.vistas()
    );
    // Y la credencial no se ha perdido: con la sesión quieta se entrega la de ahora, y entonces sí
    // se avisa de la rotación.
    llavero.desactivar();
    assert_eq!(
        cookie_de(fuente.credencial().expect("hay sesión")),
        "sesion-rotada-por-otro"
    );
    assert_eq!(aviso.vistas(), vec!["sesion-rotada-por-otro".to_owned()]);
}

#[test]
fn la_rotacion_se_avisa_y_la_fuente_no_escribe_nada() {
    let escenario = Escenario::nuevo("fuente-rotacion");
    escenario.entrar(None);
    let aviso = Arc::new(AvisoQueApunta::default());
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor))
        .con_rotacion(Arc::clone(&aviso) as Arc<dyn AvisoDeRotacion>);

    assert_eq!(
        cookie_de(fuente.credencial().expect("hay sesión")),
        SINTETICA
    );
    assert!(
        aviso.vistas().is_empty(),
        "la primera entrega no es rotación"
    );

    escenario
        .gestor
        .almacen()
        .guardar(CLAVE_SESION, "sesion-rotada-por-otro")
        .expect("el llavero de memoria acepta la cookie nueva");
    assert_eq!(
        cookie_de(fuente.credencial().expect("hay sesión")),
        "sesion-rotada-por-otro"
    );

    assert_eq!(aviso.vistas(), vec!["sesion-rotada-por-otro".to_owned()]);
    assert_eq!(
        escenario.llavero.valor(CLAVE_SESION).as_deref(),
        Some("sesion-rotada-por-otro"),
        "la fuente no ha reescrito el almacén"
    );
    // Y no hay más avisos: la misma cookie dos veces no es una rotación.
    assert_eq!(
        cookie_de(fuente.credencial().expect("hay sesión")),
        "sesion-rotada-por-otro"
    );
    assert_eq!(aviso.vistas(), vec!["sesion-rotada-por-otro".to_owned()]);
}

#[test]
fn una_sesion_sin_contexto_se_entrega_con_el_sesskey_vacio() {
    let escenario = Escenario::nuevo("fuente-sin-contexto");
    let flujo = comun::FlujoFalso::con_sesion(SINTETICA, comun::cuenta_sintetica());
    escenario
        .gestor
        .autorizar(&flujo, &consentimiento())
        .expect("la sesión sintética se guarda");
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor));

    match fuente.credencial().expect("hay sesión") {
        CredencialDeSesion::Sesion {
            sesskey, user_id, ..
        } => {
            assert!(sesskey.esta_vacio(), "sin contexto, el sesskey va vacío");
            assert_eq!(user_id, 4242);
        }
        CredencialDeSesion::Token(_) => panic!("se esperaba una sesión"),
    }
}

#[test]
fn el_debug_no_imprime_el_valor_de_nada() {
    let credencial = CredencialDeSesion::Sesion {
        cookie: Secreto::nuevo(SINTETICA),
        sesskey: Secreto::nuevo(SESSKEY),
        user_id: 4242,
    };
    let escenario = Escenario::nuevo("fuente-debug");
    escenario.entrar(None);
    let fuente = FuenteDelGestor::nueva(Arc::clone(&escenario.gestor));
    let fija = FuenteFija::con_sesion(SINTETICA, SESSKEY, 4242);
    let texto = format!("{credencial:?} {fuente:?} {fija:?}");

    for prohibido in [SINTETICA, SESSKEY] {
        assert!(!texto.contains(prohibido), "el Debug lleva «{prohibido}»");
    }
    assert!(texto.contains("4242"), "el userid sí se puede leer");
}

#[test]
fn los_codigos_y_la_forma_del_error_son_los_del_contrato() {
    assert_eq!(ErrorCredencial::SinSesion.codigo(), "no_session");
    assert_eq!(ErrorCredencial::Caducada.codigo(), "session_expired");
    assert_eq!(ErrorCredencial::Revocada.codigo(), "session_revoked");
    assert_eq!(
        ErrorCredencial::GeneracionCambiada.codigo(),
        "generation_changed"
    );
    let documento = ErrorCredencial::Caducada.como_json();
    assert_eq!(documento["code"], serde_json::json!("session_expired"));
    assert_eq!(documento["action"], serde_json::json!("renew_session"));
    assert!(
        documento["message"]
            .as_str()
            .is_some_and(|mensaje| !mensaje.is_empty()),
        "un error se lee"
    );
}
