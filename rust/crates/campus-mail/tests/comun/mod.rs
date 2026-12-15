//! Lo que comparten las pruebas de bucle local: un servidor, un cliente HTTP y un canal IMAP.
//!
//! Esto es **bucle local sintético** y nada más: `127.0.0.1`, un puerto efímero, respuestas escritas
//! a mano y ningún acceso a un proveedor. Sirve para probar que el adaptador compone bien los bytes
//! (líneas HTTP, literales de IMAP) sin que ninguna prueba salga de la máquina.
//!
//! El cliente HTTP está escrito aquí a mano con `std::net` a propósito: un cliente de 70 líneas basta
//! para lo que hay que probar, y así el adaptador se prueba con bytes que se ven, sin que el cliente
//! de verdad tape nada. El transporte real, con TLS, tiene su propia costura y su propio servidor de
//! laboratorio en `tls.rs`.

#![allow(dead_code, unreachable_pub)]

pub mod tls;

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use campus_mail::http::{ConexionHttp, HttpError, PedidoHttp, RespuestaHttp};

/// Una respuesta preparada: estado, cabeceras y cuerpo.
pub type Preparada = (u16, Vec<(String, String)>, String);

/// Un servidor HTTP de bucle local que atiende con esa función, mirando la ruta del pedido.
pub struct ServidorHttp {
    base: String,
    peticiones: Arc<Mutex<Vec<String>>>,
    conexiones: Arc<AtomicUsize>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl ServidorHttp {
    /// Levanta el servidor en un puerto efímero de la interfaz de bucle local.
    pub fn levantar<F>(manejador: F) -> Self
    where
        F: Fn(&str) -> Preparada + Send + 'static,
    {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("se puede escuchar en bucle local");
        let direccion = escucha.local_addr().expect("tiene dirección");
        let peticiones = Arc::new(Mutex::new(Vec::new()));
        let conexiones = Arc::new(AtomicUsize::new(0));
        let registro = Arc::clone(&peticiones);
        let cuenta = Arc::clone(&conexiones);
        let hilo = std::thread::spawn(move || {
            for flujo in escucha.incoming().flatten() {
                cuenta.fetch_add(1, Ordering::SeqCst);
                atender_http(&flujo, &manejador, &registro);
            }
        });
        Self {
            base: format!("http://{direccion}"),
            peticiones,
            conexiones,
            hilo: Some(hilo),
        }
    }

    /// La base de las URLs, sin barra final.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Las líneas del pedido que recibió (línea de pedido y cabeceras), en orden.
    #[must_use]
    pub fn peticiones(&self) -> Vec<String> {
        self.peticiones
            .lock()
            .map(|peticiones| peticiones.clone())
            .unwrap_or_default()
    }

    /// Cuántas conexiones aceptó.
    #[must_use]
    pub fn conexiones(&self) -> usize {
        self.conexiones.load(Ordering::SeqCst)
    }
}

impl Drop for ServidorHttp {
    fn drop(&mut self) {
        // El hilo vive mientras viva el proceso; aquí solo se suelta la referencia.
        self.hilo.take();
    }
}

fn atender_http<F>(flujo: &TcpStream, manejador: &F, registro: &Arc<Mutex<Vec<String>>>)
where
    F: Fn(&str) -> Preparada,
{
    let mut lector = BufReader::new(flujo.try_clone().expect("se puede clonar el flujo"));
    let mut linea = String::new();
    if lector.read_line(&mut linea).is_err() {
        return;
    }
    let ruta = linea.split_whitespace().nth(1).unwrap_or("/").to_owned();
    if let Ok(mut peticiones) = registro.lock() {
        peticiones.push(linea.trim_end().to_owned());
    }
    // Cabeceras hasta la línea vacía, apuntadas para poder comprobar qué viaja de verdad.
    loop {
        let mut cabecera = String::new();
        if lector.read_line(&mut cabecera).is_err() || cabecera.trim().is_empty() {
            break;
        }
        if let Ok(mut peticiones) = registro.lock() {
            peticiones.push(cabecera.trim_end().to_owned());
        }
    }
    let (estado, cabeceras, cuerpo) = manejador(&ruta);
    let mut respuesta = format!("HTTP/1.1 {estado} X\r\n");
    for (nombre, valor) in &cabeceras {
        let _ = write!(respuesta, "{nombre}: {valor}\r\n");
    }
    let _ = write!(respuesta, "Content-Length: {}\r\n", cuerpo.len());
    respuesta.push_str("Connection: close\r\n\r\n");
    respuesta.push_str(&cuerpo);
    let mut escritor = flujo.try_clone().expect("se puede clonar el flujo");
    let _ = escritor.write_all(respuesta.as_bytes());
    let _ = escritor.flush();
}

/// Un cliente HTTP de verdad, contra el servidor de arriba.
#[derive(Debug, Clone)]
pub struct ConexionTcp {
    base: String,
}

impl ConexionTcp {
    /// Un cliente contra esa base.
    #[must_use]
    pub fn nueva(base: impl Into<String>) -> Self {
        Self { base: base.into() }
    }
}

impl ConexionHttp for ConexionTcp {
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
        let destino = pedido.url.strip_prefix(&self.base).unwrap_or(&pedido.url);
        let destino = if destino.is_empty() { "/" } else { destino };
        let direccion = self
            .base
            .strip_prefix("http://")
            .unwrap_or(&self.base)
            .to_owned();
        let mut flujo = TcpStream::connect(&direccion)
            .map_err(|fallo| HttpError::Transporte(format!("no se pudo conectar: {fallo}")))?;
        let mut peticion = format!(
            "{} {destino} HTTP/1.1\r\nHost: {direccion}\r\nConnection: close\r\n",
            pedido.metodo.como_texto()
        );
        for (nombre, valor) in &pedido.cabeceras {
            let _ = write!(peticion, "{nombre}: {valor}\r\n");
        }
        peticion.push_str("\r\n");
        flujo
            .write_all(peticion.as_bytes())
            .map_err(|fallo| HttpError::Transporte(format!("no se pudo escribir: {fallo}")))?;
        flujo
            .flush()
            .map_err(|fallo| HttpError::Transporte(format!("no se pudo vaciar: {fallo}")))?;

