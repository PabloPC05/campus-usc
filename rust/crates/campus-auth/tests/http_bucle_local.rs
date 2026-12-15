//! El transporte HTTP contra un Moodle ficticio en `127.0.0.1`.
//!
//! Qué se comprueba, y por qué cada cosa:
//!
//! - **La forma de la petición**: método, ruta, formulario aplanado con corchetes, `wstoken`,
//!   `wsfunction` y `moodlewsrestformat`. Es lo que hace el oráculo y es lo único que un Moodle de
//!   verdad aceptaría.
//! - **El modo sesión**: `lib/ajax/service.php` con `sesskey` en la consulta, cookie de Moodle y
//!   `X-Requested-With`, que es el camino cuando el webservice REST no está habilitado.
//! - **Los errores**: cada familia con el texto del oráculo, incluida la sesión caducada por una
//!   redirección al login o por una página de login con `200`.
//! - **Los topes**: un cuerpo que pasa del límite se corta al leer, también cuando el servidor no
//!   declara `Content-Length` (que es el caso en el que un `len()` ingenuo no protege de nada).
//! - **La espera**: `Retry-After` se respeta una vez y no se obedece a ciegas.
//! - **La redacción**: el mensaje de un fallo no puede llevar el token.
//!
//! Nada de esto toca la USC: el servidor es local, el token es inventado y no hay ni una petición
//! saliente.

mod soporte;

use std::sync::Arc;

use campus_auth::credencial::{CredencialFija, FuenteDeCredencial, SinCredencial};
use campus_auth::http::cliente::Configuracion;
use campus_auth::http::{ClienteHttp, PoliticaDestinos, TransporteHttp};
use campus_auth::{TransporteCampus, TransporteError};
use serde_json::{Value, json};
use soporte::servidor::{MoodleFicticio, Respuesta};

const TOKEN: &str = "token-de-prueba-0123456789";
const SESSKEY: &str = "sesskey-de-prueba";

fn sitio() -> Respuesta {
    Respuesta::json(
        json!({
            "sitename": "Campus Virtual <b>USC</b>",
            "username": "alumno.sintetico",
            "fullname": "Alumno Sintético",
            "userid": 4242,
            "functions": [{"name": "core_webservice_get_site_info"}],
            "release": "4.5",
        })
        .to_string(),
    )
}

fn cliente(servidor: &MoodleFicticio, fuente: Arc<dyn FuenteDeCredencial>) -> ClienteHttp {
    cliente_con(servidor, fuente, Configuracion::de_pruebas(1_048_576))
}

fn cliente_con(
    servidor: &MoodleFicticio,
    fuente: Arc<dyn FuenteDeCredencial>,
    config: Configuracion,
) -> ClienteHttp {
    ClienteHttp::nuevo(
        &servidor.base(),
        PoliticaDestinos::bucle_local_de_pruebas(),
        fuente,
        config,
    )
    .expect("el cliente de pruebas se construye")
}

fn token() -> Arc<dyn FuenteDeCredencial> {
    Arc::new(CredencialFija::con_token(TOKEN))
}

fn sesion() -> Arc<dyn FuenteDeCredencial> {
    Arc::new(CredencialFija::con_sesion(
        "MoodleSession=cookie-de-prueba",
        SESSKEY,
        4242,
    ))
}

#[tokio::test]
async fn el_rest_manda_el_formulario_que_espera_moodle() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(
        json!({"courses": [{"id": 9}]}).to_string(),
    )]);
    let cliente = cliente(&servidor, token());
    let resultado = cliente
        .invocar(
            "core_course_get_enrolled_courses_by_timeline_classification",
            &json!({"classification": "inprogress", "limit": 0}),
        )
        .await
        .expect("el Campus ficticio contesta");
    assert_eq!(resultado, json!({"courses": [{"id": 9}]}));

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 1);
    let peticion = &peticiones[0];
    assert_eq!(peticion.metodo, "POST");
    assert_eq!(peticion.ruta(), "/webservice/rest/server.php");
    assert_eq!(peticion.cabecera("accept"), Some("application/json"));
    assert!(
        peticion
            .cuerpo
            .contains("wstoken=token-de-prueba-0123456789")
    );
    assert!(
        peticion
            .cuerpo
            .contains("wsfunction=core_course_get_enrolled_courses_by_timeline_classification")
    );
    assert!(peticion.cuerpo.contains("moodlewsrestformat=json"));
    assert!(peticion.cuerpo.contains("classification=inprogress"));
}

