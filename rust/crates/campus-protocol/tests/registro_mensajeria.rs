//! Las seis lecturas de mensajería, ahora **por el registro**, contra el dorado del oráculo.
//!
//! `rust/crates/campus-auth/tests/mensajeria.rs` prueba las funciones del dominio por dentro: les
//! pasa los argumentos ya convertidos. Lo que no probaba —porque las herramientas todavía no
//! estaban registradas— es el envoltorio que traduce el JSON del cliente a esos argumentos: los
//! valores por defecto del esquema, el orden en que se leen, el prefijo de error del despacho y el
//! texto de cable. Esta prueba recorre los mismos 33 casos del dorado
//! (`fixtures/golden/p1_mensajeria_cases.json`) llamando a [`Registro::del_piloto`], con el mismo
//! Campus de mentira y el mismo reloj, y compara el texto byte a byte.
//!
//! Si un caso no coincide, el fallo puede estar en dos sitios: en el envoltorio —un defecto mal
//! puesto, un argumento que no se traduce— o en la función portada. La prueba no adivina cuál: dice
//! el caso, el dorado y lo que sale, y quien lo lea decide. **No se toca el dorado para que pase.**
//!
//! No hay red: el transporte contesta los fixtures de `rust/fixtures/moodle/` que el propio dorado
//! nombra, en el orden en que el oráculo los pidió.
//!
//! ## Hasta dónde llega el dorado al fijar los valores por defecto
//!
//! El `Guion` compara los argumentos que van a Moodle y el texto que sale, así que un defecto del
//! envoltorio se nota siempre que se vea en uno de los dos. Comprobado rompiendo el envoltorio a
//! propósito y restaurándolo: cambiar el defecto de `direction` a `sent` hace caer tres casos, y
//! cambiar el de `limit` de `search_message_contacts` a 2 hace caer uno.
//!
//! **Dos defectos no se distinguen** con estos 33 casos, y conviene saberlo antes de fiarse:
//!
//! - `list_announcements.since_days`: el corte por antigüedad solo se ejerce con un aviso de 40
//!   días y otro de 1, así que cualquier defecto entre 2 y 39 da el mismo resultado. Cambiarlo a 31
//!   pasa la prueba sin decir nada.
//! - `search_message_contacts.limit`: el fixture devuelve cuatro contactos, así que un defecto de
//!   20, 21 o 30 no trunca y da el mismo texto; solo se notaría por debajo de 4.
//!
//! Cerrar esos dos huecos pide datos que discriminen —un aviso justo en el borde del plazo, más de
//! veinte contactos—, y eso son fixtures nuevos, no una prueba nueva.

use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_protocol::Registro;
use campus_protocol::despacho::Pedido;
use campus_protocol::registro::Contexto;
use serde_json::Value;

/// Las seis herramientas que esta prueba cubre.
const HERRAMIENTAS: [&str; 6] = [
    "list_messages",
    "list_conversation_messages",
    "list_forums",
    "list_forum_discussions",
    "list_announcements",
    "search_message_contacts",
];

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

/// El Campus de mentira de un caso: sirve su guion y comprueba lo que se le pide.
///
/// Si la función o los argumentos no son los del dorado, contesta con un error de protocolo en vez
/// de con el payload: así una diferencia de argumentos sale como caso que no coincide y no se
/// esconde detrás de un resultado que casualmente era igual.
struct Guion {
    usuario: i64,
    pendientes: Mutex<Vec<Respuesta>>,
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
        }
    }

    /// Cuántas respuestas del guion se quedaron sin pedir.
    fn sin_pedir(&self) -> usize {
        self.pendientes.lock().expect("sin envenenar").len()
    }
}

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad {
            user_id: self.usuario,
        })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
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

#[test]
fn las_seis_herramientas_de_mensajeria_coinciden_por_el_registro() {
    let registro = Registro::del_piloto();
    for herramienta in HERRAMIENTAS {
        assert!(
            registro.contiene(herramienta),
            "{herramienta} tiene que estar registrada para que su envoltorio se pueda probar"
        );
    }

    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    let ahora = DORADO["ahora"].as_i64().expect("el dorado fija el reloj");
    let mut fallos: Vec<String> = Vec::new();
    let mut cubiertos = 0usize;
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        if !HERRAMIENTAS.contains(&herramienta) {
            fallos.push(format!(
                "--- {nombre}: {herramienta} no es una de las seis lecturas de mensajería"
            ));
            continue;
        }
        cubiertos += 1;
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("texto");
        let guion = Guion::del_caso(caso);
        let contexto = Contexto {
            transporte: &guion,
            ahora,
            alcance: None,
        };
        let obtenido = match registro.invocar(
            &Pedido {
                nombre: herramienta,
                argumentos,
            },
            &contexto,
        ) {
            Ok(respuesta) => respuesta.texto,
            Err(error) => error.texto_wire(),
        };
        let sin_pedir = guion.sin_pedir();
        if sin_pedir > 0 {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nquedaron {sin_pedir} respuestas del guion sin pedir"
            ));
            continue;
        }
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {argumentos}\ndorado:\n{esperado}\nregistro:\n{obtenido}"
            ));
        }
    }
    assert_eq!(
        cubiertos,
        casos.len(),
        "el dorado tiene casos de herramientas que no son de esta tanda"
    );
    assert!(
        fallos.is_empty(),
        "{} de {} casos no coinciden:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn el_envoltorio_pone_los_valores_por_defecto_del_esquema() {
    // `list_messages` sin argumentos: el envoltorio tiene que rellenar dirección, tipo, estado,
    // paginación y orden con los defectos del oráculo, no con ceros.
    let caso = DORADO["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .find(|caso| caso["nombre"].as_str() == Some("mensajes_recibidos_todos"))
        .expect("el caso de los mensajes recibidos está en el dorado");
    let registro = Registro::del_piloto();
    let guion = Guion::del_caso(caso);
    let contexto = Contexto {
        transporte: &guion,
        ahora: DORADO["ahora"].as_i64().expect("el dorado fija el reloj"),
        alcance: None,
    };
    let respuesta = registro
        .invocar(
            &Pedido {
                nombre: "list_messages",
                argumentos: &caso["argumentos"],
            },
            &contexto,
        )
        .expect("los mensajes se leen por el registro");
    // El `Guion` ya comprueba los argumentos que van a Moodle; esto comprueba que el valor
    // estructurado que devuelve el registro es el del dorado, no solo su texto.
    assert_eq!(respuesta.valor, caso["valor"]);
    assert_eq!(
        respuesta.texto,
        caso["texto"].as_str().expect("texto del dorado")
    );
}

#[test]
fn un_argumento_que_no_es_del_tipo_se_dice_sin_llegar_al_campus() {
    // El envoltorio valida antes de invocar; el mensaje es suyo, no del oráculo, y aquí solo se
    // comprueba que el Campus no se entera y que el error sale por el cable con el prefijo.
    let registro = Registro::del_piloto();
    let guion = Guion {
        usuario: 4242,
        pendientes: Mutex::new(Vec::new()),
    };
    let contexto = Contexto {
        transporte: &guion,
        ahora: 0,
        alcance: None,
    };
    let argumentos = serde_json::json!({ "direction": 7 });
    let error = registro
        .invocar(
            &Pedido {
                nombre: "list_messages",
                argumentos: &argumentos,
            },
            &contexto,
        )
        .expect_err("una dirección numérica no es una dirección");
    assert_eq!(
        error.texto_wire(),
        "Error executing tool list_messages: direction tiene que ser un texto"
    );
    assert_eq!(guion.sin_pedir(), 0, "no se pidió nada al Campus");
}
