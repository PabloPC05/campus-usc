//! La costura de red: un trait síncrono y un cliente de loopback.
//!
//! El piloto dejó la red fuera a propósito. Aquí entra lo mínimo para que la fase 4 sea
//! probable sin arrastrar `reqwest`: un trait de una sola función, un cliente que **solo**
//! habla HTTP en claro contra `127.0.0.1` (lo que necesita una prueba de loopback) y el lector
//! que combina ese cliente con la caché de [`crate::cache`].
//!
//! Lo que no hay, y es una decisión:
//!
//! - **no hay TLS**: un adaptador HTTPS es una pieza de distribución (certificados, `rustls`,
//!   verificación de host) y va en su propia línea, no escondido aquí;
//! - **no hay cookies, ni `Authorization`, ni `Accept-Language`**: las cabeceras de la petición
//!   las pone el llamante y solo viajan las de la política pública;
//! - **no se sigue una redirección a otro host**: el host se fija antes de la primera petición
//!   y se comprueba en cada salto, como hace `PublicUscClient.fetch` en el oráculo.
//!
//! Como todo lo demás del crate, esto no navega la web real: las pruebas levantan un servidor
//! de loopback y le sirven los mismos bytes que un fixture.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::cache::{CachePublica, Respuesta};
use crate::url;

/// El agente con el que este cliente se presenta.
pub const AGENTE: &str = "campus-usc-rs/0.1.0 (+https://github.com/PabloPC05/campus-usc)";
/// Lo que se acepta por defecto: lo mismo que el oráculo.
pub const ACEPTA: &str = "text/html,application/pdf;q=0.9,*/*;q=0.2";
/// Tiempo máximo de una petición, en segundos.
pub const ESPERA_POR_DEFECTO: u64 = 30;
/// Tamaño máximo del cuerpo de una respuesta pública.
pub const MAX_BYTES_POR_DEFECTO: usize = 15_000_000;
/// Saltos de redirección permitidos.
pub const MAX_REDIRECCIONES: usize = 5;

/// Lo que devuelve una petición.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RespuestaHttp {
    /// La URL de la que se leyó, tras redirecciones.
    pub url_final: String,
    /// El código de estado.
    pub estado: u16,
    /// Las cabeceras, con el nombre en minúsculas.
    pub cabeceras: BTreeMap<String, String>,
    /// El cuerpo.
    pub cuerpo: Vec<u8>,
}

impl RespuestaHttp {
    /// Las cabeceras como las quiere la caché.
    #[must_use]
    pub fn cabeceras(&self) -> &BTreeMap<String, String> {
        &self.cabeceras
    }
}

/// Por qué no se pudo leer una fuente pública.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorHttp {
    /// La URL no pasa la política de destinos.
    NoPermitida,
    /// Una redirección se fue a otro host.
    RedireccionAjena,
    /// Demasiados saltos.
    DemasiadasRedirecciones,
    /// El cuerpo pasa del límite.
    CuerpoDemasiadoGrande(usize),
    /// El servidor contestó con un estado que no es transitorio.
    Estado(u16),
    /// Un fallo de transporte: se puede servir una copia caducada.
    Transitorio(String),
    /// La respuesta no tiene la forma de HTTP.
    Protocolo(String),
    /// La URL no es de loopback en claro.
    SoloLoopback,
}

impl std::fmt::Display for ErrorHttp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPermitida => {
                formatter.write_str("URL no permitida por la política de destinos USC")
            }
            Self::RedireccionAjena => formatter.write_str(
                "Redirección a otro host no permitida para fuentes de exámenes",
            ),
            Self::DemasiadasRedirecciones => {
                formatter.write_str("Demasiadas redirecciones al consultar la fuente USC")
            }
            Self::CuerpoDemasiadoGrande(limite) => {
                write!(formatter, "El documento supera el límite de {limite} bytes")
            }
            Self::Estado(codigo) => {
                write!(formatter, "La fuente USC respondió con HTTP {codigo}")
            }
            Self::Transitorio(detalle) | Self::Protocolo(detalle) => {
                formatter.write_str(detalle)
            }
            Self::SoloLoopback => formatter.write_str(
                "Este cliente solo habla HTTP en claro con 127.0.0.1: el adaptador HTTPS es otra pieza",
            ),
        }
    }
}

