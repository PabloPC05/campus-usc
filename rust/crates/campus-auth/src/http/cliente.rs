//! El motor HTTP: los dos caminos del oráculo, con techo, tiempo y sin trazas.
//!
//! Reproduce lo que hace `campus_usc_core.campus` con `httpx`, en el orden en que lo hace:
//!
//! 1. **REST** (`webservice/rest/server.php`): formulario con `wstoken`, `wsfunction` y
//!    `moodlewsrestformat=json`, argumentos aplanados con notación de corchetes
//!    (`options[0][name]`), respuesta JSON con posible envoltorio de excepción de Moodle.
//! 2. **AJAX** (`lib/ajax/service.php?sesskey=…&info=…`): lo que usa el oráculo cuando no hay
//!    token oficial sino la sesión del navegador. Cuerpo JSON con una lista de
//!    `{index, methodname, args}`, `X-Requested-With: XMLHttpRequest` y la cookie de Moodle.
//!    No se presupone que el webservice REST esté habilitado para la cuenta: si no lo está, este
//!    es el camino, y es el que mueve el motor HTML del Campus.
//!
//! Lo que **no** hace, a propósito: seguir redirecciones (un `302` a `/login/` es una sesión
//! caducada, no una URL nueva), leer el cuerpo sin techo, reintentar un `POST` que no dijo
//! `Retry-After`, ni escribir una sola línea de log. Los headers no se imprimen nunca porque no
//! hay `Debug` que los alcance: el cliente no expone ni la petición ni la respuesta.
//!
//! Diferencias declaradas con el oráculo (en `docs/PARITY-LEDGER.md`):
//!
//! - la clave de la caché de identidad es una huella `u64`, no un `sha256` hexadecimal;
//! - la detección de «esto es la página de login» mira dos marcas del HTML (`/login/index.php` y
//!   `logintoken`) en vez de parsear el documento entero;
//! - la cookie que Moodle rota se avisa a quien la guarde (si hay alguien), en vez de escribirla
//!   en un llavero que este crate no tiene.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::Url;
use serde_json::{Map, Value, json};

use super::politica::PoliticaDestinos;
use crate::credencial::{Credencial, FuenteDeCredencial, Modo};
use crate::redaccion::Secreto;
use crate::{Identidad, TransporteError};
use campus_core::html::html_to_text;

/// El tope del cuerpo de una respuesta JSON, el mismo que el oráculo (`_MAX_JSON_RESPONSE_BYTES`).
pub const MAX_BYTES_RESPUESTA: usize = 5 * 1024 * 1024;
/// El mínimo que se acepta configurar como tope; por debajo no cabe un payload real.
pub const MIN_BYTES_RESPUESTA: usize = 1;
/// La ruta del webservice REST del Campus.
pub const RUTA_REST: &str = "webservice/rest/server.php";
/// La ruta del AJAX de Moodle, que es el camino sin token oficial.
pub const RUTA_AJAX: &str = "lib/ajax/service.php";
/// El agente de usuario. Reproduce el del oráculo para que el Campus vea el mismo cliente.
pub const AGENTE: &str = "mcp-usc/0.11.0 (+https://github.com/PabloPC05/mcp-usc)";
/// La validez de la identidad cacheada, igual que `_IDENTITY_CACHE_TTL_SECONDS`.
pub const TTL_IDENTIDAD: Duration = Duration::from_secs(300);
/// Las entradas máximas de la caché de identidad (`_IDENTITY_CACHE_MAX_ENTRIES`).
pub const MAX_IDENTIDADES: usize = 32;

/// Los saltos de redirección que se siguen en una descarga antes de rendirse.
///
/// `pluginfile.php` redirige a veces al almacenamiento real del fichero; tres saltos cubren ese
/// caso y cualquier otro razonable. Más que eso es un bucle, y un bucle se corta.
pub const MAX_REDIRECCIONES: usize = 3;

/// Los bytes de un fichero descargado, con lo que dijo el servidor.
#[derive(Clone, PartialEq, Eq)]
pub struct BytesDescargados {
    /// El cuerpo, ya completo y dentro del techo pedido.
    pub contenido: Vec<u8>,
    /// El `Content-Type` final, si lo hubo.
    pub media_type: Option<String>,
    /// La URL de la última respuesta. Puede llevar un token: no se enseña en errores.
    pub url_final: String,
}

/// El `Debug` no enseña ni la URL ni el cuerpo.
///
/// Una URL de `pluginfile.php` puede llevar el token de la sesión dentro, y el cuerpo es el
/// contenido de un curso: las dos cosas se redactan. Lo que queda —cuántos bytes y de qué tipo— es
/// lo único que hace falta para depurar una descarga.
impl std::fmt::Debug for BytesDescargados {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BytesDescargados")
            .field("bytes", &self.contenido.len())
            .field("media_type", &self.media_type)
            .field("url_final", &"[REDACTED]")
            .finish()
    }
}

