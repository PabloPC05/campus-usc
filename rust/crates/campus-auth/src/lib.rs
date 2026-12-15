//! La frontera entre el dominio y el Campus: el transporte, la sesión y sus credenciales.
//!
//! **Este crate no autentica nada por sí solo.** No abre un navegador, no lee el llavero de esta
//! plataforma y no hace `login`: eso es lo que implementan, inyectados, quien da la credencial
//! ([`credencial::FuenteDeCredencial`]) y quien da el llavero ([`almacen`]). Lo que hay aquí es el
//! camino entre el dominio y el Campus, con dos implementaciones de [`TransporteCampus`]:
//!
//! - [`sintetico::Sintetico`], que responde con payloads de Moodle compilados dentro del binario y
//!   es lo que usan las cuatro herramientas del piloto;
//! - [`http::TransporteHttp`], el transporte de la fase 2: `reqwest` con TLS, lista blanca de
//!   destinos, tiempos de espera, cuerpo con techo, paginación y redacción, sobre los dos motores
//!   del oráculo (webservice REST y AJAX del propio Moodle).
//!
//! [`TransporteCampus`] es la costura de datos: el dominio pide `core_…`, el transporte decide de
//! dónde sale. Cambiar el sintético por el real no toca ni `campus-core` ni `campus-protocol`, y
//! —esto es lo importante— no hay ninguna ruta en la que el servidor Rust llame a Python.
//!
//! La costura es **síncrona** y lo sigue siendo: no tiene E/S propia, así que no arrastra `async`
//! ni un runtime al dominio. El adaptador HTTP envuelve su propio runtime en un hilo aparte
//! ([`http::TransporteHttp`]); quien ya viva en `tokio` —el servidor MCP— puede llamar
//! directamente a [`http::ClienteHttp::invocar`], que es `async` y no bloquea nada.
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
//! * [`vigia`] — la generación comprobada **antes y después** de la red: si la sesión cambió
//!   mientras la petición volaba, la respuesta se descarta en vez de servirse con otra identidad.
//!
//! Lo que este crate **no** hace, a propósito: no habla con la USC por su cuenta (el cliente HTTP
//! vive en [`http`] y sólo se construye cuando hay credencial), no abre ninguna ventana de
//! navegador por su cuenta —eso lo hace el adaptador inyectado— y no tiene ninguna vía para sacar
//! una sesión del navegador personal de nadie. El proveedor oficial real sigue bloqueado con su
//! motivo escrito, y todo lo demás está probado con un llavero, un flujo y un proveedor de
//! identidad inyectados.

#![forbid(unsafe_code)]

pub mod almacen;
mod archivo;
mod azar;
pub mod busqueda;
pub mod calendario;
pub mod capacidades;
pub mod cerrojo;
pub mod contenidos;
pub mod contrato;
pub mod credencial;
pub mod ficheros;
pub mod flujo;
pub mod fuente;
pub mod generacion;
pub mod historial;
pub mod http;
pub mod lecturas;
pub mod llavero;
pub mod mensajeria;
pub mod motor;
pub mod permisos;
pub mod redaccion;
pub mod reloj;
pub mod secreto;
pub mod servicio;
pub mod sesion;
pub mod sin_credencial;
pub mod sintetico;
pub mod vigia;

use serde_json::Value;

/// Quién es la cuenta autenticada, según Moodle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identidad {
    /// El `userid` con el que Moodle firma los permisos.
    pub user_id: i64,
}

/// Por qué no se pudo hablar con el Campus.
///
/// Los textos son los del oráculo para cada condición: un cliente que enseñe el error al usuario
/// tiene que ver la misma frase que veía con el Python, y la prueba diferencial compara el mensaje
/// y no solo la familia.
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
    /// Moodle no expuso esa función webservice.
    #[error("La función de Moodle {funcion} no está disponible para esta cuenta o servidor.")]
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
    /// La URL no pasa la política de destinos. Nunca repite la URL: puede llevar un token.
    #[error("URL no permitida por la política de destinos USC")]
    DestinoNoPermitido,
    /// El token REST ya no vale.
    #[error(
        "La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de nuevo \
         `mcp-usc login` o configura un token válido."
    )]
    CredencialRechazada,
    /// La sesión de navegador ya no vale.
    #[error("La sesión del Campus Virtual ha caducado. Ejecuta `mcp-usc login`.")]
    SesionCaducada,
    /// El Campus contestó con un error HTTP.
    #[error("El Campus Virtual devolvió un error HTTP {estado}.")]
    Http {
        /// El código de estado.
        estado: u16,
    },
    /// No hubo forma de conectar.
    #[error("No se pudo conectar por HTTP con el Campus Virtual.")]
    Red,
    /// El cuerpo pasaba del techo configurado.
    #[error("La respuesta supera el límite de bytes configurado.")]
    RespuestaDemasiadoGrande,
    /// El transporte está mal configurado; no es culpa del Campus.
    #[error("Error de configuración del transporte: {0}")]
    Configuracion(String),
    /// La sesión cambió mientras la petición estaba en el aire.
    ///
    /// No es «no hay sesión» ni «el Campus la rechazó»: es que la respuesta que llegó es de una
    /// sesión que ya no existe, y servirla mezclaría dos identidades. La pone
    /// [`vigia::TransporteVigilado`], que es quien compara la generación antes y después de la red.
    #[error(
        "La sesión cambió mientras se leía: la respuesta es de una sesión que ya no existe y se \
         descarta."
    )]
    GeneracionCambiada,
}

