//! El histórico de una cuenta: las instantáneas de «qué cambió» y las dos herramientas que las
//! comparan, port de `campus_usc_core.change_history` y de la mitad del servidor que lo usa.
//!
//! Tres herramientas del oráculo viven aquí, con su nombre y su JSON:
//!
//! - [`list_campus_changes`]: qué hay de nuevo desde la última instantánea guardada de la cuenta
//!   —altas, cambios y bajas—, calculado a partir de **dos instantáneas que recibe**: la guardada
//!   (el contenido del archivo de esa cuenta) y la de esta pasada. No lee el Campus, no escribe
//!   nada y no mira el reloj: `ahora` entra como argumento.
//! - [`preview_save_campus_snapshot`]: qué instantánea se guardaría y con qué parámetros. Tampoco
//!   escribe: el token de un solo uso lo emite quien tenga la capa de confirmaciones.
//! - [`save_campus_snapshot`]: devuelve la escritura que quedaría pendiente —el contenido **exacto**
//!   del archivo, byte a byte— y nada más. El guardado real es de quien tenga la capa de ficheros.
//!
//! ## La identidad es parte de la clave, no un campo del contenido
//!
//! [`alcance`] convierte el `userid` de Moodle en `u123`; sin ese nombre no se lee ni se compara
//! nada, y una instantánea guardada bajo otra cuenta no se lee nunca aunque el archivo esté donde
//! toca: el nombre va dentro del documento y se comprueba contra la ruta. Así dos cuentas no
//! comparten línea base ni por descuido, y una lectura no se convierte en la de otra persona.
//!
//! ## La parte de disco, que esta tanda no escribe
//!
//! El archivo de una cuenta iría bajo la raíz de caché del motor en `cambios/<u123>.json`, con el
//! nombre de la cuenta dentro del documento y en la ruta a la vez, para que renombrarlo o copiarlo
//! de otra persona no lo convierta en la línea base de esta. Se escribiría con permisos `0600`
//! dentro de una carpeta `0700` y con un reemplazo atómico sobre un temporal de la misma carpeta,
//! para que un corte a medias no deje medio historial. Nunca se guarda el cuerpo de un mensaje, una
//! descripción ni el comentario de una nota: solo ids, títulos, fechas y notas, porque el archivo
//! cuenta *qué* cambió y no qué decía. Y no hay escritura implícita —leer, comparar y previsualizar
//! no tocan el disco— porque un historial que se mueve solo convierte una lectura en una escritura,
//! y esa decisión tiene que ser de la persona: por eso lo único que sale de aquí son los bytes que
//! habría que dejar caer ([`contenido`] y [`EscrituraPendiente::contenido`]).

use std::fmt;

use campus_core::cambios;
use serde_json::{Map, Value, json};

/// El formato del archivo de una cuenta (`"v"`).
pub const FORMATO: u32 = 1;
/// La carpeta de las instantáneas dentro de la raíz de caché.
pub const ESPACIO: &str = "cambios";
/// Cuántas instantáneas se guardan por cuenta; la misma regla que usa el diff.
pub const RETENCION: usize = cambios::RETENCION;
/// Techo de bytes del archivo de una cuenta: lo que el oráculo se niega a guardar.
pub const MAX_BYTES: usize = 4_000_000;
/// La acción con la que se firma el token de la previsualización.
pub const ACCION: &str = "local.save_campus_snapshot";
/// Cuántos cambios se enseñan de una vez; el resto se declara, no se esconde.
pub const MAX_ELEMENTOS: usize = 200;
/// Los días que se miran si el cliente no dice otra cosa.
pub const DIAS_POR_DEFECTO: i64 = 60;
/// El máximo de días que admite la herramienta.
pub const MAX_DIAS: i64 = 366;
/// Las asignaturas que se miran si el cliente no dice otra cosa.
pub const CURSOS_POR_DEFECTO: i64 = 20;
/// El máximo de asignaturas que admite la herramienta.
pub const MAX_CURSOS: i64 = 40;

/// Lo que puede fallar antes de tener una respuesta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistorialError {
    /// Un argumento fuera de rango o un `--desde` que no se entiende; el texto es el del oráculo.
    Argumento(String),
    /// La cuenta o la instantánea no permiten seguir; el texto es el del oráculo.
    Invalido(String),
}

