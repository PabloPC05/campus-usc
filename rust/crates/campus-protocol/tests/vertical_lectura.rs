//! Auditoría independiente del corte vertical de lectura: una asignatura, una lectura, y la guarda
//! de alcance en medio.
//!
//! Este fichero **no** es del integrador y no prueba funcionalidad nueva. Mide lo que el corte
//! vertical promete —«no se lee nada que no esté declarado, y lo declarado se lee sin efectos»— con
//! un transporte espía y un alcance de fixture. Nada de aquí abre red, llavero, ficheros del
//! usuario ni credenciales: el único transporte es [`Espia`], que apunta lo que le piden y contesta
//! con datos inventados.
//!
//! Los identificadores son de `fixtures/alcance/`: 91001 y 91002 son del curso 2025/2026 y 92001 es
//! el curso en marcha (2026/2027), que el cargador ni siquiera admite. Son inventados.
//!
//! ## Lo que este fichero encontró, y por eso tiene la forma que tiene
//!
//! Las seis primeras pruebas pasan y describen la guarda **tal y como está implementada**:
//! `campus_protocol::alcance::comprobar` para la llamada y `campus_core::alcance::comprobar*` para
//! el curso y su año. La última prueba, [`el_despacho_publico_no_aplica_la_guarda`], describe el
//! hueco: el registro aplica la guarda solo cuando el contexto lleva un alcance, y
//! `despacho::invocar` —la puerta que usa el servidor MCP y la CLI— construye el contexto con
//! `alcance: None`. Es decir: la guarda existe, está probada, y **ninguna ruta de producción la
//! enciende**. Ver `docs/AUDITORIA-VERTICAL-LECTURA.md`, hallazgo B-1.

use std::path::PathBuf;
use std::sync::Mutex;

use campus_auth::sin_credencial::SinCredencial;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_core::alcance::{Alcance, ErrorAlcance, FueraDeAlcance};
use campus_protocol::Registro;
use campus_protocol::alcance::{FueraDeAlcanceLlamada, comprobar, cursos_de_la_llamada};
use campus_protocol::despacho::{Pedido, invocar};
use campus_protocol::registro::Contexto;
use serde_json::{Value, json};

fn raiz_de_fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn autorizacion(nombre: &str) -> String {
    let ruta = raiz_de_fixtures().join("alcance").join(nombre);
    std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()))
}

fn alcance_de_validacion() -> Alcance {
    Alcance::desde_json(&autorizacion("validacion.json")).expect("el fixture de validación carga")
}

/// El Campus de mentira: apunta cada función que le piden, con sus argumentos, y contesta lo justo.
///
/// No conoce más que dos funciones. Cualquier otra es `FuncionNoDisponible`, así que una prueba que
/// necesite algo que no sirve falla en vez de inventarse una respuesta.
#[derive(Default)]
struct Espia {
    llamadas: Mutex<Vec<(String, Value)>>,
}

impl Espia {
    fn llamadas(&self) -> Vec<(String, Value)> {
        self.llamadas.lock().expect("sin envenenar").clone()
    }

    fn funciones(&self) -> Vec<String> {
        self.llamadas()
            .into_iter()
            .map(|(funcion, _)| funcion)
            .collect()
    }

    /// Las funciones de Moodle que leen matrícula o catálogo entero.
    fn leyo_matricula(&self) -> bool {
        self.funciones().iter().any(|funcion| {
            funcion == "core_enrol_get_users_courses"
                || funcion == "core_course_get_courses"
                || funcion == "core_course_get_enrolled_courses_by_timeline_classification"
        })
    }
}