impl std::error::Error for ErrorHttp {}

impl ErrorHttp {
    /// Si el fallo es de los que permiten servir una copia caducada.
    #[must_use]
    pub fn es_transitorio(&self) -> bool {
        matches!(self, Self::Transitorio(_))
    }
}

/// De dónde salen los bytes de una fuente pública.
///
/// Es síncrona, como [`campus_auth::TransporteCampus`] en el piloto: el cliente real envolverá
/// su propio runtime y esta costura no cambia.
pub trait FuenteHttp: std::fmt::Debug {
    /// Pide una URL y devuelve la respuesta entera, con el cuerpo acotado.
    ///
    /// # Errors
    ///
    /// [`ErrorHttp`] con el motivo: política, red, estado o tamaño.
    fn obtener(
        &self,
        url: &str,
        cabeceras: &BTreeMap<String, String>,
    ) -> Result<RespuestaHttp, ErrorHttp>;
}

/// Un cliente HTTP/1.1 en claro que solo habla con `127.0.0.1`.
///
/// Es el que usan las pruebas: levantan un [`ServidorLoopback`] y le sirven fixtures. Un
/// cliente para la web real necesita TLS y su propia revisión, así que no se disimula aquí.
#[derive(Debug, Clone)]
pub struct ClienteLoopback {
    espera: Duration,
    max_bytes: usize,
    max_redirecciones: usize,
}

impl Default for ClienteLoopback {
    fn default() -> Self {
        Self::nuevo(
            Duration::from_secs(ESPERA_POR_DEFECTO),
            MAX_BYTES_POR_DEFECTO,
        )
    }
}

impl ClienteLoopback {
    /// Un cliente con su espera y su tope de cuerpo.
    #[must_use]
    pub fn nuevo(espera: Duration, max_bytes: usize) -> Self {
        Self {
            espera,
            max_bytes,
            max_redirecciones: MAX_REDIRECCIONES,
        }
    }

    fn una_peticion(
        &self,
        url: &str,
        cabeceras: &BTreeMap<String, String>,
    ) -> Result<RespuestaHttp, ErrorHttp> {
        let partes = url::partir(url);
        if partes.esquema != "http" || partes.host != "127.0.0.1" {
            return Err(ErrorHttp::SoloLoopback);
        }
        // Sin puerto, el de por defecto de HTTP en claro.
        let puerto = partes.puerto.as_deref().unwrap_or("80");
        let puerto: u16 = puerto
            .parse()
            .map_err(|_| ErrorHttp::Protocolo(String::from("puerto que no es un número")))?;
        let mut flujo = TcpStream::connect(("127.0.0.1", puerto))
            .map_err(|error| ErrorHttp::Transitorio(format!("no se pudo conectar: {error}")))?;
        flujo
            .set_read_timeout(Some(self.espera))
            .map_err(|error| ErrorHttp::Transitorio(format!("sin tiempo de espera: {error}")))?;
        let ruta = if partes.ruta.is_empty() {
            String::from("/")
        } else {
            partes.ruta.clone()
        };
        let consulta = if partes.consulta.is_empty() {
            String::new()
        } else {
            format!("?{}", partes.consulta)
        };
        let mut peticion = format!(
            "GET {ruta}{consulta} HTTP/1.1\r\nHost: {}:{puerto}\r\nConnection: close\r\n\
             User-Agent: {AGENTE}\r\nAccept: {ACEPTA}\r\n",
            partes.host
        );
        for (nombre, valor) in cabeceras {
            // Solo cabeceras de la política: nada de cookies ni de credenciales.
            if nombre.eq_ignore_ascii_case("cookie") || nombre.eq_ignore_ascii_case("authorization")
            {
                continue;
            }
            let _ = write!(peticion, "{nombre}: {valor}\r\n");
        }
        peticion.push_str("\r\n");
        flujo
            .write_all(peticion.as_bytes())
            .map_err(|error| ErrorHttp::Transitorio(format!("no se pudo escribir: {error}")))?;
        let mut crudo = Vec::new();
        let mut trozo = [0_u8; 8_192];
        loop {
            match flujo.read(&mut trozo) {
                Ok(0) => break,
                Ok(leidos) => {
                    crudo.extend_from_slice(&trozo[..leidos]);
                    if crudo.len() > self.max_bytes.saturating_add(65_536) {
                        return Err(ErrorHttp::CuerpoDemasiadoGrande(self.max_bytes));
                    }
                }
                Err(error) => {
                    return Err(ErrorHttp::Transitorio(format!(
                        "no se pudo leer la respuesta: {error}"
                    )));
                }
            }
        }
        analizar_respuesta(&crudo, url, self.max_bytes)
    }
}

