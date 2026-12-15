//! La lectura vertical: una asignatura autorizada del curso 2025/2026, de principio a fin.
//!
//! Todo lo que se prueba aquí está en memoria o en `127.0.0.1`: el llavero es de memoria, la
//! autorización la escribe la prueba, el token es inventado y el «Campus» es un servidor de juguete
//! que sirve las respuestas que se le dan. Ni una petición sale de la máquina y ninguna credencial es
//! de nadie.
//!
//! Qué se comprueba, y por qué:
//!
//! - **La allowlist va antes que la red.** Un curso no declarado no produce ni una llamada.
//! - **El año no se deduce.** Si la ficha del curso no dice 2025/2026, o dice otro, no se lee.
//! - **La generación manda.** Si la sesión se cierra a mitad de la lectura, la respuesta se descarta.
//! - **La cuenta no se cambia por debajo.** Si el Campus dice otra cuenta, no se lee con esa sesión.
//! - **El motor contesta el contrato**: `state` con su bloque `lectura`, el preflight sin red y la
//!   lectura con su fase y sus códigos estables.
//! - **Por el cable va el formulario que espera Moodle**, con el token de la sesión y sin nada más.

#![allow(dead_code)]

mod comun;
mod soporte;

use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use campus_auth::TransporteCampus;
use campus_auth::acceso::{FlujoTokenPegado, FuenteDeSesion, TokenPegado, consentimiento_local};
use campus_auth::almacen::{LlaveroMemoria, Politica};
use campus_auth::contrato::EstadoCorreo;
use campus_auth::flujo::ProveedorBloqueado;
use campus_auth::generacion::Generaciones;
use campus_auth::http::cliente::Configuracion;
use campus_auth::http::{ClienteHttp, PoliticaDestinos, TransporteHttp};
use campus_auth::motor::{MotorDeSesion, atender_lineas};
use campus_auth::reloj::{Reloj, RelojFijo};
use campus_auth::sesion::{Consentimiento, Gestor};
use campus_auth::vertical::{ErrorLectura, LecturaVertical};
use campus_auth::{Identidad, TransporteError};

use campus_core::alcance::{Alcance, FueraDeAlcance};
use serde_json::{Value, json};
use soporte::servidor::{MoodleFicticio, Respuesta};

use comun::{carpeta, reloj, reloj_generico, sin_credencial_de_entorno};

/// El identificador de la asignatura autorizada de esta tanda. No existe en la USC.
const CURSO: i64 = 91_001;

/// El identificador de una asignatura que **no** está autorizada.
const OTRO_CURSO: i64 = 92_001;

/// El token sintético del acceso local.
const TOKEN: &str = "token-sintetico-de-lectura-0001";

/// La autorización que escribe una persona: una asignatura, del curso pasado, con su tope.
const AUTORIZACION: &str = r#"{
  "curso_maximo_autorizado": "2025/2026",
  "cursos": [
    {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "asignatura autorizada"}
  ]
}"#;

/// La misma autorización con el curso que está en marcha: no se puede cargar.
const AUTORIZACION_EN_MARCHA: &str = r#"{
  "curso_maximo_autorizado": "2025/2026",
  "cursos": [
    {"course_id": 92001, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
  ]
}"#;

/// El `site_info` del Campus ficticio.
fn sitio(user_id: i64) -> Value {
    json!({
        "sitename": "Campus Virtual Sintético",
        "username": "alumno.sintetico",
        "fullname": "Alumno Sintético",
        "userid": user_id,
        "functions": [{"name": "core_webservice_get_site_info"}],
        "release": "4.5",
    })
}

/// La ficha del curso, con el año donde toca.
fn ficha(anio: Option<&str>) -> Value {
    match anio {
        Some(anio) => json!({
            "courses": [{
                "id": CURSO,
                "fullname": format!("Asignatura Sintética {anio}"),
                "shortname": "AS26",
                "idnumber": anio,
            }]
        }),
        None => json!({
            "courses": [{
                "id": CURSO,
                "fullname": "Asignatura Sintética",
                "shortname": "AS26",
                "idnumber": "",
            }]
        }),
    }
}