/// Cuánto se espera y cuánto se acepta de una respuesta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuracion {
    /// Lo que se puede tardar en abrir la conexión.
    pub timeout_conexion: Duration,
    /// Lo que se puede tardar en la petición entera, cuerpo incluido.
    pub timeout_total: Duration,
    /// El tope de bytes de una respuesta.
    pub max_bytes: usize,
    /// Los reintentos que se permiten cuando el servidor dice `Retry-After`. Uno por defecto.
    pub reintentos: u32,
    /// La espera máxima que se respeta de un `Retry-After`; lo que pida más se recorta.
    pub espera_maxima: Duration,
    /// El `User-Agent`.
    pub agente: String,
}

impl Default for Configuracion {
    fn default() -> Self {
        Self {
            timeout_conexion: Duration::from_secs(10),
            timeout_total: Duration::from_secs(30),
            max_bytes: MAX_BYTES_RESPUESTA,
            reintentos: 1,
            espera_maxima: Duration::from_secs(5),
            agente: AGENTE.to_owned(),
        }
    }
}

impl Configuracion {
    /// Una configuración para pruebas: sin esperas y con un tope pequeño, para que un cuerpo
    /// grande falle en milisegundos y no en cinco megabytes.
    #[must_use]
    pub fn de_pruebas(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(MIN_BYTES_RESPUESTA),
            espera_maxima: Duration::ZERO,
            ..Self::default()
        }
    }
}

/// Quien quiera enterarse de que Moodle cambió la cookie de sesión.
///
/// El transporte no guarda sesiones; si el Campus rota la cookie a mitad de una petición, la
/// nueva solo se puede conservar en quien tenga un almacén. Este trait es ese hueco, y existe
/// para que la rotación no se pierda sin que este crate tenga que saber de llaveros.
pub trait AvisoDeRotacion: Send + Sync {
    /// Moodle contestó con otra cookie de sesión.
    fn cookie_rotada(&self, cookie: &Secreto);
}

/// El cliente HTTP del Campus. Un `ClienteHttp` es un destino y una fuente de credencial.
pub struct ClienteHttp {
    /// `reqwest` ya construido: timeouts, sin redirecciones, con el agente del oráculo.
    cliente: reqwest::Client,
    config: Configuracion,
    politica: PoliticaDestinos,
    base: Url,
    fuente: Arc<dyn FuenteDeCredencial>,
    aviso: Option<Arc<dyn AvisoDeRotacion>>,
    /// `core_webservice_get_site_info` por credencial, como la caché del oráculo: pedirlo en cada
    /// herramienta sería una petición de más por llamada y el `userid` no cambia.
    sitios: Mutex<HashMap<u64, (Instant, Value)>>,
}