/// Con qué motor se está hablando, para las dos cosas que cambian según el camino.
///
/// El oráculo tiene dos gateways y no son intercambiables: el REST exige que el token habilite la
/// función y puede devolver el `site_info` con nombres, mientras que la sesión HTTP/AJAX no expone
/// `core_files_*` ni `mod_assign_*` de forma segura y saca la identidad del HTML.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetodoAcceso {
    /// Webservice REST con token de mínimo privilegio.
    WebserviceRest,
    /// Sesión de navegador por `lib/ajax/service.php`.
    SesionHttp,
}

/// Lo que el dominio necesita del Campus: identidad y funciones webservice.
///
/// Es síncrona a propósito. El dominio no tiene E/S, así que el trait no arrastra `async` ni un
/// runtime; los transportes que sí tienen red envuelven su propio runtime y esta costura sigue
/// siendo la misma para `campus-core` y `campus-protocol`.
pub trait TransporteCampus: Send + Sync {
    /// La cuenta autenticada.
    ///
    /// # Errors
    ///
    /// [`TransporteError::SinSesion`] cuando no hay sesión,
    /// [`TransporteError::CredencialRechazada`] cuando la que hay no vale,
    /// [`TransporteError::IdentidadInvalida`] cuando el `userid` no es un entero positivo.
    fn identidad(&self) -> Result<Identidad, TransporteError>;

    /// Invoca una función webservice de Moodle y devuelve el JSON tal cual llegó.
    ///
    /// # Errors
    ///
    /// [`TransporteError::FuncionNoDisponible`] si esa función no está expuesta,
    /// [`TransporteError::SinSesion`] si no hay sesión, [`TransporteError::CredencialRechazada`]
    /// si la credencial fue rechazada.
    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError>;

    /// El motor que hay debajo. Por defecto, el webservice REST.
    ///
    /// Es un método con implementación por defecto a propósito: los transportes que ya existen
    /// —el sintético del piloto y los de las otras fases— siguen compilando sin tocarlos.
    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }

    /// El `status()` del oráculo: si la credencial vale, con qué método y a nombre de quién.
    ///
    /// La implementación por defecto es la del gateway REST: preguntar el `site_info` y devolver
    /// los nombres ya en texto plano. `refrescar` solo tiene sentido cuando hay caché, y quien la
    /// tenga (el transporte HTTP) lo reimplementa.
    ///
    /// # Errors
    ///
    /// Las del transporte, más [`TransporteError::IdentidadInvalida`] si el `userid` no sirve.
    fn estado(&self, refrescar: bool) -> Result<Value, TransporteError> {
        let _ = refrescar;
        let sitio = self.invocar(
            "core_webservice_get_site_info",
            &Value::Object(serde_json::Map::new()),
        )?;
        let user_id = sitio
            .get("userid")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if user_id <= 0 {
            return Err(TransporteError::IdentidadInvalida);
        }
        Ok(serde_json::json!({
            "authenticated": true,
            "method": "moodle_webservice",
            "site_name": campus_core::html::html_to_text(
                sitio.get("sitename").and_then(Value::as_str),
                500,
            ),
            "user_name": campus_core::html::html_to_text(
                sitio.get("fullname").and_then(Value::as_str),
                500,
            ),
            "user_id": user_id,
        }))
    }
}

impl<T: TransporteCampus + ?Sized> TransporteCampus for std::sync::Arc<T> {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        (**self).identidad()
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        (**self).invocar(funcion, argumentos)
    }

    fn metodo(&self) -> MetodoAcceso {
        (**self).metodo()
    }

    fn estado(&self, refrescar: bool) -> Result<Value, TransporteError> {
        (**self).estado(refrescar)
    }
}
