//! El transporte TLS de verdad: `reqwest` con `rustls`, raíces en el binario y cero atajos.
//!
//! Esto es lo que faltaba en el crate: una costura que hable con un servidor. Lo que hay aquí es
//! deliberadamente estrecho, y cada decisión tiene su porqué:
//!
//! - **`rustls` con las raíces de `webpki-roots`**, las mismas que usa el resto del piloto. Nada de
//!   la pila TLS del sistema (`openssl`, `native-tls`, `schannel`): la CI comprueba que no entra.
//!   Un certificado que no encadene con una raíz del almacén es un fallo de transporte, no un aviso.
//! - **`https_only`**: si algo intentara hablar en claro, el cliente se niega. No hay una rama
//!   «reintentar sin TLS» que alguien pueda activar con una variable.
//! - **Las redirecciones no se siguen**, ni con `Policy::none()` ni a mano. Un `3xx` es un error
//!   que nombra el host de destino y para ahí: el bearer no se propaga a otro dominio porque no hay
//!   un segundo pedido. Es la mitad de la regla; la otra está en
//!   [`TransporteTls::nuevo`], que fija a qué host pertenece el token.
//! - **Tope de bytes con lectura por trozos**: un cuerpo grande falla mientras se lee, no después de
//!   tenerlo entero en memoria.
//! - **Ni una traza**: este módulo no escribe en `stdout`, ni en `stderr`, ni en un registro. Los
//!   errores no repiten la URL, porque una URL puede llevar una consulta con token.
//!
//! Y lo que este módulo **no** hace, que es lo que deja el buzón real fuera de alcance: no pide
//! tokens, no abre un navegador, no guarda sesiones y no conoce ningún identificador de cliente. El
//! token entra por la cabecera del [`PedidoHttp`] que compone el adaptador.
//!
//! Cómo se prueba: contra un servidor TLS de bucle local con una CA sintética
//! (`rust/fixtures/correo/tls`, generada por `rust/tools/correo-tls/generar-fixtures-tls.sh`). Esas
//! pruebas demuestran el cable y la verificación; **no** demuestran que el tenant de una universidad
//! consienta nada.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, LOCATION};

use super::politica::{DestinoRechazado, PoliticaCorreo};
use crate::http::{ConexionHttp, HttpError, PedidoHttp, RespuestaHttp};

/// El tope por defecto de un cuerpo de respuesta: 8 MB, el doble que el tope del contrato de un
/// mensaje, para que el margen lo ponga el contrato y no el cable.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// El agente del producto. Dice qué es, sin versión inventada y sin datos de la máquina.
pub const AGENTE: &str = "campus-usc/0.1 (correo; TLS con rustls)";

/// Cuánto se espera y cuánto se acepta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuracion {
    /// Lo que se puede tardar en abrir la conexión.
    pub timeout_conexion: Duration,
    /// Lo que se puede tardar el pedido entero, cuerpo incluido.
    pub timeout_total: Duration,
    /// El tope de bytes de un cuerpo de respuesta.
    pub max_bytes: usize,
    /// El `User-Agent`.
    pub agente: String,
    /// Una raíz adicional en DER, **solo** para la política de pruebas.
    raiz_extra: Option<Vec<u8>>,
}

impl Default for Configuracion {
    fn default() -> Self {
        Self {
            timeout_conexion: Duration::from_secs(10),
            timeout_total: Duration::from_secs(30),
            max_bytes: MAX_BYTES,
            agente: AGENTE.to_owned(),
            raiz_extra: None,
        }
    }
}

impl Configuracion {
    /// La configuración del servidor TLS de laboratorio: añade esa raíz y acorta las esperas.
    ///
    /// El nombre lo dice todo: esto no es una configuración de producto. El constructor del
    /// transporte la rechaza si la política no es la de pruebas.
    #[must_use]
    pub fn de_pruebas(raiz_en_der: impl Into<Vec<u8>>) -> Self {
        Self {
            timeout_conexion: Duration::from_secs(5),
            timeout_total: Duration::from_secs(10),
            max_bytes: 64 * 1024,
            agente: AGENTE.to_owned(),
            raiz_extra: Some(raiz_en_der.into()),
        }
    }

    /// La misma configuración con otro tope de bytes, para probar el corte mientras se lee.
    #[must_use]
    pub const fn con_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Si lleva una raíz adicional. No dice cuál.
    #[must_use]
    pub const fn tiene_raiz_extra(&self) -> bool {
        self.raiz_extra.is_some()
    }
}