/// Una sección con un módulo, como lo devuelve `core_course_get_contents`.
fn contenidos() -> Value {
    json!([{
        "id": 501,
        "section": 0,
        "name": "Xeral",
        "modules": [{
            "id": 7_001,
            "instance": 11,
            "modname": "resource",
            "name": "Tema 1",
            "description": "<p>Texto sintético</p>",
            "url": "https://cv.usc.es/mod/resource/view.php?id=7001",
            "visible": 1,
            "contents": [{
                "fileurl": "https://cv.usc.es/pluginfile.php/1/a.pdf",
                "filename": "a.pdf",
            }],
        }],
    }])
}

/// Un transporte guionado: contesta lo que se le pone por delante y apunta lo que le piden.
struct TransporteGuionado {
    identidad: i64,
    guion: Mutex<VecDeque<Value>>,
    llamadas: Mutex<Vec<String>>,
    al_pedir_identidad: Option<Arc<Gestor>>,
}

impl TransporteGuionado {
    fn nuevo(identidad: i64, guion: Vec<Value>) -> Arc<Self> {
        Arc::new(Self {
            identidad,
            guion: Mutex::new(guion.into()),
            llamadas: Mutex::new(Vec::new()),
            al_pedir_identidad: None,
        })
    }

    /// El mismo transporte, que cierra la sesión justo cuando le piden la identidad.
    fn que_cierra_la_sesion(mut self: Arc<Self>, gestor: Arc<Gestor>) -> Arc<Self> {
        Arc::get_mut(&mut self)
            .expect("el transporte es único todavía")
            .al_pedir_identidad = Some(gestor);
        self
    }

    fn llamadas(&self) -> Vec<String> {
        self.llamadas.lock().expect("sin envenenar").clone()
    }
}

impl TransporteCampus for TransporteGuionado {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        if let Some(gestor) = self.al_pedir_identidad.as_ref() {
            // Una persona cierra sesión mientras la lectura está en el aire.
            gestor.olvidar().expect("se puede cerrar desde la prueba");
        }
        Ok(Identidad {
            user_id: self.identidad,
        })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        self.llamadas
            .lock()
            .expect("sin envenenar")
            .push(funcion.to_owned());
        let mut guion = self.guion.lock().expect("sin envenenar");
        match guion.pop_front() {
            Some(respuesta) => Ok(respuesta),
            None => Err(TransporteError::Protocolo(
                "el guion de la prueba se quedó sin respuestas".to_owned(),
            )),
        }
    }
}

/// Un gestor con llavero de memoria y estado en una carpeta temporal.
fn gestor(etiqueta: &str) -> Arc<Gestor> {
    let casa = carpeta(etiqueta);
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let almacen = Arc::new(comun::almacen(
        llavero,
        Politica::SoloLlavero,
        casa.join("credenciales.json"),
        reloj(),
    ));
    let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
    Arc::new(Gestor::nuevo(almacen, generaciones, reloj_generico()))
}

/// El consentimiento de la persona que está delante, con el reloj de la prueba.
fn consentimiento() -> Consentimiento {
    consentimiento_local(reloj().ahora()).expect("hay persona delante en la prueba")
}

/// El mismo gestor, con un token pegado ya guardado por el camino de siempre.
fn gestor_con_token(etiqueta: &str) -> Arc<Gestor> {
    let gestor = gestor(etiqueta);
    let flujo = FlujoTokenPegado::nuevo(TokenPegado::nueva(TOKEN).expect("token válido"));
    gestor
        .autorizar(&flujo, &consentimiento())
        .expect("el token se guarda en el llavero de memoria");
    gestor
}

/// El alcance de la autorización de esta tanda.
fn alcance() -> Alcance {
    Alcance::desde_json(AUTORIZACION).expect("la autorización es válida")
}

/// La lectura montada sobre un transporte y un gestor.
fn lectura(transporte: Arc<dyn TransporteCampus>, gestor: Arc<Gestor>) -> LecturaVertical {
    LecturaVertical::nueva(transporte, alcance(), gestor, reloj_generico())
        .expect("la autorización de la prueba está dentro del tope")
}

#[test]
fn una_autorizacion_con_el_curso_en_marcha_no_se_carga() {
    let error = Alcance::desde_json(AUTORIZACION_EN_MARCHA)
        .expect_err("2026/2027 no se puede declarar en esta fase");
    assert!(
        format!("{error}").contains("2026/2027"),
        "el error dice qué año sobra: {error}"
    );
}

