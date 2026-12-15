//! Los ficheros de una materia: referencias firmadas y texto que se puede leer de ellos.
//!
//! Port de `campus_usc_core.resource_references` y `campus_usc_core.resource_text`.
//!
//! ## Por qué una referencia y no una URL
//!
//! Un listado de Moodle trae URLs con `token=` en la consulta, y el oráculo no las entrega al
//! modelo: le entrega un `resource_token` opaco que lleva dentro la URL, el nombre, el tipo y el
//! tamaño, más una firma. Así `read_course_resource` solo abre ficheros que el propio servidor
//! listó, y una URL inventada por quien lee el JSON no pasa la firma.
//!
//! La firma es HMAC-SHA-256 con una clave que sale de `MCP_USC_STATE_SECRET` (o, si no está, de
//! una clave efímera del proceso, como el oráculo). Aquí la clave se pide explícitamente —esta
//! capa no lee el entorno— y el reloj también entra como argumento, para que una prueba pueda
//! comprobar bytes exactos sin esperar diez minutos a que caduque nada.
//!
//! ## Qué texto se puede leer y qué no
//!
//! Texto plano, HTML y XML salen como en el oráculo. **PDF y Office no**: leer un PDF exige un
//! extractor y leer un `.docx` exige descomprimir un ZIP, y esta fase no trae ninguno de los dos.
//! En vez de inventar texto, esas dos ramas devuelven `readable: false` con el motivo escrito y
//! `content_is_untrusted: true`, igual que la rama de «binario no compatible» del oráculo. Es la
//! única divergencia de forma de este módulo, y el dorado no la compara: los casos de PDF y de
//! Office no se generan porque el oráculo sí sabe leerlos.
//!
//! Nada de esto escribe en disco ni descarga: los bytes llegan ya descargados por el transporte.

use std::hash::{BuildHasher, Hasher};

use campus_core::html::html_to_text;
use serde_json::{Map, Value, json};

use crate::servicio::ServicioError;

/// El mínimo de caracteres que el oráculo exige a `MCP_USC_STATE_SECRET`.
pub const SECRETO_MINIMO: usize = 32;

/// Lo que vive una referencia emitida, en segundos.
pub const VIGENCIA: i64 = 600;

/// El token más largo que se acepta, en caracteres.
pub const MAX_TOKEN: usize = 8_192;

/// El mensaje del oráculo cuando la referencia no vale o ya caducó.
pub const REFERENCIA_INVALIDA: &str =
    "El recurso no procede de una lista reciente o su referencia ha caducado.";

/// El tope de bytes por defecto de `read_course_resource`.
pub const MAX_BYTES_POR_DEFECTO: i64 = 26_214_400;

/// El tope de caracteres por defecto de `read_course_resource`.
pub const MAX_CARACTERES_POR_DEFECTO: i64 = 100_000;

/// El tope de páginas de PDF por defecto de `read_course_resource`.
pub const MAX_PAGINAS_PDF_POR_DEFECTO: i64 = 100;

/// El nombre que se pone a una referencia que no trae ninguno.
const NOMBRE_POR_DEFECTO: &str = "resource";

/// El separador de dominio de la clave derivada, igual que en el oráculo.
const DOMINIO: &[u8] = b"mcp-usc/resource-reference/v1\0";

/// La versión del sobre firmado.
const VERSION: i64 = 1;

/// El máximo de bytes que admite `max_bytes`.
const MAX_BYTES: i64 = 50 * 1024 * 1024;

/// Las extensiones que se leen como texto plano.
const EXTENSIONES_DE_TEXTO: [&str; 13] = [
    ".csv", ".html", ".htm", ".json", ".md", ".py", ".r", ".rst", ".tex", ".txt", ".xml", ".yaml",
    ".yml",
];

/// Las extensiones de Office que necesitan descomprimir el ZIP.
const EXTENSIONES_DE_OFFICE: [&str; 3] = [".docx", ".pptx", ".xlsx"];

/// El motivo con el que se cierra la rama de PDF en esta fase.
const SIN_EXTRACTOR_DE_PDF: &str =
    "No se pudo extraer texto: esta fase no incluye un extractor de PDF";

