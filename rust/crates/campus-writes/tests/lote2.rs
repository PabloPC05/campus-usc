//! Ataques sintéticos contra el lote 2 y contra la validación real.
//!
//! Todo va sobre el Campus simulado y una fuente de contenido en memoria: ninguna prueba habla con
//! la USC, ni con Moodle, ni con un fichero del disco. Que estas pruebas pasen **no** demuestra
//! compatibilidad con el Campus real; demuestra que el modelo falla cerrado cuando algo no cuadra.
//!
//! Lo que se ataca aquí:
//!
//! - la discusión de foro (audiencia, permiso, cuerpo escapado, una sola escritura);
//! - el mensaje directo (destinatario verificado, caducidad, texto ligado al token);
//! - la entrega de archivos (digestos aprobados, bytes que cambian entre medias, nada se envía);
//! - el envío a calificación (declaración explícita, nada de reenvíos);
//! - la allowlist de 2025/2026 (curso desconocido, otro curso académico, acciones prohibidas,
//!   entrega que no es nueva y aprobación que no concede nada por su cuenta).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use campus_writes::acciones::{FalloEjecucion, Peticion};
use campus_writes::adjuntos::FuenteContenido;
use campus_writes::aprobacion::{
    Aprobador, AprobadorAusente, AprobadorConcedido, Decision, SolicitudAprobacion,
};
use campus_writes::digesto::sha256_hex;
use campus_writes::error::ErrorEscritura;
use campus_writes::motor::{Configuracion, Modo, Motor};
use campus_writes::proveedor::{ClaseFallo, Simulado, simulado_del_crate};
use campus_writes::registro;
use campus_writes::reloj::RelojManual;
use campus_writes::validacion::{AmbitoValidacion, CursoAutorizado};
use serde_json::{Value, json};

const ARCHIVO: &str = "test-entrega.txt";
const CONTENIDO: &[u8] = b"Archivo de prueba sin datos reales.\n";

