//! Paridad diferencial de las lecturas P1 de calendario y cuestionarios contra el oráculo Python.
//!
//! `rust/tools/python-oracle/make_p1_calendario_goldens.py` ejecuta el servidor del Python con un
//! Campus de mentira y el reloj congelado, y guarda para cada caso el texto exacto que el servidor
//! pone en `content[0].text`. Aquí se llama a las funciones de [`campus_auth::calendario`] con los
//! **mismos** payloads —los de `rust/fixtures/moodle/`— y se compara el texto byte a byte, con la
//! misma regla que el despacho:
//!
//! ```text
//! Ok(valor)  => serde_json::to_string_pretty(&valor).unwrap()
//! Err(error) => format!("Error executing tool HERRAMIENTA: {}", error.mensaje())
//! ```
//!
//! También se comparan los argumentos que salen hacia el Campus (`pedidas`), que es donde se ve si
//! la ventana de `list_upcoming_events` y el `limitnum` de la paginación son los del oráculo.
//!
//! Qué **no** prueba: nada de esto habla con la USC. Los payloads son sintéticos y escritos a mano;
//! que Rust y el oráculo coincidan con estos bytes no dice qué devuelve el Campus de verdad.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::Mutex;

use campus_auth::calendario;
use campus_auth::servicio::ServicioError;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use serde_json::{Value, json};

/// El nombre con el que Moodle devuelve la lista de funciones habilitadas del token.
const SITIO: &str = "core_webservice_get_site_info";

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

fn entero(argumentos: &Value, clave: &str) -> i64 {
    argumentos
        .get(clave)
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("el caso no trae {clave}"))
}

fn entero_por_defecto(argumentos: &Value, clave: &str, por_defecto: i64) -> i64 {
    argumentos
        .get(clave)
        .and_then(Value::as_i64)
        .unwrap_or(por_defecto)
}

fn lista_de_enteros(argumentos: &Value, clave: &str) -> Option<Vec<i64>> {
    argumentos.get(clave).map(|valor| {
        valor
            .as_array()
            .unwrap_or_else(|| panic!("{clave} debería ser una lista"))
            .iter()
            .map(|item| item.as_i64().expect("{clave} debería traer enteros"))
            .collect()
    })
}

fn booleano(argumentos: &Value, clave: &str, por_defecto: bool) -> bool {
    argumentos
        .get(clave)
        .and_then(Value::as_bool)
        .unwrap_or(por_defecto)
}

/// Lo mismo que hace el despacho con el resultado de una herramienta.
fn texto(herramienta: &str, resultado: Result<Value, ServicioError>) -> String {
    match resultado {
        Ok(valor) => serde_json::to_string_pretty(&valor).expect("el valor se serializa"),
        Err(error) => format!("Error executing tool {herramienta}: {}", error.mensaje()),
    }
}

/// El traductor del caso: la herramienta del oráculo con los argumentos del dorado.
fn ejecutar(caso: &Value, guion: &Guion, ahora: i64) -> String {
    let herramienta = caso["herramienta"]
        .as_str()
        .expect("cada caso dice su herramienta");
    let argumentos = &caso["argumentos"];
    let cursos = lista_de_enteros(argumentos, "course_ids");
    match herramienta {
        "list_calendar_events" => texto(
            herramienta,
            calendario::eventos_de_calendario(
                guion,
                entero(argumentos, "start"),
                entero(argumentos, "end"),
                cursos.as_deref(),
                booleano(argumentos, "include_user_events", true),
                booleano(argumentos, "include_site_events", true),
            ),
        ),
        "list_upcoming_events" => texto(
            herramienta,
            calendario::eventos_proximos(
                guion,
                ahora,
                entero_por_defecto(argumentos, "days", 60),
                cursos.as_deref(),
                entero_por_defecto(argumentos, "limit", 50),
            ),
        ),
        "get_work_item" => texto(
            herramienta,
            calendario::elemento_de_trabajo(guion, entero(argumentos, "event_id")),
        ),
        "get_quiz_attempt_summary" => {
            texto(herramienta, calendario::resumen_de_intento_no_disponible())
        }
        otra => panic!("el dorado trae un caso sin traductor: {otra}"),
    }
}

