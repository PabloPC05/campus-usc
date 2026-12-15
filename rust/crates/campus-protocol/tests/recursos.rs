//! Paridad de las superficies de recurso, los prompts y el catálogo contra el oráculo Python.
//!
//! `rust/tools/python-oracle/make_recursos_goldens.py` ejecuta el servidor Python del repositorio,
//! pide `list_resources()` y `list_prompts()`, lee cada recurso, compone cada prompt y llama a
//! `describe_mcp_usc` y a `list_student_capabilities` con un Campus de mentira. Guarda el texto
//! exacto y aquí se reproduce con Rust y se compara byte a byte.
//!
//! Lo que se comprueba:
//!
//! - las dos listas (`resources/list` y `prompts/list`), con el nombre, el título, la descripción,
//!   la URI, el `mimeType` y los argumentos de cada prompt, en el orden del oráculo;
//! - el contenido de los cuatro recursos y el error de una URI desconocida;
//! - el texto de los cuatro prompts, incluidos los errores de validación y los del SDK;
//! - el JSON de `describe_mcp_usc` y de `list_student_capabilities` con token y con sesión, con el
//!   mismo texto que pondría el despacho en `content[0].text`.
//!
//! Lo que no se comprueba: nada de esto habla con la USC. Los payloads son sintéticos y lo único
//! que demuestra la coincidencia es que el port reproduce al oráculo, no que el oráculo acierte.

use std::path::PathBuf;
use std::sync::LazyLock;

use campus_auth::capacidades::listar_capacidades;
use campus_auth::servicio::ServicioError;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_core::proyecto::descripcion_del_proyecto;
use campus_protocol::recursos::{
    leer_recurso, prompts, recursos, renderizar_prompt, texto_de_contenido,
};
use serde_json::{Map, Value, json};

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/recursos_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// El Campus de mentira: contesta el `site_info` que dice el dorado y nada más.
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

/// El texto que el despacho pondría en `content[0].text` para una herramienta.
fn texto_de_herramienta(nombre: &str, resultado: Result<Value, ServicioError>) -> String {
    match resultado {
        Ok(valor) => serde_json::to_string_pretty(&valor).expect("un valor JSON siempre serializa"),
        Err(error) => format!("Error executing tool {nombre}: {}", error.mensaje()),
    }
}

fn pretty(valor: &Value) -> String {
    serde_json::to_string_pretty(valor).expect("un valor JSON siempre serializa")
}

/// Los argumentos de un caso del dorado, como mapa (o vacío si no hay).
fn argumentos(caso: &Value) -> Map<String, Value> {
    caso["argumentos"].as_object().cloned().unwrap_or_default()
}

#[test]
fn las_dos_listas_son_las_del_oraculo() {
    let recursos_esperados = pretty(&DORADO["superficie"]["resources"]);
    let recursos_obtenidos = pretty(&Value::Array(recursos()));
    assert_eq!(
        recursos_obtenidos, recursos_esperados,
        "los recursos anunciados no son los del oráculo"
    );
    let prompts_esperados = pretty(&DORADO["superficie"]["prompts"]);
    let prompts_obtenidos = pretty(&Value::Array(prompts()));
    assert_eq!(
        prompts_obtenidos, prompts_esperados,
        "los prompts anunciados no son los del oráculo"
    );
}

