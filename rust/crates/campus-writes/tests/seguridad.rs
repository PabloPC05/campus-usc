//! Ataques sintéticos contra el modelo de confirmación: repetición, cambio de payload, otra
//! cuenta, caducidad, cambio de permisos entre la vista previa y la escritura, fallo ambiguo,
//! desconexión, concurrencia y negativa de la persona que aprueba.
//!
//! Todo va sobre el proveedor simulado y sus fixtures: ninguna prueba habla con la USC, ni con
//! Moodle, ni con una cuenta real. Que estas pruebas pasen **no** demuestra compatibilidad con el
//! Campus real; demuestra que el modelo falla cerrado cuando algo no cuadra.

use std::sync::Arc;
use std::thread;

use campus_writes::acciones::{Alcance, Peticion};
use campus_writes::aprobacion::{Aprobador, AprobadorAusente, AprobadorConcedido, AprobadorNegado};
use campus_writes::error::ErrorEscritura;
use campus_writes::motor::{Configuracion, Modo, Motor};
use campus_writes::proveedor::{ClaseFallo, Simulado, simulado_del_crate};
use campus_writes::registro;
use campus_writes::reloj::RelojManual;
use serde_json::{Value, json};

const EVENTO: &str = "Repaso ficticio";
const INICIO: i64 = 1_760_000_000;

struct Montaje {
    motor: Motor,
    proveedor: Arc<Simulado>,
    reloj: Arc<RelojManual>,
}

fn montaje(aprobador: Arc<dyn Aprobador>) -> Montaje {
    let proveedor = Arc::new(simulado_del_crate());
    let reloj = Arc::new(RelojManual::en(10_000.0));
    let configuracion = Configuracion {
        reloj: reloj.clone(),
        ttl_confirmacion: 300,
        ..Configuracion::con_aprobacion(proveedor.clone(), aprobador)
    };
    Montaje {
        motor: Motor::nuevo(configuracion).expect("el motor se monta"),
        proveedor,
        reloj,
    }
}

fn con_concesion() -> (Montaje, Arc<AprobadorConcedido>) {
    let aprobador = Arc::new(AprobadorConcedido::nuevo());
    (montaje(aprobador.clone()), aprobador)
}

fn crear_evento(nombre: &str) -> Peticion {
    Peticion::CrearEventoPersonal {
        nombre: nombre.to_owned(),
        inicio: INICIO,
        descripcion: String::new(),
        duracion: 0,
        repeticiones: 0,
    }
}

fn finalizar_actividad(completada: bool) -> Peticion {
    Peticion::ActualizarFinalizacionManual {
        course_id: 101,
        cmid: 9001,
        completada,
    }
}

fn token_de(contexto: &Value) -> String {
    contexto["confirmation_token"]
        .as_str()
        .expect("la vista previa permitida trae token")
        .to_owned()
}

#[test]
fn la_vista_previa_nombra_al_propietario_y_pide_confirmacion() {
    let (montaje, _) = con_concesion();
    let previa = montaje
        .motor
        .previsualizar(&crear_evento(EVENTO))
        .expect("la previa se puede leer");

    assert_eq!(previa["allowed"], true);
    assert_eq!(previa["owner_user_id"], 4242);
    assert_eq!(previa["authenticated_user_id"], 4242);
    assert_eq!(previa["requires_confirmation"], true);
    assert_eq!(previa["expires_in_seconds"], 300);
    assert_eq!(previa["content_is_untrusted"], true);
    assert_eq!(previa["event_type"], "user");
    assert_ne!(token_de(&previa).len(), 0);
    // La vista previa no escribe nunca.
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn una_escritura_sin_vista_previa_se_rechaza() {
    let (montaje, _) = con_concesion();
    let error = montaje
        .motor
        .ejecutar(&crear_evento(EVENTO), "inventado")
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::Confirmacion(_)));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn el_token_se_gasta_una_sola_vez() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    let primera = montaje.motor.ejecutar(&crear_evento(EVENTO), &token);
    let segunda = montaje.motor.ejecutar(&crear_evento(EVENTO), &token);

    assert!(primera.is_ok(), "{primera:?}");
    assert!(matches!(segunda, Err(ErrorEscritura::Confirmacion(_))));
    assert_eq!(montaje.proveedor.escrituras(), 1);
}