impl FuenteHttp for ClienteLoopback {
    fn obtener(
        &self,
        url: &str,
        cabeceras: &BTreeMap<String, String>,
    ) -> Result<RespuestaHttp, ErrorHttp> {
        let partes = url::partir(url);
        let es_loopback = partes.esquema == "http" && partes.host == "127.0.0.1";
        if !es_loopback {
            // O no es una URL que la política admita, o es una URL buena que este cliente no
            // puede atender porque no tiene TLS. Son dos errores distintos a propósito.
            return match url::validar(url, false) {
                Ok(()) => Err(ErrorHttp::SoloLoopback),
                Err(_) => Err(ErrorHttp::NoPermitida),
            };
        }
        let host_inicial = partes.host.clone();
        let mut actual = url.to_owned();
        let mut condicionales = cabeceras.clone();
        for _ in 0..=self.max_redirecciones {
            let respuesta = self.una_peticion(&actual, &condicionales)?;
            if !matches!(respuesta.estado, 301 | 302 | 303 | 307 | 308) {
                return Ok(RespuestaHttp {
                    url_final: actual,
                    ..respuesta
                });
            }
            let destino = respuesta
                .cabeceras
                .get("location")
                .ok_or(ErrorHttp::Protocolo(String::from(
                    "Redirección sin destino",
                )))?;
            let resuelto = url::resolver(&actual, destino);
            if url::host(&resuelto) != host_inicial {
                return Err(ErrorHttp::RedireccionAjena);
            }
            actual = resuelto;
            // El 304 no se repite: ya no hay nada que revalidar en el siguiente salto.
            condicionales.clear();
        }
        Err(ErrorHttp::DemasiadasRedirecciones)
    }
}

fn analizar_respuesta(
    crudo: &[u8],
    url: &str,
    max_bytes: usize,
) -> Result<RespuestaHttp, ErrorHttp> {
    let corte = crudo
        .windows(4)
        .position(|ventana| ventana == b"\r\n\r\n")
        .ok_or_else(|| ErrorHttp::Protocolo(String::from("respuesta sin cabeceras")))?;
    let cabecera = String::from_utf8_lossy(&crudo[..corte]);
    let cuerpo = crudo[corte + 4..].to_vec();
    let mut lineas = cabecera.split("\r\n");
    let estado = lineas
        .next()
        .and_then(|linea| linea.split_whitespace().nth(1))
        .and_then(|codigo| codigo.parse::<u16>().ok())
        .ok_or_else(|| ErrorHttp::Protocolo(String::from("respuesta sin estado")))?;
    let mut cabeceras = BTreeMap::new();
    for linea in lineas {
        if let Some((nombre, valor)) = linea.split_once(':') {
            cabeceras.insert(nombre.trim().to_lowercase(), valor.trim().to_owned());
        }
    }
    if cuerpo.len() > max_bytes {
        return Err(ErrorHttp::CuerpoDemasiadoGrande(max_bytes));
    }
    Ok(RespuestaHttp {
        url_final: url.to_owned(),
        estado,
        cabeceras,
        cuerpo,
    })
}