impl TransporteCampus for Espia {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad { user_id: 4242 })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        self.llamadas
            .lock()
            .expect("sin envenenar")
            .push((funcion.to_owned(), argumentos.clone()));
        match funcion {
            // Una sección con un módulo, sin ficheros ni URLs: lo mínimo que el motor de contenidos
            // acepta sin entrar en la política de destinos ni en las referencias firmadas.
            "core_course_get_contents" => Ok(json!([{
                "id": 1,
                "name": "Sección 0",
                "section": 0,
                "modules": [{
                    "id": 11,
                    "name": "Material sintético",
                    "modname": "resource",
                }],
            }])),
            // El metadato del curso: lo que una lectura real compararía con la autorización.
            "core_course_get_courses_by_field" => Ok(json!({
                "courses": [{
                    "id": 91001,
                    "fullname": "Asignatura A (ficticia)",
                    "shortname": "A-2025-26",
                    "idnumber": "A2526",
                    "courseacademicyear": "2025/2026",
                }],
            })),
            _ => Err(TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            }),
        }
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

// ---------------------------------------------------------------------------------------------
// La lectura declarada: es el caso que la fase autoriza, y el único que debe llegar al Campus.
// ---------------------------------------------------------------------------------------------

#[test]
fn el_curso_declarado_se_lee_y_el_transporte_recibe_ese_curso() {
    let alcance = alcance_de_validacion();
    let espia = Espia::default();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: Some(&alcance),
    };

    let respuesta = registro
        .invocar(
            &Pedido {
                nombre: "list_course_contents",
                argumentos: &json!({"course_id": 91001}),
            },
            &contexto,
        )
        .expect("91001 está declarado: la lectura pasa la guarda");

    // Llega exactamente una petición, y lleva el curso declarado: no otro, y no una lista.
    let llamadas = espia.llamadas();
    assert_eq!(llamadas.len(), 1, "{llamadas:?}");
    assert_eq!(llamadas[0].0, "core_course_get_contents");
    assert_eq!(
        llamadas[0].1.get("courseid").and_then(Value::as_i64),
        Some(91001),
        "la petición tiene que llevar el curso declarado: {:?}",
        llamadas[0].1
    );
    assert!(
        !espia.leyo_matricula(),
        "una lectura de una asignatura no puede pedir el catálogo ni la matrícula: {:?}",
        espia.funciones()
    );
    // Que no haya efecto no se puede medir en `downloaded: false`: el motor lo escribe siempre, así
    // que esa aserción no podría fallar. Lo que sí se mide es que la lectura devolvió el contenido
    // del espía y que la única función pedida fue la de lectura.
    assert!(
        respuesta.texto.contains("Material sintético"),
        "la lectura no devolvió el módulo del espía: {}",
        respuesta.texto
    );
}

// ---------------------------------------------------------------------------------------------
// Lo que no está declarado no se consulta, ni para comprobar si existe.
// ---------------------------------------------------------------------------------------------

#[test]
fn el_curso_desconocido_y_el_del_curso_en_marcha_no_llegan_al_transporte() {
    let alcance = alcance_de_validacion();
    let espia = Espia::default();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: Some(&alcance),
    };

    // 99001 no está en ninguna lista; 92001 es el curso en marcha, que el cargador no admite.
    for course_id in [99001, 92001] {
        let error = registro
            .invocar(
                &Pedido {
                    nombre: "list_course_contents",
                    argumentos: &json!({"course_id": course_id}),
                },
                &contexto,
            )
            .expect_err("un curso no declarado no se lee");
        let texto = error.texto_wire();
        assert!(
            texto.contains("no está declarado para la validación"),
            "{course_id}: {texto}"
        );
        // El mensaje nombra el curso pedido y nada más: ni contenido, ni sesión, ni credencial.
        assert!(
            texto.contains(&course_id.to_string()),
            "{course_id}: {texto}"
        );
        for prohibido in ["token", "sesión", "cookie", "password"] {
            assert!(
                !texto.to_lowercase().contains(prohibido),
                "el rechazo no puede hablar de «{prohibido}»: {texto}"
            );
        }
    }

    assert!(
        espia.llamadas().is_empty(),
        "ningún curso fuera de la lista puede tocar el transporte: {:?}",
        espia.llamadas()
    );
}