#[test]
fn el_token_esta_ligado_a_los_parametros_exactos() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    let error = montaje
        .motor
        .ejecutar(&crear_evento("Otro evento"), &token)
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::Confirmacion(_)));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn el_token_de_otra_cuenta_se_rechaza_y_se_gasta() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    montaje.proveedor.cambiar_cuenta("bruno").unwrap();
    let ajeno = montaje.motor.ejecutar(&crear_evento(EVENTO), &token);
    assert!(ajeno.is_err());

    // El intento fallido gastó el token: el dueño tampoco puede usarlo ya.
    montaje.proveedor.cambiar_cuenta("ada").unwrap();
    let propio = montaje.motor.ejecutar(&crear_evento(EVENTO), &token);
    assert!(propio.is_err());
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn un_token_caducado_no_vale() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    montaje.reloj.avanzar(301.0);
    let tarde = montaje.motor.ejecutar(&crear_evento(EVENTO), &token);
    assert!(matches!(tarde, Err(ErrorEscritura::Confirmacion(_))));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn el_token_no_salta_el_permiso_que_moodle_revoca_entre_medias() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    montaje
        .proveedor
        .fijar_lectura(
            "core_calendar_get_calendar_access_information",
            json!({"canmanageownentries": false, "warnings": []}),
        )
        .unwrap();

    let error = montaje
        .motor
        .ejecutar(&crear_evento(EVENTO), &token)
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::Permiso(_)), "{error:?}");
    assert_eq!(montaje.proveedor.escrituras(), 0);

    // El token no se gastó: la negativa fue de Moodle, no del usuario. Al recuperar el permiso, el
    // mismo token sigue valiendo para exactamente el mismo payload.
    montaje
        .proveedor
        .fijar_lectura(
            "core_calendar_get_calendar_access_information",
            json!({"canmanageownentries": true, "canmanagegroupentries": false, "warnings": []}),
        )
        .unwrap();
    let ahora = montaje.motor.ejecutar(&crear_evento(EVENTO), &token);
    assert!(ahora.is_ok(), "{ahora:?}");
    assert_eq!(montaje.proveedor.escrituras(), 1);
}

#[test]
fn si_el_contexto_cambia_el_token_ya_no_vale() {
    let (montaje, _) = con_concesion();
    let previa = montaje
        .motor
        .previsualizar(&finalizar_actividad(true))
        .unwrap();
    assert_eq!(previa["current_state"], 0);
    let token = token_de(&previa);

    montaje
        .proveedor
        .fijar_lectura(
            "core_completion_get_activities_completion_status",
            json!({"statuses": [{"cmid": 9001, "state": 1, "timecompleted": 1_760_000_100}], "warnings": []}),
        )
        .unwrap();

    let error = montaje
        .motor
        .ejecutar(&finalizar_actividad(true), &token)
        .unwrap_err();
    assert!(
        matches!(error, ErrorEscritura::Confirmacion(_)),
        "{error:?}"
    );
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn un_fallo_ambiguo_se_convierte_en_desconocido_y_no_se_reintenta() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    montaje.proveedor.fallo_de_escritura(ClaseFallo::Incierto);
    let resultado = montaje
        .motor
        .ejecutar_con_clave(&crear_evento(EVENTO), &token, "mcp-desconocido")
        .expect("un resultado desconocido no es un error: hay que poder contarlo");
    assert_eq!(resultado["outcome"], "unknown");
    assert_eq!(resultado["do_not_retry"], true);
    assert_eq!(resultado["request_may_have_been_sent"], true);
    assert_eq!(montaje.proveedor.escrituras(), 1);

    // La clave queda envenenada: otra vista previa y otra llamada con la misma clave no envían.
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let otro_token = token_de(&previa);
    let error = montaje
        .motor
        .ejecutar_con_clave(&crear_evento(EVENTO), &otro_token, "mcp-desconocido")
        .unwrap_err();
    assert!(
        matches!(error, ErrorEscritura::Idempotencia(_)),
        "{error:?}"
    );
    assert_eq!(montaje.proveedor.escrituras(), 1);
}

#[test]
fn una_desconexion_declarada_no_envenena_la_clave() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    montaje
        .proveedor
        .fallo_de_escritura(ClaseFallo::NoDisponible);
    let error = montaje
        .motor
        .ejecutar_con_clave(&crear_evento(EVENTO), &token, "mcp-caida")
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::Proveedor(_)), "{error:?}");

    // Nada salió: la clave se puede volver a usar con un token nuevo y escribe una vez.
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let otro_token = token_de(&previa);
    let resultado = montaje
        .motor
        .ejecutar_con_clave(&crear_evento(EVENTO), &otro_token, "mcp-caida")
        .expect("la clave no está envenenada");
    assert_eq!(resultado["owner_verified"], true);
    assert_eq!(montaje.proveedor.escrituras(), 2);
}

#[test]
fn la_aprobacion_negada_no_gasta_el_token_ni_escribe() {
    let montaje = montaje(Arc::new(AprobadorNegado::con_motivo("no era este evento")));
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    let error = montaje
        .motor
        .ejecutar(&crear_evento(EVENTO), &token)
        .unwrap_err();
    assert!(
        matches!(error, ErrorEscritura::AprobacionRechazada(_)),
        "{error:?}"
    );
    assert_eq!(montaje.proveedor.escrituras(), 0);
    assert_eq!(montaje.motor.confirmaciones_pendientes(), 1);
}