#[tokio::test]
async fn los_argumentos_anidados_van_con_corchetes() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json("[]")]);
    let cliente = cliente(&servidor, token());
    cliente
        .invocar(
            "core_enrol_get_enrolled_users",
            &json!({
                "courseid": 9,
                "options": [{"name": "limitfrom", "value": 0}],
            }),
        )
        .await
        .expect("contestación válida");
    let cuerpo = servidor.peticiones()[0].cuerpo.clone();
    assert!(cuerpo.contains("courseid=9"), "{cuerpo}");
    assert!(
        cuerpo.contains("options%5B0%5D%5Bname%5D=limitfrom"),
        "{cuerpo}"
    );
}

#[tokio::test]
async fn un_error_de_moodle_se_traduce_a_la_familia_del_oraculo() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(
        json!({"errorcode": "invalidtoken", "message": "Invalid token"}).to_string(),
    )]);
    let cliente = cliente(&servidor, token());
    let error = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect_err("un token inválido no es una lectura");
    assert_eq!(
        error.to_string(),
        "La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de nuevo \
         `mcp-usc login` o configura un token válido."
    );
    assert!(!error.to_string().contains(TOKEN));
}

#[tokio::test]
async fn una_funcion_no_expuesta_lo_dice_con_su_nombre() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(
        json!({"errorcode": "wsfunctionnotavailable"}).to_string(),
    )]);
    let cliente = cliente(&servidor, token());
    let error = cliente
        .invocar("mod_assign_get_assignments", &json!({}))
        .await
        .expect_err("la función no está disponible");
    assert_eq!(
        error.to_string(),
        "La función de Moodle mod_assign_get_assignments no está disponible para esta cuenta o \
         servidor."
    );
}

#[tokio::test]
async fn un_codigo_http_raro_no_se_confunde_con_un_token_caducado() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::estado(500)]);
    let cliente = cliente(&servidor, token());
    let error = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect_err("500 no es un token inválido");
    assert_eq!(error, TransporteError::Http { estado: 500 });
}

#[tokio::test]
async fn una_redireccion_es_una_credencial_rechazada_y_no_se_sigue() {
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(302).con("Location", "/login/index.php"),
    ]);
    let cliente = cliente(&servidor, token());
    let error = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect_err("una redirección no es una respuesta");
    assert_eq!(error, TransporteError::CredencialRechazada);
    assert_eq!(servidor.peticiones().len(), 1);
}

#[tokio::test]
async fn el_cuerpo_se_corta_al_leer_aunque_no_haya_content_length() {
    let grande = "x".repeat(4_096);
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(grande).sin_longitud()]);
    let cliente = cliente_con(&servidor, token(), Configuracion::de_pruebas(1_024));
    let error = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect_err("el cuerpo pasa del tope");
    assert_eq!(error, TransporteError::RespuestaDemasiadoGrande);
}

#[tokio::test]
async fn se_reintenta_una_vez_cuando_el_servidor_pide_esperar() {
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(503).con("Retry-After", "0"),
        Respuesta::json(json!({"ok": true}).to_string()),
    ]);
    let cliente = cliente(&servidor, token());
    let resultado = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect("el segundo intento contesta");
    assert_eq!(resultado, json!({"ok": true}));
    assert_eq!(servidor.peticiones().len(), 2);
}

#[tokio::test]
async fn sin_retry_after_no_se_reintenta_nada() {
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(503),
        Respuesta::json(json!({"ok": true}).to_string()),
    ]);
    let cliente = cliente(&servidor, token());
    let error = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect_err("sin instrucción no se repite");
    assert_eq!(error, TransporteError::Http { estado: 503 });
    assert_eq!(servidor.peticiones().len(), 1);
}

#[tokio::test]
async fn el_modo_sesion_habla_ajax_con_sesskey_cookie_y_cabecera() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(
        json!([{"error": false, "data": {"badges": []}}]).to_string(),
    )]);
    let cliente = cliente(&servidor, sesion());
    let resultado = cliente
        .invocar("core_badges_get_user_badges", &json!({"userid": 4242}))
        .await
        .expect("el AJAX contesta");
    assert_eq!(resultado, json!({"badges": []}));

    let peticiones = servidor.peticiones();
    let peticion = &peticiones[0];
    assert_eq!(peticion.ruta(), "/lib/ajax/service.php");
    assert!(peticion.objetivo.contains("sesskey=sesskey-de-prueba"));
    assert!(
        peticion
            .objetivo
            .contains("info=core_badges_get_user_badges")
    );
    assert_eq!(
        peticion.cabecera("cookie"),
        Some("MoodleSession=cookie-de-prueba")
    );
    assert_eq!(
        peticion.cabecera("x-requested-with"),
        Some("XMLHttpRequest")
    );
    let cuerpo: Value = serde_json::from_str(&peticion.cuerpo).expect("cuerpo JSON");
    assert_eq!(
        cuerpo[0]["methodname"],
        json!("core_badges_get_user_badges")
    );
    assert_eq!(cuerpo[0]["index"], json!(0));
    assert_eq!(cuerpo[0]["args"]["userid"], json!(4242));
}

