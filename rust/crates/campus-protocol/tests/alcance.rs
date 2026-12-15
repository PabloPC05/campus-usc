//! El modo de validación, sobre el registro entero y con el Campus de mentira.
//!
//! Estas pruebas son las que impiden que la guarda de alcance se quede en un módulo bonito: montan
//! el registro de verdad con el alcance de `fixtures/alcance/validacion.json`, y comprueban que
//! **ninguna** herramienta llega al transporte si no lleva un curso declarado. El transporte es un
//! espía que apunta las funciones que se le piden, así que «no se leyó» es una aserción, no una
//! promesa.
//!
//! Los identificadores de los fixtures son inventados (91001, 91002) y el fixture del curso en
//! marcha (92001, 2026/2027) existe para comprobar que ni se carga.

use std::path::PathBuf;
use std::sync::Mutex;

use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_core::alcance::{Alcance, ErrorAlcance, FueraDeAlcance};
use campus_protocol::Registro;
use campus_protocol::alcance::{ESCAPES, SIN_CURSO};
use campus_protocol::despacho::Pedido;
use campus_protocol::registro::Contexto;
use serde_json::{Value, json};

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn leer_fixture(nombre: &str) -> String {
    let ruta = raiz().join("alcance").join(nombre);
    std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()))
}

fn alcance_de_validacion() -> Alcance {
    Alcance::desde_json(&leer_fixture("validacion.json")).expect("el fixture de validación carga")
}

/// El Campus de mentira: contesta lo justo y apunta lo que le piden.
#[derive(Default)]
struct Espia {
    pedidas: Mutex<Vec<String>>,
}

impl Espia {
    fn pedidas(&self) -> Vec<String> {
        self.pedidas.lock().expect("sin envenenar").clone()
    }

    fn leyo_algun_curso(&self) -> bool {
        self.pedidas().iter().any(|funcion| {
            funcion == "core_course_get_courses" || funcion == "core_enrol_get_users_courses"
        })
    }
}

impl TransporteCampus for Espia {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad { user_id: 4242 })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        self.pedidas
            .lock()
            .expect("sin envenenar")
            .push(funcion.to_owned());
        match funcion {
            "core_webservice_get_site_info" => Ok(json!({
                "sitename": "Campus sintético",
                "fullname": "Alumno Sintético",
                "userid": 4242,
                "release": "4.5",
                "uploadfiles": 1,
                "functions": [
                    {"name": "core_webservice_get_site_info", "version": "4.5"},
                    {"name": "core_enrol_get_enrolled_users", "version": "4.5"},
                ],
            })),
            "core_enrol_get_enrolled_users" => Ok(json!([])),
            _ => Err(TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            }),
        }
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