/// Un trabajo para el hilo del runtime, con su buzón de vuelta.
struct Trabajo {
    pedido: PedidoHttp,
    respuesta: Sender<Result<RespuestaHttp, HttpError>>,
}

/// El transporte HTTPS del correo, con la verificación del certificado puesta.
pub struct TransporteTls {
    politica: PoliticaCorreo,
    /// A qué host pertenece el token que viaja en la cabecera. Un token de Graph no sale de Graph.
    dominio_del_token: String,
    paginas: std::sync::atomic::AtomicUsize,
    trabajos: Mutex<Option<Sender<Trabajo>>>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for TransporteTls {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("TransporteTls")
            .field("politica", &self.politica)
            .field("dominio_del_token", &self.dominio_del_token)
            .finish_non_exhaustive()
    }
}

impl TransporteTls {
    /// Un transporte con su política, su configuración y el dominio al que pertenece su token.
    ///
    /// El cliente vive en un hilo con un runtime de un solo hilo y este tipo manda trabajos y espera
    /// el resultado. Es lo mismo que hace [`campus_auth`] con su costura síncrona, y por la misma
    /// razón: el motor es síncrono y no se toca.
    ///
    /// # Errors
    ///
    /// [`HttpError::Politica`] si la configuración añade una raíz y la política no es la de pruebas
    /// —una raíz de más en el producto es una puerta, no una comodidad—, o si `reqwest` no puede
    /// construir el cliente.
    pub fn nuevo(
        politica: PoliticaCorreo,
        config: &Configuracion,
        dominio_del_token: impl Into<String>,
    ) -> Result<Self, HttpError> {
        if config.tiene_raiz_extra() && !politica.es_de_pruebas() {
            return Err(HttpError::Politica(
                "una raíz de certificado adicional solo se acepta con la política de pruebas"
                    .to_owned(),
            ));
        }
        let cliente = construir(config)?;
        let (envio, recepcion) = std::sync::mpsc::channel::<Trabajo>();
        let config_del_hilo = config.clone();
        let hilo = std::thread::Builder::new()
            .name("campus-correo-tls".to_owned())
            .spawn(move || atender(&cliente, &config_del_hilo, &recepcion))
            .map_err(|fallo| {
                HttpError::Transporte(format!("no se pudo crear el hilo del transporte: {fallo}"))
            })?;
        Ok(Self {
            politica,
            dominio_del_token: dominio_del_token.into().to_lowercase(),
            paginas: std::sync::atomic::AtomicUsize::new(0),
            trabajos: Mutex::new(Some(envio)),
            hilo: Some(hilo),
        })
    }

    /// La política que aplica.
    #[must_use]
    pub const fn politica(&self) -> &PoliticaCorreo {
        &self.politica
    }
}

/// Construye el cliente con TLS, sin redirecciones y con tope de tiempo.
fn construir(config: &Configuracion) -> Result<reqwest::Client, HttpError> {
    let mut constructor = reqwest::Client::builder()
        .connect_timeout(config.timeout_conexion)
        .timeout(config.timeout_total)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .user_agent(config.agente.clone());
    if let Some(raiz) = &config.raiz_extra {
        // Solo en las pruebas: las raíces del sistema se dejan fuera a propósito, para que el
        // servidor de laboratorio tenga que encadenar con la CA sintética y con nada más.
        let certificado = reqwest::Certificate::from_der(raiz).map_err(|fallo| {
            HttpError::Politica(format!(
                "la raíz adicional no es un certificado DER: {fallo}"
            ))
        })?;
        constructor = constructor
            .tls_built_in_root_certs(false)
            .add_root_certificate(certificado);
    }
    constructor.build().map_err(|fallo| {
        HttpError::Transporte(format!("no se pudo construir el cliente TLS: {fallo}"))
    })
}

/// El bucle del hilo: un runtime de un solo hilo, un trabajo a la vez.
fn atender(cliente: &reqwest::Client, config: &Configuracion, recepcion: &Receiver<Trabajo>) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(fallo) => {
            // Sin runtime no se puede atender: se contesta el fallo a cada trabajo y se termina,
            // en vez de dejar a quien llama esperando para siempre.
            for trabajo in recepcion {
                let _ = trabajo.respuesta.send(Err(HttpError::Transporte(format!(
                    "no se pudo arrancar el runtime del transporte: {fallo}"
                ))));
            }
            return;
        }
    };
    for trabajo in recepcion {
        let resultado = runtime.block_on(realizar(cliente, config, &trabajo.pedido));
        let _ = trabajo.respuesta.send(resultado);
    }
}

