//! El histórico de una cuenta: qué se guarda de una pasada y qué cambió desde la anterior.
//!
//! Port de `campus_usc_core.campus_changes`. Una instantánea es deliberadamente pequeña —un id, un
//! título, una fecha, una nota y un resumen corto de los archivos de una carpeta— y nunca el cuerpo
//! de un mensaje, una descripción ni el comentario de una nota: lo justo para decir *qué* cambió.
//! Los registros se emparejan por el id que da Moodle (el evento, el módulo del curso, el curso, el
//! debate), así que una lista que cambia de orden no es una lista de cambios.
//!
//! Este módulo es solo la parte pura: qué se guarda, qué se compara y cómo se ordena. No toca el
//! disco, no habla con el Campus y no mira el reloj —`ahora` entra siempre como argumento—, y por
//! eso lo pueden usar la CLI y el servidor sin compartir nada más. Dónde vive el archivo y con qué
//! cuenta se firma lo decide [`crate::cambios`] no: lo decide `campus-auth` (la lectura) y, para el
//! archivo, la capa de disco.
//!
//! ## Las dos reglas que lo mantienen honesto
//!
//! - **Nada se compara sin línea base**: solo entran las fuentes que respondieron completas en
//!   *ambas* instantáneas. Una fuente que falló, que vino cortada o que nunca se vio no tiene con
//!   qué compararse, así que su ausencia no es una baja ni su presencia un alta.
//! - **El nombre del curso no es un cambio**: un registro lleva su curso para poder enseñarlo, pero
//!   renombrar una asignatura no cambia todos sus avisos, así que [`campos_de`] y
//!   [`comparados_de`] no coinciden a propósito.
//!
//! ## Diferencias declaradas con el oráculo
//!
//! - La hora de una instantánea y el instante con el que se compara un `--desde` se calculan en la
//!   hora de Madrid, como el resto del crate ([`crate::madrid`]); el oráculo usa la hora local de
//!   la máquina y sus dorados se generan con `TZ=Europe/Madrid`.
//! - Cuando dos cambios comparten sección, tipo e id —dos módulos distintos del mismo curso con el
//!   mismo número, por ejemplo— el oráculo los deja en el orden en que los recorre un `set`, que
//!   depende del *hash* de las cadenas y cambia entre ejecuciones. Aquí se desempata por la clave,
//!   que es determinista; sin empate el orden es idéntico al del oráculo.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::madrid;
use crate::valores::{colapsar_espacios, o, python_str, truthy};

/// La versión del formato de una instantánea guardada.
pub const FORMATO: u32 = 1;
/// Cuántas instantáneas se guardan por cuenta: la más vieja se tira.
pub const RETENCION: usize = 5;
/// Cuántos caracteres se guardan de un título: vienen del Campus y pueden ser enormes.
pub const TITULO: usize = 120;
/// Las secciones en el orden en que se enseñan y se ordenan.
pub const SECCIONES: [&str; 4] = ["entregas", "contenidos", "notas", "avisos"];

/// Los campos del registro de cada sección, en el orden en que se guardan.
const CAMPOS: [(&str, &[&str]); 4] = [
    ("entregas", &["fecha", "titulo", "curso", "abierta"]),
    ("contenidos", &["titulo", "ficheros", "firma", "visible"]),
    ("notas", &["nota", "curso"]),
    ("avisos", &["titulo", "curso", "ultima", "respostas"]),
];

/// Lo que se compara de cada sección: el nombre del curso nunca es una diferencia.
const COMPARADOS: [(&str, &[&str]); 4] = [
    ("entregas", &["fecha", "titulo", "abierta"]),
    ("contenidos", &["titulo", "ficheros", "firma", "visible"]),
    ("notas", &["nota"]),
    ("avisos", &["titulo", "ultima", "respostas"]),
];

/// La clave de cada fuente y la sección a la que alimenta.
const FUENTES: [(&str, &str); 4] = [
    ("pendientes", "entregas"),
    ("contenidos", "contenidos"),
    ("notas", "notas"),
    ("foro", "avisos"),
];

/// El orden en que se enseñan los tres tipos de cambio.
const ORDEN_DE_TIPO: [(&str, usize); 3] = [("alta", 0), ("cambio", 1), ("baixa", 2)];

/// Las palabras que entiende un `--desde`, con los días que restan.
const PALABRAS: [(&str, i64); 6] = [
    ("hoxe", 0),
    ("hoy", 0),
    ("onte", 1),
    ("ayer", 1),
    ("semana", 7),
    ("mes", 30),
];

/// Las palabras que piden comparar con la primera instantánea guardada.
const PRIMERAS: [&str; 5] = ["todas", "todo", "principio", "inicio", "primeira"];

const SEGUNDOS_DIA: i64 = 86_400;

/// Lo que no se entiende de un `--desde`. El mensaje se le enseña a la persona tal cual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesdeInvalido {
    mensaje: String,
}

impl DesdeInvalido {
    fn nuevo(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
        }
    }

    /// El mensaje, sin adornos.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.mensaje
    }
}

impl std::fmt::Display for DesdeInvalido {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.mensaje)
    }
}

impl std::error::Error for DesdeInvalido {}