#[tokio::test]
async fn la_identidad_de_la_sesion_no_gasta_peticiones() {
    let servidor = MoodleFicticio::arrancar(vec![]);
    let cliente = cliente(&servidor, sesion());
    let identidad = cliente.identidad().await.expect("la sesión trae su userid");
    assert_eq!(identidad.user_id, 4242);
    assert_eq!(servidor.peticiones().len(), 0);
}

#[tokio::test]
async fn la_pagina_de_login_con_200_tambien_es_una_sesion_caducada() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::html(
        "<html><body><form action=\"/login/index.php\"><input name=\"logintoken\"></form></body></html>",
    )]);
    let cliente = cliente(&servidor, sesion());
    let error = cliente
        .invocar("core_badges_get_user_badges", &json!({}))
        .await
        .expect_err("una página de login no es una respuesta AJAX");
    assert_eq!(error, TransporteError::SesionCaducada);
}

#[tokio::test]
async fn el_lote_reparte_un_resultado_por_llamada() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(
        json!([
            {"error": false, "data": {"a": 1}},
            {"error": true, "exception": {"errorcode": "invalidparameter", "message": "no"}},
        ])
        .to_string(),
    )]);
    let cliente = cliente(&servidor, sesion());
    let lote = cliente
        .invocar_lote("core_badges_get_user_badges", &[json!({}), json!({})])
        .await
        .expect("el sobre llega");
    assert_eq!(lote.len(), 2);
    assert_eq!(lote[0].as_ref().expect("primera va bien"), &json!({"a": 1}));
    assert_eq!(
        lote[1].as_ref().expect_err("la segunda falla").to_string(),
        "Moodle rechazó la operación core_badges_get_user_badges (invalidparameter)."
    );
    assert_eq!(servidor.peticiones().len(), 1);
}

#[tokio::test]
async fn la_identidad_se_pide_una_vez_y_se_reutiliza() {
    let servidor = MoodleFicticio::arrancar(vec![sitio()]);
    let cliente = cliente(&servidor, token());
    assert_eq!(
        cliente.identidad().await.expect("hay identidad").user_id,
        4242
    );
    assert_eq!(
        cliente.identidad().await.expect("sigue habiendo").user_id,
        4242
    );
    assert_eq!(servidor.peticiones().len(), 1);
}

#[tokio::test]
async fn sin_credencial_el_transporte_contesta_como_el_oraculo_sin_sesion() {
    let servidor = MoodleFicticio::arrancar(vec![]);
    let cliente = cliente(&servidor, Arc::new(SinCredencial));
    let error = cliente
        .invocar("core_course_get_contents", &json!({}))
        .await
        .expect_err("no hay sesión");
    assert_eq!(
        error.to_string(),
        "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`."
    );
    assert_eq!(servidor.peticiones().len(), 0);
}

#[tokio::test]
async fn el_estado_devuelve_los_nombres_en_texto_plano() {
    let servidor = MoodleFicticio::arrancar(vec![sitio()]);
    let cliente = cliente(&servidor, token());
    let estado = cliente.estado(false).await.expect("el estado llega");
    assert_eq!(estado["authenticated"], json!(true));
    assert_eq!(estado["method"], json!("moodle_webservice"));
    assert_eq!(estado["site_name"], json!("Campus Virtual USC"));
    assert_eq!(estado["user_name"], json!("Alumno Sintético"));
    assert_eq!(estado["user_id"], json!(4242));
}