#[test]
fn una_autorizacion_que_se_sube_el_tope_no_monta_la_lectura() {
    sin_credencial_de_entorno();
    // El fichero cumple su propia regla: 2026/2027 como máximo y un curso de 2026/2027. El programa
    // no lo admite, y la lectura se niega a existir en vez de arrancar con él.
    let en_marcha = Alcance::desde_json(
        r#"{
  "curso_maximo_autorizado": "2026/2027",
  "cursos": [
    {"course_id": 92001, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
  ]
}"#,
    )
    .expect("el fichero es válido para sí mismo");
    let gestor = gestor_con_token("vertical-tope");
    let transporte = TransporteGuionado::nuevo(4242, vec![]);

    let error = LecturaVertical::nueva(
        transporte as Arc<dyn TransporteCampus>,
        en_marcha,
        gestor,
        reloj_generico(),
    )
    .expect_err("un tope de 2026/2027 no monta la lectura");
    match error {
        ErrorLectura::FueraDeAlcance(FueraDeAlcance::MaximoNoSoportado {
            declarado,
            soportado,
        }) => {
            assert_eq!(declarado.a_texto(), "2026/2027");
            assert_eq!(soportado.a_texto(), "2025/2026");
        }
        otro => panic!("se esperaba «tope no soportado» y llegó {otro:?}"),
    }
}

#[test]
fn un_anio_ambiguo_en_la_ficha_no_se_lee() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-ambiguo");
    // El campo dice 2026/2027 y el título menciona 2025/2026: no se elige uno.
    let ficha_ambigua = json!({
        "courses": [{
            "id": CURSO,
            "fullname": "Asignatura reutilizada (2025/2026)",
            "shortname": "AS26",
            "courseacademicyear": "2026/2027",
        }]
    });
    let transporte = TransporteGuionado::nuevo(
        4242,
        vec![ficha_ambigua, json!({ "sections": contenidos() })],
    );
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let error = lectura.leer(CURSO).expect_err("un año ambiguo no se lee");
    match error {
        ErrorLectura::FueraDeAlcance(FueraDeAlcance::CursoAcademicoNoVerificable { course_id }) => {
            assert_eq!(course_id, CURSO);
        }
        otro => panic!("se esperaba «no verificable» y llegó {otro:?}"),
    }
    assert_eq!(
        transporte.llamadas(),
        vec!["core_course_get_courses_by_field".to_owned()],
        "no se pidió el contenido"
    );
}

#[test]
fn el_alcance_para_la_lectura_antes_de_cualquier_peticion() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-allowlist");
    let transporte = TransporteGuionado::nuevo(4242, vec![sitio(4242), ficha(Some("2025/2026"))]);
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let error = lectura
        .leer(OTRO_CURSO)
        .expect_err("un curso no declarado no se lee");
    match error {
        ErrorLectura::FueraDeAlcance(FueraDeAlcance::CursoNoDeclarado { course_id }) => {
            assert_eq!(course_id, OTRO_CURSO);
        }
        otro => panic!("se esperaba «no declarado» y llegó {otro:?}"),
    }
    assert_eq!(
        transporte.llamadas(),
        Vec::<String>::new(),
        "no se consultó nada"
    );
}

#[test]
fn el_preflight_no_toca_la_red_y_dice_lo_que_hay() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-preflight");
    let transporte = TransporteGuionado::nuevo(4242, vec![]);
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let preflight = lectura.preflight(CURSO).expect("el curso está declarado");
    assert_eq!(preflight.curso_academico, "2025/2026");
    assert_eq!(preflight.etiqueta, "asignatura autorizada");
    assert!(preflight.sesion, "hay token guardado");
    assert!(
        preflight.listo,
        "con sesión y curso declarado se puede leer"
    );
    assert_eq!(preflight.pendiente, None);
    assert!(
        transporte.llamadas().is_empty(),
        "el preflight no pide nada"
    );
}

#[test]
fn sin_sesion_el_preflight_queda_pendiente_y_la_lectura_falla_cerrada() {
    sin_credencial_de_entorno();
    let gestor = gestor("vertical-sin-sesion");
    let transporte = TransporteGuionado::nuevo(4242, vec![]);
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let preflight = lectura.preflight(CURSO).expect("el curso está declarado");
    assert!(!preflight.sesion);
    assert!(!preflight.listo);
    assert!(
        preflight
            .pendiente
            .as_deref()
            .is_some_and(|texto| texto.contains("credencial")),
        "se dice qué falta: {:?}",
        preflight.pendiente
    );

    let error = lectura.leer(CURSO).expect_err("sin sesión no hay lectura");
    assert_eq!(error.codigo(), "sin_sesion");
    assert_eq!(transporte.llamadas(), Vec::<String>::new());
}

