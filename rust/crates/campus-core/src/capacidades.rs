//! La lista blanca de la superficie genérica: qué funciones Moodle puede pedir un alumno.
//!
//! Port de `campus_usc_core.student_capabilities` en lo que es dominio puro: la tabla de
//! capacidades, los límites de argumentos y las dos validaciones que no dependen de la red
//! (`validate_arguments`, `bind_account`). La parte que sí es del cable —`sanitise_result`— vive
//! en [`crate::sanitise`], y el catálogo con disponibilidad vive en `campus-auth`.
//!
//! La tabla **no se reescribe a mano**: `rust/fixtures/golden/student_capabilities.json` la copia
//! del oráculo con `rust/tools/python-oracle/make_p1_tools.py`. Si el oráculo añade una función,
//! ese script lo ve y aquí aparece; si alguien edita la tabla de Rust sin tocar el fixture, la
//! prueba de paridad lo dice. Es el mismo trato que los esquemas de `campus-protocol`.

use std::sync::LazyLock;

use serde_json::{Map, Value, json};

/// El máximo de nodos JSON que puede tener `arguments`.
pub const MAX_NODOS_ARGUMENTOS: usize = 1_000;
/// La máxima profundidad de `arguments`.
pub const MAX_PROFUNDIDAD_ARGUMENTOS: usize = 8;
/// El máximo de caracteres de una cadena de `arguments`.
pub const MAX_CADENA_ARGUMENTO: usize = 100_000;
/// El máximo de bytes del `arguments` ya codificado.
pub const MAX_BYTES_ARGUMENTOS: usize = 1_000_000;

const CATALOGO: &str = include_str!("../../../fixtures/golden/student_capabilities.json");

const CLAVES_SECRETAS: [&str; 18] = [
    "access_token",
    "api_key",
    "apikey",
    "authorization",
    "chatsid",
    "client_secret",
    "clientsecret",
    "cookie",
    "checksum",
    "guestpassword",
    "moodlesession",
    "enrolmentkey",
    "moodlewsrestformat",
    "password",
    "secret",
    "sesskey",
    "token",
    "wsfunction",
];

const CAMPOS_SENSIBLES: [&str; 3] = ["instructorcustomparameters", "resourcekey", "servicesalt"];

const SUFIJOS_SECRETOS: [&str; 5] = ["password", "secret", "sesskey", "signature", "token"];

/// Cómo se accede a una función del Campus: leerla o cambiarla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acceso {
    /// Solo lectura, sin efectos en Moodle.
    Lectura,
    /// Acción: cambia algo y necesita el modelo de confirmación.
    Accion,
}

impl Acceso {
    /// El nombre que usa el oráculo en sus mensajes (`read` / `action`).
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Lectura => "read",
            Self::Accion => "action",
        }
    }

    /// El nombre en castellano que aparece en el mensaje de error del oráculo.
    #[must_use]
    pub fn en_castellano(self) -> &'static str {
        match self {
            Self::Lectura => "lectura",
            Self::Accion => "acción",
        }
    }
}

/// Una función Moodle permitida, con la categoría y el aviso que el oráculo le asocia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capacidad {
    /// El nombre de la función webservice (`core_user_get_users_by_field`).
    pub funcion: String,
    /// La categoría de la superficie genérica (`account`, `grades_and_completion`…).
    pub categoria: String,
    /// El texto que el oráculo devuelve como descripción de la capacidad.
    pub descripcion: String,
    /// Si se lee o se escribe.
    pub acceso: Acceso,
    /// Qué cambia en Moodle, para las acciones.
    pub consecuencia: Option<String>,
    /// Si la acción es destructiva.
    pub destructiva: bool,
}

/// Por qué no se puede usar una capacidad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapacidadError {
    /// La función no está en la lista blanca o no admite ese tipo de acceso.
    NoPermitida {
        /// La función pedida.
        funcion: String,
        /// El acceso con el que se pidió, en castellano.
        acceso: &'static str,
    },
    /// El nombre de la función venía vacío o no era texto.
    SinFuncion,
}

impl std::fmt::Display for CapacidadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPermitida { funcion, acceso } => write!(
                formatter,
                "'{funcion}' no está incluida en la lista blanca de {acceso} estudiantil"
            ),
            Self::SinFuncion => formatter.write_str("function es obligatorio"),
        }
    }
}

impl std::error::Error for CapacidadError {}