impl HistorialError {
    /// El mensaje para leer, tal y como lo imprime el oráculo.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        match self {
            Self::Argumento(mensaje) | Self::Invalido(mensaje) => mensaje,
        }
    }
}

impl fmt::Display for HistorialError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.mensaje())
    }
}

impl std::error::Error for HistorialError {}

/// Los parámetros con los que se pide el histórico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opciones {
    /// Días hacia delante que mira la pasada.
    pub dias: i64,
    /// Cuántas asignaturas como mucho.
    pub max_cursos: i64,
    /// Con qué instantánea comparar: una fecha, un plazo o una de las palabras del oráculo.
    pub desde: Option<String>,
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            dias: DIAS_POR_DEFECTO,
            max_cursos: CURSOS_POR_DEFECTO,
            desde: None,
        }
    }
}

impl Opciones {
    /// Unas opciones con sus tres valores.
    #[must_use]
    pub fn nuevas(dias: i64, max_cursos: i64, desde: Option<String>) -> Self {
        Self {
            dias,
            max_cursos,
            desde,
        }
    }

    /// `_bounded`: los dos enteros dentro de su límite, en el mismo orden que el oráculo.
    fn acotadas(&self) -> Result<(), HistorialError> {
        acotar(self.dias, 1, MAX_DIAS, "days")?;
        acotar(self.max_cursos, 1, MAX_CURSOS, "max_courses")?;
        Ok(())
    }
}

fn acotar(valor: i64, bajo: i64, alto: i64, nombre: &str) -> Result<i64, HistorialError> {
    if (bajo..=alto).contains(&valor) {
        Ok(valor)
    } else {
        Err(HistorialError::Argumento(format!(
            "{nombre} debe estar entre {bajo} y {alto}"
        )))
    }
}

/// Quien emite el token de un solo uso de una previsualización.
///
/// El oráculo lo saca de `confirmations.ActionConfirmationStore`: un almacén en memoria, con
/// caducidad y ligado a la acción y a los parámetros exactos. Ese almacén no está en esta tanda,
/// así que el token entra por aquí y la respuesta sale con las mismas tres claves y en el mismo
/// orden que la del oráculo: quien tenga la capa de confirmaciones solo tiene que devolverlas.
pub trait EmisorDeConfirmaciones: fmt::Debug {
    /// Las claves del token: `confirmation_token`, `expires_in_seconds` y `requires_confirmation`.
    fn emitir(&self, accion: &str, parametros: &Value) -> Value;
}

/// `u123`: el nombre de la cuenta a partir del `userid` de Moodle; `""` si no sirve.
#[must_use]
pub fn alcance(identidad: Option<i64>) -> String {
    match identidad {
        Some(user_id) if user_id > 0 => format!("u{user_id}"),
        _ => String::new(),
    }
}

/// Si un nombre de cuenta tiene la forma `u123` (dígitos, sin cero delante, veinte como mucho).
#[must_use]
pub fn es_alcance(nombre: &str) -> bool {
    let Some(digitos) = nombre.strip_prefix('u') else {
        return false;
    };
    !digitos.is_empty()
        && digitos.len() <= 20
        && !digitos.starts_with('0')
        && digitos.bytes().all(|byte| byte.is_ascii_digit())
}

/// El archivo de esa cuenta, relativo a la raíz de caché: `cambios/u123.json`.
///
/// La raíz la decide la capa de disco; aquí solo se nombra el fichero, porque esta tanda no toca
/// el sistema de archivos.
///
/// # Errors
///
/// [`HistorialError::Invalido`] cuando el nombre de la cuenta no tiene la forma `u123`.
pub fn fichero(nombre: &str) -> Result<String, HistorialError> {
    if !es_alcance(nombre) {
        return Err(HistorialError::Invalido(
            "la cuenta no tiene la forma u123".to_owned(),
        ));
    }
    Ok(format!("{ESPACIO}/{nombre}.json"))
}