/// El motivo con el que se cierra la rama de Office en esta fase.
const SIN_DESCOMPRESOR_ZIP: &str =
    "No se pudo extraer texto: esta fase no incluye un descompresor de ZIP";

/// Los topes de una lectura, tal y como los pasa la herramienta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limites {
    /// El máximo de bytes que se aceptan del fichero.
    pub max_bytes: i64,
    /// El máximo de caracteres que se devuelven.
    pub max_chars: i64,
    /// El máximo de páginas que se leen de un PDF.
    pub max_pdf_pages: i64,
}

impl Limites {
    /// Los topes con los que el oráculo anuncia la herramienta.
    #[must_use]
    pub fn por_defecto() -> Self {
        Self {
            max_bytes: MAX_BYTES_POR_DEFECTO,
            max_chars: MAX_CARACTERES_POR_DEFECTO,
            max_pdf_pages: MAX_PAGINAS_PDF_POR_DEFECTO,
        }
    }
}

impl Default for Limites {
    fn default() -> Self {
        Self::por_defecto()
    }
}

/// Lo que viaja dentro de una referencia: a qué URL apunta y cómo se llama.
///
/// El `Debug` no enseña la URL: la de un `pluginfile.php` lleva el `token` de la sesión dentro.
#[derive(Clone, PartialEq, Eq)]
pub struct Referencia {
    /// La URL del `pluginfile.php`, tal cual la dio Moodle. Lleva token: no se enseña.
    pub url: String,
    /// El nombre del fichero.
    pub filename: String,
    /// El tipo MIME que Moodle declaró, si lo declaró.
    pub media_type: String,
    /// El tamaño declarado, si lo declaró.
    pub declared_size: i64,
}

impl Referencia {
    /// Una referencia con el nombre y el tamaño por defecto del oráculo.
    #[must_use]
    pub fn nueva(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            filename: NOMBRE_POR_DEFECTO.to_owned(),
            media_type: String::new(),
            declared_size: 0,
        }
    }
}

impl std::fmt::Debug for Referencia {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("Referencia")
            .field("url", &"[REDACTED]")
            .field("filename", &self.filename)
            .field("media_type", &self.media_type)
            .field("declared_size", &self.declared_size)
            .finish()
    }
}

/// Quien firma y verifica las referencias de una sesión de trabajo.
///
/// El oráculo saca la clave de `MCP_USC_STATE_SECRET` cuando hay un secreto de al menos
/// [`SECRETO_MINIMO`] caracteres y, si no, de una clave aleatoria del proceso (que invalida las
/// referencias al reiniciar). Aquí se pide con [`Referencias::con_secreto`] o
/// [`Referencias::de_proceso`], que son las dos mismas cosas sin leer el entorno.
#[derive(Clone, PartialEq, Eq)]
pub struct Referencias {
    clave: [u8; 32],
}

impl std::fmt::Debug for Referencias {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("Referencias")
            .field("clave", &"[REDACTED]")
            .finish()
    }
}

impl Referencias {
    /// La clave derivada de un secreto compartido: la misma en todos los procesos.
    ///
    /// Si el secreto no llega a [`SECRETO_MINIMO`] caracteres —contando ya sin espacios en los
    /// extremos, como el oráculo— se usa la clave efímera del proceso, que es lo que hace
    /// `_key()` cuando la variable no está o es demasiado corta.
    #[must_use]
    pub fn con_secreto(secreto: &str) -> Self {
        let limpio = secreto.trim();
        if limpio.chars().count() < SECRETO_MINIMO {
            return Self::de_proceso();
        }
        let mut material = Vec::with_capacity(DOMINIO.len() + limpio.len());
        material.extend_from_slice(DOMINIO);
        material.extend_from_slice(limpio.as_bytes());
        Self {
            clave: sha256(&material),
        }
    }