/// Una fuente de contenido en memoria, que el test puede cambiar entre la previa y la escritura.
#[derive(Debug, Default)]
struct FuenteDePrueba {
    ficheros: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl FuenteDePrueba {
    fn con(ficheros: &[(&str, &[u8])]) -> Self {
        let mut mapa = BTreeMap::new();
        for (nombre, contenido) in ficheros {
            mapa.insert((*nombre).to_owned(), contenido.to_vec());
        }
        Self {
            ficheros: Mutex::new(mapa),
        }
    }

    fn cambiar(&self, nombre: &str, contenido: &[u8]) {
        self.ficheros
            .lock()
            .expect("la fuente no se envenena")
            .insert(nombre.to_owned(), contenido.to_vec());
    }
}

impl FuenteContenido for FuenteDePrueba {
    fn leer(&self, nombre: &str) -> Result<Vec<u8>, ErrorEscritura> {
        self.ficheros
            .lock()
            .expect("la fuente no se envenena")
            .get(nombre)
            .cloned()
            .ok_or_else(|| ErrorEscritura::Peticion("archivo de prueba inexistente".to_owned()))
    }
}

struct Montaje {
    motor: Motor,
    proveedor: Arc<Simulado>,
    reloj: Arc<RelojManual>,
    fuente: Arc<FuenteDePrueba>,
}

fn montaje(aprobador: Arc<dyn Aprobador>) -> Montaje {
    let proveedor = Arc::new(simulado_del_crate());
    let reloj = Arc::new(RelojManual::en(10_000.0));
    let fuente = Arc::new(FuenteDePrueba::con(&[(ARCHIVO, CONTENIDO)]));
    let configuracion = Configuracion {
        reloj: reloj.clone(),
        contenido: fuente.clone(),
        ..Configuracion::con_aprobacion(proveedor.clone(), aprobador)
    };
    Montaje {
        motor: Motor::nuevo(configuracion).expect("el motor se monta"),
        proveedor,
        reloj,
        fuente,
    }
}

fn con_concesion() -> (Montaje, Arc<AprobadorConcedido>) {
    let aprobador = Arc::new(AprobadorConcedido::nuevo());
    (montaje(aprobador.clone()), aprobador)
}

fn en_validacion(ambito: Vec<CursoAutorizado>, aprobador: Arc<dyn Aprobador>) -> Montaje {
    let proveedor = Arc::new(simulado_del_crate());
    let reloj = Arc::new(RelojManual::en(10_000.0));
    let fuente = Arc::new(FuenteDePrueba::con(&[(ARCHIVO, CONTENIDO)]));
    let ambito = AmbitoValidacion::nuevo(ambito).expect("la allowlist se cierra");
    let configuracion = Configuracion {
        reloj: reloj.clone(),
        contenido: fuente.clone(),
        ..Configuracion::en_validacion(proveedor.clone(), aprobador, ambito)
    };
    Montaje {
        motor: Motor::nuevo(configuracion).expect("el motor se monta"),
        proveedor,
        reloj,
        fuente,
    }
}

fn curso_autorizado(nombre: &str) -> CursoAutorizado {
    CursoAutorizado::nuevo(101, nombre, "2025/2026").expect("el curso es 2025/2026")
}

fn token_de(contexto: &Value) -> String {
    contexto["confirmation_token"]
        .as_str()
        .expect("la vista previa permitida trae token")
        .to_owned()
}

fn discusion() -> Peticion {
    Peticion::CrearDiscusionForo {
        course_id: 101,
        forum_id: 301,
        asunto: "Asunto ficticio".to_owned(),
        mensaje: "uno\ndos <b>".to_owned(),
        grupo_id: 0,
    }
}

fn mensaje(texto: &str) -> Peticion {
    Peticion::EnviarMensaje {
        destinatario: 4242,
        texto: texto.to_owned(),
    }
}

fn archivos() -> Peticion {
    Peticion::ReemplazarArchivosEntrega {
        cmid: 9001,
        assignment_id: Some(501),
        archivos: vec![ARCHIVO.to_owned()],
    }
}

fn envio(acepta: bool) -> Peticion {
    Peticion::EnviarTareaACalificacion {
        cmid: 9001,
        assignment_id: None,
        acepta_declaracion: acepta,
    }
}

#[test]
fn el_foro_resuelve_la_audiencia_y_no_publica_en_la_vista_previa() {
    let (montaje, _) = con_concesion();
    let previa = montaje
        .motor
        .previsualizar(&discusion())
        .expect("la previa se puede leer");

    assert_eq!(previa["allowed"], true);
    assert_eq!(previa["audience"]["scope"], "course");
    assert_eq!(previa["resolved_group_id"], 0);
    assert_eq!(previa["forum_name"], "Foro ficticio");
    assert_eq!(previa["may_notify_subscribers"], true);
    assert_eq!(previa["attachments"], json!([]));
    assert_eq!(previa["private_reply"], false);
    assert_eq!(previa["subject"], "Asunto ficticio");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_discusion_se_publica_una_vez_y_el_cuerpo_va_escapado() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&discusion()).unwrap();
    let token = token_de(&previa);

    let resultado = montaje
        .motor
        .ejecutar(&discusion(), &token)
        .expect("la discusión se publica");
    assert_eq!(resultado["discussion_id"], 90001);
    assert_eq!(resultado["ok"], true);

    let intentos = montaje.proveedor.intentos();
    assert_eq!(intentos.len(), 1);
    assert_eq!(intentos[0].funcion, "mod_forum_add_discussion");
    assert_eq!(intentos[0].argumentos["message"], "uno<br>dos &lt;b&gt;");
    assert_eq!(intentos[0].argumentos["groupid"], 0);
    assert_eq!(intentos[0].argumentos["options"][3]["value"], 0);

    let segunda = montaje.motor.ejecutar(&discusion(), &token);
    assert!(matches!(segunda, Err(ErrorEscritura::Confirmacion(_))));
    assert_eq!(montaje.proveedor.escrituras(), 1);
}

