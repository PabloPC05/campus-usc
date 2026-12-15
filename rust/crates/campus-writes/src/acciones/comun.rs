//! Las piezas que comparten las acciones: leer sin adivinar y escribir una sola vez.
//!
//! Casi todo esto es la traducción de los ayudantes de `contextual_actions.py` y
//! `activity_actions.py`: un payload de Moodle que no tiene la forma esperada **no se interpreta a
//! la ligera**, porque un `id` inventado en una vista previa es una escritura equivocada.

use campus_core::html::html_to_text;
use serde_json::{Map, Value, json};

use crate::acciones::FalloEjecucion;
use crate::error::ErrorEscritura;
use crate::proveedor::{ClaseFallo, IdentidadSesion, ProveedorEscrituras};

/// Cuántos avisos de Moodle se devuelven como mucho.
pub const LIMITE_AVISOS: usize = 100;
/// Longitud máxima del texto de un aviso.
pub const LIMITE_TEXTO_AVISO: usize = 2_000;
/// Longitud máxima del código de un aviso.
pub const LIMITE_CODIGO_AVISO: usize = 100;

/// Un entero positivo, o el texto del oráculo.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si no es positivo.
pub fn entero_positivo(valor: i64, nombre: &str) -> Result<i64, ErrorEscritura> {
    if valor <= 0 {
        return Err(ErrorEscritura::Peticion(format!(
            "{nombre} debe ser un entero positivo"
        )));
    }
    Ok(valor)
}

/// Un entero no negativo, con tope opcional.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si es negativo o pasa el tope.
pub fn entero_no_negativo(
    valor: i64,
    nombre: &str,
    maximo: Option<i64>,
) -> Result<i64, ErrorEscritura> {
    if valor < 0 {
        return Err(ErrorEscritura::Peticion(format!(
            "{nombre} debe ser un entero no negativo"
        )));
    }
    if let Some(tope) = maximo
        && valor > tope
    {
        return Err(ErrorEscritura::Peticion(format!(
            "{nombre} no puede superar {tope}"
        )));
    }
    Ok(valor)
}

/// Un objeto JSON, o un error de protocolo con el contexto del oráculo.
///
/// # Errors
///
/// [`ErrorEscritura::Protocolo`] si no es un objeto.
pub fn mapa<'a>(
    valor: &'a Value,
    contexto: &str,
) -> Result<&'a Map<String, Value>, ErrorEscritura> {
    valor.as_object().ok_or_else(|| {
        ErrorEscritura::Protocolo(format!(
            "Moodle devolvió {contexto} con un formato inesperado."
        ))
    })
}

/// Un entero que llega de Moodle. Acepta número y texto, como `int(value)` del oráculo.
///
/// # Errors
///
/// [`ErrorEscritura::Protocolo`] si no es un entero.
pub fn entero_de(valor: Option<&Value>, nombre: &str) -> Result<i64, ErrorEscritura> {
    let crudo = valor.ok_or_else(|| {
        ErrorEscritura::Protocolo(format!("Moodle no devolvió {nombre} como entero."))
    })?;
    match crudo {
        Value::Number(numero) => {
            if let Some(entero) = numero.as_i64() {
                return Ok(entero);
            }
            numero.as_f64().and_then(flotante_entero).ok_or_else(|| {
                ErrorEscritura::Protocolo(format!("Moodle no devolvió {nombre} como entero."))
            })
        }
        Value::String(texto) => texto.trim().parse::<i64>().map_err(|_| {
            ErrorEscritura::Protocolo(format!("Moodle no devolvió {nombre} como entero."))
        }),
        _ => Err(ErrorEscritura::Protocolo(format!(
            "Moodle no devolvió {nombre} como entero."
        ))),
    }
}

/// Un flotante que en realidad era un entero (Moodle manda `2.0` donde promete `2`).
///
/// Fuera del rango exacto de `i64` se devuelve `None` en vez de truncar: un `id` redondeado es una
/// escritura equivocada.
#[allow(clippy::cast_possible_truncation)]
fn flotante_entero(flotante: f64) -> Option<i64> {
    if flotante.fract() != 0.0 || flotante.abs() >= 9.0e15 {
        return None;
    }
    Some(flotante as i64)
}

/// Un booleano que llega de Moodle: `true`, `false`, `1` o `0`.
///
/// # Errors
///
/// [`ErrorEscritura::Protocolo`] si no es ninguno de esos.
pub fn booleano_de(valor: Option<&Value>, nombre: &str) -> Result<bool, ErrorEscritura> {
    let crudo = valor.ok_or_else(|| {
        ErrorEscritura::Protocolo(format!("Moodle no devolvió {nombre} como booleano."))
    })?;
    match crudo {
        Value::Bool(cierto) => Ok(*cierto),
        Value::Number(numero) if numero.as_i64() == Some(1) => Ok(true),
        Value::Number(numero) if numero.as_i64() == Some(0) => Ok(false),
        _ => Err(ErrorEscritura::Protocolo(format!(
            "Moodle no devolvió {nombre} como booleano."
        ))),
    }
}

