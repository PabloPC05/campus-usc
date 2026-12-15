//! El transporte sintético: estado de sesión y fidelidad del timeline.
//!
//! Dos cosas que el piloto no sabía hacer y que la auditoría independiente midió:
//!
//! * **fallar cerrado**, porque el sintético estaba siempre autenticado y el camino de error
//!   de sesión no existía;
//! * **heredar el orden de Moodle** en el timeline, porque `events.json` estaba escrito en el
//!   orden en que se le ocurrió a quien lo escribió y la paginación por `aftereventid` supone
//!   ids crecientes en el tiempo.
//!
//! Estas pruebas no tocan la red: el sintético lleva los payloads compilados dentro.

use campus_auth::sintetico::{Credencial, Sintetico};
use campus_auth::{TransporteCampus, TransporteError};
use serde_json::{Value, json};

const SIN_SESION: &str = "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.";
const CADUCADA: &str = "La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de \
                        nuevo `mcp-usc login` o configura un token válido.";

fn invocar_timeline(transporte: &Sintetico, argumentos: &Value) -> Vec<Value> {
    transporte
        .invocar("core_calendar_get_action_events_by_timesort", argumentos)
        .expect("el timeline del sintético contesta")["events"]
        .as_array()
        .expect("la respuesta trae eventos")
        .clone()
}

#[test]
fn sin_credencial_no_se_sirven_datos_y_se_dice_por_que() {
    let transporte = Sintetico::con_credencial(Credencial::Ausente);
    let identidad = transporte
        .identidad()
        .expect_err("sin sesión no hay identidad");
    assert!(matches!(identidad, TransporteError::SinSesion));
    assert_eq!(identidad.to_string(), SIN_SESION);
    let lectura = transporte
        .invocar(
            "gradereport_overview_get_course_grades",
            &json!({"userid": 4242}),
        )
        .expect_err("sin sesión no se lee nada");
    assert_eq!(lectura.to_string(), SIN_SESION);
    assert!(matches!(lectura, TransporteError::SinSesion));
}

#[test]
fn una_credencial_rechazada_no_se_confunde_con_no_tener_sesion() {
    // Son dos condiciones distintas y el mensaje tiene que distinguirlas: quien las lea tiene
    // que saber si volver a entrar cambia algo o no.
    let transporte = Sintetico::con_credencial(Credencial::Rechazada);
    let identidad = transporte.identidad().expect_err("la credencial no vale");
    assert!(matches!(identidad, TransporteError::CredencialRechazada));
    assert_eq!(identidad.to_string(), CADUCADA);
    let lectura = transporte
        .invocar("core_webservice_get_site_info", &json!({}))
        .expect_err("la credencial no vale para leer");
    assert_eq!(lectura.to_string(), CADUCADA);
}

#[test]
fn con_credencial_valida_se_contesta_lo_mismo_que_antes() {
    let transporte = Sintetico::nuevo();
    assert_eq!(
        transporte.identidad().map(|quien| quien.user_id),
        Ok(campus_auth::sintetico::USER_ID)
    );
    let cursos = transporte
        .invocar(
            "core_course_get_enrolled_courses_by_timeline_classification",
            &json!({"classification": "inprogress"}),
        )
        .expect("contesta");
    assert_eq!(cursos["courses"].as_array().map(Vec::len), Some(3));
}

#[test]
fn el_timeline_viene_ordenado_por_timesort_como_lo_manda_moodle() {
    let transporte = Sintetico::nuevo();
    let eventos = invocar_timeline(
        &transporte,
        &json!({"timesortfrom": 0, "timesortto": i64::MAX, "aftereventid": 0, "limitnum": 50}),
    );
    assert!(eventos.len() >= 4, "el fixture tiene un timeline que mirar");
    let ordenes: Vec<i64> = eventos
        .iter()
        .map(|evento| {
            evento["timesort"]
                .as_i64()
                .expect("cada evento trae timesort")
        })
        .collect();
    let mut ordenados = ordenes.clone();
    ordenados.sort_unstable();
    assert_eq!(
        ordenes, ordenados,
        "Moodle devuelve el timeline por timesort; el fixture no puede heredar otro orden"
    );
}

#[test]
fn paginar_por_aftereventid_avanza_en_el_tiempo() {
    // Con el fixture desordenado esto no probaba nada: `aftereventid` descarta por id, y un
    // id alto al principio se lleva por delante todo lo que venga detrás.
    let transporte = Sintetico::nuevo();
    let todos = invocar_timeline(
        &transporte,
        &json!({"timesortfrom": 0, "timesortto": i64::MAX, "aftereventid": 0, "limitnum": 50}),
    );
    let primero = todos.first().expect("hay eventos")["id"]
        .as_i64()
        .expect("id numérico");
    let siguientes = invocar_timeline(
        &transporte,
        &json!({"timesortfrom": 0, "timesortto": i64::MAX, "aftereventid": primero, "limitnum": 50}),
    );
    assert_eq!(
        siguientes.len(),
        todos.len() - 1,
        "después del primero quedan todos los demás"
    );
    let ultimo_orden = todos[0]["timesort"].as_i64().expect("timesort");
    for evento in &siguientes {
        let id = evento["id"].as_i64().expect("id");
        assert!(id > primero, "la página siguiente no repite el último id");
        assert!(
            evento["timesort"].as_i64().expect("timesort") >= ultimo_orden,
            "la página siguiente no vuelve atrás en el tiempo"
        );
    }
}