/// Una respuesta del Campus tal como la miran las instantáneas.
///
/// Solo importan dos cosas: si llegó entera y qué trajo. De quién es no se decide aquí: la caché y
/// el archivo de las instantáneas son de una sola cuenta, así que lo que hay es de quien está
/// usando el programa.
#[derive(Debug, Clone, PartialEq)]
pub struct Respuesta {
    /// El payload de la lectura, tal cual.
    pub datos: Value,
    /// Si la lectura llegó a término. Una respuesta sin marcar no cuenta como buena.
    pub correcta: bool,
    /// Si el Campus devolvió media lista: no se compara, porque faltarían bajas por inventar.
    pub truncada: bool,
}

impl Respuesta {
    /// Una respuesta completa.
    #[must_use]
    pub fn leida(datos: Value) -> Self {
        Self {
            datos,
            correcta: true,
            truncada: false,
        }
    }

    /// Una respuesta completa pero recortada por el límite de la lectura.
    #[must_use]
    pub fn cortada(datos: Value) -> Self {
        Self {
            datos,
            correcta: true,
            truncada: true,
        }
    }

    /// Una respuesta que falló: entra como fuente fallida, nunca como lista vacía.
    #[must_use]
    pub fn fallida() -> Self {
        Self {
            datos: Value::Null,
            correcta: false,
            truncada: false,
        }
    }
}

/// Los campos del registro de una sección, en el orden en que se guardan.
#[must_use]
pub fn campos_de(seccion: &str) -> &'static [&'static str] {
    CAMPOS
        .iter()
        .find(|(nombre, _)| *nombre == seccion)
        .map_or(&[], |(_, campos)| *campos)
}

/// Lo que se compara de una sección: todo menos el nombre del curso.
#[must_use]
pub fn comparados_de(seccion: &str) -> &'static [&'static str] {
    COMPARADOS
        .iter()
        .find(|(nombre, _)| *nombre == seccion)
        .map_or(&[], |(_, campos)| *campos)
}

/// La sección a la que alimenta una clave: `contenidos/301` → `contenidos`; `""` si no es nuestra.
#[must_use]
pub fn seccion(clave: &str) -> &'static str {
    seccion_de_clave(clave).unwrap_or("")
}

fn seccion_de_clave(clave: &str) -> Option<&'static str> {
    let fuente = clave.split('/').next().unwrap_or("");
    FUENTES
        .iter()
        .find(|(nombre, _)| *nombre == fuente)
        .map(|(_, seccion)| *seccion)
}

/// El lector de registros de una sección.
type Lector = fn(&Value, &str) -> Map<String, Value>;

fn lector_de(seccion: &str) -> Option<Lector> {
    match seccion {
        "entregas" => Some(entregas),
        "contenidos" => Some(contenidos),
        "notas" => Some(notas),
        "avisos" => Some(avisos),
        _ => None,
    }
}

// --- piezas pequeñas -------------------------------------------------------------------

/// `str(valor)` cuando el valor viene de un fichero de Moodle: lo que falta es `None`, no `""`.
fn crudo(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => "None".to_owned(),
        Some(otro) => python_str(Some(otro)),
    }
}

/// `_text`: `" ".join(str(valor or "").split())[:TITLE]`.
fn texto(valor: Option<&Value>) -> String {
    let crudo = if truthy(valor) {
        python_str(valor)
    } else {
        String::new()
    };
    colapsar_espacios(&crudo).chars().take(TITULO).collect()
}