#[test]
fn la_lectura_completa_devuelve_la_asignatura_y_su_contenido() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-lectura");
    let transporte = TransporteGuionado::nuevo(
        4242,
        vec![
            ficha(Some("2025/2026")),
            json!({ "sections": contenidos() }),
        ],
    );
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let leido = lectura
        .leer(CURSO)
        .expect("la asignatura autorizada se lee");
    assert_eq!(leido["course_id"], json!(CURSO));
    assert_eq!(leido["curso_academico"], json!("2025/2026"));
    assert_eq!(leido["user_id"], json!(4242));
    assert_eq!(leido["metodo"], json!("pasted_rest_token"));
    assert_eq!(leido["curso"]["shortname"], json!("AS26"));
    assert_eq!(leido["writes"]["enabled"], json!(false));
    let items = leido["contenidos"]["items"]
        .as_array()
        .expect("hay items de contenido");
    assert_eq!(items.len(), 1, "un módulo");
    assert_eq!(items[0]["name"], json!("Tema 1"));
    assert_eq!(items[0]["course_id"], json!(CURSO));

    assert_eq!(
        transporte.llamadas(),
        vec![
            "core_course_get_courses_by_field".to_owned(),
            "core_course_get_contents".to_owned(),
        ],
        "las dos llamadas del camino, en ese orden"
    );
    assert!(
        !format!("{leido}").contains(TOKEN),
        "el documento de la lectura no lleva la credencial"
    );
}

#[test]
fn si_la_ficha_dice_otro_anio_no_se_lee_nada_mas() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-otro-anio");
    let transporte = TransporteGuionado::nuevo(
        4242,
        vec![
            ficha(Some("2026/2027")),
            json!({ "sections": contenidos() }),
        ],
    );
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let error = lectura
        .leer(CURSO)
        .expect_err("el curso en marcha no se lee");
    assert_eq!(error.codigo(), "fuera_de_alcance");
    match error {
        ErrorLectura::FueraDeAlcance(FueraDeAlcance::CursoAcademicoDistinto {
            course_id,
            observado,
            ..
        }) => {
            assert_eq!(course_id, CURSO);
            assert!(observado.contains("2026/2027"), "{observado}");
        }
        otro => panic!("se esperaba «año distinto» y llegó {otro:?}"),
    }
    assert_eq!(
        transporte.llamadas(),
        vec!["core_course_get_courses_by_field".to_owned()],
        "no se pidió el contenido de un curso que no se pudo verificar"
    );
}

#[test]
fn si_la_ficha_no_dice_el_anio_no_se_supone() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-sin-anio");
    let transporte = TransporteGuionado::nuevo(4242, vec![ficha(None)]);
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let error = lectura.leer(CURSO).expect_err("sin año no se lee");
    match error {
        ErrorLectura::FueraDeAlcance(FueraDeAlcance::CursoAcademicoNoVerificable { course_id }) => {
            assert_eq!(course_id, CURSO);
        }
        otro => panic!("se esperaba «no verificable» y llegó {otro:?}"),
    }
}

#[test]
fn una_cuenta_distinta_en_el_campus_no_presta_la_sesion() {
    sin_credencial_de_entorno();
    // Una sesión que **sabe** de quién es (el camino de la ventana) y un Campus que dice otra
    // cuenta: la credencial es de otra persona y no se usa. Un token pegado no tiene cuenta con la
    // que comparar, y por eso esa comprobación no puede dispararse con él.
    let gestor = gestor("vertical-otra-cuenta");
    let flujo =
        comun::FlujoFalso::con_sesion("cookie-sintetica-de-sesion", comun::cuenta_sintetica());
    gestor
        .autorizar(&flujo, &consentimiento())
        .expect("la sesión de mentira se guarda");
    let transporte = TransporteGuionado::nuevo(5555, vec![ficha(Some("2025/2026"))]);
    let lectura = lectura(Arc::clone(&transporte) as Arc<dyn TransporteCampus>, gestor);

    let error = lectura.leer(CURSO).expect_err("con otra cuenta no se lee");
    assert_eq!(error.codigo(), "credencial_rechazada");
    assert_eq!(transporte.llamadas(), Vec::<String>::new());
}

