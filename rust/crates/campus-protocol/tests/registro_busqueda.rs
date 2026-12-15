//! La búsqueda a través del registro, contra el mismo dorado del oráculo.
//!
//! `tests/p1_diferencial.rs` llama al despacho, y `campus-auth/tests/busqueda.rs` llama a la función
//! directamente. Falta el camino de en medio: el envoltorio que el registro pone delante de la
//! herramienta, que es donde vive la traducción de argumentos JSON a los tipos de Rust —`query`,
//! `course_ids`, `kind`, `limit`, `offset` y `max_courses`— y donde un defecto mal puesto o una
//! lista mal leída romperían la paridad sin que fallase nada más.
//!
//! Esta prueba recorre los 26 casos de `fixtures/golden/p1_busqueda_cases.json` invocando
//! `search_campus_content` **por el registro**, con el mismo Campus de mentira que usan las otras
//! dos —los payloads de `fixtures/moodle/*_busqueda*.json`— y compara el texto de cable byte a byte
//! con el que escribió el oráculo, incluido el prefijo `Error executing tool …`.
//!
//! El reloj se fija a propósito: la búsqueda no lo usa, y así un cambio futuro que lo introduzca se
//! ve aquí. Sin alcance, que es el modo sintético del piloto: la guarda de alcance no tiene nada
//! que decir sobre una lectura sin validación contra el Campus.
//!
//! Nada de red, ni de Campus real, ni de cuentas.

use std::path::PathBuf;
use std::sync::LazyLock;

use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_protocol::Registro;
use campus_protocol::despacho::Pedido;
use campus_protocol::registro::Contexto;
use serde_json::{Value, json};

/// El nombre con el que la herramienta está registrada y con el que el oráculo la anuncia.
const HERRAMIENTA: &str = "search_campus_content";

/// La marca de tiempo de la prueba: la búsqueda no lee el reloj, y esto lo deja escrito.
const AHORA: i64 = 1_765_000_000;

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/p1_busqueda_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(nombre: &str) -> Value {
    let ruta = raiz().join("moodle").join(nombre);
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el fixture de Moodle es JSON")
}

/// El Campus de mentira: los mismos guiones que el generador del dorado, asignatura a asignatura.
struct Guion;

impl Guion {
    fn contenidos(curso: i64) -> Result<Value, TransporteError> {
        match curso {
            9 => Ok(fixture("core_course_get_contents_busqueda.json")),
            10 => Ok(fixture("core_course_get_contents_busqueda_105.json")),
            55 => Ok(fixture("core_course_get_contents_busqueda_501.json")),
            // Una asignatura que falla: se apunta en `problemas` y la búsqueda sigue.
            77 => Err(TransporteError::Http { estado: 500 }),
            // Una forma que no se puede leer: el error sube sin resultado parcial.
            78 => Ok(json!({"sections": "isto non é unha lista"})),
            otro => Err(TransporteError::Protocolo(format!(
                "El Campus de mentira no tiene contenidos de la asignatura {otro}."
            ))),
        }
    }
}

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let user_id = DORADO["usuario"].as_i64().unwrap_or_default();
        Ok(Identidad { user_id })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        if funcion == "core_course_get_enrolled_courses_by_timeline_classification" {
            return Ok(fixture(
                "core_course_get_enrolled_courses_by_timeline_classification_busqueda.json",
            ));
        }
        if funcion == "core_course_get_contents" {
            let curso = argumentos
                .get("courseid")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            return Self::contenidos(curso);
        }
        Err(TransporteError::FuncionNoDisponible {
            funcion: funcion.to_owned(),
        })
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

#[test]
fn la_herramienta_esta_registrada_con_el_nombre_del_oraculo() {
    let registro = Registro::del_piloto();
    assert!(
        registro.nombres().contains(&HERRAMIENTA),
        "{HERRAMIENTA} no está en el registro del piloto; el envoltorio no se puede probar"
    );
}

#[test]
fn el_envoltorio_del_registro_reproduce_el_texto_del_oraculo() {
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &Guion,
        ahora: AHORA,
        alcance: None,
    };
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(
        casos.len() >= 26,
        "el dorado de la búsqueda trae {} casos y se comprometieron 26",
        casos.len()
    );
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("texto");
        let pedido = Pedido {
            nombre: herramienta,
            argumentos,
        };
        let obtenido = match registro.invocar(&pedido, &contexto) {
            Ok(respuesta) => respuesta.texto,
            Err(error) => error.texto_wire(),
        };
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {argumentos}\ndorado:\n{esperado}\n\
                 registro:\n{obtenido}"
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de {} casos no coinciden pasando por el registro:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}