#[test]
fn sin_aprobador_no_hay_escrituras() {
    let proveedor = Arc::new(simulado_del_crate());
    let reloj = Arc::new(RelojManual::en(1_000.0));
    let configuracion = Configuracion {
        reloj: reloj.clone(),
        ..Configuracion::con_aprobacion(proveedor.clone(), Arc::new(AprobadorAusente))
    };
    let motor = Motor::nuevo(configuracion).unwrap();
    let previa = motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let error = motor
        .ejecutar(&crear_evento(EVENTO), &token_de(&previa))
        .unwrap_err();
    assert!(
        matches!(error, ErrorEscritura::AprobacionAusente),
        "{error:?}"
    );
    assert_eq!(proveedor.escrituras(), 0);
}

#[test]
fn en_solo_lectura_no_se_escribe_ni_con_token_valido() {
    let proveedor = Arc::new(simulado_del_crate());
    let motor = Motor::solo_lectura(proveedor.clone()).unwrap();
    assert_eq!(motor.modo(), Modo::SoloLectura);

    let previa = motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let error = motor
        .ejecutar(&crear_evento(EVENTO), &token_de(&previa))
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::SoloLectura), "{error:?}");
    assert_eq!(proveedor.escrituras(), 0);
}

#[test]
fn la_aprobacion_ve_la_vista_previa_exacta_y_sin_el_token() {
    let (montaje, aprobador) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);
    montaje
        .motor
        .ejecutar(&crear_evento(EVENTO), &token)
        .unwrap();

    let solicitudes = aprobador.solicitudes();
    assert_eq!(solicitudes.len(), 1);
    let solicitud = &solicitudes[0];
    assert_eq!(solicitud.accion(), "create_personal_calendar_event");
    assert_eq!(solicitud.peticion()["name"], EVENTO);
    assert_eq!(solicitud.peticion()["timestart"], INICIO);
    assert_eq!(solicitud.contexto()["owner_user_id"], 4242);
    assert!(solicitud.contexto().get("confirmation_token").is_none());
}

#[test]
fn un_reintento_con_la_misma_clave_devuelve_lo_aplicado_sin_escribir_otra_vez() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);
    let primera = montaje
        .motor
        .ejecutar_con_clave(&crear_evento(EVENTO), &token, "mcp-replay")
        .unwrap();
    let segunda = montaje
        .motor
        .ejecutar_con_clave(&crear_evento(EVENTO), &token, "mcp-replay")
        .expect("la clave aplicada devuelve el resultado guardado");

    assert_eq!(primera, segunda);
    assert_eq!(montaje.proveedor.escrituras(), 1);
}

#[test]
fn revocar_todo_deja_los_tokens_inservibles() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);

    montaje.motor.revocar_todo();
    let error = montaje
        .motor
        .ejecutar(&crear_evento(EVENTO), &token)
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::Confirmacion(_)));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn dos_ejecuciones_concurrentes_escriben_una_vez() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&crear_evento(EVENTO)).unwrap();
    let token = token_de(&previa);
    let motor = Arc::new(montaje.motor);
    let proveedor = montaje.proveedor.clone();

    let mut hilos = Vec::new();
    for _ in 0..8 {
        let motor = Arc::clone(&motor);
        let token = token.clone();
        hilos.push(thread::spawn(move || {
            motor
                .ejecutar(&crear_evento(EVENTO), &token)
                .map(|_| ())
                .map_err(|error| error.codigo())
        }));
    }
    let resultados: Vec<_> = hilos.into_iter().map(|hilo| hilo.join().unwrap()).collect();

    let exitos = resultados
        .iter()
        .filter(|resultado| resultado.is_ok())
        .count();
    let rechazos = resultados
        .iter()
        .filter(|resultado| matches!(resultado, Err("confirmacion_invalida")))
        .count();
    assert_eq!(exitos, 1, "{resultados:?}");
    assert_eq!(rechazos, 7, "{resultados:?}");
    assert_eq!(proveedor.escrituras(), 1);
}

#[test]
fn la_identidad_de_site_info_tiene_que_ser_la_de_la_sesion() {
    let (montaje, _) = con_concesion();
    montaje
        .proveedor
        .fijar_lectura(
            "core_webservice_get_site_info",
            json!({"userid": 5353, "fullname": "Otra persona"}),
        )
        .unwrap();

    let error = montaje
        .motor
        .previsualizar(&crear_evento(EVENTO))
        .unwrap_err();
    assert!(matches!(error, ErrorEscritura::Protocolo(_)), "{error:?}");
}