        let mut lector = BufReader::new(flujo);
        let mut linea = String::new();
        lector
            .read_line(&mut linea)
            .map_err(|fallo| HttpError::Transporte(format!("no se pudo leer: {fallo}")))?;
        let estado: u16 = linea
            .split_whitespace()
            .nth(1)
            .and_then(|estado| estado.parse().ok())
            .ok_or_else(|| HttpError::Transporte(format!("estado ilegible: {linea}")))?;
        let mut cabeceras = Vec::new();
        let mut longitud = 0usize;
        loop {
            let mut cabecera = String::new();
            lector
                .read_line(&mut cabecera)
                .map_err(|fallo| HttpError::Transporte(format!("no se pudo leer: {fallo}")))?;
            if cabecera.trim().is_empty() {
                break;
            }
            if let Some((nombre, valor)) = cabecera.split_once(':') {
                let nombre = nombre.trim().to_owned();
                let valor = valor.trim().to_owned();
                if nombre.eq_ignore_ascii_case("content-length") {
                    longitud = valor.parse().unwrap_or(0);
                }
                cabeceras.push((nombre, valor));
            }
        }
        let mut cuerpo = vec![0u8; longitud];
        lector
            .read_exact(&mut cuerpo)
            .map_err(|fallo| HttpError::Transporte(format!("cuerpo corto: {fallo}")))?;
        Ok(RespuestaHttp {
            estado,
            cabeceras,
            cuerpo: String::from_utf8_lossy(&cuerpo).into_owned(),
        })
    }
}

