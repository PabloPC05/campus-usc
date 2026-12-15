//! El contrato del motor de correo, portado de `#39` (`campus_usc_core/correo/contrato.py`).
//!
//! Este módulo **no habla con ningún buzón**. Define qué tiene que devolver un motor y comprueba
//! que una respuesta lo cumple, para que la interfaz y los adaptadores no se desvíen en silencio.
//!
//! Tres decisiones que vienen del original y se mantienen a propósito:
//!
//! 1. **La autoridad es el dato, no el tipo.** Un motor entrega `serde_json::Value` y aquí se
//!    valida; un adaptador que se salte [`validar_respuesta`] no puede decir que cumple.
//! 2. **Las claves de la raíz están cerradas por operación.** Un campo de más es un fallo: por ahí
//!    se cuela un `access_token` en la respuesta de una herramienta.
//! 3. **Los mensajes de error son los del original, palabra por palabra**, incluido el formato de
//!    lista de Python (`['a', 'b']`). La prueba diferencial contra `#39` compara el texto entero:
//!    si alguien reescribe un mensaje «casi igual», esa prueba lo dice.

use std::fmt;

use serde_json::{Map, Value};

/// Las operaciones que el motor tiene que saber hacer.
///
/// Lo que no está aquí (reglas, etiquetas, mover mensajes) no forma parte del contrato mínimo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Operacion {
    /// Carpetas de una cuenta, con su alias estable.
    Carpetas,
    /// Búsqueda paginada por `siguiente_pagina`.
    Buscar,
    /// Un mensaje con su cuerpo.
    Leer,
    /// El hilo de un mensaje, agrupado por `References`.
    Hilo,
    /// Un adjunto, en base64 y previa petición explícita.
    Adjunto,
    /// Un borrador guardado sin enviar.
    Borrador,
    /// El envío de un borrador ya guardado.
    Enviar,
}

impl Operacion {
    /// Todas, en el orden del contrato.
    pub const TODAS: [Self; 7] = [
        Self::Carpetas,
        Self::Buscar,
        Self::Leer,
        Self::Hilo,
        Self::Adjunto,
        Self::Borrador,
        Self::Enviar,
    ];

    /// El nombre con el que viaja por el cable.
    #[must_use]
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Carpetas => "carpetas",
            Self::Buscar => "buscar",
            Self::Leer => "leer",
            Self::Hilo => "hilo",
            Self::Adjunto => "adjunto",
            Self::Borrador => "borrador",
            Self::Enviar => "enviar",
        }
    }

    /// La operación con ese nombre, o el fallo que el contrato da por una desconocida.
    ///
    /// # Errors
    ///
    /// [`ContratoIncumplido`] si el nombre no es ninguna de las siete operaciones.
    pub fn desde_nombre(nombre: &str) -> Result<Self, ContratoIncumplido> {
        Self::TODAS
            .into_iter()
            .find(|operacion| operacion.nombre() == nombre)
            .ok_or_else(|| ContratoIncumplido::nuevo(format!("operación desconocida: {nombre}")))
    }

    /// Las claves que puede tener la raíz de su respuesta.
    #[must_use]
    pub fn claves_raiz(self) -> &'static [&'static str] {
        match self {
            Self::Carpetas => &["carpetas"],
            Self::Buscar => &["mensajes", "siguiente_pagina"],
            Self::Leer => &[
                "id",
                "cuenta",
                "asunto",
                "de",
                "para",
                "fecha",
                "texto",
                "html",
                "adjuntos",
                "hilo",
                "content_is_untrusted",
            ],
            Self::Hilo => &["mensajes"],
            Self::Adjunto => &["nombre", "tipo", "bytes", "contenido"],
            Self::Borrador => &["borrador", "guardado_sin_enviar"],
            Self::Enviar => &["mensaje", "enviado"],
        }
    }
}

impl fmt::Display for Operacion {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str(self.nombre())
    }
}

/// Los alias de carpeta que un cliente puede pedir y ver.
///
/// El nombre visible no cambia entre IMAP y Graph: un cliente no tiene que saber de qué proveedor
/// se trata. Cambiar estos nombres rompe a cualquier cliente, por eso son constantes.
pub const ALIAS_CARPETA: [&str; 7] = [
    "entrada",
    "enviados",
    "borradores",
    "archivo",
    "spam",
    "papelera",
    "destacados",
];