#[test]
fn si_se_cierra_la_sesion_a_mitad_la_respuesta_se_descarta() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-generacion");
    let transporte = TransporteGuionado::nuevo(
        4242,
        vec![
            ficha(Some("2025/2026")),
            json!({ "sections": contenidos() }),
        ],
    )
    .que_cierra_la_sesion(Arc::clone(&gestor));
    let lectura = lectura(transporte as Arc<dyn TransporteCampus>, gestor);

    let error = lectura
        .leer(CURSO)
        .expect_err("la respuesta es de una sesión cerrada y no se devuelve");
    assert_eq!(error.codigo(), "generacion_cambiada");
}

#[test]
fn por_el_cable_va_el_formulario_de_moodle_con_el_token_de_la_sesion() {
    sin_credencial_de_entorno();
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::json(sitio(4242).to_string()),
        Respuesta::json(ficha(Some("2025/2026")).to_string()),
        Respuesta::json(json!({ "sections": contenidos() }).to_string()),
    ]);
    let gestor = gestor_con_token("vertical-cable");
    let fuente = Arc::new(FuenteDeSesion::token(Arc::clone(&gestor)));
    let cliente = ClienteHttp::nuevo(
        &servidor.base(),
        PoliticaDestinos::bucle_local_de_pruebas(),
        fuente,
        Configuracion::de_pruebas(1_048_576),
    )
    .expect("el cliente de pruebas se construye");
    let transporte =
        TransporteHttp::nuevo(Arc::new(cliente)).expect("el hilo del transporte arranca");
    let lectura = LecturaVertical::nueva(Arc::new(transporte), alcance(), gestor, reloj_generico())
        .expect("la autorización de la prueba está dentro del tope");

    let leido = lectura.leer(CURSO).expect("el Campus ficticio contesta");
    assert_eq!(leido["curso"]["shortname"], json!("AS26"));
    assert_eq!(leido["contenidos"]["items"][0]["name"], json!("Tema 1"));

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 3, "identidad, ficha y contenido");
    for peticion in &peticiones {
        assert_eq!(peticion.metodo, "POST");
        assert_eq!(peticion.ruta(), "/webservice/rest/server.php");
        assert!(
            peticion
                .cuerpo
                .contains("wstoken=token-sintetico-de-lectura-0001"),
            "el token de la sesión va en cada petición"
        );
        assert!(peticion.cuerpo.contains("moodlewsrestformat=json"));
    }
    assert!(
        peticiones[1]
            .cuerpo
            .contains("wsfunction=core_course_get_courses_by_field"),
        "la ficha se pide por identificador"
    );
    assert!(
        peticiones[2]
            .cuerpo
            .contains("wsfunction=core_course_get_contents")
    );
}

#[test]
fn el_motor_contesta_state_con_la_seccion_de_lectura() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-motor-state");
    let transporte = TransporteGuionado::nuevo(4242, vec![]);
    let mut motor = MotorDeSesion::nuevo(
        Arc::clone(&gestor),
        Arc::new(ProveedorBloqueado::nuevo()),
        EstadoCorreo::NoDisponible,
        "prueba",
    )
    .con_lectura(Arc::new(lectura(
        transporte as Arc<dyn TransporteCampus>,
        gestor,
    )));

    let salida = conversar(&mut motor, "{\"command\": \"state\"}\n");
    let documento: Value = serde_json::from_str(&salida).expect("una línea de JSON");
    assert_eq!(documento["type"], json!("state"));
    assert_eq!(documento["state"]["lectura"]["declarados"], json!(1));
    assert_eq!(
        documento["state"]["lectura"]["curso_maximo"],
        json!("2025/2026")
    );
    assert_eq!(documento["state"]["lectura"]["sesion"], json!(true));
    assert_eq!(documento["state"]["lectura"]["listo"], json!(true));
}

#[test]
fn sin_autorizacion_el_motor_lo_dice_y_no_lee() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-motor-vacio");
    let mut motor = MotorDeSesion::nuevo(
        gestor,
        Arc::new(ProveedorBloqueado::nuevo()),
        EstadoCorreo::NoDisponible,
        "prueba",
    );

    let salida = conversar(
        &mut motor,
        "{\"command\": \"state\"}\n{\"command\": \"read_course\", \"course_id\": 91001}\n",
    );
    let lineas: Vec<Value> = salida
        .lines()
        .map(|linea| serde_json::from_str(linea).expect("JSON por línea"))
        .collect();
    assert_eq!(lineas.len(), 2);
    assert_eq!(lineas[0]["state"]["lectura"]["declarados"], json!(0));
    assert_eq!(lineas[0]["state"]["lectura"]["listo"], json!(false));
    assert_eq!(
        lineas[0]["state"]["lectura"]["sesion"],
        json!(true),
        "la forma del bloque es la misma con y sin autorización"
    );
    assert_eq!(lineas[1]["type"], json!("error"));
    assert_eq!(lineas[1]["code"], json!("sin_alcance"));
}