/// `_int`: `int(valor)` para los tipos que devuelve `json.loads`, y `0` para el resto.
fn entero(valor: Option<&Value>) -> i64 {
    match valor {
        Some(Value::Bool(cierto)) => i64::from(*cierto),
        Some(Value::Number(numero)) => numero.as_i64().unwrap_or_else(|| {
            numero
                .as_f64()
                .map_or(0, |flotante| a_entero(flotante.trunc()))
        }),
        Some(Value::String(texto)) => texto.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// `_moment`: `float(valor or 0)`, con `0.0` cuando el valor no es un número.
fn momento(valor: Option<&Value>) -> f64 {
    if !truthy(valor) {
        return 0.0;
    }
    match valor {
        Some(Value::Number(numero)) => numero.as_f64().unwrap_or(0.0),
        Some(Value::String(texto)) => texto.trim().parse::<f64>().unwrap_or(0.0),
        Some(Value::Bool(cierto)) => f64::from(u8::from(*cierto)),
        _ => 0.0,
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "satura como el `int()` de Python y siempre redondea hacia cero antes de convertir"
)]
fn a_entero(valor: f64) -> i64 {
    valor as i64
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "una marca de tiempo en segundos cabe de sobra en i64; el cast satura en los extremos"
)]
fn a_marca(valor: f64) -> i64 {
    valor.trunc() as i64
}

/// `_stamp`: una fecha como la escriben las pantallas (`2026-12-01 01:59`), o `""`.
#[must_use]
pub fn fecha_corta(valor: Option<&Value>) -> String {
    let Some((reloj, _)) = reloj_de_texto(&python_str(valor)) else {
        return String::new();
    };
    let (anio, mes, dia, hora, minuto) = descomponer(reloj);
    format!("{anio:04}-{mes:02}-{dia:02} {hora:02}:{minuto:02}")
}

/// Un resumen corto de los archivos de una carpeta: nombres, tamaños y cuándo cambiaron.
///
/// Es el `hashlib.sha1(...).hexdigest()[:8]` del oráculo: ocho caracteres de un SHA-1 sobre una
/// fila por archivo. No es una medida de seguridad, es una firma corta y barata de comparar.
#[must_use]
pub fn huella(ficheros: &[Value]) -> String {
    let filas: Vec<String> = ficheros
        .iter()
        .map(|fichero| {
            format!(
                "{}|{}|{}",
                crudo(fichero.get("file_name")),
                crudo(fichero.get("file_size")),
                crudo(fichero.get("modified_at"))
            )
        })
        .collect();
    let resumen = sha1_hex(filas.join("\n").as_bytes());
    resumen.chars().take(8).collect()
}

/// `_ident`: ordena los ids como números cuando lo son, para que el 9 vaya antes que el 10.
#[must_use]
pub fn orden_de_id(valor: Option<&Value>) -> (u8, i64, String) {
    let texto = crudo(valor);
    if !texto.is_empty() && texto.bytes().all(|byte| byte.is_ascii_digit()) {
        return (0, texto.parse::<i64>().unwrap_or(0), String::new());
    }
    (1, 0, texto)
}

/// El SHA-1 de `datos`, en hexadecimal minúsculas, como `hashlib.sha1(datos).hexdigest()`.
fn sha1_hex(datos: &[u8]) -> String {
    let mut estado: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut mensaje = datos.to_vec();
    let bits = (datos.len() as u64).wrapping_mul(8);
    mensaje.push(0x80);
    while mensaje.len() % 64 != 56 {
        mensaje.push(0);
    }
    mensaje.extend_from_slice(&bits.to_be_bytes());
    for bloque in mensaje.chunks(64) {
        let mut palabras = [0_u32; 80];
        for (indice, trozo) in bloque.chunks(4).enumerate() {
            palabras[indice] = u32::from_be_bytes([trozo[0], trozo[1], trozo[2], trozo[3]]);
        }
        for indice in 16..80 {
            palabras[indice] = (palabras[indice - 3]
                ^ palabras[indice - 8]
                ^ palabras[indice - 14]
                ^ palabras[indice - 16])
                .rotate_left(1);
        }
        let mut trabajo = [estado[0], estado[1], estado[2], estado[3], estado[4]];
        for (indice, palabra) in palabras.iter().enumerate() {
            let (funcion, constante) = match indice {
                0..=19 => (
                    (trabajo[1] & trabajo[2]) | (!trabajo[1] & trabajo[3]),
                    0x5A82_7999,
                ),
                20..=39 => (trabajo[1] ^ trabajo[2] ^ trabajo[3], 0x6ED9_EBA1),
                40..=59 => (
                    (trabajo[1] & trabajo[2])
                        | (trabajo[1] & trabajo[3])
                        | (trabajo[2] & trabajo[3]),
                    0x8F1B_BCDC,
                ),
                _ => (trabajo[1] ^ trabajo[2] ^ trabajo[3], 0xCA62_C1D6),
            };
            let nueva = trabajo[0]
                .rotate_left(5)
                .wrapping_add(funcion)
                .wrapping_add(trabajo[4])
                .wrapping_add(constante)
                .wrapping_add(*palabra);
            trabajo = [
                nueva,
                trabajo[0],
                trabajo[1].rotate_left(30),
                trabajo[2],
                trabajo[3],
            ];
        }
        for (indice, valor) in trabajo.into_iter().enumerate() {
            estado[indice] = estado[indice].wrapping_add(valor);
        }
    }
    let mut hex = String::with_capacity(40);
    for palabra in estado {
        for desplazamiento in (0..32).step_by(4).rev() {
            let digito = (palabra >> desplazamiento) & 0xF;
            hex.push(std::char::from_digit(digito, 16).unwrap_or('0'));
        }
    }
    hex
}

// --- una instantánea ------------------------------------------------------------------

fn entregas(datos: &Value, _curso: &str) -> Map<String, Value> {
    let mut encontrados = Map::new();
    for elemento in datos.as_array().map_or(&[][..], Vec::as_slice) {
        if !elemento.is_object() {
            continue;
        }
        let numero = entero(elemento.get("event_id"));
        if numero <= 0 {
            // Sin el id de Moodle no hay nada que seguir: no se compara.
            continue;
        }
        encontrados.insert(
            numero.to_string(),
            json!([
                fecha_corta(o(elemento.get("sort_at"), elemento.get("starts_at"))),
                texto(elemento.get("name")),
                texto(elemento.get("course_name")),
                truthy(elemento.get("actionable")),
            ]),
        );
    }
    encontrados
}

fn contenidos(datos: &Value, _curso: &str) -> Map<String, Value> {
    let mut encontrados = Map::new();
    let elementos = datos.get("items").and_then(Value::as_array);
    for elemento in elementos.map_or(&[][..], Vec::as_slice) {
        if !elemento.is_object() {
            continue;
        }
        let numero = entero(elemento.get("module_id"));
        if numero <= 0 {
            continue;
        }
        let ficheros: Vec<Value> =
            elemento
                .get("files")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |lista| {
                    lista
                        .iter()
                        .filter(|fichero| fichero.is_object())
                        .cloned()
                        .collect()
                });
        let visible = elemento
            .get("visible")
            .is_none_or(|valor| truthy(Some(valor)));
        encontrados.insert(
            numero.to_string(),
            json!([
                texto(elemento.get("name")),
                ficheros.len(),
                huella(&ficheros),
                visible,
            ]),
        );
    }
    encontrados
}

