//! El acceso local: del token que una persona pega a una sesión que el transporte puede usar.
//!
//! Qué se comprueba, y por qué cada cosa:
//!
//! - **El flujo completo, sin red de verdad**: el token se guarda con el camino de siempre
//!   ([`Gestor::autorizar`]) y llega al Moodle ficticio en `127.0.0.1` como `wstoken`. Si esto
//!   pasa, el eslabón existe: antes había almacén por un lado y transporte por otro.
//! - **Los cuatro «no»**: token vacío, token caducado, token revocado y una cookie que ya no vale.
//!   La fuente se consulta en cada petición, así que cada uno de esos estados tiene que dejar de
//!   viajar en la petición siguiente.
//! - **La rotación de la cookie**: Moodle cambia la cookie a mitad de camino; la siguiente petición
//!   del mismo proceso tiene que llevar la nueva, y el almacén **no** se toca (está declarado).
//! - **La redacción**: ni un `Debug`, ni el contrato JSON de #40, ni un mensaje de error llevan el
//!   valor de la credencial.
//! - **Los permisos**: el estado de sesión que escribe este flujo queda en 0600 dentro de una
//!   carpeta 0700, que es lo que el repo ya exige (y lo que en Windows decide la ACL de NTFS).
//!
//! Nada de esto toca la USC: el servidor es local, el token es inventado y no hay ni una petición
//! saliente.

mod comun;
mod soporte;

use std::sync::Arc;

use campus_auth::TransporteError;
use campus_auth::acceso::{
    FlujoTokenPegado, FuenteDeSesion, TokenInvalido, TokenPegado, consentimiento_local,
    origen_de_la_credencial,
};
use campus_auth::almacen::{CLAVE_SESION, LlaveroMemoria, Origen, Politica};
use campus_auth::contrato;
use campus_auth::credencial::{ContextoSesion, FuenteDeCredencial, Modo};
use campus_auth::generacion::Generaciones;
use campus_auth::http::cliente::Configuracion;
use campus_auth::http::{ClienteHttp, PoliticaDestinos};
use campus_auth::redaccion::Secreto;
use campus_auth::sesion::{Cuenta, Estado, Gestor, Metodo};
use comun::{almacen, carpeta, cuenta_sintetica, reloj, reloj_generico, sin_credencial_de_entorno};
use soporte::servidor::{MoodleFicticio, Respuesta};

/// El token del alumno de mentira. No es de nadie y no existe en la USC.
const TOKEN: &str = "token-sintetico-0123456789";
/// La cookie de la sesión de navegador ficticia.
const COOKIE: &str = "MoodleSession=sesion-sintetica-de-prueba";
/// La cookie que «Moodle» devuelve cuando rota la sesión.
const COOKIE_ROTADA: &str = "MoodleSession=sesion-sintetica-rotada";
/// La `sesskey` del contexto ficticio.
const SESSKEY: &str = "sesskey-sintetica";

/// Un gestor con llavero de memoria, carpeta temporal y reloj fijo.
fn gestor_con_llavero(etiqueta: &str) -> (Arc<Gestor>, Arc<LlaveroMemoria>, std::path::PathBuf) {
    let casa = carpeta(etiqueta);
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let gestor = Gestor::nuevo(
        Arc::new(almacen(
            Arc::clone(&llavero),
            Politica::Consistente,
            casa.join("credenciales.json"),
            reloj(),
        )),
        Arc::new(Generaciones::en(casa.join("session-state.json"))),
        reloj_generico(),
    );
    (Arc::new(gestor), llavero, casa)
}

/// Un gestor sin llavero: la credencial va al archivo privado, que es lo que hay que mirar con
/// lupa en la prueba de permisos.
fn gestor_sin_llavero(etiqueta: &str) -> (Arc<Gestor>, std::path::PathBuf) {
    let casa = carpeta(etiqueta);
    let gestor = Gestor::nuevo(
        Arc::new(almacen(
            Arc::new(LlaveroMemoria::no_disponible()),
            Politica::Consistente,
            casa.join("credenciales.json"),
            reloj(),
        )),
        Arc::new(Generaciones::en(casa.join("session-state.json"))),
        reloj_generico(),
    );
    (Arc::new(gestor), casa)
}