impl std::fmt::Debug for ClienteHttp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClienteHttp")
            .field("base", &self.base.as_str())
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl ClienteHttp {
    /// Un cliente para un destino, una política y una fuente de credencial.
    ///
    /// # Errors
    ///
    /// [`TransporteError::DestinoNoPermitido`] si la URL base no cumple la política, y
    /// [`TransporteError::Configuracion`] si `reqwest` no puede construir el cliente (por
    /// ejemplo, un tope de bytes en cero o un agente con caracteres de control).
    pub fn nuevo(
        base: &str,
        politica: PoliticaDestinos,
        fuente: Arc<dyn FuenteDeCredencial>,
        config: Configuracion,
    ) -> Result<Self, TransporteError> {
        if config.max_bytes < MIN_BYTES_RESPUESTA {
            return Err(TransporteError::Configuracion(
                "El límite de bytes tiene que ser positivo.".to_owned(),
            ));
        }
        let base = Url::parse(base).map_err(|_| TransporteError::DestinoNoPermitido)?;
        politica.validar(&base)?;
        let cliente = reqwest::Client::builder()
            .connect_timeout(config.timeout_conexion)
            .timeout(config.timeout_total)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(config.agente.clone())
            .build()
            .map_err(|error| TransporteError::Configuracion(error.to_string()))?;
        Ok(Self {
            cliente,
            config,
            politica,
            base,
            fuente,
            aviso: None,
            sitios: Mutex::new(HashMap::new()),
        })
    }

    /// Añade quien se entera de una cookie rotada.
    #[must_use]
    pub fn con_aviso_de_rotacion(mut self, aviso: Arc<dyn AvisoDeRotacion>) -> Self {
        self.aviso = Some(aviso);
        self
    }

    /// La URL base con la que se construyó.
    #[must_use]
    pub fn base(&self) -> &str {
        self.base.as_str()
    }

    /// La cuenta autenticada, sin volver a preguntar si ya se sabe.
    ///
    /// # Errors
    ///
    /// Las de la credencial, más [`TransporteError::IdentidadInvalida`] si el `userid` que
    /// devuelve Moodle no es un entero positivo.
    pub async fn identidad(&self) -> Result<Identidad, TransporteError> {
        let credencial = self.fuente.credencial()?;
        if let Some(user_id) = credencial.user_id_conocido() {
            return identidad_de(user_id);
        }
        let sitio = self.sitio(&credencial).await?;
        identidad_de(
            sitio
                .get("userid")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
        )
    }

    /// `_info()`: el `site_info` de la credencial, cacheado como en el oráculo.
    async fn sitio(&self, credencial: &Credencial) -> Result<Value, TransporteError> {
        let Credencial::TokenRest(token) = credencial else {
            return Err(TransporteError::Configuracion(
                "El site_info solo se pide con token; la sesión trae su identidad del HTML."
                    .to_owned(),
            ));
        };
        let huella = token.huella();
        if let Some(sitio) = self.sitio_cacheado(huella) {
            return Ok(sitio);
        }
        let payload = self
            .pedir_rest(
                credencial,
                "core_webservice_get_site_info",
                &Value::Object(Map::new()),
            )
            .await?;
        self.guardar_sitio(huella, &payload);
        Ok(payload)
    }

    /// El modo con el que la fuente va a contestar, sin gastar una petición.
    ///
    /// # Errors
    ///
    /// Las de la fuente de credencial.
    pub fn metodo(&self) -> Result<Modo, TransporteError> {
        Ok(self.fuente.credencial()?.modo())
    }

    /// El `status()` del oráculo: la cuenta, con los nombres ya en texto plano.
    ///
    /// # Errors
    ///
    /// Las del transporte y las de la credencial.
    pub async fn estado(&self, refrescar: bool) -> Result<Value, TransporteError> {
        let credencial = self.fuente.credencial()?;
        match &credencial {
            Credencial::TokenRest(token) => {
                let sitio = if refrescar {
                    self.olvidar_sitio(token.huella());
                    self.sitio(&credencial).await?
                } else {
                    self.sitio(&credencial).await?
                };
                Ok(json!({
                    "authenticated": true,
                    "method": "moodle_webservice",
                    "site_name": html_to_text(sitio.get("sitename").and_then(Value::as_str), 500),
                    "user_name": html_to_text(sitio.get("fullname").and_then(Value::as_str), 500),
                    "user_id": sitio.get("userid").and_then(Value::as_i64).unwrap_or_default(),
                }))
            }
            Credencial::Sesion { contexto, .. } => Ok(json!({
                "authenticated": true,
                "method": "moodle_http_session",
                "site_name": contexto.nombre_del_sitio(),
                "user_name": contexto.nombre_de_la_cuenta(),
                "user_id": contexto.user_id(),
            })),
        }
    }

    /// Invoca una función webservice con el camino que pida la credencial.
    ///
    /// # Errors
    ///
    /// Las del transporte, la de la credencial y las del propio Moodle
    /// ([`TransporteError::CredencialRechazada`], [`TransporteError::SesionCaducada`],
    /// [`TransporteError::FuncionNoDisponible`], [`TransporteError::Protocolo`]).
    pub async fn invocar(
        &self,
        funcion: &str,
        argumentos: &Value,
    ) -> Result<Value, TransporteError> {
        let credencial = self.fuente.credencial()?;
        match &credencial {
            Credencial::TokenRest(_) => {
                // `if function == "core_webservice_get_site_info" and not arguments`: la
                // identidad que ya se comprobó no se vuelve a pedir.
                if funcion == "core_webservice_get_site_info" && argumentos_vacios(argumentos) {
                    return self.sitio(&credencial).await;
                }
                self.pedir_rest(&credencial, funcion, argumentos).await
            }
            Credencial::Sesion { .. } => {
                let envelope = self
                    .pedir_ajax(&credencial, funcion, std::slice::from_ref(argumentos))
                    .await?;
                let mut resultados = Self::repartir_ajax(envelope, funcion, 1)?;
                match resultados.pop() {
                    Some(Ok(datos)) => Ok(datos),
                    Some(Err(error)) => Err(error),
                    None => Err(TransporteError::Protocolo(
                        "Moodle no respondió a esta llamada.".to_owned(),
                    )),
                }
            }
        }
    }

    /// Varias llamadas de la misma función de solo lectura en una sola petición AJAX.
    ///
    /// Es lo que el oráculo llama `invoke_many`: Moodle atiende una petición por sesión a la vez,
    /// así que agrupar evita hacer cola. En modo REST no existe tal cosa y se hacen en serie.
    ///
    /// # Errors
    ///
    /// Las del transporte, más [`TransporteError::Configuracion`] si se piden más de 50 llamadas
    /// (el tope del oráculo) y las de autenticación, que abortan el lote entero como allí.
    pub async fn invocar_lote(
        &self,
        funcion: &str,
        lista: &[Value],
    ) -> Result<Vec<Result<Value, TransporteError>>, TransporteError> {
        if lista.is_empty() {
            return Ok(Vec::new());
        }
        if lista.len() > 50 {
            return Err(TransporteError::Configuracion(
                "No se pueden agrupar más de 50 llamadas AJAX.".to_owned(),
            ));
        }
        let credencial = self.fuente.credencial()?;
        if credencial.modo() == Modo::Rest {
            let mut salida = Vec::with_capacity(lista.len());
            for argumentos in lista {
                salida.push(self.pedir_rest(&credencial, funcion, argumentos).await);
            }
            return Ok(salida);
        }
        let envelope = self.pedir_ajax(&credencial, funcion, lista).await?;
        Self::repartir_ajax(envelope, funcion, lista.len())
    }

    fn sitio_cacheado(&self, huella: u64) -> Option<Value> {
        let mut cache = self.sitios.lock().ok()?;
        let (expira, sitio) = cache.get(&huella)?;
        if *expira <= Instant::now() {
            cache.remove(&huella);
            return None;
        }
        Some(sitio.clone())
    }

    fn olvidar_sitio(&self, huella: u64) {
        if let Ok(mut cache) = self.sitios.lock() {
            cache.remove(&huella);
        }
    }

    fn guardar_sitio(&self, huella: u64, sitio: &Value) {
        let Ok(mut cache) = self.sitios.lock() else {
            return;
        };
        let ahora = Instant::now();
        cache.retain(|_, (expira, _)| *expira > ahora);
        while cache.len() >= MAX_IDENTIDADES {
            let Some(clave) = cache.keys().next().copied() else {
                break;
            };
            cache.remove(&clave);
        }
        cache.insert(huella, (ahora + TTL_IDENTIDAD, sitio.clone()));
    }

    /// `_moodle_error`: de un payload de error de Moodle a la familia que espera el usuario.
    fn error_de_moodle(payload: &Value, funcion: &str) -> TransporteError {
        let anidado = payload.get("exception").unwrap_or(payload);
        let codigo = texto_de(
            anidado
                .get("errorcode")
                .or_else(|| payload.get("errorcode"))
                .unwrap_or(&Value::Null),
        )
        .to_lowercase();
        let nombre = texto_de(
            anidado
                .get("exception")
                .or_else(|| payload.get("exception"))
                .unwrap_or(&Value::Null),
        )
        .to_lowercase();
        let mensaje = texto_de(
            anidado
                .get("message")
                .or_else(|| payload.get("message"))
                .unwrap_or(&Value::Null),
        )
        .to_lowercase();
        if CODIGOS_DE_SESION.contains(&codigo.as_str())
            || ["invalidtoken", "require_login", "session"]
                .iter()
                .any(|marca| nombre.contains(marca))
        {
            return TransporteError::CredencialRechazada;
        }
        let no_disponible = CODIGOS_SIN_FUNCION.contains(&codigo.as_str())
            || mensaje.contains("external_functions")
            || (mensaje.contains("function")
                && (mensaje.contains("not available") || mensaje.contains("does not exist")));
        if no_disponible {
            return TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            };
        }
        let limpio: String = codigo
            .chars()
            .filter(|caracter| {
                caracter.is_ascii_lowercase()
                    || caracter.is_ascii_digit()
                    || *caracter == '_'
                    || *caracter == '-'
            })
            .take(80)
            .collect();
        let sufijo = if limpio.is_empty() {
            String::new()
        } else {
            format!(" ({limpio})")
        };
        TransporteError::Protocolo(format!("Moodle rechazó la operación {funcion}{sufijo}."))
    }

    /// POST del webservice REST con el token del oráculo.
    async fn pedir_rest(
        &self,
        credencial: &Credencial,
        funcion: &str,
        argumentos: &Value,
    ) -> Result<Value, TransporteError> {
        let Credencial::TokenRest(token) = credencial else {
            return Err(TransporteError::Configuracion(
                "El camino REST necesita un token, no una sesión.".to_owned(),
            ));
        };
        let endpoint = self.politica.unir(self.base.as_str(), RUTA_REST)?;
        let mut forma = forma_plana(argumentos);
        forma.push(("wstoken".to_owned(), token.exponer().to_owned()));
        forma.push(("wsfunction".to_owned(), funcion.to_owned()));
        forma.push(("moodlewsrestformat".to_owned(), "json".to_owned()));
        let respuesta = self
            .enviar_con_reintento(|| {
                self.cliente
                    .post(endpoint.clone())
                    .header("Accept", "application/json")
                    .form(&forma)
            })
            .await?;
        let estado = respuesta.status();
        if estado.is_redirection() {
            return Err(TransporteError::CredencialRechazada);
        }
        if estado.as_u16() == 401 || estado.as_u16() == 403 {
            return Err(TransporteError::CredencialRechazada);
        }
        if estado.as_u16() >= 400 {
            return Err(TransporteError::Http {
                estado: estado.as_u16(),
            });
        }
        let cuerpo = self.leer(respuesta).await?;
        let payload: Value = serde_json::from_slice(&cuerpo).map_err(|_| {
            TransporteError::Protocolo("Moodle devolvió una respuesta REST no válida.".to_owned())
        })?;
        if payload.get("exception").is_some() || payload.get("errorcode").is_some() {
            return Err(Self::error_de_moodle(&payload, funcion));
        }
        Ok(payload)
    }

    /// POST del AJAX de Moodle con la sesión del navegador.
    async fn pedir_ajax(
        &self,
        credencial: &Credencial,
        funcion: &str,
        lista: &[Value],
    ) -> Result<Value, TransporteError> {
        let Credencial::Sesion { cookie, contexto } = credencial else {
            return Err(TransporteError::Configuracion(
                "El camino AJAX necesita una sesión, no un token.".to_owned(),
            ));
        };
        let mut endpoint = self.politica.unir(self.base.as_str(), RUTA_AJAX)?;
        endpoint
            .query_pairs_mut()
            .append_pair("sesskey", contexto.sesskey().exponer())
            .append_pair("info", funcion);
        let cuerpo = Value::Array(
            lista
                .iter()
                .enumerate()
                .map(|(indice, argumentos)| {
                    json!({
                        "index": indice,
                        "methodname": funcion,
                        "args": argumentos.clone(),
                    })
                })
                .collect(),
        )
        .to_string();
        let galleta = cookie.exponer().to_owned();
        let respuesta = self
            .enviar_con_reintento(|| {
                self.cliente
                    .post(endpoint.clone())
                    .header("Accept", "application/json")
                    .header("Content-Type", "application/json")
                    .header("X-Requested-With", "XMLHttpRequest")
                    .header("Cookie", &galleta)
                    .body(cuerpo.clone())
            })
            .await?;
        let estado = respuesta.status();
        if estado.as_u16() == 401 || estado.as_u16() == 403 || redirige_al_login(&respuesta) {
            return Err(TransporteError::SesionCaducada);
        }
        if estado.as_u16() >= 400 {
            return Err(TransporteError::Http {
                estado: estado.as_u16(),
            });
        }
        avisar_rotacion(self.aviso.as_deref(), &respuesta, cookie.exponer());
        let cuerpo = self.leer(respuesta).await?;
        if parece_el_login(&cuerpo) {
            return Err(TransporteError::SesionCaducada);
        }
        serde_json::from_slice(&cuerpo).map_err(|_| {
            TransporteError::Protocolo("Moodle devolvió una respuesta AJAX no válida.".to_owned())
        })
    }

    /// Reparte el sobre del AJAX en un resultado por llamada, como `_ajax_batch`.
    fn repartir_ajax(
        envelope: Value,
        funcion: &str,
        cuantas: usize,
    ) -> Result<Vec<Result<Value, TransporteError>>, TransporteError> {
        let Value::Array(items) = envelope else {
            return Err(TransporteError::Protocolo(
                "Moodle devolvió una respuesta AJAX inesperada.".to_owned(),
            ));
        };
        let mut salida: Vec<Result<Value, TransporteError>> = (0..cuantas)
            .map(|_| {
                Err(TransporteError::Protocolo(
                    "Moodle no respondió a esta llamada.".to_owned(),
                ))
            })
            .collect();
        for (posicion, item) in items.iter().take(cuantas).enumerate() {
            let Some(item) = item.as_object() else {
                continue;
            };
            let error = item.get("error");
            let tiene_error = error.is_some_and(|valor| !valor.is_null() && valor != &json!(false));
            if tiene_error {
                let generado = Self::error_de_moodle(&Value::Object(item.clone()), funcion);
                if matches!(
                    generado,
                    TransporteError::CredencialRechazada | TransporteError::SesionCaducada
                ) {
                    return Err(generado);
                }
                salida[posicion] = Err(generado);
            } else if let Some(datos) = item.get("data") {
                salida[posicion] = Ok(datos.clone());
            }
        }
        Ok(salida)
    }

    /// Envía la petición y, si el servidor pide esperar, espera lo que pida y reintenta una vez.
    ///
    /// Solo se reintenta lo que el servidor pidió con `Retry-After` en un `429` o un `503`: una
    /// petición que falla de otra forma no se repite a ciegas. La espera se recorta a
    /// [`Configuracion::espera_maxima`], así que una prueba con espera cero no espera nada y una
    /// respuesta con `Retry-After: 3600` no bloquea media hora.
    async fn enviar_con_reintento<F>(
        &self,
        construir: F,
    ) -> Result<reqwest::Response, TransporteError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let mut intentos = 0u32;
        loop {
            let respuesta = construir().send().await.map_err(|_| TransporteError::Red)?;
            let estado = respuesta.status().as_u16();
            let espera = if estado == 429 || estado == 503 {
                espera_pedida(respuesta.headers())
            } else {
                None
            };
            let Some(espera) = espera else {
                return Ok(respuesta);
            };
            if intentos >= self.config.reintentos {
                return Ok(respuesta);
            }
            intentos += 1;
            let espera = espera.min(self.config.espera_maxima);
            if !espera.is_zero() {
                tokio::time::sleep(espera).await;
            }
        }
    }

    /// Lee el cuerpo con techo, sin fiarse del `Content-Length`.
    async fn leer(&self, mut respuesta: reqwest::Response) -> Result<Vec<u8>, TransporteError> {
        if respuesta
            .content_length()
            .is_some_and(|declarado| declarado > self.config.max_bytes as u64)
        {
            return Err(TransporteError::RespuestaDemasiadoGrande);
        }
        let mut cuerpo: Vec<u8> = Vec::new();
        while let Some(trozo) = respuesta.chunk().await.map_err(|_| TransporteError::Red)? {
            if cuerpo.len() + trozo.len() > self.config.max_bytes {
                return Err(TransporteError::RespuestaDemasiadoGrande);
            }
            cuerpo.extend_from_slice(&trozo);
        }
        Ok(cuerpo)
    }

    /// Lee el cuerpo de una descarga por trozos, con el techo que pidió la llamada.
    ///
    /// Se corta en cuanto se pasa: no se acumulan bytes por encima del tope para luego
    /// descartarlos, y no se reserva de golpe lo que diga el `Content-Length`.
    async fn leer_hasta(
        &self,
        mut respuesta: reqwest::Response,
        max_bytes: usize,
    ) -> Result<Vec<u8>, TransporteError> {
        if respuesta
            .content_length()
            .is_some_and(|declarado| declarado > max_bytes as u64)
        {
            return Err(TransporteError::FicheroDemasiadoGrande);
        }
        let mut cuerpo: Vec<u8> = Vec::new();
        while let Some(trozo) = respuesta.chunk().await.map_err(|_| TransporteError::Red)? {
            if cuerpo.len().saturating_add(trozo.len()) > max_bytes {
                return Err(TransporteError::FicheroDemasiadoGrande);
            }
            cuerpo.extend_from_slice(&trozo);
        }
        Ok(cuerpo)
    }

    /// Descarga los bytes de una URL del Campus: por trozos, con techo y con redirecciones
    /// validadas salto a salto.
    ///
    /// El resto del cliente no sigue redirecciones a propósito (un `302` al login es una sesión
    /// caducada, no una URL nueva). Aquí sí, porque `pluginfile.php` manda el fichero a otra ruta:
    /// cada salto pasa por la misma política de destinos antes de pedirse, así que una redirección
    /// a otro host, a `http`, con credenciales en la URL o con un parámetro secreto se corta antes
    /// de salir de la máquina. Una redirección al login es [`TransporteError::SesionCaducada`].
    ///
    /// # Errors
    ///
    /// [`TransporteError::DestinoNoPermitido`] si la URL o algún salto no pasan la política,
    /// [`TransporteError::FicheroDemasiadoGrande`] si el cuerpo pasa de `max_bytes`,
    /// [`TransporteError::Configuracion`] si no hay sesión con la que descargar (un token REST no
    /// sirve para `pluginfile.php`, porque el token viajaría en la URL), y las de red.
    pub async fn descargar(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<BytesDescargados, TransporteError> {
        if max_bytes == 0 {
            return Err(TransporteError::Configuracion(
                "El límite de bytes de una descarga tiene que ser positivo.".to_owned(),
            ));
        }
        let credencial = self.fuente.credencial()?;
        let Credencial::Sesion { cookie, .. } = credencial else {
            return Err(TransporteError::Configuracion(
                "La descarga de ficheros necesita la sesión del Campus, no un token REST."
                    .to_owned(),
            ));
        };
        let galleta = cookie.exponer().to_owned();
        let mut actual = Url::parse(url).map_err(|_| TransporteError::DestinoNoPermitido)?;
        self.politica.validar(&actual)?;
        let mut saltos = 0_usize;
        loop {
            let respuesta = self
                .cliente
                .get(actual.clone())
                .header("Accept", "*/*")
                .header("Cookie", &galleta)
                .send()
                .await
                .map_err(|_| TransporteError::Red)?;
            let estado = respuesta.status();
            if estado.is_redirection() {
                if redirige_al_login(&respuesta) {
                    return Err(TransporteError::SesionCaducada);
                }
                if saltos >= MAX_REDIRECCIONES {
                    return Err(TransporteError::Protocolo(
                        "La descarga encadena más redirecciones de las permitidas.".to_owned(),
                    ));
                }
                let destino = respuesta
                    .headers()
                    .get("location")
                    .and_then(|valor| valor.to_str().ok())
                    .ok_or_else(|| {
                        TransporteError::Protocolo(
                            "La redirección de la descarga no trae destino.".to_owned(),
                        )
                    })?;
                let siguiente = actual
                    .join(destino)
                    .map_err(|_| TransporteError::DestinoNoPermitido)?;
                self.politica.validar(&siguiente)?;
                actual = siguiente;
                saltos += 1;
                continue;
            }
            if estado.as_u16() == 401 || estado.as_u16() == 403 {
                return Err(TransporteError::CredencialRechazada);
            }
            if estado.as_u16() >= 400 {
                return Err(TransporteError::Http {
                    estado: estado.as_u16(),
                });
            }
            let media_type = respuesta
                .headers()
                .get("content-type")
                .and_then(|valor| valor.to_str().ok())
                .map(|valor| {
                    valor
                        .split(';')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_owned()
                })
                .filter(|valor| !valor.is_empty());
            let contenido = self.leer_hasta(respuesta, max_bytes).await?;
            return Ok(BytesDescargados {
                contenido,
                media_type,
                url_final: actual.to_string(),
            });
        }
    }
}