fn notas(datos: &Value, _curso: &str) -> Map<String, Value> {
    let mut encontradas = Map::new();
    let filas = datos.get("courses").and_then(Value::as_array);
    for fila in filas.map_or(&[][..], Vec::as_slice) {
        if !fila.is_object() {
            continue;
        }
        let numero = entero(fila.get("course_id"));
        if numero <= 0 {
            continue;
        }
        encontradas.insert(
            numero.to_string(),
            json!([texto(fila.get("grade")), texto(fila.get("course_name")),]),
        );
    }
    encontradas
}

fn avisos(datos: &Value, curso: &str) -> Map<String, Value> {
    let mut encontrados = Map::new();
    let debates = datos.get("discussions").and_then(Value::as_array);
    for elemento in debates.map_or(&[][..], Vec::as_slice) {
        if !elemento.is_object() {
            continue;
        }
        let numero = entero(elemento.get("discussion_id"));
        if numero <= 0 {
            continue;
        }
        encontrados.insert(
            numero.to_string(),
            json!([
                texto(elemento.get("subject")),
                curso,
                fecha_corta(o(elemento.get("last_post_at"), elemento.get("started_at"))),
                entero(elemento.get("replies")),
            ]),
        );
    }
    encontrados
}

/// Una nota del Campus como la lista que comparan las instantáneas.
///
/// `nombres` pone el nombre de cada asignatura (la respuesta de Moodle solo trae el id); si falta,
/// el registro queda sin nombre, que es peor de leer pero nunca una nota equivocada.
#[must_use]
pub fn pagina_de_notas(overview: &Value, nombres: &Map<String, Value>) -> Value {
    let mut filas: Vec<Value> = Vec::new();
    let notas = overview.get("grades").and_then(Value::as_array);
    for nota in notas.map_or(&[][..], Vec::as_slice) {
        if !nota.is_object() {
            continue;
        }
        let curso = entero(o(nota.get("courseid"), nota.get("course_id")));
        if curso <= 0 {
            continue;
        }
        let mut valor = nota.get("grade");
        if valor.is_none_or(|valor| valor.is_null() || valor.as_str() == Some("")) {
            valor = nota.get("rawgrade");
        }
        let nombre = nombres
            .get(&curso.to_string())
            .map_or_else(String::new, |nombre| python_str(Some(nombre)));
        filas.push(json!({
            "course_id": curso,
            "course_name": nombre,
            "grade": valor.cloned().unwrap_or(Value::Null),
        }));
    }
    json!({ "courses": filas })
}

/// Los avisos del Campus como la lista de debates que comparan las instantáneas.
///
/// El número de respuestas no viaja en esa lectura, así que se guarda siempre como `0`: un campo
/// constante no puede inventar un cambio. El oráculo revienta si un elemento no es un objeto; aquí
/// se salta, porque un elemento que no se puede leer no es un debate.
#[must_use]
pub fn pagina_de_avisos(items: &[Value]) -> Value {
    let mut debates: Vec<Value> = Vec::new();
    for item in items.iter().filter(|item| item.is_object()) {
        debates.push(json!({
            "discussion_id": item.get("discussion_id").cloned().unwrap_or(Value::Null),
            "subject": item.get("title").cloned().unwrap_or(Value::Null),
            "last_post_at": o(item.get("modified_at"), item.get("created_at"))
                .cloned()
                .unwrap_or(Value::Null),
            "replies": 0,
        }));
    }
    json!({ "discussions": debates })
}

/// Una instantánea a partir de las respuestas que una pasada ya tiene.
///
/// Salen dos listas, y solo la primera se compara o se guarda: `fuentes` (respuestas completas) y
/// `fallidas` (fallaron o vinieron cortas). Nada se lee como baja porque una fuente calle.
#[must_use]
pub fn construir(
    respuestas: &[(String, Respuesta)],
    cursos: &Map<String, Value>,
    ahora: f64,
) -> Value {
    let mut fuentes: Vec<String> = Vec::new();
    let mut fallidas: Vec<String> = Vec::new();
    let mut registros = Map::new();
    for (clave, respuesta) in respuestas {
        let Some(seccion) = seccion_de_clave(clave) else {
            continue;
        };
        if !respuesta.correcta || respuesta.truncada {
            fallidas.push(clave.clone());
            continue;
        }
        fuentes.push(clave.clone());
        let Some(leer) = lector_de(seccion) else {
            continue;
        };
        let curso = python_str(cursos.get(clave));
        registros.insert(clave.clone(), Value::Object(leer(&respuesta.datos, &curso)));
    }
    fuentes.sort();
    fallidas.sort();
    let mut instantanea = Map::new();
    instantanea.insert("tomado_en".to_owned(), json!(ahora));
    instantanea.insert("fuentes".to_owned(), json!(fuentes));
    instantanea.insert("fallidas".to_owned(), json!(fallidas));
    instantanea.insert("registros".to_owned(), Value::Object(registros));
    Value::Object(instantanea)
}

// --- construir y comparar -------------------------------------------------------------