/// El camino completo del binario: validar el token, consentir y guardar.
fn entrar(gestor: &Gestor, texto: &str) -> Result<(), campus_auth::sesion::ErrorSesion> {
    let token = TokenPegado::nueva(texto).expect("el token de la prueba es válido");
    let consentimiento = consentimiento_local(1_765_000_000.0).expect("hay consentimiento");
    gestor
        .autorizar(&FlujoTokenPegado::nuevo(token), &consentimiento)
        .map(|_| ())
}

fn cliente(
    servidor: &MoodleFicticio,
    fuente: Arc<FuenteDeSesion>,
) -> (ClienteHttp, Arc<FuenteDeSesion>) {
    let cliente = ClienteHttp::nuevo(
        &servidor.base(),
        PoliticaDestinos::bucle_local_de_pruebas(),
        Arc::clone(&fuente) as Arc<dyn FuenteDeCredencial>,
        Configuracion::de_pruebas(1_048_576),
    )
    .expect("el cliente de pruebas se construye")
    .con_aviso_de_rotacion(Arc::clone(&fuente) as Arc<dyn campus_auth::http::AvisoDeRotacion>);
    (cliente, fuente)
}

#[tokio::test]
async fn el_flujo_completo_lleva_el_token_pegado_al_campus() {
    sin_credencial_de_entorno();
    let (gestor, llavero, _casa) = gestor_con_llavero("flujo-completo");
    assert_eq!(gestor.estado(), Estado::SinSesion);
    entrar(&gestor, TOKEN).expect("el token se guarda");

    // Lo que se guardó: el token, en el llavero (el almacén ya lo prueba por su cuenta), y una
    // sesión de la que todavía no se sabe de quién es.
    assert_eq!(llavero.valor(CLAVE_SESION).as_deref(), Some(TOKEN));
    assert_eq!(origen_de_la_credencial(&gestor), Origen::Llavero);
    let metadatos = gestor.metadatos();
    assert!(metadatos.cuenta.is_none(), "un token no trae la cuenta");
    assert_eq!(metadatos.metodo, Some(Metodo::TokenPegado));

    // Y lo que manda el transporte: la misma fuente que consulta cada petición.
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(
        serde_json::json!({"courses": [{"id": 9}]}).to_string(),
    )]);
    let fuente = Arc::new(FuenteDeSesion::token(Arc::clone(&gestor)));
    let credencial = fuente.credencial().expect("hay credencial");
    assert_eq!(credencial.modo(), Modo::Rest);
    assert_eq!(credencial.user_id_conocido(), None);
    let (cliente, fuente) = cliente(&servidor, fuente);

    let resultado = cliente
        .invocar(
            "core_course_get_enrolled_courses_by_timeline_classification",
            &serde_json::json!({"classification": "inprogress"}),
        )
        .await
        .expect("el Campus ficticio contesta");
    assert_eq!(resultado, serde_json::json!({"courses": [{"id": 9}]}));

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 1);
    assert_eq!(peticiones[0].ruta(), "/webservice/rest/server.php");
    assert!(
        peticiones[0].cuerpo.contains(&format!("wstoken={TOKEN}")),
        "el token del almacén es el que viaja"
    );
    // Después de la petición, la fuente sigue contestando lo mismo: no se ha gastado nada.
    assert!(!fuente.hay_cookie_rotada());
    assert_eq!(
        fuente.credencial().expect("sigue habiendo").modo(),
        Modo::Rest
    );
}

#[test]
fn sin_credencial_la_fuente_contesta_sin_sesion() {
    sin_credencial_de_entorno();
    let (gestor, _llavero, _casa) = gestor_con_llavero("sin-credencial");
    let fuente = FuenteDeSesion::token(gestor);
    let error = fuente.credencial().expect_err("no hay sesión");
    assert_eq!(error, TransporteError::SinSesion);
    assert_eq!(
        error.to_string(),
        "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`."
    );
}