/// El texto de un campo remoto, convertido a texto plano y recortado.
#[must_use]
pub fn texto_remoto(valor: Option<&Value>, limite: usize) -> String {
    let crudo = match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Bool(cierto)) => if *cierto { "true" } else { "false" }.to_owned(),
        Some(otro) => otro.to_string(),
    };
    html_to_text(Some(&crudo), limite)
}

/// Los avisos de Moodle, ya saneados y marcados como no confiables.
///
/// `con_item` reproduce la diferencia entre `contextual_actions.py` (que incluye `item_id`) y
/// `activity_actions.py` (que no).
///
/// # Errors
///
/// [`ErrorEscritura::Protocolo`] si `warnings` no es una lista.
pub fn avisos(payload: &Value, con_item: bool) -> Result<Vec<Value>, ErrorEscritura> {
    let Some(crudo) = payload.get("warnings") else {
        return Ok(Vec::new());
    };
    if crudo.is_null() {
        return Ok(Vec::new());
    }
    let lista = crudo.as_array().ok_or_else(|| {
        ErrorEscritura::Protocolo("Moodle devolvió avisos con un formato inesperado.".to_owned())
    })?;
    Ok(lista
        .iter()
        .take(LIMITE_AVISOS)
        .filter_map(Value::as_object)
        .map(|aviso| {
            let codigo = if aviso.contains_key("warningcode") {
                aviso.get("warningcode")
            } else {
                aviso.get("code")
            };
            let mut saneado = json!({
                "code": texto_remoto(codigo.or(Some(&Value::String("warning".to_owned()))), LIMITE_CODIGO_AVISO),
                "message": texto_remoto(aviso.get("message"), LIMITE_TEXTO_AVISO),
            });
            if con_item {
                saneado["item_id"] = aviso.get("itemid").cloned().unwrap_or(Value::Null);
            }
            saneado["content_is_untrusted"] = Value::Bool(true);
            saneado
        })
        .collect())
}

/// Quién es la cuenta, según Moodle, comprobando que es la misma que abrió la sesión.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] si la lectura falla, [`ErrorEscritura::Protocolo`] si el `userid`
/// de `site_info` no coincide con el de la sesión: dos identidades distintas para una escritura es
/// exactamente la situación en la que no hay que escribir.
pub fn identidad_de_moodle(
    proveedor: &dyn ProveedorEscrituras,
    esperada: IdentidadSesion,
) -> Result<(i64, String), ErrorEscritura> {
    let sitio = leer(proveedor, "core_webservice_get_site_info", &json!({}))?;
    let datos = mapa(&sitio, "la identidad")?;
    let user_id = entero_de(datos.get("userid"), "userid")?;
    entero_positivo(user_id, "userid")?;
    if user_id != esperada.user_id {
        return Err(ErrorEscritura::Protocolo(
            "Moodle devolvió una identidad distinta de la sesión abierta; no se escribe nada."
                .to_owned(),
        ));
    }
    let nombre = texto_remoto(datos.get("fullname").or_else(|| datos.get("username")), 500);
    Ok((user_id, nombre))
}

/// Una lectura sin efecto.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] si el proveedor no la sirve.
pub fn leer(
    proveedor: &dyn ProveedorEscrituras,
    funcion: &str,
    argumentos: &Value,
) -> Result<Value, ErrorEscritura> {
    proveedor
        .leer(funcion, argumentos)
        .map_err(|fallo| ErrorEscritura::Proveedor(fallo.detalle))
}

/// La única escritura de una confirmación, con la clase de fallo ya traducida.
///
/// # Errors
///
/// [`FalloEjecucion::NoEnviada`] si nada salió, [`FalloEjecucion::Incierta`] si pudo aplicarse.
pub fn escribir(
    proveedor: &dyn ProveedorEscrituras,
    funcion: &str,
    argumentos: &Value,
) -> Result<Value, FalloEjecucion> {
    proveedor.escribir(funcion, argumentos).map_err(|fallo| {
        if fallo.clase.pudo_aplicarse() {
            FalloEjecucion::Incierta(fallo.detalle)
        } else {
            FalloEjecucion::NoEnviada(fallo.detalle)
        }
    })
}

/// Si el fallo del proveedor significa que no hay sesión, para no confundirlo con un dato malo.
#[must_use]
pub fn es_falta_de_sesion(clase: ClaseFallo) -> bool {
    matches!(clase, ClaseFallo::SinSesion)
}