/// `(título, curso)` de un registro, como lo enseñarían las pantallas.
#[must_use]
pub fn etiqueta(seccion: &str, registro: &[Value]) -> (String, String) {
    let nombres = campos_de(seccion);
    let valor = |buscado: &str| -> String {
        if registro.is_empty() {
            return String::new();
        }
        let Some(indice) = nombres.iter().position(|nombre| *nombre == buscado) else {
            return String::new();
        };
        registro
            .get(indice)
            .map_or_else(String::new, |valor| crudo(Some(valor)))
    };
    let curso = valor("curso");
    let titulo = valor("titulo");
    if titulo.is_empty() {
        (curso.clone(), curso)
    } else {
        (titulo, curso)
    }
}

/// El registro como `campo → valor`, para las pantallas que enseñan un elemento entero.
fn campos_del_registro(seccion: &str, registro: &[Value]) -> Map<String, Value> {
    let mut campos = Map::new();
    for (indice, nombre) in campos_de(seccion).iter().enumerate() {
        if let Some(valor) = registro.get(indice) {
            campos.insert((*nombre).to_owned(), valor.clone());
        }
    }
    campos
}

fn cambio_detectado(
    tipo: &str,
    clave: &str,
    ident: &str,
    registro: &[Value],
    previo: &[Value],
) -> Map<String, Value> {
    let seccion = seccion(clave);
    let (titulo, curso) = etiqueta(
        seccion,
        if registro.is_empty() {
            previo
        } else {
            registro
        },
    );
    let mut campos: Vec<Value> = Vec::new();
    if tipo == "cambio" {
        let nombres = campos_de(seccion);
        for nombre in comparados_de(seccion) {
            let Some(indice) = nombres.iter().position(|campo| campo == nombre) else {
                continue;
            };
            let viejo = previo.get(indice).cloned().unwrap_or(Value::Null);
            let nuevo = registro.get(indice).cloned().unwrap_or(Value::Null);
            if viejo != nuevo {
                campos.push(json!({ "campo": nombre, "antes": viejo, "agora": nuevo }));
            }
        }
    }
    let mut cambio = Map::new();
    cambio.insert("tipo".to_owned(), json!(tipo));
    cambio.insert("seccion".to_owned(), json!(seccion));
    cambio.insert("clave".to_owned(), json!(clave));
    cambio.insert("id".to_owned(), json!(ident));
    cambio.insert("titulo".to_owned(), json!(titulo));
    cambio.insert("curso".to_owned(), json!(curso));
    cambio.insert("campos".to_owned(), Value::Array(campos));
    cambio.insert("content_is_untrusted".to_owned(), json!(true));
    if tipo != "cambio" {
        // Qué es el elemento, cuando es un alta o una baja.
        let datos = campos_del_registro(
            seccion,
            if registro.is_empty() {
                previo
            } else {
                registro
            },
        );
        cambio.insert("datos".to_owned(), Value::Object(datos));
    }
    cambio
}

fn clave_de_orden(cambio: &Value) -> (usize, usize, (u8, i64, String), String) {
    let seccion = cambio.get("seccion").and_then(Value::as_str).unwrap_or("");
    let posicion = SECCIONES
        .iter()
        .position(|nombre| *nombre == seccion)
        .unwrap_or(SECCIONES.len());
    let tipo = cambio.get("tipo").and_then(Value::as_str).unwrap_or("");
    let orden = ORDEN_DE_TIPO
        .iter()
        .find(|(nombre, _)| *nombre == tipo)
        .map_or(ORDEN_DE_TIPO.len(), |(_, orden)| *orden);
    let id = orden_de_id(cambio.get("id"));
    let clave = cambio.get("clave").and_then(Value::as_str).unwrap_or("");
    (posicion, orden, id, clave.to_owned())
}

/// Orden de sección, después altas, cambios y bajas, y por último el id.
///
/// Donde el oráculo dejaría el orden de un `set`, aquí se desempata por la clave: el resultado es
/// determinista y, sin empate, el mismo que el suyo.
#[must_use]
pub fn ordenar(mut cambios: Vec<Value>) -> Vec<Value> {
    cambios.sort_by_cached_key(clave_de_orden);
    cambios
}

fn lista_de_cadenas(valor: Option<&Value>) -> BTreeSet<&str> {
    valor
        .and_then(Value::as_array)
        .map_or_else(BTreeSet::new, |lista| {
            lista.iter().filter_map(Value::as_str).collect()
        })
}

fn registros_de(instantanea: &Value) -> Option<&Map<String, Value>> {
    instantanea.get("registros").and_then(Value::as_object)
}