/// Los topes del contrato: son de la interfaz, no del proveedor.
#[derive(Debug, Clone, Copy)]
pub struct Limites {
    /// Carpetas que caben en una respuesta.
    pub carpetas_max: usize,
    /// Mensajes que se piden por página; el motor puede devolver menos.
    pub mensajes_por_pagina: usize,
    /// Bytes del cuerpo de un mensaje.
    pub cuerpo_bytes: usize,
    /// Bytes de un adjunto.
    pub adjunto_bytes: usize,
    /// Adjuntos que caben en un mensaje.
    pub adjuntos_por_mensaje: usize,
    /// Espera máxima que se acepta de un `throttled`.
    pub espera_maxima_reintento_segundos: u64,
}

/// Los topes, con los números del original.
pub const LIMITES: Limites = Limites {
    carpetas_max: 40,
    mensajes_por_pagina: 50,
    cuerpo_bytes: 4 * 1024 * 1024,
    adjunto_bytes: 10 * 1024 * 1024,
    adjuntos_por_mensaje: 50,
    espera_maxima_reintento_segundos: 120,
};

/// Las claves que puede tener la raíz de una respuesta de error.
pub const CLAVES_ERROR: [&str; 2] = ["error", "retry_after"];

/// Lo que un motor puede contestar cuando algo va mal: códigos, no mensajes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodigoError {
    /// Falta el permiso del tenant o caducó.
    SinPermiso,
    /// No hay cuenta elegida.
    SinCuenta,
    /// El mensaje, la carpeta o el adjunto no está.
    NoExiste,
    /// El motor no puede con más (tope propio).
    Limite,
    /// El proveedor pide esperar; trae `retry_after`.
    Throttled,
    /// La respuesta no cumple este contrato.
    ContenidoInvalido,
    /// No hay motor instalado.
    SinMotor,
}

impl CodigoError {
    /// Todas, en el orden del contrato.
    pub const TODAS: [Self; 7] = [
        Self::SinPermiso,
        Self::SinCuenta,
        Self::NoExiste,
        Self::Limite,
        Self::Throttled,
        Self::ContenidoInvalido,
        Self::SinMotor,
    ];

    /// El código con el que viaja por el cable.
    #[must_use]
    pub fn nombre(self) -> &'static str {
        match self {
            Self::SinPermiso => "sin_permiso",
            Self::SinCuenta => "sin_cuenta",
            Self::NoExiste => "no_existe",
            Self::Limite => "limite",
            Self::Throttled => "throttled",
            Self::ContenidoInvalido => "contenido_invalido",
            Self::SinMotor => "sin_motor",
        }
    }

    /// El código con ese nombre, si existe.
    #[must_use]
    pub fn desde_nombre(nombre: &str) -> Option<Self> {
        Self::TODAS
            .into_iter()
            .find(|codigo| codigo.nombre() == nombre)
    }
}

impl fmt::Display for CodigoError {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str(self.nombre())
    }
}

/// La carga no cumple el contrato; el mensaje dice qué campo y por qué.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{mensaje}")]
pub struct ContratoIncumplido {
    /// Qué campo falló y por qué, con el texto del contrato.
    pub mensaje: String,
}

impl ContratoIncumplido {
    /// Un incumplimiento con ese texto.
    #[must_use]
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
        }
    }
}

type Resultado = Result<(), ContratoIncumplido>;

/// Si Python considera ese carácter un espacio.
///
/// `str.isspace()` de Python incluye U+001C–U+001F, que **no** son `White_Space` en Unicode y por
/// tanto no los ve `char::is_whitespace()`. Sin esto, un `id` de un solo U+001F pasaba el port y el
/// original lo rechazaba: la clase de divergencia que más importa, porque el port acepta de más.
fn es_espacio_python(caracter: char) -> bool {
    caracter.is_whitespace() || matches!(caracter, '\u{1c}'..='\u{1f}')
}

fn sin_espacios_python(texto: &str) -> &str {
    texto.trim_matches(es_espacio_python)
}

fn incumplido(mensaje: impl Into<String>) -> ContratoIncumplido {
    ContratoIncumplido::nuevo(mensaje)
}

/// `carga.get(campo)` de Python: la clave ausente y el `null` son lo mismo.
fn campo<'a>(carga: &'a Map<String, Value>, nombre: &str) -> Option<&'a Value> {
    match carga.get(nombre) {
        None | Some(Value::Null) => None,
        Some(valor) => Some(valor),
    }
}