#[test]
fn las_lecturas_de_calendario_reproducen_el_texto_del_oraculo() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(casos.len() >= 20, "el dorado tiene muy pocos casos");
    let ahora = DORADO["ahora"]
        .as_i64()
        .expect("el dorado fija el instante de `ahora`");
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let esperado = caso["texto"].as_str().expect("cada caso trae su texto");
        let guion = el_guion_de(caso);
        let obtenido = ejecutar(caso, &guion, ahora);
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre}\ndorado:\n{esperado}\nrust:\n{obtenido}"
            ));
            continue;
        }
        let esperadas = caso["pedidas"]
            .as_array()
            .expect("cada caso apunta sus llamadas");
        let pedidas = guion.lecturas();
        if &pedidas != esperadas {
            fallos.push(format!(
                "--- {nombre}: las llamadas al Campus no son las del oráculo\ndorado: \
                 {}\nrust: {}",
                Value::Array(esperadas.clone()),
                Value::Array(pedidas)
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
fn el_dorado_cubre_las_cuatro_herramientas() {
    let mut herramientas: Vec<&str> = DORADO["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .filter_map(|caso| caso["herramienta"].as_str())
        .collect();
    herramientas.sort_unstable();
    herramientas.dedup();
    assert_eq!(
        herramientas,
        vec![
            "get_quiz_attempt_summary",
            "get_work_item",
            "list_calendar_events",
            "list_upcoming_events",
        ]
    );
}

#[test]
fn sin_la_funcion_en_el_token_no_se_pide_la_lectura() {
    // El oráculo comprueba la capacidad antes de invocar: del Campus solo sale el `site_info`.
    let guion = Guion::nuevo(&[]);
    let error = calendario::eventos_de_calendario(&guion, 0, 10, None, true, true)
        .expect_err("sin la función no hay lectura");
    assert_eq!(
        error.mensaje(),
        "El token de Moodle no habilita estas funciones requeridas: \
         core_calendar_get_calendar_events"
    );
    let pedidas = guion.registro();
    assert_eq!(
        pedidas,
        vec![json!([SITIO, {}])],
        "solo se preguntó el site_info"
    );
}

#[test]
fn el_detalle_no_necesita_que_el_token_habilite_el_listado() {
    // `get_work_item` no pasa por la lista blanca del oráculo: pide el evento y ya está.
    let guion = Guion::nuevo(&["core_calendar_get_calendar_event_by_id".to_owned()]);
    let valor = calendario::elemento_de_trabajo(&guion, 21).expect("el detalle llega");
    assert_eq!(valor["event_id"], json!(21));
    assert_eq!(valor["module"], json!("assign"));
    assert_eq!(
        guion.registro(),
        vec![json!([
            "core_calendar_get_calendar_event_by_id",
            { "eventid": 21 }
        ])]
    );
}

#[test]
fn el_listado_sin_filtro_normaliza_los_cursos_vacios() {
    // `course_ids or []` en el oráculo: una lista vacía no filtra, y la página se pide con el
    // límite de la herramienta y no con el máximo.
    let guion = Guion::nuevo(&["core_calendar_get_action_events_by_timesort".to_owned()]);
    let vacios: Vec<i64> = Vec::new();
    let valor = calendario::eventos_proximos(&guion, 1_768_471_200, 60, Some(&vacios), 50)
        .expect("la lista llega");
    assert_eq!(
        valor.as_array().expect("es una lista").len(),
        3,
        "sin filtro no se cae ningún evento"
    );
    assert_eq!(
        guion.registro(),
        vec![json!([
            "core_calendar_get_action_events_by_timesort",
            {
                "timesortfrom": 1_768_471_200,
                "timesortto": 1_773_655_200,
                "aftereventid": 0,
                "limitnum": 50,
            }
        ])]
    );
}