#[test]
fn el_transporte_sincrono_atiende_desde_dentro_de_tokio() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::json(json!({"ok": true}).to_string())]);
    let cliente = Arc::new(cliente(&servidor, token()));
    let transporte = TransporteHttp::nuevo(cliente).expect("el hilo del transporte arranca");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime de prueba");
    let resultado = runtime.block_on(async move {
        // Una tarea `tokio` llamando a la cara síncrona: no puede reventar con «runtime dentro
        // de runtime», que es exactamente lo que este adaptador evita.
        tokio::task::spawn_blocking(move || {
            transporte.invocar("core_course_get_contents", &json!({}))
        })
        .await
        .expect("la tarea no entra en pánico")
    });
    assert_eq!(resultado.expect("contesta"), json!({"ok": true}));
}

#[test]
fn una_url_fuera_de_la_politica_no_construye_un_cliente() {
    let error = ClienteHttp::nuevo(
        "https://ejemplo.example",
        PoliticaDestinos::campus_usc(),
        token(),
        Configuracion::de_pruebas(1_024),
    )
    .expect_err("un host ajeno no es el Campus");
    assert_eq!(error, TransporteError::DestinoNoPermitido);
}

#[test]
fn el_mensaje_de_un_fallo_de_red_no_lleva_el_token() {
    // Sin servidor: el puerto está cerrado y `reqwest` falla al conectar.
    let cliente = ClienteHttp::nuevo(
        "http://127.0.0.1:1",
        PoliticaDestinos::bucle_local_de_pruebas(),
        token(),
        Configuracion::de_pruebas(1_024),
    )
    .expect("cliente construido");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime de prueba");
    let error = runtime
        .block_on(cliente.invocar("core_course_get_contents", &json!({})))
        .expect_err("no hay servidor");
    assert_eq!(error, TransporteError::Red);
    assert!(!error.to_string().contains(TOKEN));
}

/// El payload sintético de las tareas, el mismo que usa el dorado del oráculo.
fn tareas_fixture() -> String {
    let ruta = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/moodle/mod_assign_get_assignments.json");
    std::fs::read_to_string(&ruta).expect("el fixture de tareas existe")
}

#[tokio::test]
async fn una_lectura_p1_atraviesa_el_transporte_y_coincide_con_el_dorado() {
    // El camino completo: formulario REST → JSON de Moodle → dominio → herramienta. El valor que
    // sale tiene que ser el que el oráculo Python devolvió para el mismo payload.
    let dorado: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/golden/p1_cases.json"),
        )
        .expect("el dorado existe"),
    )
    .expect("el dorado es JSON");
    let esperado = dorado["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .find(|caso| caso["nombre"] == json!("tareas"))
        .map(|caso| caso["valor"].clone())
        .expect("el dorado tiene el caso de tareas");

    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::json(tareas_fixture()),
        Respuesta::json(json!({"userid": 4242, "functions": []}).to_string()),
    ]);
    let cliente = Arc::new(cliente(&servidor, token()));
    let transporte = TransporteHttp::nuevo(cliente).expect("el transporte arranca");
    let valor = campus_auth::lecturas::tareas(&transporte, None).expect("las tareas llegan");
    assert_eq!(valor, esperado);

    // Y la petición que salió es la del oráculo: `mod_assign_get_assignments` por formulario.
    // Sin cursos, `courseids` va vacío y no se manda —igual que el aplanado de Python, que no
    // escribe una clave por una lista vacía—.
    let peticiones = servidor.peticiones();
    assert_eq!(peticiones[0].ruta(), "/webservice/rest/server.php");
    assert!(
        peticiones[0]
            .cuerpo
            .contains("wsfunction=mod_assign_get_assignments")
    );
    assert!(!peticiones[0].cuerpo.contains("courseids"));
}

#[tokio::test]
async fn una_lectura_p1_funciona_tambien_por_ajax_con_sesion() {
    // Sin token oficial: el camino es `lib/ajax/service.php`, con la sesión y su `sesskey`.
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::json(
            json!([{"error": false, "data": {"preferences": [{"name": "a", "value": "1"}]}}])
                .to_string(),
        ),
        Respuesta::json(json!({"userid": 4242, "functions": []}).to_string()),
    ]);
    let cliente = Arc::new(cliente(&servidor, sesion()));
    let transporte = TransporteHttp::nuevo(cliente).expect("el transporte arranca");
    let valor = campus_auth::lecturas::call_student_read(
        &transporte,
        "core_user_get_user_preferences",
        &json!({"userid": 4242}),
    )
    .expect("la lectura genérica pasa");
    assert_eq!(valor["result"]["preferences"][0]["name"], json!("a"));
    let peticiones = servidor.peticiones();
    assert_eq!(peticiones[0].ruta(), "/lib/ajax/service.php");
}