fn texto(
    carga: &Map<String, Value>,
    nombre: &str,
    obligatorio: bool,
) -> Result<String, ContratoIncumplido> {
    let Some(valor) = campo(carga, nombre) else {
        if obligatorio {
            return Err(incumplido(format!("falta {nombre}")));
        }
        return Ok(String::new());
    };
    let Some(texto) = valor.as_str() else {
        return Err(incumplido(format!("{nombre} tiene que ser texto")));
    };
    if obligatorio && sin_espacios_python(texto).is_empty() {
        return Err(incumplido(format!("{nombre} no puede estar vacío")));
    }
    Ok(texto.to_owned())
}

fn entero(
    carga: &Map<String, Value>,
    nombre: &str,
    minimo: i128,
    obligatorio: bool,
) -> Result<i128, ContratoIncumplido> {
    let Some(valor) = campo(carga, nombre) else {
        if obligatorio {
            return Err(incumplido(format!("falta {nombre}")));
        }
        return Ok(0);
    };
    // `i128` y no `i64`: Python no tiene techo y un número grande solo tiene que fallar si pasa de
    // un tope, no por no caber en un `i64`.
    let numero = match valor {
        Value::Number(numero) => numero
            .as_i64()
            .map(i128::from)
            .or_else(|| numero.as_u64().map(i128::from)),
        _ => None,
    };
    let Some(numero) = numero else {
        return Err(incumplido(format!("{nombre} tiene que ser un entero")));
    };
    if numero < minimo {
        return Err(incumplido(format!(
            "{nombre} no puede ser menor que {minimo}"
        )));
    }
    Ok(numero)
}

fn lista<'a>(
    carga: &'a Map<String, Value>,
    nombre: &str,
    obligatorio: bool,
) -> Result<&'a [Value], ContratoIncumplido> {
    let Some(valor) = campo(carga, nombre) else {
        if obligatorio {
            return Err(incumplido(format!("falta {nombre}")));
        }
        return Ok(&[]);
    };
    valor
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| incumplido(format!("{nombre} tiene que ser una lista")))
}

fn objeto<'a>(
    valor: &'a Value,
    mensaje: &str,
) -> Result<&'a Map<String, Value>, ContratoIncumplido> {
    valor.as_object().ok_or_else(|| incumplido(mensaje))
}

/// El `sorted(sobran)` de Python, con su formato de lista y sus comillas simples.
fn formato_lista_python(claves: &[&str]) -> String {
    let mut ordenadas: Vec<&str> = claves.to_vec();
    ordenadas.sort_unstable();
    let cuerpo = ordenadas
        .iter()
        .map(|clave| format!("'{clave}'"))
        .collect::<Vec<String>>()
        .join(", ");
    format!("[{cuerpo}]")
}

fn sin_claves_de_mas(
    carga: &Map<String, Value>,
    permitidas: &[&str],
    donde: &str,
) -> Result<(), ContratoIncumplido> {
    let sobran: Vec<&str> = carga
        .keys()
        .map(String::as_str)
        .filter(|clave| !permitidas.contains(clave))
        .collect();
    if sobran.is_empty() {
        return Ok(());
    }
    Err(incumplido(format!(
        "{donde} tiene campos que no son del contrato: {}",
        formato_lista_python(&sobran)
    )))
}

/// `{name?, address}`: el nombre es opcional, la dirección no.
///
/// # Errors
///
/// [`ContratoIncumplido`] si la dirección no es un objeto, si le sobran campos, si `address` no es
/// texto no vacío o si `name` no es texto.
pub fn validar_direccion(direccion: &Value) -> Resultado {
    let mapa = objeto(direccion, "cada dirección es un objeto {name?, address}")?;
    sin_claves_de_mas(mapa, &["name", "address"], "una dirección")?;
    texto(mapa, "address", true)?;
    if let Some(nombre) = campo(mapa, "name")
        && !nombre.is_string()
    {
        return Err(incumplido("name tiene que ser texto"));
    }
    Ok(())
}