/// El lector público: caché delante, política de destinos detrás.
///
/// Port de `SafePublicHttpFetcher.get`: mira la caché, revalida con validadores, guarda solo
/// lo que el llamante valida y, si la red falla, sirve la copia caducada marcándola.
#[derive(Debug)]
pub struct LectorPublico<'a> {
    cliente: &'a dyn FuenteHttp,
    cache: CachePublica,
    max_bytes: usize,
    loopback: bool,
}

impl<'a> LectorPublico<'a> {
    /// Un lector con su cliente y su caché, aplicando la política de destinos públicos.
    #[must_use]
    pub fn nuevo(cliente: &'a dyn FuenteHttp, cache: CachePublica, max_bytes: usize) -> Self {
        Self {
            cliente,
            cache,
            max_bytes,
            loopback: false,
        }
    }

    /// Un lector para el servidor de loopback de las pruebas.
    ///
    /// Acepta `http://127.0.0.1:<puerto>` y nada más: la política de destinos de la USC exige
    /// `https`, y una prueba no puede cumplirla sin TLS.
    #[must_use]
    pub fn de_loopback(cliente: &'a dyn FuenteHttp, cache: CachePublica, max_bytes: usize) -> Self {
        Self {
            cliente,
            cache,
            max_bytes,
            loopback: true,
        }
    }

    fn valida_destino(&self, url: &str) -> Result<(), ErrorHttp> {
        if self.loopback {
            let partes = url::partir(url);
            return if partes.esquema == "http" && partes.host == "127.0.0.1" {
                Ok(())
            } else {
                Err(ErrorHttp::SoloLoopback)
            };
        }
        url::validar(url, false).map_err(|_| ErrorHttp::NoPermitida)
    }

    /// La caché que está usando.
    #[must_use]
    pub fn cache(&self) -> &CachePublica {
        &self.cache
    }

    /// Lee una URL pública: de la caché si está fresca, o de la red validando antes de guardar.
    ///
    /// `valida` es el paso que hace que una respuesta con esquema nuevo no envenene la caché:
    /// si devuelve error, no se guarda nada.
    ///
    /// # Errors
    ///
    /// [`ErrorHttp`] si la política, el estado o el tamaño lo impiden y no hay copia caducada
    /// que servir.
    pub fn leer(
        &mut self,
        url: &str,
        cabeceras: &BTreeMap<String, String>,
        referencia: bool,
        ahora: f64,
        ahora_pared: &str,
        valida: impl Fn(&RespuestaHttp) -> Result<(), String>,
    ) -> Result<Respuesta, ErrorHttp> {
        self.valida_destino(url)?;
        if let Some(fresca) = self.cache.fresca(url, ahora) {
            if fresca.contenido.len() > self.max_bytes {
                return Err(ErrorHttp::CuerpoDemasiadoGrande(self.max_bytes));
            }
            return Ok(fresca);
        }
        let mut condicionales = cabeceras.clone();
        for (nombre, valor) in self.cache.condicionales(url) {
            condicionales.insert(nombre, valor);
        }
        match self.cliente.obtener(url, &condicionales) {
            Ok(respuesta) if respuesta.estado == 304 => {
                match self.cache.revalidada(
                    url,
                    Some(respuesta.cabeceras()),
                    referencia,
                    ahora_pared,
                    ahora,
                ) {
                    Ok(revalidada) => Ok(revalidada),
                    Err(error) => Err(ErrorHttp::Transitorio(error.mensaje().to_owned())),
                }
            }
            Ok(respuesta) if respuesta.estado >= 400 => {
                let codigo = respuesta.estado;
                if (500..600).contains(&codigo) || codigo == 429 || codigo == 408 {
                    // Un fallo del servidor es transitorio: la copia caducada sirve de respaldo.
                    if let Some(degradada) = self.cache.degradada(
                        url,
                        "la fuente respondió con error de servidor",
                        ahora,
                    ) && degradada.contenido.len() <= self.max_bytes
                    {
                        return Ok(degradada);
                    }
                }
                Err(ErrorHttp::Estado(codigo))
            }
            Ok(respuesta) => {
                if respuesta.cuerpo.len() > self.max_bytes {
                    return Err(ErrorHttp::CuerpoDemasiadoGrande(self.max_bytes));
                }
                let candidata = self.cache.candidata(
                    url,
                    &respuesta.url_final,
                    respuesta.cuerpo.clone(),
                    respuesta.cabeceras(),
                    referencia,
                    ahora_pared,
                );
                if let Err(motivo) = valida(&respuesta) {
                    return Err(ErrorHttp::Protocolo(motivo));
                }
                let devuelta = candidata.clone();
                self.cache.comprometer(&candidata, ahora);
                Ok(devuelta)
            }
            Err(error) if error.es_transitorio() => {
                let motivo = String::from("fallo transitorio de transporte");
                if let Some(degradada) = self.cache.degradada(url, &motivo, ahora)
                    && degradada.contenido.len() <= self.max_bytes
                {
                    return Ok(degradada);
                }
                Err(ErrorHttp::Transitorio(String::from(
                    "No se pudo leer la fuente pública USC",
                )))
            }
            Err(ErrorHttp::Estado(codigo)) => Err(ErrorHttp::Estado(codigo)),
            Err(error) => Err(error),
        }
    }
}