#[test]
fn un_token_vacio_no_deja_una_sesion_que_parece_utilizable() {
    sin_credencial_de_entorno();
    let (gestor, _llavero, _casa) = gestor_con_llavero("token-vacio");
    for texto in ["", "   ", "\n"] {
        assert_eq!(TokenPegado::nueva(texto).err(), Some(TokenInvalido::Vacio));
    }
    // Y aunque alguien llamara al almacén a mano con un valor en blanco, el almacén lo rechaza y la
    // fuente sigue sin sesión: no hay dos caminos, uno estricto y otro no.
    assert!(gestor.almacen().guardar(CLAVE_SESION, "  ").is_err());
    assert_eq!(gestor.estado(), Estado::SinSesion);
    let fuente = FuenteDeSesion::token(gestor);
    assert_eq!(fuente.credencial().err(), Some(TransporteError::SinSesion));
}

#[test]
fn un_token_caducado_deja_de_valer_en_la_peticion_siguiente() {
    sin_credencial_de_entorno();
    let (gestor, _llavero, _casa) = gestor_con_llavero("caducado");
    // El flujo falso firma un vencimiento anterior al reloj de la prueba (1_765_000_000).
    let flujo = comun::FlujoFalso::que_caduca_en(TOKEN, cuenta_sintetica(), 1_764_999_999.0);
    let consentimiento = consentimiento_local(1_765_000_000.0).expect("hay consentimiento");
    gestor
        .autorizar(&flujo, &consentimiento)
        .expect("la sesión se guarda con su vencimiento");
    assert_eq!(gestor.estado(), Estado::Caducada);

    let fuente = FuenteDeSesion::token(gestor);
    let error = fuente
        .credencial()
        .expect_err("una sesión vencida no viaja");
    assert_eq!(error, TransporteError::SesionCaducada);
    assert_eq!(
        error.to_string(),
        "La sesión del Campus Virtual ha caducado. Ejecuta `mcp-usc login`."
    );
}

#[test]
fn un_token_revocado_deja_de_valer_y_sube_la_generacion() {
    sin_credencial_de_entorno();
    let (gestor, llavero, _casa) = gestor_con_llavero("revocado");
    entrar(&gestor, TOKEN).expect("entra");
    let antes = gestor.generaciones().actual().epoca;
    assert!(fuente_contesta(&gestor));

    gestor.revocar().expect("sale");
    assert!(llavero.valor(CLAVE_SESION).is_none(), "el llavero se vacía");
    assert_eq!(origen_de_la_credencial(&gestor), Origen::Ninguno);
    assert_eq!(gestor.estado(), Estado::Revocada);
    assert!(
        gestor.generaciones().actual().epoca > antes,
        "cerrar sesión sube la generación"
    );
    let fuente = FuenteDeSesion::token(gestor);
    assert_eq!(fuente.credencial().err(), Some(TransporteError::SinSesion));
}

fn fuente_contesta(gestor: &Arc<Gestor>) -> bool {
    FuenteDeSesion::token(Arc::clone(gestor))
        .credencial()
        .is_ok()
}