fn registro_como_lista(registros: Option<&Map<String, Value>>, ident: &str) -> Vec<Value> {
    registros
        .and_then(|mapa| mapa.get(ident))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Qué es nuevo, qué desapareció y qué cambió entre dos instantáneas.
///
/// Solo se comparan las fuentes que respondieron en *ambas*: una fuente que falló, que devolvió
/// media lista o que nunca se vio no tiene línea base, así que su ausencia no es una baja ni su
/// presencia un alta. Nunca se inventa nada.
#[must_use]
pub fn diferencia(referencia: Option<&Value>, actual: &Value) -> Vec<Value> {
    let Some(referencia) = referencia else {
        return Vec::new();
    };
    let vacio = Map::new();
    let antes = registros_de(referencia).unwrap_or(&vacio);
    let despues = registros_de(actual).unwrap_or(&vacio);
    let compartidas: BTreeSet<&str> = lista_de_cadenas(referencia.get("fuentes"))
        .intersection(&lista_de_cadenas(actual.get("fuentes")))
        .copied()
        .collect();
    let mut encontrados: Vec<Value> = Vec::new();
    for clave in compartidas {
        if seccion_de_clave(clave).is_none() {
            continue;
        }
        let previos = antes.get(clave).and_then(Value::as_object);
        let nuevos = despues.get(clave).and_then(Value::as_object);
        let claves_previas: BTreeSet<&str> = previos.map_or_else(BTreeSet::new, |mapa| {
            mapa.keys().map(String::as_str).collect()
        });
        let claves_nuevas: BTreeSet<&str> = nuevos.map_or_else(BTreeSet::new, |mapa| {
            mapa.keys().map(String::as_str).collect()
        });
        for ident in claves_nuevas.difference(&claves_previas) {
            let registro = registro_como_lista(nuevos, ident);
            encontrados.push(Value::Object(cambio_detectado(
                "alta",
                clave,
                ident,
                &registro,
                &[],
            )));
        }
        for ident in claves_nuevas.intersection(&claves_previas) {
            let registro = registro_como_lista(nuevos, ident);
            let previo = registro_como_lista(previos, ident);
            if registro == previo {
                continue;
            }
            let cambio = cambio_detectado("cambio", clave, ident, &registro, &previo);
            // Solo cuenta lo que se compara: el nombre del curso no es una diferencia.
            let tiene_campos = cambio
                .get("campos")
                .and_then(Value::as_array)
                .is_some_and(|campos| !campos.is_empty());
            if tiene_campos {
                encontrados.push(Value::Object(cambio));
            }
        }
        for ident in claves_previas.difference(&claves_nuevas) {
            let previo = registro_como_lista(previos, ident);
            encontrados.push(Value::Object(cambio_detectado(
                "baixa",
                clave,
                ident,
                &[],
                &previo,
            )));
        }
    }
    ordenar(encontrados)
}

/// Cuántos de cada tipo, para la cabecera y para el `--json`.
#[must_use]
pub fn resumen(cambios: &[Value]) -> Value {
    let mut altas = 0_i64;
    let mut cambios_detectados = 0_i64;
    let mut baixas = 0_i64;
    for cambio in cambios {
        match cambio.get("tipo").and_then(Value::as_str).unwrap_or("") {
            "alta" => altas += 1,
            "baixa" => baixas += 1,
            _ => cambios_detectados += 1,
        }
    }
    json!({
        "altas": altas,
        "cambios": cambios_detectados,
        "baixas": baixas,
    })
}

// --- ¿cuál es una instantánea que se puede usar? ---------------------------------------

/// Si ese JSON es una instantánea de este formato (y no un archivo raro).
#[must_use]
pub fn utilizable(instantanea: &Value) -> bool {
    instantanea.is_object()
        && instantanea.get("registros").is_some_and(Value::is_object)
        && instantanea.get("fuentes").is_some_and(Value::is_array)
        && momento(instantanea.get("tomado_en")) > 0.0
}

/// La historia que deja `instantanea`: la sustituye si no cambió nada, o la añade al final.
///
/// Es la única copia de esta regla. El almacén de la CLI y el archivo por cuenta del servidor
/// guardan en sitios distintos y con ciclos de vida distintos, pero deciden lo mismo sobre qué se
/// conserva: las últimas `retener` instantáneas, y una pasada que no cambió nada no amontona una
/// copia idéntica de la anterior.
#[must_use]
pub fn recordar(guardadas: &[Value], instantanea: &Value, retener: usize) -> Vec<Value> {
    if retener == 0 {
        return Vec::new();
    }
    let mut historia: Vec<Value> = guardadas.to_vec();
    let igual = historia
        .last()
        .is_some_and(|ultima| ultima.get("registros") == instantanea.get("registros"));
    if igual {
        historia.pop();
    }
    historia.push(instantanea.clone());
    if historia.len() > retener {
        let sobra = historia.len() - retener;
        historia.drain(..sobra);
    }
    historia
}

/// `01/12/2026 10:15`: cuándo se tomó la instantánea, en la hora de Madrid.
///
/// Usa la misma regla europea que [`crate::madrid`] y la misma ventana: fuera de ella (antes de
/// 1996 o después de 2200) el reloj se queda en UTC en vez de inventar el desfase histórico del
/// oráculo, que es lo que hace el resto del crate.
#[must_use]
pub fn fecha_de_instantanea(instantanea: &Value) -> String {
    let marca = a_marca(momento(instantanea.get("tomado_en")));
    let desfase = madrid::desfase_madrid(marca).unwrap_or(0);
    let local = marca.saturating_add(desfase);
    let dias = local.div_euclid(SEGUNDOS_DIA);
    let resto = local.rem_euclid(SEGUNDOS_DIA);
    let (anio, mes, dia) = madrid::civil_de_dias(dias);
    let (hora, minuto) = (resto / 3_600, (resto % 3_600) / 60);
    format!("{dia:02}/{mes:02}/{anio:04} {hora:02}:{minuto:02}")
}

// --- comparar con cuál ----------------------------------------------------------------

fn desde_invalido(texto: &str) -> DesdeInvalido {
    DesdeInvalido::nuevo(format!(
        "No entendo «{texto}»: para --desde escribe unha data (2026-12-01), un prazo (7d, 12h) ou \
         «hoxe», «onte», «semana», «mes» ou «todas»."
    ))
}

fn es_primera(texto: &str) -> bool {
    let plegado = texto.to_lowercase();
    PRIMERAS.contains(&plegado.as_str())
}

/// `_target`: el instante con el que comparar, o `None` si el texto no se entiende.
fn objetivo(texto: &str, ahora: f64) -> Option<f64> {
    let plegado: String = texto
        .to_lowercase()
        .chars()
        .filter(|caracter| *caracter != ' ')
        .collect();
    if let Some((_, dias)) = PALABRAS.iter().find(|(palabra, _)| *palabra == plegado) {
        return Some(ahora - a_flotante(dias * SEGUNDOS_DIA));
    }
    if let Some((cantidad, unidad)) = tramo(&plegado) {
        let segundos = if unidad == 'h' {
            cantidad * 3_600
        } else {
            cantidad * SEGUNDOS_DIA
        };
        return Some(ahora - a_flotante(segundos));
    }
    let marca = marca_local(&plegado.replace('/', "-"))?;
    Some(a_flotante(marca))
}

#[allow(
    clippy::cast_precision_loss,
    reason = "un instante en segundos pierde precisión por debajo del milisegundo, y el oráculo \
              compara marcas enteras"
)]
fn a_flotante(segundos: i64) -> f64 {
    segundos as f64
}