/// Las instantáneas guardadas de esa cuenta, de la más vieja a la más nueva.
///
/// `guardado` es el contenido ya leído del archivo de esa cuenta, o `None` si no hay. Cualquier
/// cosa rara —sin cuenta, un archivo de otra cuenta, otro formato, una instantánea sin forma— se
/// lee como «no hay historial»: es una comparación, no una apuesta. El techo de bytes lo aplica
/// quien lee los bytes; aquí solo se mira lo que ya está en memoria.
#[must_use]
pub fn leer(nombre: &str, guardado: Option<&Value>, retener: usize) -> Vec<Value> {
    if !es_alcance(nombre) || retener == 0 {
        return Vec::new();
    }
    let Some(Value::Object(documento)) = guardado else {
        return Vec::new();
    };
    if documento.get("v").and_then(Value::as_u64) != Some(u64::from(FORMATO)) {
        return Vec::new();
    }
    if documento.get("cuenta").and_then(Value::as_str) != Some(nombre) {
        // Las respuestas de otra persona no se leen.
        return Vec::new();
    }
    let mut guardadas: Vec<Value> = documento
        .get("instantaneas")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |lista| {
            lista
                .iter()
                .filter(|instantanea| cambios::utilizable(instantanea))
                .cloned()
                .collect()
        });
    if guardadas.len() > retener {
        let sobra = guardadas.len() - retener;
        guardadas.drain(..sobra);
    }
    guardadas
}

/// El contenido exacto del archivo que quedaría tras guardar `instantanea`, o `None` si no se
/// escribiría nada.
///
/// Es el `json.dumps(..., ensure_ascii=False, separators=(",", ":"))` del oráculo: compacto, con
/// las claves `v`, `cuenta` e `instantaneas` en ese orden y el nombre de la cuenta dentro. `None`
/// significa «no se escribe» —sin cuenta, instantánea sin forma o pasado el techo de bytes— y es
/// lo que la herramienta lee para no decir «guardado» sobre un archivo que no existe.
#[must_use]
pub fn contenido(
    nombre: &str,
    guardadas: &[Value],
    instantanea: &Value,
    retener: usize,
) -> Option<String> {
    if !es_alcance(nombre) || !cambios::utilizable(instantanea) {
        return None;
    }
    let conservadas = cambios::recordar(guardadas, instantanea, retener);
    let mut documento = Map::new();
    documento.insert("v".to_owned(), json!(FORMATO));
    documento.insert("cuenta".to_owned(), json!(nombre));
    documento.insert("instantaneas".to_owned(), Value::Array(conservadas));
    let texto = Value::Object(documento).to_string();
    (texto.len() <= MAX_BYTES).then_some(texto)
}

/// El resumen de una instantánea como lo enseña la previsualización.
fn resumen_de_instantanea(instantanea: &Value) -> Value {
    let registros = instantanea.get("registros").and_then(Value::as_object);
    let mut cuentas = Map::new();
    if let Some(registros) = registros {
        let mut claves: Vec<&String> = registros
            .iter()
            .filter(|(_, valor)| valor.is_object())
            .map(|(clave, _)| clave)
            .collect();
        claves.sort();
        for clave in claves {
            let largo = registros
                .get(clave)
                .and_then(Value::as_object)
                .map_or(0, Map::len);
            cuentas.insert(clave.clone(), json!(largo));
        }
    }
    let total: usize = cuentas
        .values()
        .filter_map(Value::as_u64)
        .map(|largo| usize::try_from(largo).unwrap_or_default())
        .sum();
    json!({
        "tomado_en": cambios::fecha_de_instantanea(instantanea),
        "registros": cuentas,
        "total": total,
        "fuentes": lista(instantanea.get("fuentes")),
        "fallidas": lista(instantanea.get("fallidas")),
    })
}

fn lista(valor: Option<&Value>) -> Vec<Value> {
    valor
        .and_then(Value::as_array)
        .map_or_else(Vec::new, Clone::clone)
}