// ---------------------------------------------------------------------------------------------
// La ruta global: la que no dice de qué curso habla leería el curso que está en marcha.
// ---------------------------------------------------------------------------------------------

#[test]
fn la_ruta_global_se_para_antes_de_red() {
    let alcance = alcance_de_validacion();
    let espia = Espia::default();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: Some(&alcance),
    };

    // `list_courses` es la lectura global de la matrícula, y `search_campus_content` sin cursos
    // recorre todo lo que hay: las dos tienen que quedar paradas sin un solo byte de red.
    for (herramienta, argumentos) in [
        ("list_courses", json!({})),
        ("search_campus_content", json!({"query": "material"})),
    ] {
        let error = registro
            .invocar(
                &Pedido {
                    nombre: herramienta,
                    argumentos: &argumentos,
                },
                &contexto,
            )
            .expect_err("sin curso declarado no se atiende");
        assert!(
            error
                .texto_wire()
                .contains("necesita el identificador de un curso declarado"),
            "{herramienta}: {}",
            error.texto_wire()
        );
    }

    assert!(
        espia.llamadas().is_empty(),
        "la ruta global no debió preguntar nada: {:?}",
        espia.llamadas()
    );
}

// ---------------------------------------------------------------------------------------------
// La ruta indirecta: el curso va escondido en los argumentos de otra función de Moodle.
// ---------------------------------------------------------------------------------------------

#[test]
fn la_ruta_indirecta_tampoco_esquiva_la_guarda() {
    let alcance = alcance_de_validacion();

    // `call_student_read` ejecuta una función de la lista blanca de lecturas y el curso viaja dentro
    // de `arguments`. La guarda baja hasta ahí; si no lo hiciera, este sería el agujero.
    let error = comprobar(
        "call_student_read",
        &json!({
            "function": "core_course_get_contents",
            "arguments": {"courseid": 92001},
        }),
        &alcance,
    )
    .expect_err("92001 no está declarado, ni por la puerta de atrás");
    assert_eq!(
        error,
        FueraDeAlcanceLlamada::Alcance(FueraDeAlcance::CursoNoDeclarado { course_id: 92001 })
    );

    // Y una lectura indirecta que no lleva curso también se para: falla cerrado en vez de suponer
    // que la función elegida es inocua.
    assert_eq!(
        comprobar(
            "call_student_read",
            &json!({"function": "core_webservice_get_site_info", "arguments": {}}),
            &alcance
        ),
        Err(FueraDeAlcanceLlamada::SinCurso {
            herramienta: "call_student_read".to_owned()
        })
    );

    // Un curso escrito como texto no se interpreta: se trata como «sin curso».
    assert_eq!(
        cursos_de_la_llamada(&json!({"course_id": "91001"})),
        Vec::<i64>::new()
    );
    assert_eq!(
        cursos_de_la_llamada(&json!({"arguments": {"courseid": 91001}})),
        vec![91001]
    );
}

// ---------------------------------------------------------------------------------------------
// El metadato ambiguo: no se elige, se aborta.
// ---------------------------------------------------------------------------------------------

