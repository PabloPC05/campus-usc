//! El despacho de una llamada: argumentos JSON dentro, los bloques de `content` y el
//! `structuredContent` que pondría el oráculo fuera.
//!
//! El empaquetado no es decoración: el oráculo manda un bloque por elemento en las listas y
//! `structuredContent` con `outputSchema` declarado. Un cliente que lea `content[0].text`
//! esperando la lista entera se rompe si aquí sale otra forma, y por eso las dos cosas
//! (contenido y empaquetado) se prueban por separado.
//!
//! Los mensajes de error se copian del oráculo **incluido el prefijo** que pone FastMCP
//! (`Error executing tool <nombre>: …` y `Unknown tool: …`), porque un cliente que muestre el
//! error al usuario verá ese texto y no otro.
//!
//! Las validaciones de forma de argumento que en Python hace pydantic (una lista que no es
//! lista, un campo obligatorio que falta) aquí se resuelven con el mismo mensaje que el oráculo
//! da para el caso equivalente, y esa diferencia está anotada en `docs/PARITY-LEDGER.md`.

use campus_auth::TransporteCampus;
use campus_auth::servicio::{ServicioError, listar_cursos, listar_eventos, notas};
use campus_core::decimal::{clave, numero};
use campus_core::grades::{MAX_DECIMALES, Parte, parte_desde_json, simular};
use campus_core::valores::{como_entero, truthy};
use rust_decimal::Decimal;
use serde_json::{Value, json};

/// Una llamada a una herramienta.
#[derive(Debug, Clone, Copy)]
pub struct Pedido<'a> {
    /// El nombre de la herramienta.
    pub nombre: &'a str,
    /// Los argumentos, tal y como llegaron.
    pub argumentos: &'a Value,
}

/// Lo que contesta una herramienta.
#[derive(Debug, Clone, PartialEq)]
pub struct Respuesta {
    /// El valor estructurado, por si la interfaz quiere pintarlo.
    pub valor: Value,
    /// Los textos de `content`, en orden.
    ///
    /// El oráculo (FastMCP) manda **un bloque por elemento** cuando la herramienta devuelve
    /// una lista, y un solo bloque cuando devuelve un objeto. Un cliente que haga
    /// `json.loads(content[0].text)` obtiene el primer curso, no la lista: el número de
    /// bloques es parte del contrato, no una elección de estilo.
    pub bloques: Vec<String>,
    /// `structuredContent`, cuando el contrato lo declara.
    ///
    /// Las listas van envueltas como `{"result": [...]}`, que es lo que manda FastMCP. Las
    /// herramientas que devuelven un objeto no lo envían porque el oráculo tampoco lo envía:
    /// inventarlo aquí sería prometer un campo que el contrato congelado no tiene.
    pub estructurado: Option<Value>,
}

/// Por qué no se pudo contestar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorInvocacion {
    /// La herramienta no existe en este servidor.
    #[error("Unknown tool: {nombre}")]
    Desconocida {
        /// El nombre que pidió el cliente.
        nombre: String,
    },
    /// La herramienta existe y falló; el mensaje es para el usuario.
    #[error("{mensaje}")]
    Fallo {
        /// La herramienta que falló.
        nombre: String,
        /// El mensaje sin el prefijo.
        mensaje: String,
    },
}

impl ErrorInvocacion {
    /// El texto que va en `content[0].text` con `isError: true`.
    #[must_use]
    pub fn texto_wire(&self) -> String {
        match self {
            Self::Desconocida { nombre } => format!("Unknown tool: {nombre}"),
            Self::Fallo { nombre, mensaje } => {
                format!("Error executing tool {nombre}: {mensaje}")
            }
        }
    }
}