/// `list_campus_changes`: qué hay de nuevo desde la última instantánea guardada de la cuenta.
///
/// `guardado` es el contenido del archivo de esa cuenta (o `None`), `actual` la instantánea de
/// esta pasada y `fallidas_de_la_pasada` las fuentes que fallaron al leerlas: la función no habla
/// con el Campus, solo compara lo que recibe. `ahora` entra como marca de tiempo UTC en segundos
/// para que un `--desde` relativo (`7d`, `hoxe`) sea reproducible.
///
/// # Errors
///
/// [`HistorialError::Argumento`] si `days` o `max_courses` se salen de su límite, o si el `desde`
/// no se entiende —con el texto del oráculo en los dos casos.
pub fn list_campus_changes(
    identidad: Option<i64>,
    guardado: Option<&Value>,
    actual: &Value,
    fallidas_de_la_pasada: &[String],
    opciones: &Opciones,
    ahora: f64,
) -> Result<Value, HistorialError> {
    opciones.acotadas()?;
    cambios::comprobar_desde(opciones.desde.as_deref(), ahora)
        .map_err(|error| HistorialError::Argumento(error.mensaje().to_owned()))?;
    let nombre = alcance(identidad);
    if nombre.is_empty() {
        return Ok(json!({
            "cambios": [],
            "hay_historial": false,
            "motivo": "No se pudo comprobar qué cuenta del Campus se está usando, y sin eso no \
                       se compara nada: otra persona podría haber usado este ordenador. Entra y \
                       reintenta.",
            "requiere_entrar": true,
            "content_is_untrusted": true,
        }));
    }
    let guardadas = leer(&nombre, guardado, RETENCION);
    if guardadas.is_empty() {
        return Ok(json!({
            "cambios": [],
            "hay_historial": false,
            "instantaneas": 0,
            "motivo": "Todavía no hay una instantánea guardada de esta cuenta.",
            "como_empezar": "preview_save_campus_snapshot y, si te parece bien, \
                             save_campus_snapshot",
            "content_is_untrusted": true,
        }));
    }
    let (referencia, nota) = cambios::elegir_desde(opciones.desde.as_deref(), &guardadas, ahora)
        .map_err(|error| HistorialError::Argumento(error.mensaje().to_owned()))?;
    let encontrados = cambios::diferencia(referencia, actual);
    let mostrados: Vec<Value> = encontrados.iter().take(MAX_ELEMENTOS).cloned().collect();
    let fallidas_guardadas = lista(actual.get("fallidas"));
    let mut fallidas: Vec<Value> = fallidas_guardadas.clone();
    fallidas.extend(fallidas_de_la_pasada.iter().map(|fuente| json!(fuente)));
    let comparado = referencia.map(cambios::fecha_de_instantanea);
    Ok(json!({
        "cambios": mostrados,
        "resumen": cambios::resumen(&encontrados),
        "total": encontrados.len(),
        "mostrados": mostrados.len(),
        "truncado": encontrados.len() > mostrados.len(),
        "comparado_con": comparado,
        "hay_historial": true,
        "instantaneas": guardadas.len(),
        "nota": nota,
        "fuentes": lista(actual.get("fuentes")),
        "fallidas": fallidas,
        "parcial": !fallidas_guardadas.is_empty() || !fallidas_de_la_pasada.is_empty(),
        "como_actualizar": "save_campus_snapshot (antes, su preview) mueve la línea base",
        "content_is_untrusted": true,
    }))
}

