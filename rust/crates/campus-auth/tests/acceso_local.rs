//! El acceso local: el token pegado es una sesión de verdad y el transporte la ve en cada petición.
//!
//! Ni red, ni llavero del sistema, ni Campus: el almacén es de memoria, el token es inventado y las
//! rutas viven en una carpeta temporal propia. Lo que se comprueba es el eslabón, que es donde estaba
//! el hueco: del token que pega una persona al `Credencial::TokenRest` que pide el transporte.

mod comun;

use std::sync::Arc;

use campus_auth::TransporteError;
use campus_auth::acceso::{
    FlujoTokenPegado, FuenteDeSesion, TokenInvalido, TokenPegado, consentimiento_local,
    hay_sesion_en_el_entorno, origen_de_la_credencial,
};
use campus_auth::almacen::{LlaveroMemoria, Origen, Politica};
use campus_auth::credencial::{Credencial, FuenteDeCredencial, Modo};
use campus_auth::generacion::Generaciones;
use campus_auth::reloj::Reloj;
use campus_auth::sesion::{ErrorSesion, Gestor, Metodo};

use comun::{almacen, carpeta, reloj, reloj_generico, sin_credencial_de_entorno};

/// El token sintético de la tanda: no es un token de nadie y el Campus no lo conoce.
const TOKEN: &str = "token-sintetico-de-prueba-0001";

/// Un gestor con llavero de memoria, estado en una carpeta temporal y reloj fijo.
fn gestor(etiqueta: &str) -> Arc<Gestor> {
    let casa = carpeta(etiqueta);
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let almacen = Arc::new(almacen(
        llavero,
        Politica::SoloLlavero,
        casa.join("credenciales.json"),
        reloj(),
    ));
    let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
    Arc::new(Gestor::nuevo(almacen, generaciones, reloj_generico()))
}

/// El flujo local con el token de esta tanda.
fn flujo() -> FlujoTokenPegado {
    FlujoTokenPegado::nuevo(TokenPegado::nueva(TOKEN).expect("el token sintético es válido"))
}

/// El consentimiento de la persona que está delante, con el reloj de la prueba.
fn consentimiento() -> campus_auth::sesion::Consentimiento {
    consentimiento_local(reloj().ahora()).expect("hay persona y por tanto consentimiento")
}

#[test]
fn el_token_pegado_se_guarda_y_el_transporte_lo_usa() {
    sin_credencial_de_entorno();
    let gestor = gestor("acceso-guarda");

    let sesion = gestor
        .autorizar(&flujo(), &consentimiento())
        .expect("el flujo local entra sin abrir nada");
    assert!(
        sesion.cuenta().is_none(),
        "un token no lleva la cuenta dentro y no se inventa"
    );
    assert_eq!(sesion.metodo(), Some(Metodo::TokenPegado));
    assert_eq!(
        origen_de_la_credencial(&gestor),
        Origen::Llavero,
        "el token va al llavero, no a un archivo en claro"
    );

    let fuente = FuenteDeSesion::token(Arc::clone(&gestor));
    let credencial = fuente.credencial().expect("hay credencial que ofrecer");
    assert_eq!(credencial.modo(), Modo::Rest);
    match &credencial {
        // El valor se comprueba por la huella pública: el secreto no se puede exponer fuera del
        // crate, que es justo la propiedad que este eslabón tiene que conservar.
        Credencial::TokenRest(secreto) => {
            assert_eq!(
                secreto.huella(),
                campus_auth::redaccion::Secreto::nuevo(TOKEN).huella()
            );
            assert!(!format!("{secreto:?}").contains("sintetico"));
        }
        otra @ Credencial::Sesion { .. } => {
            panic!("se esperaba un token REST y llegó {otra:?}")
        }
    }
}

#[test]
fn sin_sesion_la_fuente_no_inventa_una_credencial() {
    sin_credencial_de_entorno();
    let gestor = gestor("acceso-vacio");
    let fuente = FuenteDeSesion::token(gestor);

    assert_eq!(fuente.credencial(), Err(TransporteError::SinSesion));
    assert_eq!(origen_de_la_credencial(fuente.gestor()), Origen::Ninguno);
}

#[test]
fn olvidar_y_revocar_dejan_de_entregar_la_credencial() {
    sin_credencial_de_entorno();

    let olvidado = gestor("acceso-olvidar");
    olvidado
        .autorizar(&flujo(), &consentimiento())
        .expect("entra");
    olvidado.olvidar().expect("se puede olvidar");
    assert_eq!(
        FuenteDeSesion::token(Arc::clone(&olvidado)).credencial(),
        Err(TransporteError::SinSesion)
    );

    let revocado = gestor("acceso-revocar");
    revocado
        .autorizar(&flujo(), &consentimiento())
        .expect("entra");
    revocado.revocar().expect("se puede revocar");
    assert_eq!(
        FuenteDeSesion::token(Arc::clone(&revocado)).credencial(),
        Err(TransporteError::SinSesion),
        "una sesión revocada no se presta"
    );
}

#[test]
fn la_renovacion_de_un_token_pegado_dice_que_no_se_renueva() {
    sin_credencial_de_entorno();
    let gestor = gestor("acceso-renovar");
    gestor
        .autorizar(&flujo(), &consentimiento())
        .expect("entra");

    let error = gestor
        .renovar(&flujo(), &consentimiento())
        .expect_err("un token pegado no se renueva solo");
    match error {
        ErrorSesion::FlujoNoDisponible { motivo, detalle } => {
            assert_eq!(motivo, "not_renewable");
            assert!(detalle.contains("token pegado"), "{detalle}");
        }
        otro => panic!("se esperaba `not_renewable` y llegó {otro:?}"),
    }
}

#[test]
fn el_token_y_su_fuente_no_imprimen_el_valor() {
    let token = TokenPegado::nueva(TOKEN).expect("válido");
    let texto = format!("{token:?}");
    assert!(!texto.contains("sintetico"), "el Debug no repite el token");

    let gestor = gestor("acceso-debug");
    gestor
        .autorizar(&flujo(), &consentimiento())
        .expect("entra");
    let fuente = FuenteDeSesion::token(gestor);
    let texto = format!("{fuente:?}");
    assert!(
        !texto.contains("sintetico"),
        "la fuente no imprime el token"
    );
    assert!(!fuente.hay_cookie_rotada(), "un token no rota cookie");
}

#[test]
fn un_token_que_no_lo_parece_se_rechaza_antes_de_guardarlo() {
    for texto in ["", "   ", "dos palabras", "token-con-ñ"] {
        assert!(
            TokenPegado::nueva(texto).is_err(),
            "«{texto}» no es un token pegable"
        );
    }
    assert_eq!(TokenPegado::nueva("").err(), Some(TokenInvalido::Vacio));
}

#[test]
fn el_entorno_no_es_una_fuente_de_sesion() {
    sin_credencial_de_entorno();
    assert!(
        !hay_sesion_en_el_entorno(None),
        "sin variable no hay sesión de entorno"
    );
    assert!(
        hay_sesion_en_el_entorno(Some("MoodleSession=algo")),
        "una variable con valor sí se detecta, para rechazarla"
    );
}