static TABLA: LazyLock<Vec<Capacidad>> = LazyLock::new(|| {
    let catalogo: Value = serde_json::from_str(CATALOGO)
        .unwrap_or_else(|error| panic!("el catálogo de capacidades no es JSON válido: {error}"));
    let mut tabla: Vec<Capacidad> = catalogo
        .get("capabilities")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("el catálogo de capacidades no tiene la clave `capabilities`"))
        .iter()
        .filter_map(capacidad_desde_json)
        .collect();
    tabla.sort_by(|uno, otro| uno.funcion.cmp(&otro.funcion));
    tabla
});

fn capacidad_desde_json(crudo: &Value) -> Option<Capacidad> {
    let acceso = match crudo.get("access").and_then(Value::as_str) {
        Some("read") => Acceso::Lectura,
        Some("action") => Acceso::Accion,
        _ => return None,
    };
    Some(Capacidad {
        funcion: crudo.get("function").and_then(Value::as_str)?.to_owned(),
        categoria: crudo
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        descripcion: crudo
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        acceso,
        consecuencia: crudo
            .get("consequence")
            .and_then(Value::as_str)
            .map(str::to_owned),
        destructiva: crudo
            .get("destructive")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// El catálogo entero, ordenado por nombre de función.
#[must_use]
pub fn catalogo() -> &'static [Capacidad] {
    &TABLA
}

/// La capacidad de una función, si está permitida con ese acceso.
///
/// # Errors
///
/// [`CapacidadError::SinFuncion`] si el nombre viene vacío y [`CapacidadError::NoPermitida`] si la
/// función no está en la lista blanca o se pide con el acceso contrario al que tiene.
pub fn capacidad(funcion: &str, acceso: Acceso) -> Result<&'static Capacidad, CapacidadError> {
    if funcion.is_empty() {
        return Err(CapacidadError::SinFuncion);
    }
    match TABLA.binary_search_by(|item| item.funcion.as_str().cmp(funcion)) {
        Ok(indice) if TABLA[indice].acceso == acceso => Ok(&TABLA[indice]),
        _ => Err(CapacidadError::NoPermitida {
            funcion: funcion.to_owned(),
            acceso: acceso.en_castellano(),
        }),
    }
}

/// Por qué no se admiten unos argumentos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentoError(String);

impl std::fmt::Display for ArgumentoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ArgumentoError {}

impl ArgumentoError {
    /// El mensaje, para ponerlo tal cual en la respuesta de la herramienta.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.0
    }
}

/// `validate_arguments`: normaliza los argumentos y rechaza secretos, NaN y excesos.
///
/// No cambia valores: lo que devuelve es lo que se enviará a Moodle. Los tres límites son los del
/// oráculo (nodos, profundidad y bytes), y las claves sensibles se rechazan en vez de redactarse
/// porque un token en los argumentos no es un dato que haya que enseñar, es una petición mal hecha.
///
/// # Errors
///
/// [`ArgumentoError`] con el mismo mensaje que el oráculo cuando los argumentos no son un objeto,
/// llevan una clave sensible, superan un límite o contienen algo que no es JSON.
pub fn validar_argumentos(argumentos: &Value) -> Result<Value, ArgumentoError> {
    if argumentos.is_null() {
        return Ok(Value::Object(Map::new()));
    }
    let Value::Object(_) = argumentos else {
        return Err(ArgumentoError(
            "arguments debe ser un objeto JSON".to_owned(),
        ));
    };
    let mut nodos = 0usize;
    let limpio = visitar(argumentos, 0, None, &mut nodos)?;
    let codificado = serde_json::to_vec(&limpio)
        .map_err(|error| ArgumentoError(format!("arguments solo admite valores JSON: {error}")))?;
    if codificado.len() > MAX_BYTES_ARGUMENTOS {
        return Err(ArgumentoError(
            "arguments supera el límite total de 1 MB".to_owned(),
        ));
    }
    Ok(limpio)
}