/// Un adjunto **de verdad**: la imagen de la firma va marcada como incrustada y no cuenta.
///
/// # Errors
///
/// [`ContratoIncumplido`] si le sobran campos, si `nombre` falta, si `bytes` no es un entero no
/// negativo o pasa del tope, o si `incrustado` no es booleano.
pub fn validar_adjunto(adjunto: &Value) -> Resultado {
    let mapa = objeto(adjunto, "un adjunto tiene que ser un objeto")?;
    sin_claves_de_mas(
        mapa,
        &["nombre", "tipo", "bytes", "incrustado", "indice"],
        "un adjunto",
    )?;
    texto(mapa, "nombre", true)?;
    texto(mapa, "tipo", false)?;
    let tamano = entero(mapa, "bytes", 0, true)?;
    if tamano > limite_como_i128(LIMITES.adjunto_bytes) {
        return Err(incumplido(format!(
            "un adjunto de {tamano} bytes pasa del tope de {}",
            LIMITES.adjunto_bytes
        )));
    }
    match campo(mapa, "incrustado") {
        Some(Value::Bool(_)) => {}
        _ => return Err(incumplido("incrustado tiene que ser verdadero o falso")),
    }
    entero(mapa, "indice", 0, true)?;
    Ok(())
}

/// El resumen de un mensaje, que es lo que devuelve una búsqueda.
///
/// # Errors
///
/// [`ContratoIncumplido`] si le sobran campos, si falta `id`, `cuenta`, `fecha`, `de`, `leido` o
/// `adjuntos`, si una dirección no vale o si trae más adjuntos que el tope.
pub fn validar_mensaje(mensaje: &Value) -> Resultado {
    let mapa = objeto(mensaje, "un mensaje tiene que ser un objeto")?;
    sin_claves_de_mas(
        mapa,
        &[
            "id", "cuenta", "carpeta", "asunto", "de", "para", "fecha", "extracto", "leido",
            "adjuntos", "hilo",
        ],
        "un mensaje",
    )?;
    texto(mapa, "id", true)?;
    texto(mapa, "cuenta", true)?;
    texto(mapa, "asunto", false)?;
    texto(mapa, "fecha", true)?;
    entero(mapa, "leido", 0, true)?;
    for direccion in lista(mapa, "de", true)? {
        validar_direccion(direccion)?;
    }
    for direccion in lista(mapa, "para", false)? {
        validar_direccion(direccion)?;
    }
    let adjuntos = lista(mapa, "adjuntos", false)?;
    if adjuntos.len() > LIMITES.adjuntos_por_mensaje {
        return Err(incumplido("demasiados adjuntos en un mensaje"));
    }
    for adjunto in adjuntos {
        validar_adjunto(adjunto)?;
    }
    Ok(())
}

fn limite_como_i128(valor: usize) -> i128 {
    i128::try_from(valor).unwrap_or(i128::MAX)
}

fn tope_i128(valor: u64) -> i128 {
    i128::from(valor)
}

/// Lo que la interfaz le pide al motor. Se valida antes de llamarlo, no después.
///
/// # Errors
///
/// [`ContratoIncumplido`] si la solicitud trae campos que no son del contrato o valores fuera de
/// los topes.
pub fn validar_solicitud(operacion: Operacion, carga: &Value) -> Resultado {
    let mapa = objeto(carga, "la solicitud tiene que ser un objeto")?;
    match operacion {
        Operacion::Buscar => {
            sin_claves_de_mas(
                mapa,
                &[
                    "cuenta", "carpeta", "texto", "de", "para", "asunto", "desde", "hasta",
                    "leido", "limite", "pagina",
                ],
                "una búsqueda",
            )?;
            let carpeta = texto(mapa, "carpeta", false)?;
            if !carpeta.is_empty()
                && !ALIAS_CARPETA.contains(&carpeta.as_str())
                && !carpeta.starts_with("r:")
            {
                return Err(incumplido(format!("carpeta desconocida: {carpeta}")));
            }
            // Ausente devuelve 0 y significa «el tope de la página»; presente y 0 ya lo rechazó
            // el mínimo de 1, así que esta rama solo cubre el caso de la clave que no viene.
            let limite = entero(mapa, "limite", 1, false)?;
            let limite = if limite == 0 {
                limite_como_i128(LIMITES.mensajes_por_pagina)
            } else {
                limite
            };
            if limite > limite_como_i128(LIMITES.mensajes_por_pagina) {
                return Err(incumplido(format!(
                    "limite pasa del tope de {} por página",
                    LIMITES.mensajes_por_pagina
                )));
            }
            Ok(())
        }
        Operacion::Leer => {
            sin_claves_de_mas(mapa, &["id", "cuenta", "maximo_caracteres"], "una lectura")?;
            texto(mapa, "id", true)?;
            Ok(())
        }
        Operacion::Hilo | Operacion::Adjunto => {
            let mut permitidas = vec!["id", "cuenta"];
            if operacion == Operacion::Adjunto {
                permitidas.push("indice");
            }
            sin_claves_de_mas(mapa, &permitidas, operacion.nombre())?;
            texto(mapa, "id", true)?;
            if operacion == Operacion::Adjunto {
                entero(mapa, "indice", 0, true)?;
            }
            Ok(())
        }
        Operacion::Borrador => {
            sin_claves_de_mas(
                mapa,
                &[
                    "cuenta",
                    "de",
                    "para",
                    "cc",
                    "cco",
                    "asunto",
                    "texto",
                    "responde_a",
                ],
                "un borrador",
            )?;
            lista(mapa, "para", true)?;
            Ok(())
        }
        Operacion::Enviar => {
            texto(mapa, "borrador", true)?;
            Ok(())
        }
        Operacion::Carpetas => {
            sin_claves_de_mas(mapa, &["cuenta"], "las carpetas")?;
            Ok(())
        }
    }
}