#[test]
fn una_audiencia_que_no_se_puede_resolver_deniega() {
    let (montaje, _) = con_concesion();
    montaje
        .proveedor
        .fijar_lectura("core_group_get_activity_groupmode", json!({"groupmode": 1}))
        .unwrap();

    let previa = montaje.motor.previsualizar(&discusion()).unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "ambiguous_or_forbidden_audience");
    assert!(montaje.motor.ejecutar(&discusion(), "inventado").is_err());
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn sin_permiso_para_iniciar_discusion_no_hay_escritura() {
    let (montaje, _) = con_concesion();
    montaje
        .proveedor
        .fijar_lectura("mod_forum_can_add_discussion", json!({"status": false}))
        .unwrap();

    let previa = montaje.motor.previsualizar(&discusion()).unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "cannot_start_discussion");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn un_mensaje_sin_busqueda_previa_se_rechaza() {
    let (montaje, _) = con_concesion();
    let error = montaje
        .motor
        .previsualizar(&mensaje("hola"))
        .expect_err("sin búsqueda no hay destinatario verificado");
    assert!(matches!(error, ErrorEscritura::Peticion(_)));
    assert!(error.to_string().contains("búsqueda reciente"));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn el_mensaje_se_envia_al_destinatario_verificado_una_sola_vez() {
    let (montaje, _) = con_concesion();
    let contactos = montaje.motor.buscar_contactos("ada", 5).unwrap();
    assert_eq!(contactos[0]["user_id"], 4242);
    assert_eq!(contactos[0]["full_name"], "Ada Núñez Sintética");

    let previa = montaje.motor.previsualizar(&mensaje("hola")).unwrap();
    assert_eq!(previa["sent"], false);
    assert_eq!(previa["recipient_user_id"], 4242);
    assert_eq!(previa["recipient_full_name"], "Ada Núñez Sintética");
    assert_eq!(previa["copies"], 0);

    let token = token_de(&previa);
    let resultado = montaje.motor.ejecutar(&mensaje("hola"), &token).unwrap();
    assert_eq!(resultado["sent"], true);
    assert_eq!(resultado["msgid"], 771);

    let intentos = montaje.proveedor.intentos();
    assert_eq!(intentos.len(), 1);
    assert_eq!(intentos[0].funcion, "core_message_send_instant_messages");
    assert_eq!(intentos[0].argumentos["messages"][0]["touserid"], 4242);
    assert_eq!(intentos[0].argumentos["messages"][0]["text"], "hola");
    assert_eq!(intentos[0].argumentos["messages"][0]["textformat"], 2);
}

#[test]
fn el_token_del_mensaje_no_vale_para_otro_texto() {
    let (montaje, _) = con_concesion();
    montaje.motor.buscar_contactos("ada", 5).unwrap();
    let previa = montaje.motor.previsualizar(&mensaje("hola")).unwrap();
    let token = token_de(&previa);

    let error = montaje.motor.ejecutar(&mensaje("otra cosa"), &token);
    assert!(matches!(error, Err(ErrorEscritura::Confirmacion(_))));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn un_contacto_caducado_no_autoriza_el_envio() {
    let (montaje, _) = con_concesion();
    montaje.motor.buscar_contactos("ada", 5).unwrap();
    montaje.reloj.avanzar(601.0);

    let error = montaje
        .motor
        .previsualizar(&mensaje("hola"))
        .expect_err("el contacto caducó");
    assert!(error.to_string().contains("búsqueda reciente"));
}

#[test]
fn revocar_todo_olvida_los_contactos_verificados() {
    let (montaje, _) = con_concesion();
    montaje.motor.buscar_contactos("ada", 5).unwrap();
    montaje.motor.revocar_todo();
    assert!(montaje.motor.previsualizar(&mensaje("hola")).is_err());
}

#[test]
fn la_entrega_nueva_muestra_los_digestos_y_no_envia_nada() {
    let (montaje, _) = con_concesion();
    let previa = montaje
        .motor
        .previsualizar(&archivos())
        .expect("la previa se puede leer");

    assert_eq!(previa["allowed"], true);
    assert_eq!(previa["course_id"], 101);
    assert_eq!(previa["assignment_id"], 501);
    assert_eq!(previa["assignment_name"], "Tarea ficticia");
    assert_eq!(previa["files"][0]["filename"], ARCHIVO);
    assert_eq!(previa["files"][0]["sha256"], sha256_hex(CONTENIDO));
    assert_eq!(previa["files"][0]["size"], CONTENIDO.len());
    assert_eq!(previa["total_bytes"], CONTENIDO.len());
    assert_eq!(previa["status"]["attempt_number"], 0);
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_entrega_envia_los_bytes_aprobados_una_sola_vez() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&archivos()).unwrap();
    let token = token_de(&previa);

    let resultado = montaje
        .motor
        .ejecutar(&archivos(), &token)
        .expect("la entrega se guarda");
    assert_eq!(resultado["assignment_id"], 501);

    let intentos = montaje.proveedor.intentos();
    assert_eq!(intentos.len(), 1);
    assert_eq!(intentos[0].funcion, "mod_assign_save_submission");
    assert_eq!(
        intentos[0].argumentos["files"][0]["sha256"],
        sha256_hex(CONTENIDO)
    );
    assert_eq!(intentos[0].argumentos["files"][0]["filename"], ARCHIVO);
}

#[test]
fn si_un_archivo_cambia_despues_de_aprobar_no_se_envia_nada() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&archivos()).unwrap();
    let token = token_de(&previa);

    montaje.fuente.cambiar(ARCHIVO, b"otro contenido distinto");

    // La revalidación vuelve a medir los bytes, así que el contexto ya no es el que se aprobó y el
    // token no vale: se rechaza sin gastar la escritura.
    let error = montaje
        .motor
        .ejecutar(&archivos(), &token)
        .expect_err("los bytes ya no son los aprobados");
    assert_eq!(error.codigo(), "confirmacion_invalida");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_reverificacion_byte_a_byte_cubre_la_ventana_hasta_la_escritura() {
    let (montaje, _) = con_concesion();
    let contexto = json!({
        "assignment_id": 501,
        "files": [{
            "filename": ARCHIVO,
            "media_type": "text/plain",
            "size": CONTENIDO.len(),
            "sha256": sha256_hex(CONTENIDO),
        }],
    });

    montaje.fuente.cambiar(ARCHIVO, b"otro contenido distinto");

    let error = campus_writes::acciones::entrega::ejecutar_archivos(
        montaje.proveedor.as_ref(),
        montaje.fuente.as_ref(),
        &contexto,
    )
    .expect_err("la fuente ya no tiene los bytes aprobados");
    let FalloEjecucion::NoEnviada(detalle) = error else {
        panic!("un archivo cambiado no se envía: {error:?}");
    };
    assert!(detalle.contains("cambió"), "{detalle}");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn un_envio_sin_declaracion_no_se_planea() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&envio(false)).unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "submission_statement_not_accepted");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn el_envio_a_calificacion_escribe_una_vez() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&envio(true)).unwrap();
    assert_eq!(previa["allowed"], true);
    let token = token_de(&previa);

    let resultado = montaje.motor.ejecutar(&envio(true), &token).unwrap();
    assert_eq!(resultado["ok"], true);

    let intentos = montaje.proveedor.intentos();
    assert_eq!(intentos.len(), 1);
    assert_eq!(intentos[0].funcion, "mod_assign_submit_for_grading");
    assert_eq!(intentos[0].argumentos["acceptsubmissionstatement"], true);
}