/// `_flatten_form`: los argumentos como formulario con corchetes, que es lo que Moodle lee.
#[must_use]
pub fn forma_plana(argumentos: &Value) -> Vec<(String, String)> {
    let mut salida = Vec::new();
    if let Value::Object(mapa) = argumentos {
        for (clave, valor) in mapa {
            visitar_forma(clave, valor, &mut salida);
        }
    }
    salida
}

fn visitar_forma(nombre: &str, valor: &Value, salida: &mut Vec<(String, String)>) {
    match valor {
        Value::Object(mapa) => {
            for (clave, hijo) in mapa {
                visitar_forma(&format!("{nombre}[{clave}]"), hijo, salida);
            }
        }
        Value::Array(items) => {
            for (indice, hijo) in items.iter().enumerate() {
                visitar_forma(&format!("{nombre}[{indice}]"), hijo, salida);
            }
        }
        otro => salida.push((nombre.to_owned(), valor_de_forma(otro))),
    }
}

/// `_form_value`: `true` es `1`, `false` es `0`, `null` es vacío y lo demás es su texto.
fn valor_de_forma(valor: &Value) -> String {
    match valor {
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) => "0".to_owned(),
        Value::Null => String::new(),
        Value::String(texto) => texto.clone(),
        otro => otro.to_string(),
    }
}