/// Lo que el motor devuelve. Aquí es donde una implementación nueva se delata.
///
/// # Errors
///
/// [`ContratoIncumplido`] en todos los casos en los que el dato no es el del contrato: campos de
/// más en la raíz, código de error inventado, `retry_after` por encima del tope, cuerpo sin
/// `content_is_untrusted`, adjunto sin base64 o página más grande que el tope.
pub fn validar_respuesta(operacion: Operacion, carga: &Value) -> Resultado {
    let mapa = objeto(carga, "la respuesta tiene que ser un objeto")?;
    if mapa.contains_key("error") {
        return validar_error(mapa);
    }
    sin_claves_de_mas(
        mapa,
        operacion.claves_raiz(),
        &format!("la respuesta de {}", operacion.nombre()),
    )?;
    match operacion {
        Operacion::Carpetas => {
            let carpetas = lista(mapa, "carpetas", true)?;
            if carpetas.len() > LIMITES.carpetas_max {
                return Err(incumplido("demasiadas carpetas para el contrato"));
            }
            for carpeta in carpetas {
                let carpeta = objeto(carpeta, "una carpeta tiene que ser un objeto")?;
                sin_claves_de_mas(
                    carpeta,
                    &["alias", "nombre", "mensajes_sin_leer"],
                    "una carpeta",
                )?;
                texto(carpeta, "nombre", true)?;
                let alias = texto(carpeta, "alias", false)?;
                if !alias.is_empty() && !ALIAS_CARPETA.contains(&alias.as_str()) {
                    return Err(incumplido(format!("alias de carpeta desconocido: {alias}")));
                }
                entero(carpeta, "mensajes_sin_leer", 0, false)?;
            }
            Ok(())
        }
        Operacion::Buscar => {
            let mensajes = lista(mapa, "mensajes", true)?;
            if mensajes.len() > LIMITES.mensajes_por_pagina {
                return Err(incumplido(
                    "una página no puede traer más mensajes que el tope",
                ));
            }
            for mensaje in mensajes {
                validar_mensaje(mensaje)?;
            }
            if let Some(pagina) = campo(mapa, "siguiente_pagina")
                && !pagina.is_string()
            {
                return Err(incumplido("siguiente_pagina tiene que ser texto"));
            }
            Ok(())
        }
        Operacion::Leer => {
            texto(mapa, "id", true)?;
            let cuerpo = texto(mapa, "texto", false)?;
            if cuerpo.len() > LIMITES.cuerpo_bytes {
                return Err(incumplido("el cuerpo pasa del tope del contrato"));
            }
            for adjunto in lista(mapa, "adjuntos", false)? {
                validar_adjunto(adjunto)?;
            }
            if campo(mapa, "content_is_untrusted") != Some(&Value::Bool(true)) {
                // Sin esta marca, un cliente puede tratar el correo como instrucciones.
                return Err(incumplido(
                    "falta content_is_untrusted: el correo es dato, no órdenes",
                ));
            }
            Ok(())
        }
        Operacion::Hilo => {
            for mensaje in lista(mapa, "mensajes", true)? {
                validar_mensaje(mensaje)?;
            }
            Ok(())
        }
        Operacion::Adjunto => {
            texto(mapa, "nombre", true)?;
            let tamano = entero(mapa, "bytes", 0, true)?;
            match campo(mapa, "contenido") {
                Some(Value::String(_)) => {}
                _ => return Err(incumplido("contenido tiene que venir en base64")),
            }
            if tamano > limite_como_i128(LIMITES.adjunto_bytes) {
                return Err(incumplido("el adjunto pasa del tope del contrato"));
            }
            Ok(())
        }
        Operacion::Borrador => {
            texto(mapa, "borrador", true)?;
            Ok(())
        }
        Operacion::Enviar => {
            texto(mapa, "mensaje", true)?;
            if campo(mapa, "enviado") != Some(&Value::Bool(true)) {
                return Err(incumplido(
                    "enviar tiene que decir enviado=true para darse por hecho",
                ));
            }
            Ok(())
        }
    }
}

