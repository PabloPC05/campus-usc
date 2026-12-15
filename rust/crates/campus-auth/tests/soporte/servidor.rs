//! Un Moodle ficticio en `127.0.0.1`, con guion y sin red de verdad.
//!
//! Es el mismo enfoque que el Moodle sintético del arnés de la fase 0: un servidor HTTP local que
//! contesta lo que dice un guion. Aquí no hay TLS, ni host, ni certificado: es `http` en bucle
//! local a propósito, y el transporte solo lo acepta porque la prueba le pasa
//! [`campus_auth::http::PoliticaDestinos::bucle_local_de_pruebas`].
//!
//! Lo que sabe hacer, que es lo que las pruebas necesitan:
//!
//! - contestar en orden, una respuesta por petición, y decir `Connection: close` para que cada
//!   petición abra su conexión (así el guion es determinista);
//! - contestar sin `Content-Length` (cuerpo hasta cerrar), que es lo que ejercita la lectura por
//!   trozos con techo;
//! - apuntar cada petición recibida —método, ruta, cabeceras y cuerpo— para poder afirmar qué se
//!   pidió y en qué orden.
//!
//! No abre puertos fuera de `127.0.0.1`, no escucha en IPv6 y no hace ninguna petición saliente:
//! no hay forma de que esto hable con la USC aunque el guion lo pidiera.

#![allow(dead_code, unreachable_pub)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Una petición que el servidor recibió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peticion {
    /// El método (`POST`).
    pub metodo: String,
    /// La ruta con su consulta, tal cual llegó.
    pub objetivo: String,
    /// Las cabeceras en minúsculas.
    pub cabeceras: Vec<(String, String)>,
    /// El cuerpo, como texto.
    pub cuerpo: String,
}

impl Peticion {
    /// Una cabecera, buscada sin distinguir mayúsculas.
    #[must_use]
    pub fn cabecera(&self, nombre: &str) -> Option<&str> {
        let nombre = nombre.to_lowercase();
        self.cabeceras
            .iter()
            .find(|(clave, _)| *clave == nombre)
            .map(|(_, valor)| valor.as_str())
    }

    /// La ruta sin la consulta.
    #[must_use]
    pub fn ruta(&self) -> &str {
        self.objetivo.split('?').next().unwrap_or_default()
    }
}

/// Una respuesta del guion.
#[derive(Debug, Clone)]
pub struct Respuesta {
    /// El código de estado.
    pub estado: u16,
    /// Las cabeceras extra.
    pub cabeceras: Vec<(String, String)>,
    /// El cuerpo.
    pub cuerpo: String,
    /// Si se omite `Content-Length` y se cierra la conexión al terminar.
    pub sin_longitud: bool,
}

impl Respuesta {
    /// Un `200` con JSON.
    #[must_use]
    pub fn json(cuerpo: impl Into<String>) -> Self {
        Self {
            estado: 200,
            cabeceras: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            cuerpo: cuerpo.into(),
            sin_longitud: false,
        }
    }

    /// Un `200` con HTML.
    #[must_use]
    pub fn html(cuerpo: impl Into<String>) -> Self {
        Self {
            estado: 200,
            cabeceras: vec![(
                "Content-Type".to_owned(),
                "text/html; charset=utf-8".to_owned(),
            )],
            cuerpo: cuerpo.into(),
            sin_longitud: false,
        }
    }

    /// Un estado sin cuerpo.
    #[must_use]
    pub fn estado(estado: u16) -> Self {
        Self {
            estado,
            cabeceras: Vec::new(),
            cuerpo: String::new(),
            sin_longitud: false,
        }
    }

    /// El mismo estado, con una cabecera.
    #[must_use]
    pub fn con(mut self, nombre: &str, valor: &str) -> Self {
        self.cabeceras.push((nombre.to_owned(), valor.to_owned()));
        self
    }

    /// El mismo cuerpo, pero sin `Content-Length`: se lee hasta que se cierra la conexión.
    #[must_use]
    pub fn sin_longitud(mut self) -> Self {
        self.sin_longitud = true;
        self
    }
}