/// Ejecuta una herramienta con el transporte y el reloj que se le pasen.
///
/// `ahora` es la marca de tiempo UTC en segundos: entra como argumento para que el
/// comportamiento sea reproducible y no dependa del reloj de la máquina al probarlo.
///
/// # Errors
///
/// [`ErrorInvocacion::Desconocida`] si el nombre no está implementado,
/// [`ErrorInvocacion::Fallo`] si la herramienta existe y no pudo contestar.
pub fn invocar(
    pedido: &Pedido<'_>,
    transporte: &dyn TransporteCampus,
    ahora: i64,
) -> Result<Respuesta, ErrorInvocacion> {
    let valor = match pedido.nombre {
        "simulate_grade" => simulate_grade(pedido.argumentos),
        "list_courses" => list_courses(pedido.argumentos, transporte),
        "list_pending_work" => list_pending_work(pedido.argumentos, transporte, ahora),
        "get_my_grades" => get_my_grades(pedido.argumentos, transporte),
        otro => {
            return Err(ErrorInvocacion::Desconocida {
                nombre: otro.to_owned(),
            });
        }
    }
    .map_err(|mensaje| ErrorInvocacion::Fallo {
        nombre: pedido.nombre.to_owned(),
        mensaje,
    })?;
    respuesta(valor).map_err(|error| ErrorInvocacion::Fallo {
        nombre: pedido.nombre.to_owned(),
        mensaje: error.to_string(),
    })
}

/// Envuelve el valor en los bloques y el `structuredContent` que pondría FastMCP.
///
/// La regla es la del oráculo y está medida, no copiada de la documentación: una lista sale
/// como **un bloque por elemento** más `structuredContent: {"result": [...]}`; un objeto sale
/// como un bloque y sin `structuredContent`.
fn respuesta(valor: Value) -> Result<Respuesta, serde_json::Error> {
    let Value::Array(elementos) = &valor else {
        return Ok(Respuesta {
            bloques: vec![serde_json::to_string_pretty(&valor)?],
            estructurado: None,
            valor,
        });
    };
    let mut bloques = Vec::with_capacity(elementos.len());
    for elemento in elementos {
        bloques.push(serde_json::to_string_pretty(elemento)?);
    }
    let estructurado = Some(json!({ "result": &valor }));
    Ok(Respuesta {
        valor,
        bloques,
        estructurado,
    })
}

fn simulate_grade(argumentos: &Value) -> Result<Value, String> {
    let partes_json = match argumentos.get("parts") {
        Some(Value::Array(partes)) if !partes.is_empty() => partes,
        _ => {
            return Err(
                "parts necesita al menos una parte con su peso, por ejemplo peso 100".to_owned(),
            );
        }
    };
    let escala = escala(argumentos)?;
    let mut construidas: Vec<Parte> = Vec::with_capacity(partes_json.len());
    let mut vistas: Vec<String> = Vec::with_capacity(partes_json.len());
    for (indice, crudo) in partes_json.iter().enumerate() {
        let parte =
            parte_desde_json(indice + 1, crudo).map_err(|error| error.mensaje().to_owned())?;
        let marca = clave(&parte.nombre);
        if vistas.contains(&marca) {
            return Err(format!(
                "«{}» aparece dos veces: cada parte se escribe una vez",
                parte.nombre
            ));
        }
        vistas.push(marca);
        construidas.push(parte);
    }
    let objetivo = match argumentos.get("target") {
        None => Decimal::from(5),
        objetivo => numero(objetivo, "target").map_err(|error| error.mensaje().to_owned())?,
    };
    let decimales = entero_acotado(
        argumentos.get("decimals"),
        2,
        0,
        i64::from(MAX_DECIMALES),
        "decimals",
    )?;
    let decimales = u32::try_from(decimales).unwrap_or(2);
    let simulacion = simular(construidas, objetivo, escala, decimales)
        .map_err(|error| error.mensaje().to_owned())?;
    let mut salida = simulacion.to_dict();
    salida.insert("content_is_untrusted".to_owned(), json!(false));
    salida.insert(
        "practicas".to_owned(),
        json!("no se lee el Campus y no se guarda nada; los números son los que diste tú"),
    );
    Ok(Value::Object(salida))
}