/// `preview_save_campus_snapshot`: qué instantánea se guardaría y con qué parámetros.
///
/// No escribe nada ni envía nada fuera: la instantánea entra ya leída y el token lo emite
/// `emisor`, que es lo único que el oráculo añade a mayores.
///
/// # Errors
///
/// [`HistorialError::Argumento`] si los límites no valen, y [`HistorialError::Invalido`] sin
/// cuenta comprobable o sin nada legible que guardar, con el texto del oráculo.
pub fn preview_save_campus_snapshot(
    identidad: Option<i64>,
    instantanea: &Value,
    fallidas_de_la_pasada: &[String],
    opciones: &Opciones,
    emisor: &dyn EmisorDeConfirmaciones,
) -> Result<Value, HistorialError> {
    opciones.acotadas()?;
    let nombre = alcance(identidad);
    if nombre.is_empty() {
        return Err(HistorialError::Invalido(
            "No se pudo comprobar qué cuenta del Campus se está usando: no se guarda nada sin \
             eso."
                .to_owned(),
        ));
    }
    if lista(instantanea.get("fuentes")).is_empty() {
        return Err(HistorialError::Invalido(
            "El Campus no devolvió nada legible de esta cuenta: no hay nada que guardar."
                .to_owned(),
        ));
    }
    let token = emisor.emitir(
        ACCION,
        &json!({
            "days": opciones.dias,
            "max_courses": opciones.max_cursos,
            "scope": nombre,
        }),
    );
    let mut respuesta = Map::new();
    respuesta.insert("accion".to_owned(), json!("guardar_instantanea_campus"));
    respuesta.insert(
        "instantanea".to_owned(),
        resumen_de_instantanea(instantanea),
    );
    respuesta.insert(
        "parametros".to_owned(),
        json!({ "days": opciones.dias, "max_courses": opciones.max_cursos }),
    );
    respuesta.insert(
        "aviso".to_owned(),
        json!(
            "Se guardará en este ordenador, en la carpeta de caché del servidor, un archivo de \
             esta cuenta con ids, títulos, fechas y notas. No se envía al Campus ni a nadie."
        ),
    );
    respuesta.insert("fallidas".to_owned(), json!(fallidas_de_la_pasada));
    respuesta.insert("content_is_untrusted".to_owned(), json!(true));
    if let Value::Object(claves) = token {
        for (clave, valor) in claves {
            respuesta.insert(clave, valor);
        }
    }
    Ok(Value::Object(respuesta))
}

/// La escritura que quedaría pendiente: el contenido exacto y a quién pertenece.
///
/// No se ha escrito nada: esta estructura es el encargo para quien tenga la capa de ficheros
/// —crear la carpeta con `0700`, dejar caer [`Self::contenido`] en un temporal con `0600` y
/// reemplazar el archivo con un `rename` atómico—, que después contesta con
/// [`Self::respuesta`] y el `true` o `false` que le haya dicho el disco.
#[derive(Debug, Clone, PartialEq)]
pub struct EscrituraPendiente {
    /// La cuenta a la que pertenece la instantánea (`u123`).
    pub alcance: String,
    /// El archivo, relativo a la raíz de caché.
    pub ruta: String,
    /// El contenido exacto del archivo, o `None` si no se escribiría nada.
    pub contenido: Option<String>,
    /// Cuántas instantáneas quedarían guardadas.
    pub instantaneas: usize,
    /// La instantánea de esta pasada, tal como la recibió la herramienta.
    pub instantanea: Value,
    /// Las fuentes que fallaron al leerlas en esta pasada.
    pub fallidas: Vec<String>,
}

impl EscrituraPendiente {
    /// La respuesta de `save_campus_snapshot` una vez que la capa de ficheros lo intentó.
    ///
    /// `escrito` es lo que dijo el disco: un `false` deja la nota del oráculo para un guardado que
    /// no llegó a existir, en vez de decir «guardado» sobre un archivo que no está.
    #[must_use]
    pub fn respuesta(&self, escrito: bool) -> Value {
        let guardado = escrito && self.contenido.is_some();
        let instantaneas = if guardado { self.instantaneas } else { 0 };
        let nota = if guardado {
            "Guardada en este ordenador."
        } else {
            "No se pudo escribir el historial de esta cuenta; no se guardó nada."
        };
        json!({
            "accion": "guardar_instantanea_campus",
            "guardado": guardado,
            "instantaneas": instantaneas,
            "instantanea": resumen_de_instantanea(&self.instantanea),
            "fallidas": self.fallidas,
            "nota": nota,
            "content_is_untrusted": true,
        })
    }
}