/// `(\d+)([dh])?` con `fullmatch`: un plazo como `7d` o `12h`.
fn tramo(texto: &str) -> Option<(i64, char)> {
    let ultimo = texto.chars().last()?;
    let (digitos, unidad) = match ultimo {
        'h' | 'd' => (&texto[..texto.len() - 1], ultimo),
        '0'..='9' => (texto, 'd'),
        _ => return None,
    };
    if digitos.is_empty() || !digitos.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((digitos.parse::<i64>().ok()?, unidad))
}

/// `datetime.fromisoformat(texto).timestamp()`, con la hora de Madrid cuando no hay desfase.
fn marca_local(texto: &str) -> Option<i64> {
    let (reloj, desfase) = reloj_de_texto(texto)?;
    match desfase {
        Some(desfase) => Some(reloj - desfase),
        None => Some(instante_de_madrid(reloj)),
    }
}

/// El reloj de pared de una fecha ISO 8601 y, si lo trae, su desfase respecto a UTC.
///
/// Acepta lo que el oráculo recibe de verdad: `2026-12-01`, `2026-12-01T01:59`,
/// `2026-12-01 01:59:00`, con fracción de segundo y con `Z` o `±HH:MM` al final. La `T` puede
/// venir en minúscula, porque `--desde` se compara plegado con `casefold`. El reloj que devuelve es
/// el que se lee en el texto, sin convertir: es lo que enseñan las pantallas.
fn reloj_de_texto(texto: &str) -> Option<(i64, Option<i64>)> {
    let mut resto = texto.trim();
    if resto.is_empty() {
        return None;
    }
    let mut desfase = None;
    if resto.ends_with(['Z', 'z']) {
        desfase = Some(0);
        resto = &resto[..resto.len() - 1];
    } else if let Some(posicion) = resto.rfind(['+', '-']) {
        // Los guiones de la fecha van antes de la posición 11; un signo más allá es el desfase.
        if posicion > 10 {
            desfase = Some(desfase_de(&resto[posicion..])?);
            resto = &resto[..posicion];
        }
    }
    let (fecha, hora) = match resto.split_once(['T', 't', ' ']) {
        Some((fecha, hora)) => (fecha, Some(hora)),
        None => (resto, None),
    };
    let (anio, mes, dia) = fecha_de_texto(fecha)?;
    let (horas, minutos, segundos) = match hora {
        Some(hora) => hora_de_texto(hora)?,
        None => (0, 0, 0),
    };
    let reloj = madrid::dias_de_civil(anio, mes, dia) * SEGUNDOS_DIA
        + i64::from(horas) * 3_600
        + i64::from(minutos) * 60
        + i64::from(segundos);
    Some((reloj, desfase))
}

fn descomponer(reloj: i64) -> (i64, i64, i64, i64, i64) {
    let dias = reloj.div_euclid(SEGUNDOS_DIA);
    let resto = reloj.rem_euclid(SEGUNDOS_DIA);
    let (anio, mes, dia) = madrid::civil_de_dias(dias);
    (anio, mes, dia, resto / 3_600, (resto % 3_600) / 60)
}

fn fecha_de_texto(texto: &str) -> Option<(i64, i64, i64)> {
    let partes: Vec<&str> = texto.split('-').collect();
    if partes.len() != 3 {
        return None;
    }
    let anio: i64 = partes[0].parse().ok()?;
    let mes: i64 = partes[1].parse().ok()?;
    let dia: i64 = partes[2].parse().ok()?;
    if !(1..=12).contains(&mes) || dia < 1 || dia > dias_del_mes(anio, mes) {
        return None;
    }
    Some((anio, mes, dia))
}