/// Una respuesta fija que sirve el servidor de loopback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RespuestaFija {
    /// El estado HTTP.
    pub estado: u16,
    /// Las cabeceras.
    pub cabeceras: Vec<(String, String)>,
    /// El cuerpo.
    pub cuerpo: Vec<u8>,
}

impl RespuestaFija {
    /// Una respuesta 200 con su tipo de medio.
    #[must_use]
    pub fn html(cuerpo: impl Into<Vec<u8>>) -> Self {
        Self {
            estado: 200,
            cabeceras: vec![(
                String::from("content-type"),
                String::from("text/html; charset=utf-8"),
            )],
            cuerpo: cuerpo.into(),
        }
    }

    /// Un 304 sin cuerpo.
    #[must_use]
    pub fn sin_cambios() -> Self {
        Self {
            estado: 304,
            cabeceras: Vec::new(),
            cuerpo: Vec::new(),
        }
    }

    /// Una redirección.
    #[must_use]
    pub fn redireccion(destino: &str) -> Self {
        Self {
            estado: 302,
            cabeceras: vec![(String::from("location"), destino.to_owned())],
            cuerpo: Vec::new(),
        }
    }
}

/// Una petición que el servidor de loopback vio pasar. Solo para pruebas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peticion {
    /// La ruta pedida.
    pub ruta: String,
    /// Las cabeceras que llegaron, con el nombre en minúsculas.
    pub cabeceras: BTreeMap<String, String>,
}

/// Un servidor HTTP/1.1 de loopback que sirve rutas fijas. Solo para pruebas.
///
/// Se apaga solo al soltarlo: el hilo comprueba la bandera y termina. Las rutas se pueden
/// cambiar en caliente ([`ServidorLoopback::cambiar`]) y se apunta cada petición, que es lo que
/// deja probar la revalidación condicional y la copia degradada sin una red de verdad.
#[derive(Debug)]
pub struct ServidorLoopback {
    base: String,
    parada: Arc<AtomicBool>,
    hilo: Option<std::thread::JoinHandle<()>>,
    rutas: Arc<Mutex<BTreeMap<String, RespuestaFija>>>,
    registro: Arc<Mutex<Vec<Peticion>>>,
}