    /// La clave efímera del proceso, como `secrets.token_bytes(32)` en el oráculo.
    ///
    /// Sale del estado aleatorio que la biblioteca estándar siembra una vez por proceso, que es
    /// suficiente para que una referencia emitida por este servidor no valga en otro. No es un
    /// generador criptográfico del sistema: para compartir referencias entre procesos está
    /// [`Referencias::con_secreto`].
    #[must_use]
    pub fn de_proceso() -> Self {
        let estado = std::collections::hash_map::RandomState::new();
        let mut clave = [0u8; 32];
        for (bloque, trozo) in clave.chunks_mut(8).enumerate() {
            let mut hasher = estado.build_hasher();
            hasher.write_usize(bloque);
            hasher.write(b"mcp-usc/reference");
            trozo.copy_from_slice(&hasher.finish().to_le_bytes());
        }
        Self { clave }
    }

    /// Emite el token de una referencia: sobre en base64url y firma separadas por un punto.
    #[must_use]
    pub fn emitir(&self, referencia: &Referencia, ahora: i64) -> String {
        let cuerpo = base64url(&sobre_json(referencia, ahora));
        let firma = base64url(&self.firma(&cuerpo));
        format!("{cuerpo}.{firma}")
    }

    /// Recupera la referencia de un token, o el error del oráculo si no vale.
    ///
    /// # Errors
    ///
    /// [`ServicioError::Argumento`] con [`REFERENCIA_INVALIDA`] si el token está mal formado, si
    /// la firma no cuadra, si la versión no es la de esta fase o si ya caducó.
    pub fn resolver(&self, token: &str, ahora: i64) -> Result<Referencia, ServicioError> {
        if token.is_empty() || token.chars().count() > MAX_TOKEN || token.matches('.').count() != 1
        {
            return Err(invalida());
        }
        let Some((cuerpo, firma)) = token.split_once('.') else {
            return Err(invalida());
        };
        if cuerpo.is_empty() || !iguales_en_tiempo_constante(firma, &base64url(&self.firma(cuerpo)))
        {
            return Err(invalida());
        }
        let bytes = desbase64url(cuerpo).ok_or_else(invalida)?;
        let texto = String::from_utf8(bytes).map_err(|_| invalida())?;
        let payload: Value = serde_json::from_str(&texto).map_err(|_| invalida())?;
        let Some(mapa) = payload.as_object() else {
            return Err(invalida());
        };
        if mapa.get("v").and_then(Value::as_i64) != Some(VERSION) {
            return Err(invalida());
        }
        let Some(caduca) = mapa.get("exp").and_then(Value::as_i64) else {
            return Err(invalida());
        };
        let Some(url) = mapa.get("url").and_then(Value::as_str) else {
            return Err(invalida());
        };
        if caduca < ahora {
            return Err(invalida());
        }
        Ok(Referencia {
            url: url.to_owned(),
            filename: nombre_de(mapa.get("filename")),
            media_type: texto_de(mapa.get("media_type")),
            declared_size: mapa
                .get("declared_size")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        })
    }

    fn firma(&self, cuerpo: &str) -> [u8; 32] {
        hmac_sha256(&self.clave, cuerpo.as_bytes())
    }
}

/// Los bytes de un fichero ya descargados por el transporte, con lo que dijo el servidor.
#[derive(Clone, Copy)]
pub struct Descarga<'a> {
    /// El cuerpo del fichero.
    pub contenido: &'a [u8],
    /// El tipo MIME que devolvió el servidor; si falta, se usa el de la referencia.
    pub media_type: Option<&'a str>,
    /// La URL final de la descarga, que es la que se enseña como `source_url`.
    pub source_url: &'a str,
}

/// El `Debug` no enseña ni la URL ni el cuerpo, igual que [`Referencia`]: los dos pueden llevar un
/// token o el contenido del curso.
impl std::fmt::Debug for Descarga<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Descarga")
            .field("bytes", &self.contenido.len())
            .field("media_type", &self.media_type)
            .field("source_url", &"[REDACTED]")
            .finish()
    }
}