fn dias_del_mes(anio: i64, mes: i64) -> i64 {
    let siguiente = if mes == 12 {
        madrid::dias_de_civil(anio + 1, 1, 1)
    } else {
        madrid::dias_de_civil(anio, mes + 1, 1)
    };
    siguiente - madrid::dias_de_civil(anio, mes, 1)
}

fn hora_de_texto(texto: &str) -> Option<(u32, u32, u32)> {
    let partes: Vec<&str> = texto.split(':').collect();
    if partes.len() < 2 {
        return None;
    }
    let horas: u32 = partes[0].parse().ok()?;
    let minutos: u32 = partes[1].parse().ok()?;
    let segundos = match partes.get(2) {
        Some(segundos) => {
            let entero = segundos.split('.').next().unwrap_or("");
            if entero.is_empty() {
                0
            } else {
                entero.parse().ok()?
            }
        }
        None => 0,
    };
    if horas > 23 || minutos > 59 || segundos > 59 {
        return None;
    }
    Some((horas, minutos, segundos))
}

fn desfase_de(texto: &str) -> Option<i64> {
    let signo = match texto.chars().next()? {
        '+' => 1_i64,
        '-' => -1_i64,
        _ => return None,
    };
    let cuerpo = &texto[1..];
    let (horas, minutos) = match cuerpo.split_once(':') {
        Some((horas, minutos)) => (horas, minutos),
        None if cuerpo.len() == 4 => cuerpo.split_at(2),
        None => return None,
    };
    let horas: i64 = horas.parse().ok()?;
    let minutos: i64 = minutos.parse().ok()?;
    Some(signo * (horas * 3_600 + minutos * 60))
}

/// Un reloj de pared de Madrid como instante: dos pasadas para acertar con el cambio de hora.
fn instante_de_madrid(reloj: i64) -> i64 {
    let primero = madrid::desfase_madrid(reloj).unwrap_or(0);
    let marca = reloj - primero;
    let segundo = madrid::desfase_madrid(marca).unwrap_or(primero);
    reloj - segundo
}

/// Lanza un error para un `--desde` que no se entiende, antes de leer nada.
///
/// # Errors
///
/// [`DesdeInvalido`] con el texto del oráculo cuando el valor no es una fecha, un plazo ni una de
/// las palabras que acepta.
pub fn comprobar_desde(desde: Option<&str>, ahora: f64) -> Result<(), DesdeInvalido> {
    let texto = desde.unwrap_or("").trim();
    if texto.is_empty() || es_primera(texto) {
        return Ok(());
    }
    if objetivo(texto, ahora).is_none() {
        return Err(desde_invalido(texto));
    }
    Ok(())
}

/// La instantánea con la que comparar, y una nota cuando no es la que se pidió.
///
/// # Errors
///
/// [`DesdeInvalido`] con el texto del oráculo cuando el valor no se entiende.
#[allow(
    clippy::float_cmp,
    reason = "las dos distancias se calculan igual y se comparan tal cual para desempatar por la \
              marca, que es lo que hace el oráculo"
)]
pub fn elegir_desde<'a>(
    desde: Option<&'a str>,
    guardadas: &'a [Value],
    ahora: f64,
) -> Result<(Option<&'a Value>, String), DesdeInvalido> {
    let Some(ultima) = guardadas.last() else {
        return Ok((None, String::new()));
    };
    let texto = desde.unwrap_or("").trim();
    if texto.is_empty() {
        return Ok((Some(ultima), String::new()));
    }
    if es_primera(texto) {
        return Ok((guardadas.first(), String::new()));
    }
    let Some(objetivo) = objetivo(texto, ahora) else {
        return Err(desde_invalido(texto));
    };
    let mut elegida = ultima;
    let mut distancia = (momento(elegida.get("tomado_en")) - objetivo).abs();
    for candidata in guardadas {
        let suya = (momento(candidata.get("tomado_en")) - objetivo).abs();
        let su_marca = momento(candidata.get("tomado_en"));
        if suya < distancia || (suya == distancia && su_marca < momento(elegida.get("tomado_en"))) {
            elegida = candidata;
            distancia = suya;
        }
    }
    let nota = if momento(elegida.get("tomado_en")) > objetivo + 60.0 {
        format!(
            "Non gardo instantáneas tan antigas: comparo coa primeira que teño, a de {}.",
            fecha_de_instantanea(elegida)
        )
    } else {
        String::new()
    };
    Ok((Some(elegida), nota))
}

#[cfg(test)]
mod pruebas_de_la_huella {
    use super::sha1_hex;

    /// Los tres vectores de FIPS 180-1, que es lo que hace verificable un hash escrito a mano:
    /// si el port se desvía, aquí se ve antes de que se note en la huella de una instantánea.
    #[test]
    fn el_sha1_reproduce_los_vectores_de_la_norma() {
        assert_eq!(
            sha1_hex(b""),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709",
            "cadena vacía"
        );
        assert_eq!(
            sha1_hex(b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d",
            "abc"
        );
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1",
            "el bloque de la norma"
        );
    }

    #[test]
    fn el_sha1_no_se_queda_corto_con_un_mensaje_largo() {
        // Un millón de 'a': el vector largo de la norma, que es el que obliga a encadenar bloques.
        let datos = vec![b'a'; 1_000_000];
        assert_eq!(
            sha1_hex(&datos),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f",
            "un millón de aes"
        );
    }
}