#[test]
fn el_motor_hace_el_preflight_sin_red_y_la_lectura_con_su_fase() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-motor-lectura");
    let transporte = TransporteGuionado::nuevo(
        4242,
        vec![
            ficha(Some("2025/2026")),
            json!({ "sections": contenidos() }),
        ],
    );
    let mut motor = MotorDeSesion::nuevo(
        Arc::clone(&gestor),
        Arc::new(ProveedorBloqueado::nuevo()),
        EstadoCorreo::NoDisponible,
        "prueba",
    )
    .con_lectura(Arc::new(lectura(
        Arc::clone(&transporte) as Arc<dyn TransporteCampus>,
        gestor,
    )));

    let salida = conversar(
        &mut motor,
        "{\"command\": \"read_preflight\", \"course_id\": 91001}\n\
         {\"command\": \"read_course\", \"course_id\": 91001}\n",
    );
    let lineas: Vec<Value> = salida
        .lines()
        .map(|linea| serde_json::from_str(linea).expect("JSON por línea"))
        .collect();
    assert_eq!(lineas.len(), 2, "una respuesta por orden y ni una más");

    assert_eq!(lineas[0]["type"], json!("read"));
    assert_eq!(lineas[0]["phase"], json!("preflight"));
    assert_eq!(lineas[0]["preflight"]["course_id"], json!(CURSO));
    assert_eq!(lineas[0]["preflight"]["listo"], json!(true));

    assert_eq!(lineas[1]["type"], json!("read"));
    assert_eq!(lineas[1]["phase"], json!("read"));
    assert_eq!(lineas[1]["lectura"]["course_id"], json!(CURSO));
    assert_eq!(
        transporte.llamadas(),
        vec![
            "core_course_get_courses_by_field".to_owned(),
            "core_course_get_contents".to_owned(),
        ],
        "el preflight no pidió nada y la lectura pidió las dos"
    );
}

#[test]
fn una_orden_de_lectura_sin_curso_entero_se_rechaza_sin_tocar_nada() {
    sin_credencial_de_entorno();
    let gestor = gestor_con_token("vertical-motor-invalida");
    let transporte = TransporteGuionado::nuevo(4242, vec![]);
    let mut motor = MotorDeSesion::nuevo(
        gestor.clone(),
        Arc::new(ProveedorBloqueado::nuevo()),
        EstadoCorreo::NoDisponible,
        "prueba",
    )
    .con_lectura(Arc::new(lectura(
        Arc::clone(&transporte) as Arc<dyn TransporteCampus>,
        gestor,
    )));

    let salida = conversar(
        &mut motor,
        "{\"command\": \"read_course\"}\n\
         {\"command\": \"read_course\", \"course_id\": -3}\n\
         {\"command\": \"read_preflight\", \"course_id\": \"91001\"}\n",
    );
    for linea in salida.lines() {
        let documento: Value = serde_json::from_str(linea).expect("JSON por línea");
        assert_eq!(documento["type"], json!("error"));
        assert_eq!(documento["code"], json!("curso_invalido"));
    }
    assert_eq!(transporte.llamadas(), Vec::<String>::new());
}

/// Habla el protocolo con el motor y devuelve lo que contestó, todo junto.
fn conversar(motor: &mut MotorDeSesion, lineas: &str) -> String {
    let mut salida = Vec::new();
    atender_lineas(motor, Cursor::new(lineas.as_bytes()), &mut salida)
        .expect("el bucle atiende las líneas");
    String::from_utf8(salida).expect("la respuesta es UTF-8")
}

/// El reloj fijo, para que este fichero no dependa del de la máquina.
fn reloj_fijo() -> Arc<RelojFijo> {
    reloj()
}

#[test]
fn el_reloj_fijo_de_la_prueba_no_depende_del_sistema() {
    let reloj = reloj_fijo();
    assert_eq!(reloj.ahora(), 1_765_000_000.0);
}