/// Si una respuesta rota la cookie de sesión, avisar a quien la guarde.
fn avisar_rotacion(
    aviso: Option<&dyn AvisoDeRotacion>,
    respuesta: &reqwest::Response,
    anterior: &str,
) {
    let Some(aviso) = aviso else {
        return;
    };
    for valor in respuesta.headers().get_all("set-cookie") {
        let Ok(texto) = valor.to_str() else {
            continue;
        };
        let Some(resto) = texto.strip_prefix("MoodleSession=") else {
            continue;
        };
        let Some(nueva) = resto.split(';').next() else {
            continue;
        };
        if !nueva.is_empty() && nueva != anterior && cookie_plausible(nueva) {
            aviso.cookie_rotada(&Secreto::nuevo(nueva));
        }
    }
}

fn argumentos_vacios(argumentos: &Value) -> bool {
    match argumentos {
        Value::Null => true,
        Value::Object(mapa) => mapa.is_empty(),
        _ => false,
    }
}

fn texto_de(valor: &Value) -> String {
    match valor {
        Value::String(texto) => texto.clone(),
        Value::Null => String::new(),
        otro => otro.to_string(),
    }
}

fn identidad_de(user_id: i64) -> Result<Identidad, TransporteError> {
    if user_id <= 0 {
        return Err(TransporteError::IdentidadInvalida);
    }
    Ok(Identidad { user_id })
}