/// Un servidor IMAP de bucle local: lee órdenes y contesta con lo que diga el guion.
pub struct ServidorImap {
    direccion: String,
    ordenes: Arc<Mutex<Vec<String>>>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl ServidorImap {
    /// Levanta el servidor con esa función orden → respuesta.
    pub fn levantar<F>(manejador: F) -> Self
    where
        F: Fn(&str) -> String + Send + Sync + 'static,
    {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("se puede escuchar en bucle local");
        let direccion = escucha.local_addr().expect("tiene dirección").to_string();
        let ordenes = Arc::new(Mutex::new(Vec::new()));
        let registro = Arc::clone(&ordenes);
        let manejador = Arc::new(manejador);
        let hilo = std::thread::spawn(move || {
            for flujo in escucha.incoming().flatten() {
                // Una conexión por sesión: se atiende hasta que el cliente la cierra.
                let mut lector = BufReader::new(flujo.try_clone().expect("se puede clonar"));
                let mut escritor = flujo;
                let _ = escritor.write_all(b"* OK sintetico listo\r\n");
                let mut linea = String::new();
                while lector.read_line(&mut linea).unwrap_or(0) > 0 {
                    let orden = linea.trim_end().to_owned();
                    if orden.is_empty() {
                        continue;
                    }
                    if let Ok(mut registro) = registro.lock() {
                        registro.push(orden.clone());
                    }
                    let respuesta = manejador(&orden);
                    let _ = escritor.write_all(respuesta.as_bytes());
                    let _ = escritor.flush();
                    linea.clear();
                }
            }
        });
        Self {
            direccion,
            ordenes,
            hilo: Some(hilo),
        }
    }

    /// `host:puerto` del servidor.
    #[must_use]
    pub fn direccion(&self) -> &str {
        &self.direccion
    }

    /// Las órdenes que recibió, ya sin el salto de línea.
    #[must_use]
    pub fn ordenes(&self) -> Vec<String> {
        self.ordenes
            .lock()
            .map(|ordenes| ordenes.clone())
            .unwrap_or_default()
    }
}

impl Drop for ServidorImap {
    fn drop(&mut self) {
        self.hilo.take();
    }
}

/// Un canal IMAP sobre TCP, con la sesión abierta hasta que se suelta.
pub struct CanalTcp {
    direccion: String,
    sesion: Mutex<Option<BufReader<TcpStream>>>,
}

impl CanalTcp {
    /// Un canal contra ese `host:puerto`.
    #[must_use]
    pub fn nueva(direccion: impl Into<String>) -> Self {
        Self {
            direccion: direccion.into(),
            sesion: Mutex::new(None),
        }
    }
}

impl campus_mail::imap::CanalImap for CanalTcp {
    fn mandar(&self, orden: &str) -> Result<String, campus_mail::imap::ImapError> {
        let mut guardia = self
            .sesion
            .lock()
            .map_err(|_| campus_mail::imap::ImapError::Canal("la sesión se envenenó".to_owned()))?;
        if guardia.is_none() {
            let flujo = TcpStream::connect(&self.direccion).map_err(|fallo| {
                campus_mail::imap::ImapError::Canal(format!("no se pudo conectar: {fallo}"))
            })?;
            let mut lector = BufReader::new(flujo);
            let mut saludo = String::new();
            let _ = lector.read_line(&mut saludo);
            *guardia = Some(lector);
        }
        let lector = guardia.as_mut().expect("la sesión está abierta");
        let mut escritor = lector
            .get_ref()
            .try_clone()
            .map_err(|fallo| campus_mail::imap::ImapError::Canal(fallo.to_string()))?;
        escritor
            .write_all(format!("{orden}\r\n").as_bytes())
            .and_then(|()| escritor.flush())
            .map_err(|fallo| campus_mail::imap::ImapError::Canal(fallo.to_string()))?;

        let mut respuesta = String::new();
        loop {
            let mut linea = String::new();
            let leidos = lector
                .read_line(&mut linea)
                .map_err(|fallo| campus_mail::imap::ImapError::Canal(fallo.to_string()))?;
            if leidos == 0 {
                break;
            }
            respuesta.push_str(&linea);
            // La respuesta termina en su línea etiquetada; además, si hay un literal, hay que
            // leer sus bytes para no dejarlos en el flujo.
            if let Some(longitud) = literal_al_final(&linea) {
                let mut cuerpo = vec![0u8; longitud];
                lector
                    .read_exact(&mut cuerpo)
                    .map_err(|fallo| campus_mail::imap::ImapError::Canal(fallo.to_string()))?;
                respuesta.push_str(&String::from_utf8_lossy(&cuerpo));
            }
            if linea.starts_with("a1 ") || linea.starts_with("* BYE") {
                break;
            }
        }
        Ok(respuesta)
    }
}

fn literal_al_final(linea: &str) -> Option<usize> {
    let recortada = linea.trim_end();
    let cierre = recortada.rfind('}')?;
    if recortada.as_bytes().get(cierre.wrapping_sub(1)) != Some(&b'{') {
        // Puede ser `{123}` con más cosas detrás; se busca el último `{`.
        let abre = recortada.rfind('{')?;
        return recortada[abre + 1..cierre].parse().ok();
    }
    let abre = cierre - 1;
    recortada[abre + 1..cierre].parse().ok()
}
