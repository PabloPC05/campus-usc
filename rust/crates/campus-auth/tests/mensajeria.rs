//! Paridad diferencial de las seis lecturas P1 de mensajería y foros contra el oráculo Python.
//!
//! `rust/tools/python-oracle/make_p1_mensajeria_goldens.py` ejecuta el servidor del Python con un
//! Campus de mentira y guarda, para cada caso, el texto exacto que la herramienta devolvería y la
//! lista de invocaciones que hizo falta —con sus argumentos—. Aquí se llama a las funciones de
//! [`campus_auth::mensajeria`] con el mismo guion de payloads y se compara el texto byte a byte.
//!
//! Estas seis lecturas todavía no están en el registro (`campus-protocol::p1`), así que la prueba
//! llama a la función directamente y compone el mismo texto que compondrá el despacho:
//! `to_string_pretty` para el valor y `Error executing tool <herramienta>: <mensaje>` para el error.
//!
//! Qué cubre, y qué no:
//!
//! - cubre la forma de la respuesta, el orden de las claves, los recortes, el HTML saneado, la
//!   heurística de foros de novedades, el corte por antigüedad, el orden de los avisos, la unión de
//!   contactos y todos los mensajes de validación;
//! - cubre también los argumentos con los que se pide cada función de Moodle, no solo la salida: un
//!   `useridto` de más o de menos también es una diferencia;
//! - **no** prueba compatibilidad con la USC: los payloads son sintéticos y escritos a mano. Que
//!   Rust y el oráculo coincidan con estos bytes no dice nada de lo que Moodle devuelve de verdad.

use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::Mutex;

use campus_auth::mensajeria;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use serde_json::Value;

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/p1_mensajeria_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// El fixture de Moodle con el nombre que el dorado le dio.
fn fixture(nombre: &str) -> Value {
    let ruta = raiz().join("moodle").join(format!("{nombre}.json"));
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el fixture de Moodle es JSON")
}

/// Una respuesta que el Campus de mentira tiene que servir, en orden.
struct Respuesta {
    funcion: String,
    argumentos: Value,
    payload: Value,
}

/// El Campus de mentira de un caso: sirve su guion y apunta lo que se le pidió.
struct Guion {
    usuario: i64,
    pendientes: Mutex<Vec<Respuesta>>,
    pedidas: Mutex<Vec<(String, Value)>>,
}

impl Guion {
    fn del_caso(caso: &Value) -> Self {
        let usuario = DORADO["usuario"]
            .as_i64()
            .expect("el dorado dice el usuario");
        let crudos = caso["intercambios"]
            .as_array()
            .expect("cada caso trae su guion");
        let mut pendientes: Vec<Respuesta> = crudos
            .iter()
            .map(|intercambio| Respuesta {
                funcion: intercambio["funcion"]
                    .as_str()
                    .expect("la función del guion")
                    .to_owned(),
                argumentos: intercambio["argumentos"].clone(),
                payload: fixture(
                    intercambio["fixture"]
                        .as_str()
                        .expect("el fixture del guion"),
                ),
            })
            .collect();
        pendientes.reverse();
        Self {
            usuario,
            pendientes: Mutex::new(pendientes),
            pedidas: Mutex::new(Vec::new()),
        }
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
        let mut pendientes = self.pendientes.lock().expect("sin envenenar");
        let Some(respuesta) = pendientes.pop() else {
            return Err(TransporteError::Protocolo(format!(
                "el guion del caso se acabó antes de pedir {funcion}"
            )));
        };
        if respuesta.funcion != funcion {
            return Err(TransporteError::Protocolo(format!(
                "el guion esperaba {} y se pidió {funcion}",
                respuesta.funcion
            )));
        }
        if respuesta.argumentos != *argumentos {
            return Err(TransporteError::Protocolo(format!(
                "argumentos distintos para {funcion}: dorado {} y rust {argumentos}",
                respuesta.argumentos
            )));
        }
        Ok(respuesta.payload)
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

fn entero(argumentos: &Value, clave: &str, por_defecto: i64) -> i64 {
    argumentos
        .get(clave)
        .and_then(Value::as_i64)
        .unwrap_or(por_defecto)
}

fn texto<'a>(argumentos: &'a Value, clave: &str, por_defecto: &'a str) -> &'a str {
    argumentos
        .get(clave)
        .and_then(Value::as_str)
        .unwrap_or(por_defecto)
}

fn logico(argumentos: &Value, clave: &str, por_defecto: bool) -> bool {
    argumentos
        .get(clave)
        .and_then(Value::as_bool)
        .unwrap_or(por_defecto)
}

fn cursos(argumentos: &Value) -> Option<Vec<i64>> {
    argumentos
        .get("course_ids")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_i64).collect::<Vec<i64>>())
}