/// `Retry-After` en segundos. La forma de fecha HTTP no se interpreta: se ignora.
fn espera_pedida(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let valor = headers.get("retry-after")?.to_str().ok()?;
    let segundos: u64 = valor.trim().parse().ok()?;
    Some(Duration::from_secs(segundos))
}

/// Si una ruta es la página de entrada o la de salida, en cualquiera de sus formas.
///
/// El `Location` de Moodle no siempre es absoluto: un despliegue puede contestar `login/index.php`
/// sin la barra delante. Comparar solo con `/login/` dejaba pasar ese caso, y entonces la descarga
/// seguía adelante en vez de decir que la sesión caducó.
fn parece_login_o_salida(destino: &str) -> bool {
    let destino = destino.to_lowercase();
    let ruta = destino.split('?').next().unwrap_or_default();
    ruta.ends_with("/login/index.php")
        || ruta == "login/index.php"
        || ruta.contains("/login/")
        || ruta.ends_with("/logout.php")
        || ruta == "logout.php"
        || ruta.ends_with("/logout")
}

fn redirige_al_login(respuesta: &reqwest::Response) -> bool {
    if !respuesta.status().is_redirection() {
        return false;
    }
    let Some(destino) = respuesta.headers().get("location") else {
        return false;
    };
    let Ok(destino) = destino.to_str() else {
        return false;
    };
    parece_login_o_salida(destino) || destino.to_lowercase().contains("login.microsoftonline.com")
}

