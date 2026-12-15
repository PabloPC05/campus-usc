//! Paridad del envoltorio del registro para las cuatro herramientas de calendario y cuestionarios.
//!
//! `rust/crates/campus-auth/tests/calendario.rs` prueba las funciones del módulo directamente. Lo
//! que falta por demostrar es lo de en medio: que el registro traduce los argumentos JSON a esas
//! funciones —un defecto mal puesto, un `days` que no llega, un `course_ids` que se pierde— sin
//! romper la paridad. Aquí se recorren los mismos 22 casos de
//! `rust/fixtures/golden/p1_calendario_cases.json` llamando por [`Registro::invocar`] y se compara
//! el texto de cable, con su prefijo `Error executing tool …` incluido.
//!
//! El Campus de mentira es el mismo: los payloads salen de `rust/fixtures/moodle/` y las funciones
//! habilitadas del token, del gateway que el dorado apunta en cada caso. El reloj es el `ahora` del
//! dorado, porque `list_upcoming_events` calcula su ventana con él.
//!
//! Nada de esto habla con la USC: los payloads son sintéticos.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::Mutex;

use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_protocol::Registro;
use campus_protocol::despacho::Pedido;
use campus_protocol::registro::Contexto;
use serde_json::{Value, json};

/// El nombre con el que Moodle devuelve la lista de funciones habilitadas del token.
const SITIO: &str = "core_webservice_get_site_info";

/// Las cuatro herramientas que este fichero cubre, con el nombre del oráculo.
const HERRAMIENTAS: [&str; 4] = [
    "list_calendar_events",
    "list_upcoming_events",
    "get_work_item",
    "get_quiz_attempt_summary",
];

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/p1_calendario_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

/// Los payloads del calendario, tal y como los escribió el generador del dorado.
static RESPUESTAS: LazyLock<BTreeMap<String, Value>> = LazyLock::new(|| {
    let mut mapa = BTreeMap::new();
    for nombre in DORADO["fixtures"]
        .as_object()
        .expect("el dorado dice qué fixtures usa")
        .keys()
    {
        let ruta = raiz().join("moodle").join(format!("{nombre}.json"));
        let texto = std::fs::read_to_string(&ruta)
            .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
        mapa.insert(
            nombre.clone(),
            serde_json::from_str(&texto).expect("el fixture de Moodle es JSON"),
        );
    }
    mapa
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// El Campus de mentira: contesta los payloads del calendario y apunta lo que se le pidió.
struct Guion {
    usuario: i64,
    funciones: Vec<String>,
    pedidas: Mutex<Vec<(String, Value)>>,
}

impl Guion {
    fn nuevo(funciones: &[String]) -> Self {
        Self {
            usuario: DORADO["usuario"].as_i64().unwrap_or_default(),
            funciones: funciones.to_vec(),
            pedidas: Mutex::new(Vec::new()),
        }
    }

    /// Todas las llamadas al Campus, en orden.
    fn registro(&self) -> Vec<Value> {
        self.pedidas
            .lock()
            .expect("sin envenenar")
            .iter()
            .map(|(funcion, argumentos)| json!([funcion, argumentos]))
            .collect()
    }

    /// Las llamadas de datos, sin el `site_info` que el Campus de mentira del oráculo no registra.
    fn lecturas(&self) -> Vec<Value> {
        self.registro()
            .into_iter()
            .filter(|llamada| llamada[0] != json!(SITIO))
            .collect()
    }
}

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad {
            user_id: self.usuario,
        })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        self.pedidas
            .lock()
            .expect("sin envenenar")
            .push((funcion.to_owned(), argumentos.clone()));
        if funcion == SITIO {
            return Ok(json!({
                "userid": self.usuario,
                "functions": self
                    .funciones
                    .iter()
                    .map(|nombre| json!({ "name": nombre }))
                    .collect::<Vec<Value>>(),
            }));
        }
        RESPUESTAS
            .get(funcion)
            .cloned()
            .ok_or_else(|| TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            })
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

fn el_guion_de(caso: &Value) -> Guion {
    let nombre = caso["gateway"].as_str().expect("cada caso dice su gateway");
    let funciones: Vec<String> = DORADO["gateways"][nombre]
        .as_array()
        .unwrap_or_else(|| panic!("el dorado no describe el gateway {nombre}"))
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    Guion::nuevo(&funciones)
}

#[test]
fn las_cuatro_herramientas_estan_en_el_registro_del_piloto() {
    let registro = Registro::del_piloto();
    for nombre in HERRAMIENTAS {
        assert!(registro.contiene(nombre), "{nombre} no está registrada");
    }
}

#[test]
fn el_registro_reproduce_el_texto_de_cable_del_oraculo() {
    let registro = Registro::del_piloto();
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert_eq!(casos.len(), 22, "el dorado del calendario tiene 22 casos");
    let ahora = DORADO["ahora"]
        .as_i64()
        .expect("el dorado fija el instante de `ahora`");
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("cada caso trae su texto");
        let guion = el_guion_de(caso);
        let contexto = Contexto {
            transporte: &guion,
            ahora,
            alcance: None,
        };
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
            continue;
        }
        // Y los argumentos que salieron hacia el Campus son los del oráculo: es donde se ve si el
        // envoltorio tradujo bien la ventana temporal, el límite de la página y la lista de cursos.
        let esperadas = caso["pedidas"]
            .as_array()
            .expect("cada caso apunta sus llamadas");
        let pedidas = guion.lecturas();
        if &pedidas != esperadas {
            fallos.push(format!(
                "--- {nombre}: las llamadas al Campus no son las del oráculo\ndorado: {}\n\
                 registro: {}",
                Value::Array(esperadas.clone()),
                Value::Array(pedidas)
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de {} casos no coinciden por el registro:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}