#[test]
fn el_metadato_ambiguo_o_ausente_aborta_en_vez_de_elegir() {
    let alcance = alcance_de_validacion();

    // Un curso que dice dos cursos académicos a la vez no se puede validar: se aborta.
    assert_eq!(
        alcance.comprobar_curso_academico(91001, Some("2025/2026 (y también 2026/2027)")),
        Err(FueraDeAlcance::CursoAcademicoNoVerificable { course_id: 91001 })
    );
    // El curso en marcha, declarado: distinto del autorizado.
    assert!(matches!(
        alcance.comprobar_curso_academico(91001, Some("2026/2027")),
        Err(FueraDeAlcance::CursoAcademicoDistinto { .. })
    ));
    // Sin dato no se supone nada.
    for ausente in [None, Some(""), Some("   ")] {
        assert_eq!(
            alcance.comprobar_curso_academico(91001, ausente),
            Err(FueraDeAlcance::CursoAcademicoNoVerificable { course_id: 91001 }),
            "{ausente:?}"
        );
    }
    // Y un curso que no está declarado no llega ni a compararse.
    assert_eq!(
        alcance.comprobar_curso_academico(92001, Some("2025/2026")),
        Err(FueraDeAlcance::CursoNoDeclarado { course_id: 92001 })
    );

    // Una autorización con el mismo curso dos veces es ambigua: no carga.
    let repetida = json!({
        "curso_maximo_autorizado": "2025/2026",
        "cursos": [
            {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "A"},
            {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "A otra vez"},
        ],
    });
    assert_eq!(
        Alcance::desde_json(&repetida.to_string()),
        Err(ErrorAlcance::DeclaracionRepetida { course_id: 91001 })
    );

    // El fixture que declara el curso en marcha no carga: el tope lo impide.
    assert!(matches!(
        Alcance::desde_json(&autorizacion("prohibido.json")),
        Err(ErrorAlcance::CursoAcademicoNoAutorizado { .. })
    ));
}

// ---------------------------------------------------------------------------------------------
// El error de sesión es el del oráculo, y tampoco es un dato.
// ---------------------------------------------------------------------------------------------

#[test]
fn sin_credencial_el_error_de_sesion_es_el_del_oraculo() {
    let transporte = SinCredencial::nuevo();
    let alcance = alcance_de_validacion();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &transporte,
        ahora: 0,
        alcance: Some(&alcance),
    };

    // `auth_status` está en `SIN_CURSO`, así que aquí la guarda **sí** se aplica y la deja pasar:
    // esta llamada mide las dos cosas, que la clasificación no para una lectura de cuenta y que el
    // transporte cerrado contesta el error de sesión del oráculo.
    let error = registro
        .invocar(
            &Pedido {
                nombre: "auth_status",
                argumentos: &json!({}),
            },
            &contexto,
        )
        .expect_err("sin credencial no hay estado");
    let texto = error.texto_wire();
    assert!(
        texto.contains("No hay una sesión del Campus Virtual"),
        "{texto}"
    );
    assert!(
        texto.contains("mcp-usc login"),
        "el error tiene que decir qué hacer: {texto}"
    );
}

// ---------------------------------------------------------------------------------------------
// El hueco: la guarda no está enchufada en la puerta de producción. Esta prueba describe el estado
// actual, no una virtud.
// ---------------------------------------------------------------------------------------------

/// **Hallazgo B-1.** `despacho::invocar` monta el contexto con `alcance: None`, así que el registro
/// no llama a `alcance::comprobar` y una lectura del curso en marcha llega al transporte.
///
/// Esto es lo que impide la lectura real de esta fase: no falta la guarda, falta el cable. Cuando
/// alguien lo enchufe, esta prueba empezará a fallar; ese día hay que invertir la aserción —el
/// transporte tiene que quedar vacío y el error tiene que ser el de alcance— y quitar el bloqueo
/// B-1 de `docs/AUDITORIA-VERTICAL-LECTURA.md`. Mientras tanto, que falle es la señal de que el
/// cable se puso, no de que algo se rompió.
#[test]
fn el_despacho_publico_no_aplica_la_guarda() {
    let espia = Espia::default();

    let resultado = invocar(
        &Pedido {
            nombre: "list_course_contents",
            argumentos: &json!({"course_id": 92001}),
        },
        &espia,
        0,
    );

    assert!(
        resultado.is_ok(),
        "si esto ya falla por alcance, el cable se puso: invierte la prueba y quita el bloqueo \
         B-1. Resultado: {resultado:?}"
    );
    let llamadas = espia.llamadas();
    assert_eq!(
        llamadas.len(),
        1,
        "el despacho público no consultó el alcance y llegó al transporte: {llamadas:?}"
    );
    assert_eq!(
        llamadas[0].1.get("courseid").and_then(Value::as_i64),
        Some(92001),
        "y lo hizo con el curso en marcha, que es justo el que no se puede leer"
    );
}