/// La herramienta del oráculo, con los valores por defecto de su esquema.
fn ejecutar(
    herramienta: &str,
    argumentos: &Value,
    transporte: &Guion,
    ahora: i64,
) -> Result<Value, campus_auth::servicio::ServicioError> {
    match herramienta {
        "list_messages" => mensajeria::mensajes(
            transporte,
            texto(argumentos, "direction", "received"),
            texto(argumentos, "message_type", "conversations"),
            texto(argumentos, "read_status", "all"),
            entero(argumentos, "offset", 0),
            entero(argumentos, "limit", 50),
            logico(argumentos, "newest", true),
        ),
        "list_conversation_messages" => mensajeria::mensajes_de_conversacion(
            transporte,
            entero(argumentos, "conversation_id", 0),
            entero(argumentos, "offset", 0),
            entero(argumentos, "limit", 50),
            logico(argumentos, "newest", true),
            entero(argumentos, "time_from", 0),
        ),
        "list_forums" => {
            let lista = cursos(argumentos);
            mensajeria::foros(
                transporte,
                lista.as_deref(),
                entero(argumentos, "offset", 0),
                entero(argumentos, "limit", 50),
            )
        }
        "list_forum_discussions" => mensajeria::discusiones(
            transporte,
            entero(argumentos, "forum_id", 0),
            entero(argumentos, "page", 0),
            entero(argumentos, "per_page", 20),
            -1,
            0,
        ),
        "list_announcements" => {
            let lista = cursos(argumentos);
            mensajeria::anuncios(
                transporte,
                ahora,
                lista.as_deref(),
                entero(argumentos, "since_days", 30),
                entero(argumentos, "limit", 30),
            )
        }
        "search_message_contacts" => mensajeria::contactos(
            transporte,
            texto(argumentos, "query", ""),
            entero(argumentos, "limit", 20),
        ),
        otra => panic!("{otra} no es una de las seis lecturas de mensajería"),
    }
}

#[test]
fn las_lecturas_de_mensajeria_reproducen_el_texto_del_oraculo() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(casos.len() >= 30, "el dorado tiene muy pocos casos");
    let ahora = DORADO["ahora"].as_i64().expect("el dorado fija el reloj");
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("texto");
        let transporte = Guion::del_caso(caso);
        let obtenido = match ejecutar(herramienta, argumentos, &transporte, ahora) {
            Ok(valor) => serde_json::to_string_pretty(&valor).expect("el valor se serializa"),
            Err(error) => format!("Error executing tool {herramienta}: {}", error.mensaje()),
        };
        let sobrantes = transporte.pendientes.lock().expect("sin envenenar").len();
        if sobrantes > 0 {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nquedaron {sobrantes} respuestas del guion sin pedir"
            ));
            continue;
        }
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {argumentos}\ndorado:\n{esperado}\nrust:\n{obtenido}"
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
fn cada_caso_comprueba_los_argumentos_que_van_al_campus() {
    // El guion no es solo la respuesta: `Guion::invocar` falla si la función o los argumentos no son
    // los del dorado, así que este caso comprueba que la prueba de arriba no pasó por casualidad.
    let caso = DORADO["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .find(|caso| caso["nombre"].as_str() == Some("mensajes_recibidos_todos"))
        .expect("el caso de los mensajes recibidos está en el dorado");
    let transporte = Guion::del_caso(caso);
    let ahora = DORADO["ahora"].as_i64().expect("el dorado fija el reloj");
    ejecutar(
        caso["herramienta"].as_str().expect("herramienta"),
        &caso["argumentos"],
        &transporte,
        ahora,
    )
    .expect("los mensajes se leen");
    let pedidas = transporte.pedidas.lock().expect("sin envenenar");
    assert_eq!(
        pedidas.len(),
        2,
        "la sonda de no leídos es una segunda consulta"
    );
    assert!(
        pedidas
            .iter()
            .all(|(funcion, _)| funcion == "core_message_get_messages"),
        "las dos consultas son de la misma función"
    );
    assert_eq!(
        pedidas[1].1["read"],
        serde_json::json!(0),
        "la segunda consulta pregunta por los no leídos"
    );
    assert_eq!(
        pedidas[1].1["limitnum"],
        serde_json::json!(50),
        "la sonda usa el tope fijo del oráculo, no el límite pedido"
    );
}

#[test]
fn un_payload_que_no_es_lista_se_dice_con_el_texto_del_oraculo() {
    // El dorado no tiene un caso con `messages` no-lista, pero el mensaje es contrato: se comprueba
    // aquí con un Campus que contesta cualquier cosa.
    struct Roto;

    impl TransporteCampus for Roto {
        fn identidad(&self) -> Result<Identidad, TransporteError> {
            Ok(Identidad { user_id: 4242 })
        }

        fn invocar(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
            Ok(serde_json::json!({ "messages": "no soy una lista" }))
        }

        fn metodo(&self) -> MetodoAcceso {
            MetodoAcceso::WebserviceRest
        }
    }

    let error = mensajeria::mensajes(&Roto, "received", "conversations", "unread", 0, 50, true)
        .expect_err("sin lista no hay mensajes");
    assert_eq!(
        error.mensaje(),
        "Moodle no devolvió una lista válida en messages."
    );
}