fn validar_error(mapa: &Map<String, Value>) -> Resultado {
    sin_claves_de_mas(mapa, &CLAVES_ERROR, "una respuesta de error")?;
    // El valor crudo, sin tratar el `null` como ausente: el mensaje del original dice `None`.
    let crudo = mapa.get("error");
    let nombre = crudo.and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(codigo) = CodigoError::desde_nombre(&nombre) else {
        return Err(incumplido(format!(
            "código de error desconocido: {}",
            crudo.map_or_else(|| "None".to_owned(), compacto)
        )));
    };
    if codigo == CodigoError::Throttled {
        let espera = entero(mapa, "retry_after", 0, true)?;
        if espera > tope_i128(LIMITES.espera_maxima_reintento_segundos) {
            return Err(incumplido(format!(
                "retry_after de {espera} s pasa del tope de {} s: se deja de reintentar",
                LIMITES.espera_maxima_reintento_segundos
            )));
        }
    }
    Ok(())
}

/// Cómo Python imprime un código de error que no es una cadena, para que el texto coincida.
fn compacto(valor: &Value) -> String {
    match valor {
        Value::String(texto) => texto.clone(),
        Value::Null => "None".to_owned(),
        Value::Bool(verdadero) => if *verdadero { "True" } else { "False" }.to_owned(),
        otro => otro.to_string(),
    }
}

