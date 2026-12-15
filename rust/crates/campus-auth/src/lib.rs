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
//!
//! Y el contrato de credencial del transporte: [`credencial`] dice de dónde sale, [`secreto`] la
//! mantiene opaca y [`redaccion`] la borra de cualquier mensaje antes de que llegue a una persona.
//!
//! Lo que este crate **no** hace, todavía y a propósito: no habla con la USC, no abre un navegador,
//! no lee el llavero de esta plataforma y no tiene ningún flujo de acceso real. El adaptador del
//! llavero ([`almacen::LlaveroBloqueado`]) y el del acceso ([`sesion::FlujoBloqueado`]) están
//! bloqueados con un error explícito, y el resto está probado con un llavero y un flujo inyectados.
//! `rust/docs/AUTH-SESION.md` dice qué hay que decidir para enchufar los de verdad.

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
pub mod generacion;
pub mod historial;
pub mod http;
pub mod lecturas;
pub mod mensajeria;
pub mod redaccion;
pub mod reloj;
pub mod secreto;
pub mod servicio;
pub mod sesion;
pub mod sin_credencial;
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
/// Los textos son los del oráculo para cada condición: un cliente que enseñe el error al usuario
/// tiene que ver la misma frase que veía con el Python, y la prueba diferencial compara el mensaje
/// y no solo la familia.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransporteError {
    /// No hay sesión: el caso de un `campus` recién instalado.
    #[error("No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.")]
    SinSesion,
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
    /// El fichero pedido pasaba del tope de la propia llamada.
    #[error("El fichero supera el límite de bytes pedido.")]
    FicheroDemasiadoGrande,
    /// El transporte no sabe descargar ficheros: el sintético, por ejemplo.
    #[error("Este transporte no puede descargar ficheros del Campus.")]
    DescargaNoDisponible,
    /// El transporte está mal configurado; no es culpa del Campus.
    #[error("Error de configuración del transporte: {0}")]
    Configuracion(String),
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
    /// [`TransporteError::SinSesion`] cuando no hay sesión, [`TransporteError::IdentidadInvalida`]
    /// cuando el `userid` no es un entero positivo.
    fn identidad(&self) -> Result<Identidad, TransporteError>;

    /// Invoca una función webservice de Moodle y devuelve el JSON tal cual llegó.
    ///
    /// # Errors
    ///
    /// [`TransporteError::FuncionNoDisponible`] si esa función no está expuesta,
    /// [`TransporteError::SinSesion`] si no hay sesión, y las del motor HTTP cuando lo hay.
    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError>;

    /// Los bytes de un fichero del Campus, con un techo por llamada.
    ///
    /// Por defecto, [`TransporteError::DescargaNoDisponible`]: el transporte sintético del piloto
    /// no tiene ficheros que servir, y decirlo es mejor que inventar bytes. Es un método con
    /// implementación por defecto para que los transportes que ya existen sigan compilando.
    ///
    /// # Errors
    ///
    /// [`TransporteError::DescargaNoDisponible`] si este transporte no descarga, y las del motor
    /// HTTP cuando sí: destino no permitido, fichero demasiado grande, sesión caducada o red.
    fn descargar(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<crate::http::BytesDescargados, TransporteError> {
        let _ = (url, max_bytes);
        Err(TransporteError::DescargaNoDisponible)
    }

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

    fn descargar(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<crate::http::BytesDescargados, TransporteError> {
        (**self).descargar(url, max_bytes)
    }

    fn metodo(&self) -> MetodoAcceso {
        (**self).metodo()
    }

    fn estado(&self, refrescar: bool) -> Result<Value, TransporteError> {
        (**self).estado(refrescar)
    }
}