/// El camino barato de `_looks_like_login`: dos marcas que solo tiene la página de entrada.
fn parece_el_login(cuerpo: &[u8]) -> bool {
    if cuerpo.len() > MAX_BYTES_RESPUESTA {
        return false;
    }
    let inicio: &[u8] = cuerpo
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .map_or(&[], |posicion| &cuerpo[posicion..]);
    let es_html = inicio.starts_with(b"<html")
        || inicio.starts_with(b"<!doctype")
        || inicio.starts_with(b"<form")
        || inicio.starts_with(b"<?xml");
    if !es_html {
        return false;
    }
    let texto = String::from_utf8_lossy(cuerpo).to_lowercase();
    texto.contains("/login/index.php") || texto.contains("name=\"logintoken\"")
}

fn cookie_plausible(valor: &str) -> bool {
    valor.len() >= 8
        && valor.len() <= 512
        && valor.chars().all(|caracter| {
            caracter.is_ascii_alphanumeric()
                || caracter == ','
                || caracter == '_'
                || caracter == '-'
        })
}

/// Los códigos de Moodle que significan «esta credencial ya no vale».
const CODIGOS_DE_SESION: [&str; 6] = [
    "invalidlogin",
    "invalidsesskey",
    "invalidtoken",
    "notloggedin",
    "requireloginerror",
    "servicerequireslogin",
];

