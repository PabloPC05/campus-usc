//! El envoltorio del registro no rompe la paridad de las dos herramientas de texto.
//!
//! `tests/recursos.rs` llama a las funciones puras —`descripcion_del_proyecto` y
//! `listar_capacidades`— porque cuando se escribió no estaban registradas. Ahora sí lo están
//! (`describe_mcp_usc` y `list_student_capabilities` en el registro del piloto), y entre el JSON del
//! cable y esas funciones hay un envoltorio: el que traduce los argumentos, pone los defectos y
//! convierte el valor en el texto de `content[0].text`.
//!
//! Esta prueba recorre **los mismos casos** de `fixtures/golden/recursos_cases.json`, con el mismo
//! `Guion` de Campus de mentira y el mismo instante de reloj, pero entrando por
//! [`Registro::invocar`]. Si un caso no coincide, el fallo es del envoltorio y no del oráculo: el
//! dorado no se toca.
//!
//! Los recursos y los prompts no pasan por `tools/call`, así que no entran aquí.

use std::path::PathBuf;
use std::sync::LazyLock;

use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_protocol::Registro;
use campus_protocol::despacho::Pedido;
use campus_protocol::registro::Contexto;
use serde_json::{Map, Value, json};

/// El reloj inyectado. Ninguna de las dos herramientas mira la hora, y el dorado se generó sin
/// reloj: si alguna empezara a mirarla, este número fijo lo delataría como una diferencia.
const AHORA: i64 = 1_765_000_000;

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/recursos_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// El Campus de mentira de `tests/recursos.rs`: contesta el `site_info` que dice el dorado y nada.
struct Guion {
    motor: MetodoAcceso,
    sitio: Value,
}

impl Guion {
    fn segun_el_dorado(motor: &str) -> Self {
        let funciones: Vec<Value> = DORADO["funciones_del_token"]
            .as_array()
            .expect("el dorado trae las funciones del token")
            .iter()
            .map(|nombre| json!({ "name": nombre, "version": "4.5" }))
            .collect();
        let motor = match motor {
            "sesion" => MetodoAcceso::SesionHttp,
            _ => MetodoAcceso::WebserviceRest,
        };
        Self {
            motor,
            sitio: json!({
                "sitename": "Campus Virtual <b>USC</b>",
                "fullname": "Alumno Sintético",
                "userid": DORADO["usuario"],
                "uploadfiles": 1,
                "functions": funciones,
            }),
        }
    }
}

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad {
            user_id: DORADO["usuario"].as_i64().unwrap_or_default(),
        })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        if funcion == "core_webservice_get_site_info" {
            return Ok(self.sitio.clone());
        }
        Err(TransporteError::FuncionNoDisponible {
            funcion: funcion.to_owned(),
        })
    }

    fn metodo(&self) -> MetodoAcceso {
        self.motor
    }
}

/// Los argumentos de un caso, como objeto (o vacío si no hay).
fn argumentos(caso: &Value) -> Map<String, Value> {
    caso["argumentos"].as_object().cloned().unwrap_or_default()
}

#[test]
fn el_registro_reproduce_el_dorado_de_las_dos_herramientas_de_texto() {
    let registro = Registro::del_piloto();
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    // Once desde que el dorado cubre también `category: ""` y `access: ""`, que el oráculo
    // rechaza: el envoltorio no puede convertir un valor vacío en «no lo dijo».
    assert_eq!(
        casos.len(),
        11,
        "el dorado tiene que traer los once casos de herramienta"
    );
    let mut fallos: Vec<String> = Vec::new();
    let mut cubiertos = 0usize;
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let esperado = caso["texto"].as_str().expect("texto");
        if !matches!(
            herramienta,
            "describe_mcp_usc" | "list_student_capabilities"
        ) {
            fallos.push(format!(
                "--- {nombre}\nel dorado trae {herramienta}, que esta prueba no cubre"
            ));
            continue;
        }
        if !registro.contiene(herramienta) {
            fallos.push(format!(
                "--- {nombre}\n{herramienta} no está en el registro del piloto"
            ));
            continue;
        }
        let guion = Guion::segun_el_dorado(caso["motor"].as_str().unwrap_or_default());
        let contexto = Contexto {
            transporte: &guion,
            ahora: AHORA,
            alcance: None,
        };
        let obtenido = match registro.invocar(
            &Pedido {
                nombre: herramienta,
                argumentos: &caso["argumentos"],
            },
            &contexto,
        ) {
            Ok(respuesta) => respuesta.texto,
            Err(error) => error.texto_wire(),
        };
        cubiertos += 1;
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {:?}\ndorado:\n{esperado}\nregistro:\n{obtenido}",
                argumentos(caso)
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
    assert_eq!(
        cubiertos,
        casos.len(),
        "se quedaron casos sin pasar por el registro"
    );
}

#[test]
fn las_dos_herramientas_de_texto_se_anuncian_con_la_entrada_del_oraculo() {
    let registro = Registro::del_piloto();
    let anunciadas = registro.nombres();
    for nombre in ["describe_mcp_usc", "list_student_capabilities"] {
        assert!(registro.contiene(nombre), "{nombre} no está en el registro");
        assert!(
            anunciadas.contains(&nombre),
            "{nombre} está registrada pero no se anuncia en tools/list"
        );
    }
    // La entrada de `tools/list` de las dos sale del manifiesto copiado del oráculo, no de un
    // esquema escrito a mano aquí.
    let implementadas: Vec<&str> = campus_protocol::herramientas_implementadas()
        .iter()
        .filter_map(|entrada| entrada.get("name").and_then(Value::as_str))
        .collect();
    assert!(implementadas.contains(&"describe_mcp_usc"));
    assert!(implementadas.contains(&"list_student_capabilities"));
}