/// Comprueba los tres topes con los textos del oráculo.
///
/// Está separada de [`leer_recurso`] para que quien tenga que descargar antes de leer pueda
/// rechazar unos límites imposibles **sin** pedir un byte: bajar 26 MB para luego decir que
/// `max_bytes` no valía sería trabajo tirado y una petición de más.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si algún tope se sale de rango.
pub fn validar_limites(limites: Limites) -> Result<(), ServicioError> {
    if !(1..=MAX_BYTES).contains(&limites.max_bytes) {
        return Err(ServicioError::Argumento(format!(
            "max_bytes debe estar entre 1 y {MAX_BYTES}"
        )));
    }
    if !(1..=500_000).contains(&limites.max_chars) {
        return Err(ServicioError::Argumento(
            "max_chars debe estar entre 1 y 500000".to_owned(),
        ));
    }
    if !(1..=300).contains(&limites.max_pdf_pages) {
        return Err(ServicioError::Argumento(
            "max_pdf_pages debe estar entre 1 y 300".to_owned(),
        ));
    }
    Ok(())
}

/// `read_course_resource`: el texto de un recurso que el propio servidor listó antes.
///
/// Los bytes no se piden aquí: los trae el transporte de ficheros de la fase 2, que es el que
/// aplica [`Limites::max_bytes`] al leer. Esta función valida los tres topes con los textos del
/// oráculo, resuelve la referencia y extrae el texto.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si el token está vacío, si la referencia no vale o si algún tope
/// se sale de rango.
pub fn leer_recurso(
    referencias: &Referencias,
    token: &str,
    descarga: &Descarga<'_>,
    limites: Limites,
    ahora: i64,
) -> Result<Value, ServicioError> {
    if token.is_empty() {
        return Err(ServicioError::Argumento(
            "resource_token es obligatorio".to_owned(),
        ));
    }
    let referencia = referencias.resolver(token, ahora)?;
    validar_limites(limites)?;
    let declarado = descarga.media_type.filter(|tipo| !tipo.is_empty());
    let media_type = declarado.unwrap_or(&referencia.media_type);
    let extraido = extraer_texto(
        descarga.contenido,
        media_type,
        &referencia.filename,
        limites.max_chars,
        limites.max_pdf_pages,
    )?;
    let mut salida = Map::new();
    salida.insert("file_name".to_owned(), json!(referencia.filename));
    salida.insert("media_type".to_owned(), json!(media_type));
    salida.insert(
        "downloaded_bytes".to_owned(),
        json!(i64::try_from(descarga.contenido.len()).unwrap_or(i64::MAX)),
    );
    salida.insert("source_url".to_owned(), json!(descarga.source_url));
    if let Value::Object(campos) = extraido {
        for (clave, valor) in campos {
            salida.insert(clave, valor);
        }
    }
    Ok(Value::Object(salida))
}

/// `extract_resource_text`: el texto de un fichero, según su tipo y su extensión.
///
/// El orden de las ramas es el del oráculo: primero PDF, después HTML, después texto (por tipo
/// `text/*` o por extensión conocida), después Office y, si nada encaja, un binario que no se
/// intenta leer.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si `max_chars` o `max_pdf_pages` se salen de rango.
pub fn extraer_texto(
    contenido: &[u8],
    media_type: &str,
    filename: &str,
    max_chars: i64,
    max_pdf_pages: i64,
) -> Result<Value, ServicioError> {
    if !(1..=500_000).contains(&max_chars) {
        return Err(ServicioError::Argumento(
            "max_chars debe estar entre 1 y 500000".to_owned(),
        ));
    }
    if !(1..=300).contains(&max_pdf_pages) {
        return Err(ServicioError::Argumento(
            "max_pdf_pages debe estar entre 1 y 300".to_owned(),
        ));
    }
    let sufijo = sufijo(&filename.to_lowercase());
    let tipo = media_type
        .to_lowercase()
        .split(';')
        .next()
        .unwrap_or_default()
        .to_owned();
    let tope = usize::try_from(max_chars).unwrap_or(0);
    if tipo == "application/pdf" || sufijo == ".pdf" {
        return Ok(ilegible(SIN_EXTRACTOR_DE_PDF));
    }
    if matches!(tipo.as_str(), "text/html" | "application/xhtml+xml")
        || matches!(sufijo.as_str(), ".html" | ".htm")
    {
        let decodificado = decodificar(contenido);
        let plano = html_to_text(Some(&decodificado), tope.saturating_add(1));
        return Ok(legible(&plano, tope));
    }
    if tipo.starts_with("text/") || EXTENSIONES_DE_TEXTO.contains(&sufijo.as_str()) {
        return Ok(legible(&decodificar(contenido), tope));
    }
    if EXTENSIONES_DE_OFFICE.contains(&sufijo.as_str()) {
        return Ok(ilegible(SIN_DESCOMPRESOR_ZIP));
    }
    Ok(ilegible(
        "Formato binario no compatible con extracción de texto",
    ))
}