fn visitar(
    valor: &Value,
    profundidad: usize,
    clave: Option<&str>,
    nodos: &mut usize,
) -> Result<Value, ArgumentoError> {
    *nodos += 1;
    if *nodos > MAX_NODOS_ARGUMENTOS {
        return Err(ArgumentoError(
            "arguments contiene demasiados elementos".to_owned(),
        ));
    }
    if profundidad > MAX_PROFUNDIDAD_ARGUMENTOS {
        return Err(ArgumentoError(
            "arguments supera la profundidad permitida".to_owned(),
        ));
    }
    if let Some(clave) = clave
        && es_clave_secreta(clave)
    {
        return Err(ArgumentoError(format!(
            "El parámetro sensible '{clave}' no se admite"
        )));
    }
    match valor {
        Value::Null | Value::Bool(_) | Value::Number(_) => Ok(valor.clone()),
        Value::String(texto) => {
            if texto.chars().count() > MAX_CADENA_ARGUMENTO {
                return Err(ArgumentoError(
                    "Un texto de arguments supera el límite permitido".to_owned(),
                ));
            }
            Ok(valor.clone())
        }
        Value::Array(items) => {
            let mut salida = Vec::with_capacity(items.len());
            for item in items {
                salida.push(visitar(item, profundidad + 1, None, nodos)?);
            }
            Ok(Value::Array(salida))
        }
        Value::Object(mapa) => {
            let mut salida = Map::new();
            for (clave, hijo) in mapa {
                if clave.is_empty() || clave.chars().count() > 100 {
                    return Err(ArgumentoError(
                        "Las claves de arguments deben ser textos breves".to_owned(),
                    ));
                }
                salida.insert(
                    clave.clone(),
                    visitar(hijo, profundidad + 1, Some(clave), nodos)?,
                );
            }
            Ok(Value::Object(salida))
        }
    }
}

fn es_clave_secreta(clave: &str) -> bool {
    let normal = clave.to_lowercase().replace('-', "_");
    CLAVES_SECRETAS.contains(&normal.as_str())
        || CAMPOS_SENSIBLES.contains(&normal.as_str())
        || SUFIJOS_SECRETOS
            .iter()
            .any(|sufijo| normal.ends_with(sufijo))
}

/// `bind_account`: una lectura genérica solo puede hablar de la cuenta autenticada.
///
/// # Errors
///
/// [`ArgumentoError`] si los argumentos nombran a otro `userid`, o si el perfil genérico se pide
/// con algo que no es la propia cuenta.
pub fn atar_a_la_cuenta(
    argumentos: &Value,
    user_id: i64,
    funcion: Option<&str>,
) -> Result<Value, ArgumentoError> {
    revisar_identidades(argumentos, user_id, None)?;
    if funcion == Some("core_user_get_users_by_field")
        && *argumentos != json!({ "field": "id", "values": [user_id.to_string()] })
    {
        return Err(ArgumentoError(
            "El perfil genérico está limitado a la cuenta autenticada".to_owned(),
        ));
    }
    Ok(argumentos.clone())
}

fn revisar_identidades(
    valor: &Value,
    user_id: i64,
    clave: Option<&str>,
) -> Result<(), ArgumentoError> {
    match valor {
        Value::Object(mapa) => {
            for (hijo, contenido) in mapa {
                revisar_identidades(contenido, user_id, Some(hijo))?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                revisar_identidades(item, user_id, clave)?;
            }
            Ok(())
        }
        otro => {
            let normal = clave.unwrap_or_default().to_lowercase().replace('_', "");
            let es_identidad = matches!(normal.as_str(), "userid" | "useridto" | "useridfrom");
            if !es_identidad {
                return Ok(());
            }
            let propio = otro.as_i64() == Some(0) || otro.as_i64() == Some(user_id);
            if propio {
                Ok(())
            } else {
                Err(ArgumentoError(
                    "La operación genérica solo puede usar la identidad autenticada".to_owned(),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tabla_tiene_las_capacidades_del_oraculo() {
        assert_eq!(catalogo().len(), 301);
        assert!(capacidad("core_user_get_users_by_field", Acceso::Lectura).is_ok());
    }

    #[test]
    fn una_accion_no_se_puede_leer() {
        let error = capacidad("core_message_mark_message_read", Acceso::Lectura)
            .expect_err("una acción no es una lectura");
        assert_eq!(
            error.to_string(),
            "'core_message_mark_message_read' no está incluida en la lista blanca de lectura estudiantil"
        );
    }

    #[test]
    fn un_argumento_con_token_se_rechaza() {
        let error = validar_argumentos(&json!({ "wstoken": "abc" }))
            .expect_err("un token no es un argumento");
        assert_eq!(
            error.mensaje(),
            "El parámetro sensible 'wstoken' no se admite"
        );
    }

    #[test]
    fn el_perfil_generico_solo_habla_de_la_cuenta_propia() {
        let propio = json!({ "field": "id", "values": ["4242"] });
        assert!(atar_a_la_cuenta(&propio, 4242, Some("core_user_get_users_by_field")).is_ok());
        let ajeno = json!({ "field": "id", "values": ["7"] });
        assert!(atar_a_la_cuenta(&ajeno, 4242, Some("core_user_get_users_by_field")).is_err());
    }
}