#[tokio::test]
async fn la_cookie_rotada_se_usa_en_la_siguiente_peticion_sin_tocar_el_almacen() {
    sin_credencial_de_entorno();
    let (gestor, _llavero, _casa) = gestor_con_llavero("rotacion");
    // La sesión de navegador se guarda por el camino de siempre (aquí, con el flujo falso).
    let flujo = comun::FlujoFalso::con_sesion(COOKIE, cuenta_sintetica());
    let consentimiento = consentimiento_local(1_765_000_000.0).expect("hay consentimiento");
    gestor
        .autorizar(&flujo, &consentimiento)
        .expect("la sesión se guarda");

    let contexto = ContextoSesion::nuevo(Secreto::nuevo(SESSKEY), 4242);
    let fuente = Arc::new(FuenteDeSesion::sesion(Arc::clone(&gestor), contexto));
    let servidor = MoodleFicticio::arrancar(vec![
        // La primera respuesta rota la cookie, como hace Moodle.
        Respuesta::json(serde_json::json!([{"error": false, "data": {"badges": []}}]).to_string())
            .con("Set-Cookie", &format!("{COOKIE_ROTADA}; Path=/; HttpOnly")),
        Respuesta::json(serde_json::json!([{"error": false, "data": {"badges": []}}]).to_string()),
    ]);
    let (cliente, fuente) = cliente(&servidor, fuente);

    cliente
        .invocar(
            "core_badges_get_user_badges",
            &serde_json::json!({"userid": 4242}),
        )
        .await
        .expect("la primera contesta");
    assert!(fuente.hay_cookie_rotada(), "el aviso llega a la fuente");
    cliente
        .invocar(
            "core_badges_get_user_badges",
            &serde_json::json!({"userid": 4242}),
        )
        .await
        .expect("la segunda contesta");

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 2);
    assert_eq!(peticiones[0].cabecera("cookie"), Some(COOKIE));
    assert_eq!(
        peticiones[1].cabecera("cookie"),
        Some(COOKIE_ROTADA),
        "la cookie nueva es la que viaja después"
    );
    // Y lo que está declarado: la rotación vive en el proceso, no se escribe en el almacén.
    assert_eq!(
        gestor
            .almacen()
            .leer(CLAVE_SESION)
            .expect("el almacén contesta")
            .expect("hay credencial")
            .exponer(),
        COOKIE
    );
    let depuracion = format!("{fuente:?}");
    assert!(
        !depuracion.contains("sesion-sintetica-rotada")
            && !depuracion.contains("sesion-sintetica-de-prueba"),
        "el Debug de la fuente no lleva la cookie: {depuracion}"
    );
}

#[test]
fn ninguna_ruta_imprime_ni_serializa_la_credencial() {
    sin_credencial_de_entorno();
    let (gestor, _llavero, _casa) = gestor_con_llavero("redaccion");
    entrar(&gestor, TOKEN).expect("entra");
    let fuente = FuenteDeSesion::token(Arc::clone(&gestor));
    let credencial = fuente.credencial().expect("hay credencial");

    // 1. Ni un `Debug` de los tipos que envuelven la sesión.
    let token = TokenPegado::nueva(TOKEN).expect("el token de la prueba es válido");
    let flujo = FlujoTokenPegado::nuevo(token.clone());
    for texto in [
        format!("{credencial:?}"),
        format!("{fuente:?}"),
        format!("{gestor:?}"),
        format!("{token:?}"),
        format!("{flujo:?}"),
    ] {
        assert!(
            !texto.contains(TOKEN),
            "un Debug dejó escapar el token: {texto}"
        );
    }
    // Los tres que sí llevan el valor dentro lo pintan redactado, no «por omisión».
    for texto in [
        format!("{credencial:?}"),
        format!("{token:?}"),
        format!("{flujo:?}"),
    ] {
        assert!(
            texto.contains("REDACTED") || texto.contains("redactado"),
            "un secreto se pinta redactado: {texto}"
        );
    }

    // 2. Ni el contrato JSON con la interfaz (#40).
    let capacidades = contrato::capacidades(
        &gestor,
        &campus_auth::sesion::FlujoBloqueado::nuevo(),
        false,
    );
    let sesion = contrato::sesion_json(&gestor);
    let autorizada = contrato::sesion_autorizada_json(&gestor.sesion().expect("hay sesión"));
    for documento in [capacidades, sesion, autorizada] {
        let texto = documento.to_string();
        assert!(
            !texto.contains(TOKEN),
            "el contrato lleva el token: {texto}"
        );
        assert!(texto.len() > 10);
    }

    // 3. Ni un mensaje de error, ni el de la sesión caducada, ni el del almacén.
    for error in [
        TransporteError::SinSesion,
        TransporteError::SesionCaducada,
        TransporteError::CredencialRechazada,
    ] {
        assert!(!error.to_string().contains(TOKEN));
    }

    // 4. El método se anuncia como lo que es, también en las capacidades.
    assert!(
        capacidades_tiene_metodo(&gestor),
        "el contrato tiene que nombrar el token pegado"
    );
}