/// Los códigos de Moodle que significan «esta función no está expuesta».
const CODIGOS_SIN_FUNCION: [&str; 3] = [
    "wsfunctionnotavailable",
    "servicedonotexist",
    "servicenotavailable",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_argumentos_se_aplanan_con_corchetes() {
        let argumentos = json!({
            "courseid": 9,
            "options": [{"name": "limitfrom", "value": 0}],
            "visible": true,
            "nota": null,
        });
        let forma = forma_plana(&argumentos);
        assert!(forma.contains(&("courseid".to_owned(), "9".to_owned())));
        assert!(forma.contains(&("options[0][name]".to_owned(), "limitfrom".to_owned())));
        assert!(forma.contains(&("visible".to_owned(), "1".to_owned())));
        assert!(forma.contains(&("nota".to_owned(), String::new())));
    }

    #[test]
    fn un_error_de_moodle_se_clasifica_como_el_oraculo() {
        let sesion = json!({"errorcode": "invalidtoken", "message": "Invalid token"});
        assert_eq!(
            ClienteHttp::error_de_moodle(&sesion, "x").to_string(),
            "La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de nuevo \
             `mcp-usc login` o configura un token válido."
        );
        let sin_funcion = json!({"errorcode": "wsfunctionnotavailable"});
        assert_eq!(
            ClienteHttp::error_de_moodle(&sin_funcion, "mod_x").to_string(),
            "La función de Moodle mod_x no está disponible para esta cuenta o servidor."
        );
        let otro = json!({"errorcode": "invalidparameter", "message": "nope"});
        assert_eq!(
            ClienteHttp::error_de_moodle(&otro, "mod_x").to_string(),
            "Moodle rechazó la operación mod_x (invalidparameter)."
        );
    }

    #[test]
    fn solo_una_pagina_de_login_cuenta_como_caducidad() {
        assert!(parece_el_login(
            b"<html><form action=\"/login/index.php\"><input name=\"logintoken\"></form></html>"
        ));
        assert!(!parece_el_login(b"<html><body>Notas</body></html>"));
        assert!(!parece_el_login(b"{\"ok\":true}"));
    }
}