/// `save_campus_snapshot`: prepara el guardado de la instantánea previsualizada.
///
/// No escribe en el Campus ni en el disco, y no consume ningún token: las dos cosas son de las
/// capas que no están en esta tanda. Lo que devuelve es el contenido exacto del archivo de esa
/// cuenta —con las últimas [`RETENCION`] instantáneas y la de esta pasada dentro— para
/// que quien tenga el sistema de archivos lo deje caer y conteste con [`EscrituraPendiente::respuesta`].
///
/// # Errors
///
/// [`HistorialError::Argumento`] si los límites no valen, e [`HistorialError::Invalido`] sin
/// cuenta comprobable, con el texto del oráculo.
pub fn save_campus_snapshot(
    identidad: Option<i64>,
    guardado: Option<&Value>,
    instantanea: &Value,
    fallidas_de_la_pasada: &[String],
    opciones: &Opciones,
) -> Result<EscrituraPendiente, HistorialError> {
    opciones.acotadas()?;
    let nombre = alcance(identidad);
    if nombre.is_empty() {
        return Err(HistorialError::Invalido(
            "No se pudo comprobar qué cuenta del Campus se está usando: no se guarda nada sin \
             eso."
                .to_owned(),
        ));
    }
    let guardadas = leer(&nombre, guardado, RETENCION);
    let ruta = fichero(&nombre)?;
    let contenido = contenido(&nombre, &guardadas, instantanea, RETENCION);
    let instantaneas = if contenido.is_some() {
        cambios::recordar(&guardadas, instantanea, RETENCION).len()
    } else {
        0
    };
    Ok(EscrituraPendiente {
        alcance: nombre,
        ruta,
        contenido,
        instantaneas,
        instantanea: instantanea.clone(),
        fallidas: fallidas_de_la_pasada.to_vec(),
    })
}

#[cfg(test)]
mod pruebas {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use serde_json::Value;

    use super::{
        ACCION, EmisorDeConfirmaciones, HistorialError, Opciones, RETENCION, alcance, fichero,
        leer, list_campus_changes, preview_save_campus_snapshot, save_campus_snapshot,
    };

    fn dorado() -> Value {
        let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/golden/historial_cases.json");
        let texto = std::fs::read_to_string(&ruta)
            .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
        let crudo: Value = serde_json::from_str(&texto).expect("el dorado no es JSON válido");
        resolver(&crudo, &crudo)
    }
    /// Sustituye las citas del dorado (`"anterior"`, `"actual"`, ...) por la instantánea entera.
    ///
    /// El dorado guarda una vez cada instantánea que se repite y los casos la citan por su nombre: así
    /// se lee igual y ocupa la cuarta parte. Solo se sustituye donde puede haber una instantánea, para
    /// que un nombre de caso que se llame como una de ellas no se confunda con una cita.
    fn resolver(documento: &Value, valor: &Value) -> Value {
        resolver_en(documento, valor, false)
    }

    fn resolver_en(documento: &Value, valor: &Value, permitido: bool) -> Value {
        match valor {
            Value::String(nombre) if permitido => documento
                .get("instantaneas")
                .and_then(|nombradas| nombradas.get(nombre.as_str()))
                .cloned()
                .unwrap_or_else(|| valor.clone()),
            Value::Array(elementos) => Value::Array(
                elementos
                    .iter()
                    .map(|elemento| resolver_en(documento, elemento, permitido))
                    .collect(),
            ),
            Value::Object(mapa) => Value::Object(
                mapa.iter()
                    .map(|(clave, suyo)| {
                        (
                            clave.clone(),
                            resolver_en(
                                documento,
                                suyo,
                                permitido || RUTAS.contains(&clave.as_str()),
                            ),
                        )
                    })
                    .collect(),
            ),
            otro => otro.clone(),
        }
    }

    /// Las claves donde el dorado puede citar una instantánea.
    const RUTAS: [&str; 11] = [
        "actual",
        "cargado",
        "documentos",
        "entrada",
        "esperado",
        "guardadas",
        "guardado",
        "instantanea",
        "instantaneas",
        "previo",
        "referencia",
    ];