fn invalida() -> ServicioError {
    ServicioError::Argumento(REFERENCIA_INVALIDA.to_owned())
}

fn ilegible(motivo: &str) -> Value {
    json!({
        "readable": false,
        "reason": motivo,
        "content_is_untrusted": true,
    })
}

/// `clean = " ".join(text.split())` y recorte por caracteres, como el oráculo.
fn legible(texto: &str, max_chars: usize) -> Value {
    let limpio: Vec<&str> = texto.split_whitespace().collect();
    let plano = limpio.join(" ");
    let recortado: String = plano.chars().take(max_chars).collect();
    json!({
        "readable": true,
        "text": recortado,
        "truncated": plano.chars().count() > max_chars,
        "content_is_untrusted": true,
    })
}

/// `_decode_text`: UTF-8 con BOM, después UTF-8, después cp1252 y por último latin-1.
fn decodificar(contenido: &[u8]) -> String {
    if let Ok(texto) = std::str::from_utf8(
        contenido
            .strip_prefix(&[0xEF, 0xBB, 0xBF])
            .unwrap_or(contenido),
    ) {
        return texto.to_owned();
    }
    if let Some(texto) = decodificar_cp1252(contenido) {
        return texto;
    }
    contenido.iter().map(|byte| char::from(*byte)).collect()
}

/// `cp1252`, que falla en los cinco bytes que el códec de Python no sabe mapear.
fn decodificar_cp1252(contenido: &[u8]) -> Option<String> {
    let mut salida = String::with_capacity(contenido.len());
    for byte in contenido {
        if (0x80..=0x9F).contains(byte) {
            salida.push(CP1252_ALTOS[usize::from(byte - 0x80)]?);
        } else {
            salida.push(char::from(*byte));
        }
    }
    Some(salida)
}

/// Los 32 caracteres de `cp1252` entre 0x80 y 0x9F; `None` es un byte sin asignar.
const CP1252_ALTOS: [Option<char>; 32] = [
    Some('€'),
    None,
    Some('‚'),
    Some('ƒ'),
    Some('„'),
    Some('…'),
    Some('†'),
    Some('‡'),
    Some('ˆ'),
    Some('‰'),
    Some('Š'),
    Some('‹'),
    Some('Œ'),
    None,
    Some('Ž'),
    None,
    None,
    Some('‘'),
    Some('’'),
    Some('“'),
    Some('”'),
    Some('•'),
    Some('–'),
    Some('—'),
    Some('˜'),
    Some('™'),
    Some('š'),
    Some('›'),
    Some('œ'),
    None,
    Some('ž'),
    Some('Ÿ'),
];

/// `PurePosixPath(nombre).suffix`, con el nombre ya en minúsculas.
///
/// La regla de `pathlib` es la de siempre: el último punto del último componente, y ni el punto
/// inicial de un fichero oculto ni el punto final cuentan como extensión.
fn sufijo(nombre: &str) -> String {
    let componente = nombre.rsplit('/').next().unwrap_or_default();
    let Some(posicion) = componente.rfind('.') else {
        return String::new();
    };
    if posicion == 0 || posicion + 1 == componente.len() {
        return String::new();
    }
    componente[posicion..].to_owned()
}