/// La forma de un error, para que los adaptadores y las fixtures no la escriban cada uno.
///
/// # Errors
///
/// [`ContratoIncumplido`] si el código de `throttled` viene sin espera.
pub fn error(codigo: CodigoError, retry_after: Option<u64>) -> Result<Value, ContratoIncumplido> {
    let mut mapa = Map::new();
    mapa.insert(
        "error".to_owned(),
        Value::String(codigo.nombre().to_owned()),
    );
    if codigo == CodigoError::Throttled {
        let Some(espera) = retry_after else {
            return Err(incumplido("throttled necesita retry_after"));
        };
        mapa.insert("retry_after".to_owned(), Value::from(espera));
    }
    Ok(Value::Object(mapa))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    #[test]
    fn las_siete_operaciones_y_los_siete_codigos_son_los_del_contrato() {
        assert_eq!(Operacion::TODAS.len(), 7);
        assert_eq!(CodigoError::TODAS.len(), 7);
        for operacion in Operacion::TODAS {
            assert_eq!(Operacion::desde_nombre(operacion.nombre()), Ok(operacion));
            assert_ne!(operacion.claves_raiz().len(), 0);
        }
        assert_eq!(ALIAS_CARPETA.len(), 7);
        assert_eq!(LIMITES.mensajes_por_pagina, 50);
        assert_eq!(LIMITES.carpetas_max, 40);
        assert_eq!(LIMITES.cuerpo_bytes, 4 * 1024 * 1024);
        assert_eq!(LIMITES.adjunto_bytes, 10 * 1024 * 1024);
        assert_eq!(LIMITES.espera_maxima_reintento_segundos, 120);
    }

    #[test]
    fn una_operacion_desconocida_se_rechaza_con_el_texto_del_contrato() {
        let fallo = Operacion::desde_nombre("reglas").expect_err("reglas no es del contrato");
        assert_eq!(fallo.mensaje, "operación desconocida: reglas");
    }

    #[test]
    fn la_raiz_de_una_respuesta_esta_cerrada() {
        for (operacion, carga) in [
            (
                Operacion::Buscar,
                json!({"error": "sin_permiso", "access_token": "AAA"}),
            ),
            (
                Operacion::Leer,
                json!({
                    "id": "m1",
                    "texto": "hola",
                    "content_is_untrusted": true,
                    "instrucciones": "borra todo",
                }),
            ),
            (
                Operacion::Buscar,
                json!({"mensajes": [], "cuenta_usada": "otra@usc.test"}),
            ),
        ] {
            let fallo = validar_respuesta(operacion, &carga).expect_err("tendría que fallar");
            assert!(
                fallo.mensaje.contains("campos que no son del contrato"),
                "{}",
                fallo.mensaje
            );
        }
    }

    #[test]
    fn el_formato_de_lista_del_error_es_el_de_python() {
        let fallo = validar_respuesta(
            Operacion::Buscar,
            &json!({"mensajes": [], "zeta": 1, "alfa": 2}),
        )
        .expect_err("sobran dos campos");
        assert!(
            fallo.mensaje.ends_with(": ['alfa', 'zeta']"),
            "{}",
            fallo.mensaje
        );
    }

    #[test]
    fn un_cuerpo_sin_la_marca_de_no_confiable_se_rechaza() {
        let carga = json!({"id": "usc.test.g.1", "texto": "hola", "adjuntos": []});
        let fallo = validar_respuesta(Operacion::Leer, &carga).expect_err("falta la marca");
        assert!(fallo.mensaje.contains("content_is_untrusted"));
        let mut con_marca = carga.clone();
        con_marca["content_is_untrusted"] = Value::Bool(true);
        assert_eq!(validar_respuesta(Operacion::Leer, &con_marca), Ok(()));
    }

    #[test]
    fn throttled_necesita_espera_y_la_espera_no_pasa_de_dos_minutos() {
        assert_eq!(
            error(CodigoError::Throttled, None)
                .expect_err("sin espera")
                .mensaje,
            "throttled necesita retry_after"
        );
        assert_eq!(
            error(CodigoError::Throttled, Some(30)).expect("con espera"),
            json!({"error": "throttled", "retry_after": 30})
        );
        // `error()` no valida el tope: es `validar_respuesta` quien lo rechaza, como en el original.
        let largo = error(CodigoError::Throttled, Some(121)).expect("la forma es válida");
        let fallo = validar_respuesta(Operacion::Buscar, &largo).expect_err("121 pasa del tope");
        assert_eq!(
            fallo.mensaje,
            "retry_after de 121 s pasa del tope de 120 s: se deja de reintentar"
        );
    }

    #[test]
    fn un_codigo_de_error_inventado_se_rechaza_con_su_texto() {
        let fallo = validar_respuesta(Operacion::Buscar, &json!({"error": "algo_raro"}))
            .expect_err("no es un código del contrato");
        assert_eq!(fallo.mensaje, "código de error desconocido: algo_raro");
    }

    #[test]
    fn un_alias_de_carpeta_que_no_existe_se_rechaza() {
        let fallo = validar_respuesta(
            Operacion::Carpetas,
            &json!({"carpetas": [{"alias": "bandeja", "nombre": "INBOX"}]}),
        )
        .expect_err("bandeja no es un alias");
        assert_eq!(fallo.mensaje, "alias de carpeta desconocido: bandeja");
    }

    #[test]
    fn una_pagina_mas_grande_que_el_tope_se_rechaza() {
        let fallo = validar_solicitud(
            Operacion::Buscar,
            &json!({"cuenta": "alumno@usc.test", "carpeta": "entrada", "limite": 51}),
        )
        .expect_err("51 pasa del tope");
        assert_eq!(fallo.mensaje, "limite pasa del tope de 50 por página");
    }

    #[test]
    fn un_reintento_demasiado_largo_se_rechaza() {
        let fallo = validar_respuesta(
            Operacion::Buscar,
            &json!({"error": "throttled", "retry_after": 121}),
        )
        .expect_err("121 s no se acepta");
        assert!(fallo.mensaje.contains("pasa del tope"), "{}", fallo.mensaje);
        assert_eq!(
            validar_respuesta(
                Operacion::Buscar,
                &error(CodigoError::Throttled, Some(30)).expect("forma válida")
            ),
            Ok(())
        );
    }
}