#[test]
fn cada_recurso_sirve_el_contenido_del_oraculo() {
    let casos = DORADO["recursos"]
        .as_array()
        .expect("recursos es una lista");
    assert_eq!(
        casos.len(),
        5,
        "el dorado tiene que traer los cuatro y uno roto"
    );
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let uri = caso["uri"].as_str().expect("cada recurso tiene uri");
        let esperado = caso["texto"].as_str().expect("cada recurso tiene texto");
        let obtenido = match leer_recurso(uri) {
            Ok(contenido) => {
                let mime_esperado = caso["mime_type"].as_str().unwrap_or_default();
                if contenido.mime_type != mime_esperado {
                    fallos.push(format!(
                        "--- {uri}\nmimeType dorado: {mime_esperado}\nmimeType rust: {}",
                        contenido.mime_type
                    ));
                }
                texto_de_contenido(&contenido.valor)
            }
            Err(error) => error.texto_wire(),
        };
        if obtenido != esperado {
            fallos.push(format!("--- {uri}\ndorado:\n{esperado}\nrust:\n{obtenido}"));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de {} lecturas de recurso no coinciden:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn cada_prompt_produce_el_texto_del_oraculo() {
    let casos = DORADO["prompts_render"]
        .as_array()
        .expect("prompts_render es una lista");
    assert!(
        casos.len() >= 15,
        "el dorado tiene muy pocos textos de prompt"
    );
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let argumentos = argumentos(caso);
        let esperado = caso["texto"].as_str().expect("cada caso tiene texto");
        let obtenido = match renderizar_prompt(nombre, &argumentos) {
            Ok(texto) => texto,
            Err(error) => error.texto_wire(),
        };
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({argumentos:?})\ndorado:\n{esperado}\nrust:\n{obtenido}"
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de {} prompts no coinciden:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn describe_y_catalogo_reproducen_el_texto_del_oraculo() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(
        casos.len() >= 8,
        "el dorado tiene muy pocos casos de herramienta"
    );
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let argumentos = argumentos(caso);
        let esperado = caso["texto"].as_str().expect("texto");
        let obtenido = match herramienta {
            "describe_mcp_usc" => texto_de_herramienta(herramienta, Ok(descripcion_del_proyecto())),
            "list_student_capabilities" => {
                let guion = Guion::segun_el_dorado(caso["motor"].as_str().unwrap_or_default());
                let categoria = argumentos.get("category").and_then(Value::as_str);
                let acceso = argumentos.get("access").and_then(Value::as_str);
                let solo_disponibles = argumentos
                    .get("available_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                texto_de_herramienta(
                    herramienta,
                    listar_capacidades(&guion, categoria, acceso, solo_disponibles),
                )
            }
            otra => panic!("el dorado trae una herramienta que esta prueba no conoce: {otra}"),
        };
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {argumentos:?}\ndorado:\n{esperado}\nrust:\n{obtenido}"
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de {} casos no coinciden:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn un_argumento_con_el_tipo_equivocado_se_informa_en_castellano() {
    // Esta es la diferencia declarada del módulo: el texto de un error de tipo lo pone pydantic en
    // el oráculo, así que no hay dorado que lo cubra. Lo que sí se comprueba es que no se inventa
    // una respuesta: el prompt no se compone con un valor que no vale.
    let caso = |pares: &[(&str, Value)]| -> Map<String, Value> {
        pares
            .iter()
            .map(|(clave, valor)| ((*clave).to_owned(), valor.clone()))
            .collect()
    };
    let error = renderizar_prompt("daily_briefing", &caso(&[("days", json!("mañana"))]))
        .expect_err("un texto no es un entero");
    assert_eq!(
        error.texto_wire(),
        "Error rendering prompt daily_briefing: days tiene que ser un entero"
    );
    let error = renderizar_prompt("exam_planning", &caso(&[("academic_year", Value::Null)]))
        .expect_err("un nulo no es un curso académico");
    assert_eq!(
        error.mensaje(),
        "academic_year tiene que ser un texto",
        "un nulo cuenta como argumento dado, como en el SDK"
    );
    let sin_argumentos =
        renderizar_prompt("exam_planning", &Map::new()).expect_err("academic_year es obligatorio");
    assert_eq!(
        sin_argumentos.texto_wire(),
        "Missing required arguments: {'academic_year'}"
    );
}

#[test]
fn los_recursos_y_los_prompts_son_los_cuatro_de_siempre() {
    assert_eq!(recursos().len(), 4);
    assert_eq!(prompts().len(), 4);
    let uris: Vec<&str> = campus_protocol::recursos::RECURSOS
        .iter()
        .map(|recurso| recurso.uri)
        .collect();
    assert_eq!(
        uris,
        vec![
            "usc://about",
            "usc://safety",
            "usc://compatibility",
            "usc://workflows"
        ]
    );
    assert!(leer_recurso("usc://no-existe").is_err());
    assert!(renderizar_prompt("no_existe", &Map::new()).is_err());
}