async fn realizar(
    cliente: &reqwest::Client,
    config: &Configuracion,
    pedido: &PedidoHttp,
) -> Result<RespuestaHttp, HttpError> {
    let peticion = componer(cliente, pedido)?;
    let respuesta = peticion
        .send()
        .await
        .map_err(|fallo| HttpError::Transporte(clasificar(&fallo)))?;
    let estado = respuesta.status().as_u16();
    if (300..400).contains(&estado) {
        // No se sigue. Y del `Location` solo se dice el host: una redirección puede llevar la
        // consulta del original, y esa consulta se queda donde está.
        let destino = respuesta
            .headers()
            .get(LOCATION)
            .and_then(|valor| valor.to_str().ok())
            .and_then(|valor| reqwest::Url::parse(valor).ok())
            .and_then(|url| url.host_str().map(ToOwned::to_owned))
            .unwrap_or_else(|| "[sin host legible]".to_owned());
        return Err(HttpError::Redireccion { estado, destino });
    }
    let cabeceras = respuesta
        .headers()
        .iter()
        .filter_map(|(nombre, valor)| {
            valor
                .to_str()
                .ok()
                .map(|valor| (nombre.as_str().to_owned(), valor.to_owned()))
        })
        .collect::<Vec<_>>();
    let cuerpo = leer_cuerpo(respuesta, config.max_bytes).await?;
    Ok(RespuestaHttp {
        estado,
        cabeceras,
        cuerpo,
    })
}

/// Compone el pedido, con las cabeceras comprobadas una a una.
fn componer(
    cliente: &reqwest::Client,
    pedido: &PedidoHttp,
) -> Result<reqwest::RequestBuilder, HttpError> {
    let metodo =
        reqwest::Method::from_bytes(pedido.metodo.como_texto().as_bytes()).map_err(|_| {
            HttpError::Peticion(format!("método no válido: {}", pedido.metodo.como_texto()))
        })?;
    let mut cabeceras = HeaderMap::new();
    for (nombre, valor) in &pedido.cabeceras {
        // `HeaderName`/`HeaderValue` rechazan caracteres de control: una cabecera con un `\r\n`
        // dentro es una inyección, y aquí no pasa.
        let nombre = HeaderName::from_bytes(nombre.as_bytes())
            .map_err(|_| HttpError::Peticion("nombre de cabecera no válido".to_owned()))?;
        let valor = HeaderValue::from_str(valor)
            .map_err(|_| HttpError::Peticion("valor de cabecera no válido".to_owned()))?;
        if NOMBRES_RESERVADOS.contains(&nombre.as_str()) {
            return Err(HttpError::Peticion(format!(
                "la cabecera {} la pone el transporte, no el adaptador",
                nombre.as_str()
            )));
        }
        cabeceras.append(nombre, valor);
    }
    let mut peticion = cliente
        .request(metodo, pedido.url.as_str())
        .headers(cabeceras);
    if let Some(cuerpo) = &pedido.cuerpo {
        peticion = peticion.body(cuerpo.clone());
    }
    Ok(peticion)
}

/// Cabeceras que describen el transporte y no el contenido: si el adaptador las pone, se rechaza el
/// pedido en vez de dejar que dos valores se peleen.
const NOMBRES_RESERVADOS: [&str; 4] = ["host", "content-length", "transfer-encoding", "connection"];

/// Lee el cuerpo por trozos, con tope.
async fn leer_cuerpo(
    mut respuesta: reqwest::Response,
    max_bytes: usize,
) -> Result<String, HttpError> {
    let mut acumulado: Vec<u8> = Vec::new();
    while let Some(trozo) = respuesta
        .chunk()
        .await
        .map_err(|fallo| HttpError::Transporte(clasificar(&fallo)))?
    {
        if acumulado.len() + trozo.len() > max_bytes {
            return Err(HttpError::Limite(format!(
                "la respuesta pasa del tope de {max_bytes} bytes"
            )));
        }
        acumulado.extend_from_slice(&trozo);
    }
    // Graph responde UTF-8. Un byte roto no puede tumbar la lectura: se sustituye y se sigue.
    Ok(String::from_utf8_lossy(&acumulado).into_owned())
}

/// Un motivo corto para un fallo de `reqwest`, sin URL, sin cuerpo y sin cabeceras.
///
/// El `Display` de `reqwest::Error` incluye la URL del pedido, y una URL es justo lo que no se
/// quiere arrastrar a un mensaje de error: se clasifica y se dice lo justo.
fn clasificar(fallo: &reqwest::Error) -> String {
    let que = if fallo.is_timeout() {
        "se agotó el tiempo de espera"
    } else if fallo.is_connect() {
        "no se pudo conectar: TLS o red"
    } else if fallo.is_body() || fallo.is_decode() {
        "el cuerpo no se pudo leer"
    } else if fallo.is_request() {
        "el pedido no se pudo enviar"
    } else {
        "fallo de transporte"
    };
    que.to_owned()
}