fn list_courses(argumentos: &Value, transporte: &dyn TransporteCampus) -> Result<Value, String> {
    let incluir_archivados = argumentos
        .get("include_archived")
        .is_some_and(|valor| truthy(Some(valor)));
    let cursos = listar_cursos(transporte, incluir_archivados)
        .map_err(|error| mensaje_de_servicio(&error))?;
    Ok(Value::Array(
        cursos.into_iter().map(Value::Object).collect(),
    ))
}

fn list_pending_work(
    argumentos: &Value,
    transporte: &dyn TransporteCampus,
    ahora: i64,
) -> Result<Value, String> {
    let dias = entero(argumentos.get("days"), 60, "days")?;
    let incluir_retrasadas = argumentos
        .get("include_overdue")
        .is_none_or(|valor| truthy(Some(valor)));
    let limite = entero(argumentos.get("limit"), 50, "limit")?;
    let ids = lista_de_enteros(argumentos.get("course_ids"))?;
    let eventos = listar_eventos(
        transporte,
        ahora,
        dias,
        incluir_retrasadas,
        ids.as_deref(),
        limite,
    )
    .map_err(|error| mensaje_de_servicio(&error))?;
    Ok(Value::Array(
        eventos.into_iter().map(Value::Object).collect(),
    ))
}

fn get_my_grades(argumentos: &Value, transporte: &dyn TransporteCampus) -> Result<Value, String> {
    let curso = match argumentos.get("course_id") {
        None | Some(Value::Null) => None,
        Some(valor) => {
            Some(como_entero(Some(valor)).ok_or_else(|| "course_id debe ser positivo".to_owned())?)
        }
    };
    let respuesta = notas(transporte, curso).map_err(|error| mensaje_de_servicio(&error))?;
    Ok(Value::Object(respuesta))
}

fn escala(argumentos: &Value) -> Result<Decimal, String> {
    let Some(valor) = argumentos.get("scale") else {
        return Ok(Decimal::TEN);
    };
    if matches!(valor, Value::Bool(_)) {
        return Err("scale debe ser mayor que 0".to_owned());
    }
    let decimal =
        numero(Some(valor), "scale").map_err(|_| "scale debe ser mayor que 0".to_owned())?;
    if decimal <= Decimal::ZERO {
        return Err("scale debe ser mayor que 0".to_owned());
    }
    Ok(decimal)
}

fn entero(valor: Option<&Value>, defecto: i64, nombre: &str) -> Result<i64, String> {
    match valor {
        None | Some(Value::Null) => Ok(defecto),
        Some(valor) => {
            como_entero(Some(valor)).ok_or_else(|| format!("{nombre} tiene que ser un entero"))
        }
    }
}

fn entero_acotado(
    valor: Option<&Value>,
    defecto: i64,
    bajo: i64,
    alto: i64,
    nombre: &str,
) -> Result<i64, String> {
    let Some(valor) = valor else {
        return Ok(defecto);
    };
    let numero = match valor {
        Value::Bool(_) => None,
        otro => como_entero(Some(otro)),
    };
    match numero {
        Some(numero) if (bajo..=alto).contains(&numero) => Ok(numero),
        _ => Err(format!("{nombre} debe estar entre {bajo} y {alto}")),
    }
}

fn lista_de_enteros(valor: Option<&Value>) -> Result<Option<Vec<i64>>, String> {
    match valor {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut salida = Vec::with_capacity(items.len());
            for item in items {
                let entero = como_entero(Some(item))
                    .ok_or_else(|| "course_ids tiene que ser una lista de enteros".to_owned())?;
                salida.push(entero);
            }
            Ok(Some(salida))
        }
        Some(_) => Err("course_ids tiene que ser una lista de enteros".to_owned()),
    }
}

fn mensaje_de_servicio(error: &ServicioError) -> String {
    error.mensaje()
}
