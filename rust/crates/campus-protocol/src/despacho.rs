//! El despacho de una llamada: argumentos JSON dentro, bloques de `content` fuera.
//!
//! Los bloques se cuentan como los cuenta FastMCP: uno por elemento cuando la herramienta
//! devuelve una lista y uno solo cuando devuelve un objeto ([`bloques_de`]). El valor entero va
//! además en [`Respuesta::texto`], que es lo que imprime la CLI y lo que guardan los dorados.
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
use campus_core::alcance::Alcance;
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
    /// El valor entero en JSON, con dos espacios de sangrado.
    ///
    /// Es lo que imprime `campus-mcp-rs call` y lo que guardan los dorados, pero **no** es «el
    /// texto de `content[0].text`» cuando la herramienta devuelve una lista: ahí el cable lleva un
    /// bloque por elemento. Para el cable, [`Respuesta::bloques`].
    pub texto: String,
    /// Los textos que van en `content`, en orden.
    ///
    /// El oráculo no serializa una lista en un solo bloque: FastMCP la reparte en uno por elemento
    /// (`_convert_to_content`), de modo que `content[0].text` es el primer elemento y una lista
    /// vacía no manda ningún bloque. Los objetos, en cambio, van en un único bloque. Medido, no
    /// supuesto: `rust/tools/python-oracle/capturar_cable.py` arranca el servidor Python por stdio
    /// y guarda la respuesta literal en `fixtures/golden/cable_listas.json`.
    pub bloques: Vec<String>,
    /// Lo que va en `structuredContent`, si la herramienta declara `outputSchema`.
    ///
    /// El oráculo envuelve el resultado en `{"result": …}` porque su esquema de salida lo exige, y
    /// el texto de `content[0].text` sigue siendo el valor **sin** envolver, que es lo que guardan
    /// los dorados. Las dos cosas a la vez es lo que pide el protocolo: el `structuredContent`
    /// valida contra el esquema y el texto queda para clientes que no lo lean.
    pub estructurado: Option<Value>,
}

/// Los textos de `content` que el oráculo manda para un valor.
///
/// Un elemento por bloque si el valor es una lista (`[]` si está vacía) y un bloque único con el
/// valor entero si es un objeto, que es exactamente lo que hace [`Respuesta::bloques`].
///
/// # Errors
///
/// El error de `serde_json` si el valor no se puede serializar, que con un `Value` no pasa.
pub fn bloques_de(valor: &Value) -> Result<Vec<String>, serde_json::Error> {
    match valor {
        Value::Array(elementos) => elementos.iter().map(serde_json::to_string_pretty).collect(),
        otro => Ok(vec![serde_json::to_string_pretty(otro)?]),
    }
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
/// El despacho sale del registro ([`crate::registro::Registro`]), no de un `match` aquí: así las
/// herramientas de escritura, la interfaz y los módulos externos pueden añadir las suyas sin
/// tocar este fichero. Las cuatro del piloto siguen implementadas más abajo, con su lógica y sus
/// pruebas intactas.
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
    invocar_con_alcance(pedido, transporte, ahora, None)
}

/// Ejecuta una herramienta con la guarda de alcance puesta.
///
/// Es la misma tabla y el mismo despacho que [`invocar`]; lo que cambia es que el [`Contexto`] lleva
/// la lista de cursos autorizados, y el registro comprueba la llamada contra ella **antes** de tocar
/// el transporte. `None` es el modo del piloto (sin declaraciones, sin guarda); un `Some` con la
/// lista vacía no deja pasar nada, que es lo que debe hacer una validación a la que nadie le dio
/// cursos.
///
/// # Errors
///
/// Las de [`invocar`], más [`ErrorInvocacion::Fallo`] cuando la llamada no cabe en el alcance: ese
/// error sale sin que el transporte haya visto la petición.
pub fn invocar_con_alcance(
    pedido: &Pedido<'_>,
    transporte: &dyn TransporteCampus,
    ahora: i64,
    alcance: Option<&Alcance>,
) -> Result<Respuesta, ErrorInvocacion> {
    // Una sola tabla para anunciar y para despachar. `por_entorno` añade la herramienta
    // opt-in del correo cuando su interruptor está encendido; apagada, son las mismas de
    // siempre y su nombre no existe para el cliente.
    static REGISTRO: std::sync::LazyLock<crate::registro::Registro> =
        std::sync::LazyLock::new(crate::registro::Registro::por_entorno);
    let contexto = crate::registro::Contexto {
        transporte,
        ahora,
        alcance,
    };
    REGISTRO.invocar(pedido, &contexto)
}

/// La lógica de una de las cuatro herramientas del piloto, para el registro.
///
/// Se queda aquí, y no en el registro, porque es dominio de estas cuatro: el registro solo
/// envuelve. Si una herramienta deja de ser del piloto, se mueve con sus pruebas.
pub(crate) fn ejecutar_del_piloto(
    nombre: &str,
    argumentos: &Value,
    transporte: &dyn TransporteCampus,
    ahora: i64,
) -> Result<Value, String> {
    match nombre {
        "simulate_grade" => simulate_grade(argumentos),
        "list_courses" => list_courses(argumentos, transporte),
        "list_pending_work" => list_pending_work(argumentos, transporte, ahora),
        "get_my_grades" => get_my_grades(argumentos, transporte),
        otro => Err(format!("Unknown tool: {otro}")),
    }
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
    // `course_ids: []` no filtra: el oráculo hace `wanted = set(course_ids or [])` y solo mira
    // `if wanted:`, así que la lista vacía es lo mismo que no pasarla. Un `Some(vec![])` aquí
    // filtraba a nada y contestaba una lista vacía que el oráculo nunca devuelve.
    let ids = lista_de_enteros(argumentos.get("course_ids"))?.filter(|ids| !ids.is_empty());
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