fn sobre_json(referencia: &Referencia, ahora: i64) -> Vec<u8> {
    // `json.dumps(..., sort_keys=True, separators=(",", ":"))`: claves ordenadas y sin espacios.
    let nombre = if referencia.filename.is_empty() {
        NOMBRE_POR_DEFECTO
    } else {
        referencia.filename.as_str()
    };
    let cuerpo = format!(
        "{{\"declared_size\":{},\"exp\":{},\"filename\":{},\"media_type\":{},\"url\":{},\"v\":{VERSION}}}",
        referencia.declared_size,
        ahora.saturating_add(VIGENCIA),
        cadena_json(nombre),
        cadena_json(&referencia.media_type),
        cadena_json(&referencia.url),
    );
    cuerpo.into_bytes()
}

/// Una cadena JSON con las mismas escapes que `json.dumps(ensure_ascii=False)`.
fn cadena_json(valor: &str) -> String {
    serde_json::to_string(valor).unwrap_or_else(|_| "\"\"".to_owned())
}

fn nombre_de(valor: Option<&Value>) -> String {
    let nombre = texto_de(valor);
    if nombre.is_empty() {
        NOMBRE_POR_DEFECTO.to_owned()
    } else {
        nombre
    }
}

fn texto_de(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Bool(cierto)) => if *cierto { "True" } else { "False" }.to_owned(),
        Some(otro) => otro.to_string(),
    }
}

fn iguales_en_tiempo_constante(izquierda: &str, derecha: &str) -> bool {
    let (izquierda, derecha) = (izquierda.as_bytes(), derecha.as_bytes());
    if izquierda.len() != derecha.len() {
        return false;
    }
    let mut diferencia = 0u8;
    for (uno, otro) in izquierda.iter().zip(derecha) {
        diferencia |= uno ^ otro;
    }
    diferencia == 0
}

/// El alfabeto de `base64.urlsafe_b64encode` sin relleno.
fn base64url(datos: &[u8]) -> String {
    const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut salida = String::with_capacity(datos.len().div_ceil(3) * 4);
    for trozo in datos.chunks(3) {
        let primero = u32::from(trozo[0]);
        let segundo = trozo.get(1).map_or(0, |byte| u32::from(*byte));
        let tercero = trozo.get(2).map_or(0, |byte| u32::from(*byte));
        let bloque = (primero << 16) | (segundo << 8) | tercero;
        salida.push(char::from(ALFABETO[((bloque >> 18) & 0x3F) as usize]));
        salida.push(char::from(ALFABETO[((bloque >> 12) & 0x3F) as usize]));
        if trozo.len() > 1 {
            salida.push(char::from(ALFABETO[((bloque >> 6) & 0x3F) as usize]));
        }
        if trozo.len() > 2 {
            salida.push(char::from(ALFABETO[(bloque & 0x3F) as usize]));
        }
    }
    salida
}

fn desbase64url(datos: &str) -> Option<Vec<u8>> {
    let mut salida = Vec::with_capacity(datos.len() * 3 / 4 + 3);
    let mut bloque: u32 = 0;
    let mut cuantos = 0;
    for caracter in datos.chars() {
        let valor = match caracter {
            'A'..='Z' => caracter as u32 - u32::from(b'A'),
            'a'..='z' => caracter as u32 - u32::from(b'a') + 26,
            '0'..='9' => caracter as u32 - u32::from(b'0') + 52,
            '-' | '+' => 62,
            '_' | '/' => 63,
            '=' => continue,
            _ => return None,
        };
        bloque = (bloque << 6) | valor;
        cuantos += 1;
        if cuantos == 4 {
            salida.push(u8::try_from((bloque >> 16) & 0xFF).ok()?);
            salida.push(u8::try_from((bloque >> 8) & 0xFF).ok()?);
            salida.push(u8::try_from(bloque & 0xFF).ok()?);
            bloque = 0;
            cuantos = 0;
        }
    }
    match cuantos {
        0 => {}
        1 => return None,
        2 => salida.push(u8::try_from((bloque >> 4) & 0xFF).ok()?),
        _ => {
            salida.push(u8::try_from((bloque >> 10) & 0xFF).ok()?);
            salida.push(u8::try_from((bloque >> 2) & 0xFF).ok()?);
        }
    }
    Some(salida)
}