/// El servidor: un hilo escuchando en `127.0.0.1` con un guion de respuestas.
pub struct MoodleFicticio {
    puerto: u16,
    peticiones: Arc<Mutex<Vec<Peticion>>>,
    parar: Arc<AtomicBool>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl MoodleFicticio {
    /// Arranca el servidor con un guion. Cuando el guion se acaba, contesta `404`.
    ///
    /// # Panics
    ///
    /// Si el sistema no deja escuchar en `127.0.0.1`: sin eso no hay prueba posible, y fallar aquí
    /// es más claro que un `unwrap` en cada aserción.
    #[must_use]
    pub fn arrancar(guion: Vec<Respuesta>) -> Self {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("no se pudo escuchar en 127.0.0.1");
        let puerto = escucha.local_addr().expect("dirección local").port();
        let peticiones = Arc::new(Mutex::new(Vec::new()));
        let parar = Arc::new(AtomicBool::new(false));
        let guion = Arc::new(Mutex::new(guion.into_iter().collect::<Vec<_>>()));
        let registro = Arc::clone(&peticiones);
        let bandera = Arc::clone(&parar);
        let hilo = std::thread::Builder::new()
            .name("moodle-ficticio".to_owned())
            .spawn(move || {
                for conexion in escucha.incoming() {
                    if bandera.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut flujo) = conexion else {
                        continue;
                    };
                    let pedido = leer_peticion(&mut flujo);
                    let Some(pedido) = pedido else {
                        continue;
                    };
                    if let Ok(mut lista) = registro.lock() {
                        lista.push(pedido);
                    }
                    let respuesta = guion
                        .lock()
                        .ok()
                        .and_then(|mut cola| {
                            if cola.is_empty() {
                                None
                            } else {
                                Some(cola.remove(0))
                            }
                        })
                        .unwrap_or_else(|| Respuesta::estado(404));
                    let _ = escribir_respuesta(&mut flujo, &respuesta);
                }
            })
            .expect("no se pudo crear el hilo del servidor ficticio");
        Self {
            puerto,
            peticiones,
            parar,
            hilo: Some(hilo),
        }
    }

    /// La URL base con la que hay que hablarle.
    #[must_use]
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.puerto)
    }

    /// Las peticiones recibidas, en orden.
    #[must_use]
    pub fn peticiones(&self) -> Vec<Peticion> {
        self.peticiones
            .lock()
            .map(|lista| lista.clone())
            .unwrap_or_default()
    }
}

impl Drop for MoodleFicticio {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::SeqCst);
        // Desbloquear el `accept` con una conexión propia; el hilo ve la bandera y sale.
        let _ = TcpStream::connect(("127.0.0.1", self.puerto));
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

fn leer_peticion(flujo: &mut TcpStream) -> Option<Peticion> {
    let mut crudo = Vec::new();
    let mut trozo = [0u8; 4096];
    let cabeceras_fin = loop {
        let leidos = flujo.read(&mut trozo).ok()?;
        if leidos == 0 {
            break None;
        }
        crudo.extend_from_slice(&trozo[..leidos]);
        if let Some(posicion) = buscar(&crudo, b"\r\n\r\n") {
            break Some(posicion);
        }
        if crudo.len() > 1_000_000 {
            break None;
        }
    }?;
    let texto = String::from_utf8_lossy(&crudo[..cabeceras_fin]).to_string();
    let mut lineas = texto.split("\r\n");
    let mut primera = lineas.next()?.split(' ');
    let metodo = primera.next()?.to_owned();
    let objetivo = primera.next()?.to_owned();
    let mut cabeceras = Vec::new();
    for linea in lineas {
        if let Some((clave, valor)) = linea.split_once(':') {
            cabeceras.push((clave.trim().to_lowercase(), valor.trim().to_owned()));
        }
    }
    let longitud: usize = cabeceras
        .iter()
        .find(|(clave, _)| clave == "content-length")
        .and_then(|(_, valor)| valor.parse().ok())
        .unwrap_or(0);
    let inicio = cabeceras_fin + 4;
    let mut cuerpo = crudo[inicio..].to_vec();
    while cuerpo.len() < longitud {
        let leidos = flujo.read(&mut trozo).ok()?;
        if leidos == 0 {
            break;
        }
        cuerpo.extend_from_slice(&trozo[..leidos]);
    }
    Some(Peticion {
        metodo,
        objetivo,
        cabeceras,
        cuerpo: String::from_utf8_lossy(&cuerpo).to_string(),
    })
}

fn escribir_respuesta(flujo: &mut TcpStream, respuesta: &Respuesta) -> std::io::Result<()> {
    let mut cabeza = format!("HTTP/1.1 {} Ficticio\r\n", respuesta.estado);
    for (nombre, valor) in &respuesta.cabeceras {
        cabeza.push_str(nombre);
        cabeza.push_str(": ");
        cabeza.push_str(valor);
        cabeza.push_str("\r\n");
    }
    if !respuesta.sin_longitud {
        cabeza.push_str("Content-Length: ");
        cabeza.push_str(&respuesta.cuerpo.len().to_string());
        cabeza.push_str("\r\n");
    }
    cabeza.push_str("Connection: close\r\n\r\n");
    flujo.write_all(cabeza.as_bytes())?;
    flujo.write_all(respuesta.cuerpo.as_bytes())?;
    flujo.flush()
}

fn buscar(haystack: &[u8], aguja: &[u8]) -> Option<usize> {
    haystack
        .windows(aguja.len())
        .position(|ventana| ventana == aguja)
}