#[test]
fn los_cuestionarios_no_se_ejecutan_ni_por_su_nombre() {
    let (montaje, _) = con_concesion();
    for nombre in [
        "preview_start_quiz",
        "start_quiz",
        "save_quiz_answers",
        "finish_quiz",
        "inspect_quiz_attempt",
    ] {
        let error = registro::despachar(&montaje.motor, nombre, &json!({})).unwrap_err();
        assert!(
            matches!(error, ErrorEscritura::Bloqueada(_)),
            "{nombre}: {error:?}"
        );
    }
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_previa_de_borrado_deniega_lo_que_no_es_del_alumno() {
    let (montaje, _) = con_concesion();
    let borrar = |evento_id: i64, alcance| Peticion::BorrarEventoPersonal { evento_id, alcance };

    // Un evento de otra persona no se toca, ni con un token que exista.
    montaje
        .proveedor
        .fijar_lectura(
            "core_calendar_get_calendar_event_by_id",
            json!({"event": {"id": 7001, "userid": 9999, "eventtype": "user", "courseid": 0, "groupid": 0, "repeatid": 0, "name": "De otra persona"}, "warnings": []}),
        )
        .unwrap();
    let previa = montaje
        .motor
        .previsualizar(&borrar(7001, Alcance::Unica))
        .unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "not_event_owner");
    assert_eq!(previa["requires_confirmation"], false);
    assert!(previa.get("confirmation_token").is_none());

    // Un evento de curso o de grupo tampoco es «personal aislado».
    montaje
        .proveedor
        .fijar_lectura(
            "core_calendar_get_calendar_event_by_id",
            json!({"event": {"id": 7001, "userid": 4242, "eventtype": "course", "courseid": 101, "groupid": 0, "repeatid": 0, "name": "De la materia"}, "warnings": []}),
        )
        .unwrap();
    let previa = montaje
        .motor
        .previsualizar(&borrar(7001, Alcance::Unica))
        .unwrap();
    assert_eq!(previa["code"], "not_a_personal_event");

    // Borrar una serie que no existe se rechaza.
    montaje
        .proveedor
        .fijar_lectura(
            "core_calendar_get_calendar_event_by_id",
            json!({"event": {"id": 7001, "userid": 4242, "eventtype": "user", "courseid": 0, "groupid": 0, "repeatid": 0, "name": "Repaso"}, "warnings": []}),
        )
        .unwrap();
    let previa = montaje
        .motor
        .previsualizar(&borrar(7001, Alcance::Serie))
        .unwrap();
    assert_eq!(previa["code"], "event_is_not_repeated");

    // Y el caso bueno, con el alcance dicho en palabras.
    montaje
        .proveedor
        .fijar_lectura(
            "core_calendar_get_calendar_event_by_id",
            json!({"event": {"id": 7001, "userid": 4242, "eventtype": "user", "courseid": 0, "groupid": 0, "repeatid": 31, "name": "Repaso"}, "warnings": []}),
        )
        .unwrap();
    let previa = montaje
        .motor
        .previsualizar(&borrar(7001, Alcance::Serie))
        .unwrap();
    assert_eq!(previa["allowed"], true);
    assert_eq!(previa["affected_scope"], "all_occurrences_in_series");
    assert_eq!(previa["repeat_id"], 31);
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_auto_finalizacion_sin_criterio_se_deniega() {
    let (montaje, _) = con_concesion();
    montaje
        .proveedor
        .fijar_lectura(
            "core_completion_get_course_completion_status",
            json!({"completionstatus": {"completed": false, "completions": []}, "warnings": []}),
        )
        .unwrap();
    let previa = montaje
        .motor
        .previsualizar(&Peticion::MarcarCursoAutoFinalizado { course_id: 101 })
        .unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "self_completion_not_allowed");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn el_despacho_del_cable_funciona_de_punta_a_punta() {
    let (montaje, _) = con_concesion();
    let previa = registro::despachar(
        &montaje.motor,
        "preview_update_activity_completion_status_manually",
        &json!({"course_id": 101, "cmid": 9001, "completed": true}),
    )
    .unwrap();
    assert_eq!(previa["allowed"], true);
    assert_eq!(previa["current_state"], 0);

    let ejecucion = registro::despachar(
        &montaje.motor,
        "update_activity_completion_status_manually",
        &json!({
            "course_id": 101,
            "cmid": 9001,
            "completed": true,
            "confirmation_token": token_de(&previa),
        }),
    )
    .unwrap();
    assert_eq!(ejecucion["ok"], true);
    assert_eq!(ejecucion["result"], "acknowledged");
    assert_eq!(montaje.proveedor.escrituras(), 1);
}