#[test]
fn una_entrega_ya_enviada_no_se_reenvia() {
    let (montaje, _) = con_concesion();
    montaje
        .proveedor
        .fijar_lectura(
            "mod_assign_get_submission_status",
            json!({
                "lastattempt": {
                    "submission": {
                        "status": "submitted",
                        "attemptnumber": 1,
                        "plugins": [{"type": "file"}]
                    },
                    "canedit": true,
                    "cansubmit": true,
                    "submissionsenabled": true,
                    "locked": false
                },
                "warnings": []
            }),
        )
        .unwrap();

    let previa = montaje.motor.previsualizar(&envio(true)).unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "already_submitted");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_validacion_aborta_con_un_curso_que_no_esta_en_la_lista() {
    let otro = CursoAutorizado::nuevo(999, "Otra materia", "2025/2026").unwrap();
    let montaje = en_validacion(vec![otro], Arc::new(AprobadorAusente));
    let error = montaje
        .motor
        .previsualizar(&archivos())
        .expect_err("el curso no está en la allowlist");
    assert_eq!(error.codigo(), "validacion");
    assert!(
        error
            .to_string()
            .contains("no está identificado previamente")
    );
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_validacion_aborta_si_el_curso_declara_otro_anio() {
    let montaje = en_validacion(
        vec![curso_autorizado("Materia Ficticia 2025/2026")],
        Arc::new(AprobadorAusente),
    );
    // El nombre completo sigue siendo el registrado; el año lo declara el nombre corto.
    montaje
        .proveedor
        .fijar_lectura(
            "core_course_get_courses_by_field",
            json!({
                "courses": [{
                    "id": 101,
                    "fullname": "Materia Ficticia 2025/2026",
                    "shortname": "FICT-2026-27"
                }],
                "warnings": []
            }),
        )
        .unwrap();

    let error = montaje
        .motor
        .previsualizar(&archivos())
        .expect_err("el metadato declara 2026/2027");
    assert_eq!(error.codigo(), "validacion");
    assert!(error.to_string().contains("2026/2027"));
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_validacion_aborta_si_el_curso_ya_no_es_el_identificado() {
    let montaje = en_validacion(
        vec![curso_autorizado("Otra materia distinta")],
        Arc::new(AprobadorAusente),
    );
    let error = montaje
        .motor
        .previsualizar(&archivos())
        .expect_err("el nombre no coincide");
    assert_eq!(error.codigo(), "validacion");
    assert!(error.to_string().contains("ya no es el que se identificó"));
}

#[test]
fn la_validacion_no_deja_pasar_mensajes_foros_ni_calendario() {
    let montaje = en_validacion(
        vec![curso_autorizado("Materia Ficticia 2025/2026")],
        Arc::new(AprobadorAusente),
    );
    for (peticion, esperado) in [
        (mensaje("hola"), "no incluye enviar mensajes"),
        (discusion(), "no incluye publicar en foros"),
        (
            Peticion::MarcarCursoAutoFinalizado { course_id: 101 },
            "no incluye la auto-finalización",
        ),
        (
            Peticion::CrearEventoPersonal {
                nombre: "Repaso".to_owned(),
                inicio: 1_760_000_000,
                descripcion: String::new(),
                duracion: 0,
                repeticiones: 0,
            },
            "no incluye el calendario",
        ),
    ] {
        let error = montaje
            .motor
            .previsualizar(&peticion)
            .expect_err("la acción no está en el procedimiento");
        assert_eq!(error.codigo(), "validacion", "{peticion:?}");
        assert!(error.to_string().contains(esperado), "{error}");
    }
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_validacion_solo_escribe_en_una_entrega_nueva() {
    let montaje = en_validacion(
        vec![curso_autorizado("Materia Ficticia 2025/2026")],
        Arc::new(AprobadorAusente),
    );
    montaje
        .proveedor
        .fijar_lectura(
            "mod_assign_get_submission_status",
            json!({
                "lastattempt": {
                    "submission": {
                        "status": "draft",
                        "attemptnumber": 1,
                        "plugins": [{"type": "file"}]
                    },
                    "canedit": true,
                    "cansubmit": true,
                    "submissionsenabled": true,
                    "locked": false
                },
                "warnings": []
            }),
        )
        .unwrap();

    let previa = montaje.motor.previsualizar(&archivos()).unwrap();
    assert_eq!(previa["allowed"], false);
    assert_eq!(previa["code"], "not_new_submission");
    assert_eq!(previa["requires_confirmation"], false);

    // En ejecución la misma comprobación devuelve una negativa de Moodle, no del usuario: el token
    // no se gasta y no se escribe nada.
    let error = montaje
        .motor
        .ejecutar(&archivos(), "inventado")
        .expect_err("la entrega no es nueva");
    assert_eq!(error.codigo(), "sin_permiso");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_validacion_no_aprueba_nada_sin_humano() {
    let montaje = en_validacion(
        vec![curso_autorizado("Materia Ficticia 2025/2026")],
        Arc::new(AprobadorAusente),
    );
    let previa = montaje.motor.previsualizar(&archivos()).unwrap();
    assert_eq!(previa["allowed"], true);
    assert_eq!(previa["validacion"]["academic_year"], "2025/2026");
    assert_eq!(previa["validacion"]["course_id"], 101);
    let token = token_de(&previa);

    let error = montaje
        .motor
        .ejecutar(&archivos(), &token)
        .expect_err("sin aprobador no se escribe");
    assert_eq!(error.codigo(), "aprobacion_ausente");
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn la_validacion_serializa_el_curso_comprobado_en_la_aprobacion() {
    let aprobador = Arc::new(AprobadorConcedido::nuevo());
    let montaje = en_validacion(
        vec![curso_autorizado("Materia Ficticia 2025/2026")],
        aprobador.clone(),
    );
    let previa = montaje.motor.previsualizar(&archivos()).unwrap();
    let token = token_de(&previa);
    montaje.motor.ejecutar(&archivos(), &token).unwrap();

    let solicitudes = aprobador.solicitudes();
    assert_eq!(solicitudes.len(), 1);
    let contexto = &solicitudes[0].contexto()["validacion"];
    assert_eq!(contexto["academic_year"], "2025/2026");
    assert_eq!(contexto["course_full_name"], "Materia Ficticia 2025/2026");
    assert!(solicitudes[0].peticion().get("files").is_some());
}

#[test]
fn la_aprobacion_de_la_validacion_rechaza_lo_que_no_lleva_curso_comprobado() {
    let aprobador =
        campus_writes::validacion::aprobacion_validada(Arc::new(AprobadorConcedido::nuevo()));
    let solicitud = SolicitudAprobacion::nuevo(
        "replace_submission_files",
        json!({"course_module_id": 9001}),
        json!({"allowed": true}),
    );
    assert!(matches!(
        aprobador.decidir(&solicitud),
        Decision::Rechazada(_)
    ));

    let solicitud = SolicitudAprobacion::nuevo(
        "replace_submission_files",
        json!({"course_module_id": 9001}),
        json!({"allowed": true, "validacion": {"course_id": 101}}),
    );
    assert_eq!(aprobador.decidir(&solicitud), Decision::Aprobada);
}

#[test]
fn el_motor_no_se_monta_con_un_modo_y_una_allowlist_que_no_encajan() {
    let proveedor: Arc<dyn campus_writes::proveedor::ProveedorEscrituras> =
        Arc::new(simulado_del_crate());
    let sin_allowlist = Configuracion {
        modo: Modo::Validacion,
        ..Configuracion::con_aprobacion(proveedor.clone(), Arc::new(AprobadorAusente))
    };
    let error = Motor::nuevo(sin_allowlist).expect_err("sin allowlist no hay validación");
    assert_eq!(error.codigo(), "validacion");

    let otro = CursoAutorizado::nuevo(101, "Materia Ficticia 2025/2026", "2025/2026").unwrap();
    let con_allowlist_fuera_de_modo = Configuracion {
        validacion: Some(Arc::new(AmbitoValidacion::nuevo(vec![otro]).unwrap())),
        ..Configuracion::con_aprobacion(proveedor, Arc::new(AprobadorAusente))
    };
    let error = Motor::nuevo(con_allowlist_fuera_de_modo)
        .expect_err("la allowlist solo vale en validación");
    assert_eq!(error.codigo(), "validacion");
}

#[test]
fn los_cuestionarios_siguen_fuera_del_alcance_en_cualquier_modo() {
    let (montaje, _) = con_concesion();
    for nombre in ["preview_start_quiz", "start_quiz", "finish_quiz"] {
        let error = registro::despachar(&montaje.motor, nombre, &json!({}))
            .expect_err("los cuestionarios están bloqueados");
        assert_eq!(error.codigo(), "bloqueada");
    }
    assert_eq!(montaje.motor.modo(), Modo::EscriturasConAprobacion);
    assert_eq!(montaje.proveedor.escrituras(), 0);
}

#[test]
fn un_transporte_que_no_sube_archivos_no_envia_nada() {
    let (montaje, _) = con_concesion();
    let previa = montaje.motor.previsualizar(&archivos()).unwrap();
    let token = token_de(&previa);
    montaje
        .proveedor
        .fallo_de_escritura(ClaseFallo::NoDisponible);

    let error = montaje
        .motor
        .ejecutar(&archivos(), &token)
        .expect_err("el transporte no sabe subir");
    assert_eq!(error.codigo(), "proveedor");
}
