//! La frontera entre el dominio y el Campus, y el transporte que existe en el piloto.
//!
//! **Este crate no autentica nada.** El piloto no habla con la USC, no abre un navegador, no
//! lee llaveros y no guarda credenciales: lo único que trae es [`sintetico::Sintetico`], un
//! transporte que responde con payloads de Moodle escritos a mano. La autenticación real —el
//! inicio de sesión en el navegador del alumno, el token REST de mínimo privilegio y el estado
//! de sesión en disco— es la fase 2 y **no** entra aquí hasta que tenga su propio contrato.
//!
//! [`TransporteCampus`] es la costura: el dominio pide `core_…`, el transporte decide de dónde
//! sale. Cambiar el sintético por el real no toca ni `campus-core` ni `campus-protocol`, y
//! —esto es lo importante— no hay ninguna ruta en la que el servidor Rust llame a Python.

#![forbid(unsafe_code)]

pub mod servicio;
pub mod sintetico;

use serde_json::Value;

/// Quién es la cuenta autenticada, según Moodle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identidad {
    /// El `userid` con el que Moodle firma los permisos.
    pub user_id: i64,
}

/// Por qué no se pudo hablar con el Campus.
///
/// Los textos son los del oráculo para las condiciones que el piloto ya reproduce; el resto
/// queda escrito para cuando llegue el transporte real.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransporteError {
    /// No hay sesión: el caso de un `campus` recién instalado.
    #[error("No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.")]
    SinSesion,
    /// Hay una credencial y el Campus la rechazó: caducada o inventada.
    ///
    /// Es el otro lado de [`TransporteError::SinSesion`]: «no hay sesión» y «la sesión que hay
    /// ya no vale» son dos condiciones distintas, y una herramienta conectada de verdad tiene
    /// que poder distinguirlas antes de decidir si pide volver a entrar.
    #[error(
        "La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de nuevo \
         `mcp-usc login` o configura un token válido."
    )]
    CredencialInvalida,
    /// Moodle no expuso esa función webservice.
    #[error("Moodle no expuso la función {funcion}.")]
    FuncionNoDisponible {
        /// El nombre de la función webservice que falta.
        funcion: String,
    },
    /// La respuesta de identidad no sirve.
    #[error("Moodle no devolvió una identidad válida.")]
    IdentidadInvalida,
    /// El payload no tiene la forma esperada.
    #[error("{0}")]
    Protocolo(String),
}

/// Lo que el dominio necesita del Campus: identidad y funciones webservice.
///
/// Es síncrona a propósito. El piloto no tiene I/O, así que el trait no arrastra `async` ni
/// un runtime; cuando llegue el transporte HTTP, el adaptador envolverá su propio runtime y
/// esta costura seguirá siendo la misma.
pub trait TransporteCampus: Send + Sync {
    /// La cuenta autenticada.
    ///
    /// # Errors
    ///
    /// [`TransporteError::SinSesion`] cuando no hay sesión,
    /// [`TransporteError::CredencialInvalida`] cuando la que hay no vale,
    /// [`TransporteError::IdentidadInvalida`] cuando el `userid` no es un entero positivo.
    fn identidad(&self) -> Result<Identidad, TransporteError>;

    /// Invoca una función webservice de Moodle y devuelve el JSON tal cual llegó.
    ///
    /// # Errors
    ///
    /// [`TransporteError::FuncionNoDisponible`] si esa función no está expuesta,
    /// [`TransporteError::SinSesion`] si no hay sesión, [`TransporteError::CredencialInvalida`]
    /// si la credencial fue rechazada.
    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError>;
}

impl<T: TransporteCampus + ?Sized> TransporteCampus for std::sync::Arc<T> {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        (**self).identidad()
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        (**self).invocar(funcion, argumentos)
    }
}