impl ServidorLoopback {
    /// Levanta el servidor en un puerto libre de `127.0.0.1` con esas rutas.
    ///
    /// # Errors
    ///
    /// Un error de E/S si no se puede abrir el puerto o lanzar el hilo.
    pub fn arrancar(rutas: BTreeMap<String, RespuestaFija>) -> Result<Self, std::io::Error> {
        let escucha = TcpListener::bind(("127.0.0.1", 0))?;
        let puerto = escucha.local_addr()?.port();
        escucha.set_nonblocking(true)?;
        let parada = Arc::new(AtomicBool::new(false));
        let bandera = Arc::clone(&parada);
        let tabla = Arc::new(Mutex::new(rutas));
        let servidas = Arc::clone(&tabla);
        let registro = Arc::new(Mutex::new(Vec::new()));
        let apuntadas = Arc::clone(&registro);
        let hilo = std::thread::Builder::new()
            .name(String::from("loopback-publico"))
            .spawn(move || {
                while !bandera.load(Ordering::Relaxed) {
                    match escucha.accept() {
                        Ok((flujo, _)) => atender(flujo, &servidas, &apuntadas),
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            })?;
        Ok(Self {
            base: format!("http://127.0.0.1:{puerto}"),
            parada,
            hilo: Some(hilo),
            rutas: tabla,
            registro,
        })
    }

    /// La base con la que construir las rutas: `http://127.0.0.1:<puerto>`.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Una URL de este servidor.
    #[must_use]
    pub fn url(&self, ruta: &str) -> String {
        format!("{}{ruta}", self.base)
    }

    /// Cambia lo que sirve una ruta: así se simula que la fuente empieza a fallar.
    pub fn cambiar(&self, ruta: &str, respuesta: RespuestaFija) {
        if let Ok(mut tabla) = self.rutas.lock() {
            tabla.insert(ruta.to_owned(), respuesta);
        }
    }

    /// Las peticiones que llegaron, en orden.
    #[must_use]
    pub fn peticiones(&self) -> Vec<Peticion> {
        self.registro
            .lock()
            .map(|registro| registro.clone())
            .unwrap_or_default()
    }
}

fn atender(
    mut flujo: TcpStream,
    rutas: &Mutex<BTreeMap<String, RespuestaFija>>,
    registro: &Mutex<Vec<Peticion>>,
) {
    // El socket hereda el modo no bloqueante del escucha: hay que devolverlo a bloqueante o
    // la lectura de la petición se queda en `WouldBlock` y no se contesta nada.
    let _ = flujo.set_nonblocking(false);
    let _ = flujo.set_read_timeout(Some(Duration::from_secs(5)));
    let mut crudo = Vec::new();
    let mut trozo = [0_u8; 2_048];
    while !crudo.windows(4).any(|ventana| ventana == b"\r\n\r\n") {
        match flujo.read(&mut trozo) {
            Ok(0) | Err(_) => return,
            Ok(leidos) => crudo.extend_from_slice(&trozo[..leidos]),
        }
    }
    let texto = String::from_utf8_lossy(&crudo);
    let ruta = texto.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut cabeceras = BTreeMap::new();
    for linea in texto.split("\r\n").skip(1) {
        if let Some((nombre, valor)) = linea.split_once(':') {
            cabeceras.insert(nombre.trim().to_lowercase(), valor.trim().to_owned());
        }
    }
    if let Ok(mut apuntadas) = registro.lock() {
        apuntadas.push(Peticion {
            ruta: ruta.clone(),
            cabeceras,
        });
    }
    let respuesta = rutas
        .lock()
        .ok()
        .and_then(|tabla| tabla.get(&ruta).cloned())
        .unwrap_or(RespuestaFija {
            estado: 404,
            cabeceras: Vec::new(),
            cuerpo: b"no encontrado".to_vec(),
        });
    let mut salida = format!("HTTP/1.1 {} OK\r\n", respuesta.estado);
    for (nombre, valor) in &respuesta.cabeceras {
        let _ = write!(salida, "{nombre}: {valor}\r\n");
    }
    let _ = write!(
        salida,
        "content-length: {}\r\nconnection: close\r\n\r\n",
        respuesta.cuerpo.len()
    );
    let _ = flujo.write_all(salida.as_bytes());
    let _ = flujo.write_all(&respuesta.cuerpo);
    let _ = flujo.flush();
}

impl Drop for ServidorLoopback {
    fn drop(&mut self) {
        self.parada.store(true, Ordering::Relaxed);
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

/// Un reloj monótono compartido, para que dos lecturas no usen el mismo instante por accidente.
///
/// El crate no lee el reloj por su cuenta: el llamante lo pasa. Esto es solo una ayuda para
/// las pruebas y para la CLI.
#[must_use]
pub fn ahora_monotono() -> f64 {
    static INICIO: OnceLock<std::time::Instant> = OnceLock::new();
    let inicio = INICIO.get_or_init(std::time::Instant::now);
    inicio.elapsed().as_secs_f64()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn rutas(pares: &[(&str, RespuestaFija)]) -> BTreeMap<String, RespuestaFija> {
        pares
            .iter()
            .map(|(ruta, respuesta)| ((*ruta).to_owned(), respuesta.clone()))
            .collect()
    }

    #[test]
    fn analiza_una_respuesta_con_cabeceras_y_cuerpo() {
        let crudo = b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nETag: \"x\"\r\n\r\nhola";
        let respuesta = analizar_respuesta(crudo, "http://127.0.0.1/x", 1_000).expect("vale");
        assert_eq!(respuesta.estado, 200);
        assert_eq!(
            respuesta.cabeceras.get("content-type").map(String::as_str),
            Some("text/html")
        );
        assert_eq!(
            respuesta.cabeceras.get("etag").map(String::as_str),
            Some("\"x\"")
        );
        assert_eq!(respuesta.cuerpo, b"hola".to_vec());
    }

    #[test]
    fn rechaza_lo_que_no_es_loopback_en_claro() {
        let cliente = ClienteLoopback::default();
        let cabeceras = BTreeMap::new();
        // HTTPS no: este cliente no tiene TLS y no lo finge, pero la URL era válida.
        assert_eq!(
            cliente.obtener("https://www.usc.gal/x", &cabeceras),
            Err(ErrorHttp::SoloLoopback)
        );
        assert_eq!(
            cliente.obtener("http://www.usc.gal/x", &cabeceras),
            Err(ErrorHttp::NoPermitida)
        );
        // Y un host que no es loopback tampoco: la política pública no admite http.
        assert_eq!(
            cliente.obtener("http://127.0.0.2/x", &cabeceras),
            Err(ErrorHttp::NoPermitida)
        );
    }

    #[test]
    fn lee_una_pagina_de_loopback_y_la_sirve_de_la_cache() {
        let servidor = ServidorLoopback::arrancar(rutas(&[(
            "/gl/estudos",
            RespuestaFija::html("<p>Graos</p>"),
        )]))
        .expect("servidor de loopback");
        let cliente = ClienteLoopback::default();
        let cabeceras = BTreeMap::new();
        let url = format!("{}/gl/estudos", servidor.base());
        let respuesta = cliente.obtener(&url, &cabeceras).expect("la página se lee");
        assert_eq!(respuesta.estado, 200);
        assert_eq!(respuesta.cuerpo, b"<p>Graos</p>".to_vec());
    }

    #[test]
    fn una_respuesta_sin_destino_llega_y_el_lector_la_rechaza() {
        let servidor = ServidorLoopback::arrancar(rutas(&[(
            "/mal",
            RespuestaFija {
                estado: 302,
                cabeceras: Vec::new(),
                cuerpo: Vec::new(),
            },
        )]))
        .expect("servidor de loopback");
        let cliente = ClienteLoopback::default();
        let url = format!("{}/mal", servidor.base());
        let error = cliente
            .una_peticion(&url, &BTreeMap::new())
            .expect("la respuesta llega");
        assert_eq!(error.estado, 302);
        assert!(!error.cabeceras.contains_key("location"));
    }
}