#[test]
fn la_autorizacion_del_curso_en_marcha_no_carga() {
    let error = Alcance::desde_json(&leer_fixture("prohibido.json"))
        .expect_err("2026/2027 no está autorizado");
    assert!(
        matches!(
            error,
            ErrorAlcance::CursoAcademicoNoAutorizado {
                course_id: 92001,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn en_validacion_una_lectura_sin_curso_no_llega_al_campus() {
    let alcance = alcance_de_validacion();
    let espia = Espia::default();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: Some(&alcance),
    };
    for herramienta in ["list_courses", "list_pending_work", "get_my_grades"] {
        let error = registro
            .invocar(
                &Pedido {
                    nombre: herramienta,
                    argumentos: &json!({}),
                },
                &contexto,
            )
            .expect_err("sin curso declarado no se lee");
        let texto = error.texto_wire();
        assert!(
            texto.contains("necesita el identificador de un curso declarado"),
            "{herramienta}: {texto}"
        );
    }
    assert!(
        espia.pedidas().is_empty(),
        "no se debió preguntar nada al Campus: {:?}",
        espia.pedidas()
    );
}

#[test]
fn en_validacion_el_curso_declarado_se_lee_y_el_no_declarado_se_para_antes() {
    let alcance = alcance_de_validacion();
    let espia = Espia::default();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: Some(&alcance),
    };

    let declarado = registro.invocar(
        &Pedido {
            nombre: "list_course_participants",
            argumentos: &json!({"course_id": 91001}),
        },
        &contexto,
    );
    assert!(declarado.is_ok(), "{declarado:?}");
    assert!(
        espia
            .pedidas()
            .contains(&"core_enrol_get_enrolled_users".to_owned())
    );

    // El curso 92001 es el que está en marcha: fuera de la lista, y ni se pregunta por él.
    let antes = espia.pedidas().len();
    let error = registro
        .invocar(
            &Pedido {
                nombre: "list_course_participants",
                argumentos: &json!({"course_id": 92001}),
            },
            &contexto,
        )
        .expect_err("92001 no está declarado");
    assert_eq!(
        error.texto_wire(),
        "Error executing tool list_course_participants: el curso 92001 no está declarado para la \
         validación"
    );
    assert_eq!(
        espia.pedidas().len(),
        antes,
        "el curso no declarado no debió tocar el transporte"
    );
    // Y en ningún momento se pidió el catálogo de matrículas para clasificar nada.
    assert!(!espia.leyo_algun_curso(), "{:?}", espia.pedidas());
}

#[test]
fn sin_alcance_el_registro_se_comporta_como_el_piloto_sintetico() {
    let espia = Espia::default();
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: None,
    };
    // `list_courses` con el transporte sintético de verdad devuelve cursos; aquí el espía no la
    // conoce, pero lo que importa es que la guarda no la intercepta.
    let respuesta = registro.invocar(
        &Pedido {
            nombre: "list_courses",
            argumentos: &json!({}),
        },
        &contexto,
    );
    let texto = match respuesta {
        Ok(salida) => salida.texto,
        Err(error) => error.texto_wire(),
    };
    assert!(
        !texto.contains("curso declarado"),
        "sin alcance no hay guarda: {texto}"
    );
}

#[test]
fn cada_herramienta_del_registro_esta_clasificada_o_pide_curso() {
    let alcance = alcance_de_validacion();
    let espia = Espia::default();
    let contexto = Contexto {
        transporte: &espia,
        ahora: 0,
        alcance: Some(&alcance),
    };
    let registro = Registro::del_piloto();
    for nombre in registro.nombres() {
        let sin_curso = SIN_CURSO.contains(&nombre);
        let escape = ESCAPES.contains(&nombre);
        // Sin argumentos: es el caso más permisivo que puede llegar de un cliente, y el que tiene
        // que quedar parado cuando la herramienta no está en `SIN_CURSO`.
        let argumentos = json!({});
        let resultado = registro.invocar(
            &Pedido {
                nombre,
                argumentos: &argumentos,
            },
            &contexto,
        );
        if escape {
            // Un escape no pasa nunca, ni con curso ni sin él.
            let error = resultado.expect_err("un escape no se atiende");
            assert!(
                error.texto_wire().contains("ninguna lista de cursos acota"),
                "{nombre}: {}",
                error.texto_wire()
            );
        } else if sin_curso {
            // Puede fallar por otras razones (el espía no sirve todas las funciones), pero nunca
            // por la guarda.
            if let Err(error) = resultado {
                assert!(
                    !error.texto_wire().contains("curso declarado"),
                    "{nombre} está en SIN_CURSO y la guarda la paró"
                );
            }
        } else {
            let error = resultado.expect_err("sin curso no se atiende");
            assert!(
                error
                    .texto_wire()
                    .contains("necesita el identificador de un curso declarado"),
                "{nombre}: {}",
                error.texto_wire()
            );
        }
    }
    assert!(
        matches!(
            alcance.comprobar(92001),
            Err(FueraDeAlcance::CursoNoDeclarado { .. })
        ),
        "el curso en marcha no puede estar declarado"
    );
}

/// La guarda, por el despacho que usa el binario: `invocar_con_alcance`.
///
/// Las pruebas de arriba montan el `Contexto` a mano; esta comprueba la costura pública que
/// conecta la CLI y el servidor MCP con el registro, que es la que puede quedarse sin poner.
#[test]
fn el_despacho_con_alcance_para_la_llamada_antes_de_tocar_el_campus() {
    use campus_protocol::despacho::invocar_con_alcance;

    let alcance = alcance_de_validacion();
    let espia = Espia::default();

    // Un curso declarado: la guarda deja pasar y la petición sale hacia el transporte (el espía no
    // sirve `core_course_get_contents`, así que la lectura falla después, ya con la petición hecha).
    let _ = invocar_con_alcance(
        &Pedido {
            nombre: "list_course_contents",
            argumentos: &json!({"course_id": 91001}),
        },
        &espia,
        0,
        Some(&alcance),
    );
    assert_eq!(
        espia.pedidas(),
        vec!["core_course_get_contents".to_owned()],
        "la lectura del curso declarado tiene que llegar al transporte"
    );

    // Un curso que no está declarado —el que está en marcha (2026/2027)— no llega ni a pedirse.
    let antes = espia.pedidas().len();
    let error = invocar_con_alcance(
        &Pedido {
            nombre: "list_course_contents",
            argumentos: &json!({"course_id": 92001}),
        },
        &espia,
        0,
        Some(&alcance),
    )
    .expect_err("92001 no está declarado");
    assert!(
        error.texto_wire().contains("no está declarado"),
        "{}",
        error.texto_wire()
    );

    // Y el escape tampoco, aunque lleve un curso declarado dentro.
    let escape = invocar_con_alcance(
        &Pedido {
            nombre: "call_student_read",
            argumentos: &json!({
                "function": "core_course_get_contents",
                "arguments": {"courseid": 91001},
            }),
        },
        &espia,
        0,
        Some(&alcance),
    )
    .expect_err("un escape no se atiende");
    assert!(
        escape
            .texto_wire()
            .contains("ninguna lista de cursos acota"),
        "{}",
        escape.texto_wire()
    );
    assert_eq!(
        espia.pedidas().len(),
        antes,
        "ni el curso no declarado ni el escape pueden tocar el transporte"
    );
}
