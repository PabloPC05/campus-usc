//! La frontera entre el dominio y el Campus: el transporte, la sesión y sus credenciales.
//!
//! [`TransporteCampus`] es la costura de datos: el dominio pide `core_…`, el transporte decide de
//! dónde sale. Cambiar el sintético por el real no toca ni `campus-core` ni `campus-protocol`, y
//! —esto es lo importante— no hay ninguna ruta en la que el servidor Rust llame a Python.
//!
//! La **sesión** vive en su propio conjunto de módulos, separada del transporte HTTP a propósito:
//!
//! * [`almacen`] — dónde va la credencial: el llavero del sistema (inyectable) o, si no hay, un
//!   archivo privado 0600 en una carpeta 0700. Dos almacenes, un valor, y una regla para cuando no
//!   coinciden.
//! * [`generacion`] — la generación de la sesión: contador durable más `nonce`, para distinguir la
//!   sesión con la que empezó una petición de la que hay ahora, también entre procesos.
//! * [`sesion`] — el estado, el consentimiento local explícito y el contrato opaco con el
//!   transporte y con la ventana: identidad, generación y vencimiento, sin secretos.
//! * [`cerrojo`] — un cerrojo entre procesos, portable, para los dos archivos que se reescriben.
//! * [`contrato`] — el JSON de #40 (`capacities`, `session`, `connections`, `error`), reutilizado.
//! * [`llavero`] — el llavero de verdad de cada sistema operativo, a través de `keyring`: Keychain,
//!   Administrador de credenciales y Secret Service, sin `unsafe` propio y con la política estricta
//!   por defecto (el llavero o nada: esta distribución no escribe credenciales en claro).
//! * [`permisos`] — `0600`/`0700` en Unix y el cierre de la ACL en Windows, con `icacls`.
//! * [`flujo`] — el acceso oficial interactivo: la persona entra en la web de la USC, en su equipo y
//!   en un perfil dedicado. Sin capturar contraseñas, sin leer el navegador personal y sin
//!   automatizar MFA; donde no hay vía legítima, el flujo lo dice y no inventa una.
//! * [`motor`] — el motor por líneas JSON que conduce la ventana nativa, y [`fuente`], la fuente de
//!   credencial que pide el transporte HTTP.
//!
//! Lo que este crate **no** hace, a propósito: no habla con la USC (no tiene cliente HTTP, ni
//! `tokio`, ni `rmcp`), no abre ninguna ventana de navegador por su cuenta —eso lo hace el adaptador
//! inyectado— y no tiene ninguna vía para sacar una sesión del navegador personal de nadie. El
//! proveedor oficial real sigue bloqueado con su motivo escrito, y todo lo demás está probado con un
//! llavero, un flujo y un proveedor de identidad inyectados.

#![forbid(unsafe_code)]

pub mod almacen;
mod archivo;
mod azar;
pub mod cerrojo;
pub mod contrato;
pub mod flujo;
pub mod fuente;
pub mod generacion;
pub mod llavero;
pub mod motor;
pub mod permisos;
pub mod reloj;
pub mod secreto;
pub mod servicio;
pub mod sesion;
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
    /// [`TransporteError::SinSesion`] cuando no hay sesión, [`TransporteError::IdentidadInvalida`]
    /// cuando el `userid` no es un entero positivo.
    fn identidad(&self) -> Result<Identidad, TransporteError>;

    /// Invoca una función webservice de Moodle y devuelve el JSON tal cual llegó.
    ///
    /// # Errors
    ///
    /// [`TransporteError::FuncionNoDisponible`] si esa función no está expuesta,
    /// [`TransporteError::SinSesion`] si no hay sesión.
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