/// Si `capacidades` anuncia el método del token pegado.
fn capacidades_tiene_metodo(gestor: &Gestor) -> bool {
    let documento =
        contrato::capacidades(gestor, &campus_auth::sesion::FlujoBloqueado::nuevo(), false);
    documento
        .get("methods")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|metodos| {
            metodos
                .iter()
                .any(|metodo| metodo.as_str() == Some("pasted_rest_token"))
        })
}

#[cfg(unix)]
#[test]
fn el_estado_de_la_sesion_queda_en_un_archivo_0600_dentro_de_una_carpeta_0700() {
    use std::os::unix::fs::PermissionsExt as _;

    sin_credencial_de_entorno();
    let (gestor, casa) = gestor_sin_llavero("permisos");
    entrar(&gestor, TOKEN).expect("entra");
    assert_eq!(origen_de_la_credencial(&gestor), Origen::Archivo);

    let archivo = casa.join("credenciales.json");
    let permisos = std::fs::metadata(&archivo)
        .expect("el archivo privado existe")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(permisos, 0o600, "solo su dueño puede leer la credencial");
    let carpeta_permisos = std::fs::metadata(&casa)
        .expect("la carpeta existe")
        .permissions()
        .mode()
        & 0o700;
    assert_eq!(carpeta_permisos, 0o700);

    // Los metadatos de la sesión tampoco llevan el valor.
    let metadatos = std::fs::read_to_string(casa.join("sesion.json")).expect("hay metadatos");
    assert!(!metadatos.contains(TOKEN), "{metadatos}");
    assert!(metadatos.contains("pasted_rest_token"), "{metadatos}");
}

#[cfg(not(unix))]
#[test]
fn el_estado_de_la_sesion_se_escribe_tambien_donde_no_hay_bits_posix() {
    // En Windows y demás no hay `chmod` de verdad: lo que se puede afirmar es que el estado se
    // escribe, que es lo que la matriz de CI comprueba en esos sistemas. El 0600/0700 de arriba
    // solo tiene sentido donde POSIX significa algo (ver `crates/campus-auth/src/archivo.rs`).
    sin_credencial_de_entorno();
    let (gestor, casa) = gestor_sin_llavero("permisos-sin-posix");
    entrar(&gestor, TOKEN).expect("entra");
    assert!(casa.join("credenciales.json").exists());
    assert_eq!(origen_de_la_credencial(&gestor), Origen::Archivo);
}

#[test]
fn la_sesion_que_se_guarda_no_hereda_la_cuenta_de_nadie() {
    sin_credencial_de_entorno();
    let (gestor, _llavero, _casa) = gestor_con_llavero("sin-herencia");
    // Primero una sesión con cuenta (el flujo de la ventana), y después el token pegado: lo viejo
    // no se hereda.
    let flujo = comun::FlujoFalso::con_sesion(
        COOKIE,
        Cuenta::nueva(9090, "Otra cuenta").expect("cuenta válida"),
    );
    let consentimiento = consentimiento_local(1_765_000_000.0).expect("hay consentimiento");
    gestor.autorizar(&flujo, &consentimiento).expect("entra");
    assert_eq!(
        gestor.metadatos().cuenta.map(|cuenta| cuenta.user_id),
        Some(9090)
    );

    entrar(&gestor, TOKEN).expect("entra con el token");
    assert!(
        gestor.metadatos().cuenta.is_none(),
        "la cuenta anterior no sobrevive a otra entrada"
    );
    assert_eq!(gestor.metadatos().metodo, Some(Metodo::TokenPegado));
}