fn hmac_sha256(clave: &[u8; 32], mensaje: &[u8]) -> [u8; 32] {
    const BLOQUE: usize = 64;
    let mut relleno = [0u8; BLOQUE];
    relleno[..clave.len()].copy_from_slice(clave);
    let mut interno = Vec::with_capacity(BLOQUE + mensaje.len());
    let mut externo = Vec::with_capacity(BLOQUE + 32);
    for byte in &relleno {
        interno.push(byte ^ 0x36);
        externo.push(byte ^ 0x5c);
    }
    interno.extend_from_slice(mensaje);
    externo.extend_from_slice(&sha256(&interno));
    sha256(&externo)
}

/// El SHA-256 de FIPS 180-4. Es el único trozo criptográfico del crate y no necesita ayuda.
fn sha256(datos: &[u8]) -> [u8; 32] {
    let mut estado: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let mut mensaje = datos.to_vec();
    let bits = u64::try_from(datos.len())
        .unwrap_or(u64::MAX)
        .wrapping_mul(8);
    mensaje.push(0x80);
    while mensaje.len() % 64 != 56 {
        mensaje.push(0);
    }
    mensaje.extend_from_slice(&bits.to_be_bytes());
    for bloque in mensaje.chunks(64) {
        comprimir(&mut estado, bloque);
    }
    let mut resumen = [0u8; 32];
    for (trozo, palabra) in resumen.chunks_mut(4).zip(estado) {
        trozo.copy_from_slice(&palabra.to_be_bytes());
    }
    resumen
}

fn comprimir(estado: &mut [u32; 8], bloque: &[u8]) {
    let mut palabras = [0u32; 64];
    for (indice, trozo) in bloque.chunks(4).enumerate() {
        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(trozo);
        palabras[indice] = u32::from_be_bytes(bytes);
    }
    for indice in 16..64 {
        let s0 = palabras[indice - 15].rotate_right(7)
            ^ palabras[indice - 15].rotate_right(18)
            ^ (palabras[indice - 15] >> 3);
        let s1 = palabras[indice - 2].rotate_right(17)
            ^ palabras[indice - 2].rotate_right(19)
            ^ (palabras[indice - 2] >> 10);
        palabras[indice] = palabras[indice - 16]
            .wrapping_add(s0)
            .wrapping_add(palabras[indice - 7])
            .wrapping_add(s1);
    }
    let mut trabajo = *estado;
    for indice in 0..64 {
        let suma1 =
            trabajo[4].rotate_right(6) ^ trabajo[4].rotate_right(11) ^ trabajo[4].rotate_right(25);
        let elegido = (trabajo[4] & trabajo[5]) ^ (!trabajo[4] & trabajo[6]);
        let temporal1 = trabajo[7]
            .wrapping_add(suma1)
            .wrapping_add(elegido)
            .wrapping_add(K[indice])
            .wrapping_add(palabras[indice]);
        let suma0 =
            trabajo[0].rotate_right(2) ^ trabajo[0].rotate_right(13) ^ trabajo[0].rotate_right(22);
        let mayoria =
            (trabajo[0] & trabajo[1]) ^ (trabajo[0] & trabajo[2]) ^ (trabajo[1] & trabajo[2]);
        let temporal2 = suma0.wrapping_add(mayoria);
        trabajo[7] = trabajo[6];
        trabajo[6] = trabajo[5];
        trabajo[5] = trabajo[4];
        trabajo[4] = trabajo[3].wrapping_add(temporal1);
        trabajo[3] = trabajo[2];
        trabajo[2] = trabajo[1];
        trabajo[1] = trabajo[0];
        trabajo[0] = temporal1.wrapping_add(temporal2);
    }
    for (acumulado, sumando) in estado.iter_mut().zip(trabajo) {
        *acumulado = acumulado.wrapping_add(sumando);
    }
}

/// Las 64 constantes de ronda del SHA-256.
const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];