impl ConexionHttp for TransporteTls {
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
        let url = self
            .politica
            .validar(&pedido.url)
            .map_err(|fallo| HttpError::Politica(fallo.to_string()))?;
        let host = url.host_str().unwrap_or_default().to_lowercase();
        if pedido.cabecera("authorization").is_some() && host != self.dominio_del_token {
            // La regla, en un solo sitio: el bearer no sale del dominio al que pertenece.
            return Err(HttpError::Politica(format!(
                "el token no viaja a otro dominio: se pidió {}",
                self.dominio_del_token
            )));
        }
        let es_pagina = url.query_pairs().any(|(clave, _)| {
            let clave = clave.to_lowercase();
            clave == "$skiptoken" || clave == "$skip"
        });
        if es_pagina {
            let vistas = self
                .paginas
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.politica
                .validar_pagina(vistas)
                .map_err(|fallo: DestinoRechazado| HttpError::Politica(fallo.to_string()))?;
        }
        let (envio, recepcion) = std::sync::mpsc::channel();
        {
            let guardia = self.trabajos.lock().map_err(|_| {
                HttpError::Transporte("el canal del transporte está envenenado".to_owned())
            })?;
            let Some(canal) = guardia.as_ref() else {
                return Err(HttpError::Transporte(
                    "el transporte ya se cerró".to_owned(),
                ));
            };
            canal
                .send(Trabajo {
                    pedido: pedido.clone(),
                    respuesta: envio,
                })
                .map_err(|_| {
                    HttpError::Transporte("el hilo del transporte ya no atiende".to_owned())
                })?;
        }
        recepcion
            .recv()
            .map_err(|_| HttpError::Transporte("el hilo del transporte no contestó".to_owned()))?
    }
}

impl Drop for TransporteTls {
    fn drop(&mut self) {
        // Soltar el emisor deja al hilo sin trabajos: sale del bucle y se puede esperar por él.
        if let Ok(mut guardia) = self.trabajos.lock() {
            let _ = guardia.take();
        }
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn una_raiz_adicional_con_la_politica_del_producto_es_un_error() {
        let fallo = TransporteTls::nuevo(
            PoliticaCorreo::graph(),
            &Configuracion::de_pruebas(vec![0x30, 0x00]),
            "graph.microsoft.com",
        )
        .expect_err("una raíz de más no entra en el producto");
        assert!(matches!(fallo, HttpError::Politica(_)), "{fallo:?}");
    }

    #[test]
    fn el_debug_del_transporte_dice_la_politica_y_el_dominio_del_token() {
        let transporte = TransporteTls::nuevo(
            PoliticaCorreo::graph(),
            &Configuracion::default(),
            "graph.microsoft.com",
        )
        .expect("el cliente TLS se construye");
        let texto = format!("{transporte:?}");
        assert!(texto.contains("graph.microsoft.com"), "{texto}");
    }

    #[test]
    fn un_pedido_fuera_de_la_politica_no_llega_a_la_red() {
        let transporte = TransporteTls::nuevo(
            PoliticaCorreo::graph(),
            &Configuracion::default(),
            "graph.microsoft.com",
        )
        .expect("el cliente TLS se construye");
        let fallo = transporte
            .enviar(&PedidoHttp::get("https://evil.test/v1.0/me/messages"))
            .expect_err("fuera de la política no hay pedido");
        assert!(matches!(fallo, HttpError::Politica(_)), "{fallo:?}");
    }

    #[test]
    fn el_bearer_no_viaja_a_otro_host_ni_con_politica_de_pruebas() {
        // Dos hosts permitidos y un token del primero: el pedido al segundo se rechaza antes de
        // abrir nada. Es la prueba de la regla, no la de la lista.
        let transporte = TransporteTls::nuevo(
            PoliticaCorreo::bucle_local_de_pruebas(),
            &Configuracion::default(),
            "127.0.0.1",
        )
        .expect("el cliente TLS se construye");
        let pedido = PedidoHttp::get("https://localhost/v1.0/me/messages")
            .con_cabecera("Authorization", "Bearer token-de-laboratorio");
        let fallo = transporte
            .enviar(&pedido)
            .expect_err("el token no sale de su dominio");
        let texto = fallo.to_string();
        assert!(!texto.contains("token-de-laboratorio"), "{texto}");
        assert!(texto.contains("otro dominio"), "{texto}");
    }
}