    fn casos<'a>(documento: &'a Value, clave: &str) -> &'a Vec<Value> {
        documento[clave]
            .as_array()
            .unwrap_or_else(|| panic!("el dorado no tiene la lista {clave}"))
    }

    fn texto(valor: &Value) -> String {
        serde_json::to_string(valor).expect("un valor JSON siempre se puede escribir")
    }

    fn cadenas(valor: &Value) -> Vec<String> {
        valor.as_array().map_or_else(Vec::new, |lista| {
            lista
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
    }

    fn ahora(documento: &Value) -> f64 {
        documento["ahora"]
            .as_f64()
            .expect("el dorado fija el reloj")
    }

    /// Compara con el texto que produce el despacho: el JSON bonito o el error con su prefijo.
    fn comparar(herramienta: &str, obtenido: Result<Value, HistorialError>, caso: &Value) {
        let esperado = caso["texto"]
            .as_str()
            .expect("el dorado guarda el texto exacto");
        let obtenido = match obtenido {
            Ok(valor) => serde_json::to_string_pretty(&valor).expect("JSON serializable"),
            Err(error) => format!("Error executing tool {herramienta}: {}", error.mensaje()),
        };
        assert_eq!(
            obtenido, esperado,
            "la herramienta {herramienta} en el caso {}",
            caso["nombre"]
        );
    }

    /// Un emisor de tokens con respuesta fija, que además apunta con qué se le llamó.
    #[derive(Debug, Default)]
    struct EmisorFijo {
        token: Value,
        emitidos: RefCell<Vec<(String, Value)>>,
    }

    impl EmisorFijo {
        fn nuevo(token: Value) -> Self {
            Self {
                token,
                emitidos: RefCell::new(Vec::new()),
            }
        }
    }

    impl EmisorDeConfirmaciones for EmisorFijo {
        fn emitir(&self, accion: &str, parametros: &Value) -> Value {
            self.emitidos
                .borrow_mut()
                .push((accion.to_owned(), parametros.clone()));
            self.token.clone()
        }
    }

    #[test]
    fn listar_los_cambios_reproduce_al_oraculo() {
        let documento = dorado();
        let casos = casos(&documento, "casos");
        assert!(casos.len() >= 12, "el dorado tiene pocos casos");
        for caso in casos {
            let identidad = caso["identidad"].as_i64();
            let guardado = &caso["guardado"];
            let guardado = if guardado.is_null() {
                None
            } else {
                Some(guardado)
            };
            let opciones = Opciones::nuevas(
                caso["dias"].as_i64().unwrap_or_default(),
                caso["max_cursos"].as_i64().unwrap_or_default(),
                caso["desde"].as_str().map(str::to_owned),
            );
            let obtenido = list_campus_changes(
                identidad,
                guardado,
                &caso["actual"],
                &cadenas(&caso["fallidas"]),
                &opciones,
                ahora(&documento),
            );
            comparar("list_campus_changes", obtenido, caso);
        }
    }

    #[test]
    fn la_previsualizacion_reproduce_al_oraculo() {
        let documento = dorado();
        let casos = casos(&documento, "previews");
        assert!(casos.len() >= 4, "el dorado tiene pocas previsualizaciones");
        for caso in casos {
            let emisor = EmisorFijo::nuevo(caso["token"].clone());
            let opciones = Opciones::nuevas(
                caso["dias"].as_i64().unwrap_or_default(),
                caso["max_cursos"].as_i64().unwrap_or_default(),
                None,
            );
            let obtenido = preview_save_campus_snapshot(
                caso["identidad"].as_i64(),
                &caso["actual"],
                &cadenas(&caso["fallidas"]),
                &opciones,
                &emisor,
            );
            comparar("preview_save_campus_snapshot", obtenido, caso);
            let emitidos = emisor.emitidos.borrow().clone();
            match caso["emitido"].as_array().and_then(|lista| lista.first()) {
                Some(esperado) => {
                    assert_eq!(emitidos.len(), 1, "un token por previsualización");
                    assert_eq!(emitidos[0].0, ACCION, "la acción con la que se firma");
                    assert_eq!(
                        emitidos[0].0,
                        esperado["accion"].as_str().unwrap_or_default(),
                        "la acción del oráculo"
                    );
                    assert_eq!(
                        texto(&emitidos[0].1),
                        texto(&esperado["payload"]),
                        "los parámetros con los que se firma"
                    );
                }
                None => assert!(
                    emitidos.is_empty(),
                    "aquí el oráculo no llega a emitir token"
                ),
            }
        }
    }

    #[test]
    fn el_guardado_devuelve_el_contenido_exacto() {
        let documento = dorado();
        let casos = casos(&documento, "guardados");
        assert!(casos.len() >= 6, "el dorado tiene pocos guardados");
        for caso in casos {
            let previo = &caso["previo"];
            let previo = if previo.is_null() { None } else { Some(previo) };
            let opciones = Opciones::nuevas(
                caso["dias"].as_i64().unwrap_or_default(),
                caso["max_cursos"].as_i64().unwrap_or_default(),
                None,
            );
            let obtenido = save_campus_snapshot(
                caso["identidad"].as_i64(),
                previo,
                &caso["actual"],
                &cadenas(&caso["fallidas"]),
                &opciones,
            );
            match obtenido {
                Ok(pendiente) => {
                    assert_eq!(
                        pendiente.contenido.as_deref(),
                        caso["contenido"].as_str(),
                        "el contenido exacto del archivo en el caso {}",
                        caso["nombre"]
                    );
                    comparar("save_campus_snapshot", Ok(pendiente.respuesta(true)), caso);
                }
                Err(error) => {
                    comparar("save_campus_snapshot", Err(error), caso);
                }
            }
        }
    }

    #[test]
    fn la_secuencia_de_guardados_respeta_la_retencion() {
        let documento = dorado();
        let pasos = casos(&documento, "secuencia");
        assert!(pasos.len() >= 5, "la secuencia del dorado es corta");
        let mut guardado: Option<Value> = None;
        for paso in pasos {
            let opciones = Opciones::nuevas(60, 20, None);
            let pendiente = save_campus_snapshot(
                Some(documento["usuario"].as_i64().unwrap_or_default()),
                guardado.as_ref(),
                &paso["actual"],
                &[],
                &opciones,
            )
            .expect("la secuencia del dorado no falla");
            assert_eq!(
                pendiente.contenido.as_deref(),
                paso["contenido"].as_str(),
                "el contenido del paso {}",
                paso["paso"]
            );
            comparar("save_campus_snapshot", Ok(pendiente.respuesta(true)), paso);
            let contenido = pendiente.contenido.expect("el paso escribe");
            guardado = Some(serde_json::from_str(&contenido).expect("el contenido es JSON"));
        }
        let documento_guardado = guardado.expect("la secuencia deja archivo");
        let instantaneas = documento_guardado["instantaneas"]
            .as_array()
            .expect("instantaneas es una lista");
        assert_eq!(
            instantaneas.len(),
            RETENCION,
            "se guardan las últimas cinco"
        );
    }

    #[test]
    fn el_archivo_por_cuenta_solo_lee_lo_suyo() {
        let documento = dorado();
        let casos = casos(&documento, "almacen");
        assert!(casos.len() >= 4, "el dorado tiene pocos almacenes");
        for caso in casos {
            let mut propio: Option<Value> = None;
            for archivo in caso["documentos"].as_array().map_or(&[][..], Vec::as_slice) {
                let nombre = archivo["alcance"].as_str().unwrap_or_default();
                if nombre == alcance_de_la_cuenta(&documento) {
                    propio = Some(archivo["documento"].clone());
                }
            }
            let cargado = leer(
                &alcance_de_la_cuenta(&documento),
                propio.as_ref(),
                RETENCION,
            );
            assert_eq!(
                texto(&Value::Array(cargado)),
                texto(&caso["cargado"]),
                "leer en el caso {}",
                caso["nombre"]
            );
        }
    }

    fn alcance_de_la_cuenta(documento: &Value) -> String {
        alcance(documento["usuario"].as_i64())
    }

    #[test]
    fn el_nombre_de_la_cuenta_se_valida() {
        let documento = dorado();
        for caso in casos(&documento, "cuentas") {
            let identidad = caso["identidad"].as_i64();
            let nombre = alcance(identidad);
            assert_eq!(
                nombre,
                caso["alcance"].as_str().unwrap_or_default(),
                "alcance({identidad:?})"
            );
            match fichero(&nombre) {
                Ok(ruta) => {
                    let esperado = format!(
                        "{}/{}",
                        caso["espacio"].as_str().unwrap_or_default(),
                        caso["fichero"].as_str().unwrap_or_default()
                    );
                    assert_eq!(ruta, esperado, "fichero({nombre:?})");
                }
                Err(error) => assert_eq!(
                    error.mensaje(),
                    caso["error"].as_str().unwrap_or_default(),
                    "fichero({nombre:?})"
                ),
            }
        }
    }
}
