//! El servidor TLS de las pruebas: un `127.0.0.1` de verdad, con certificados sintéticos.
//!
//! Esto es lo que permite probar el transporte **con TLS puesto** sin salir de la máquina: el
//! servidor presenta un certificado de la CA sintética de `rust/fixtures/correo/tls`, y el cliente
//! tiene que verificarlo como verificaría el de Graph. Las cuatro hojas existen para poder probar
//! los cuatro rechazos que importan:
//!
//! | Hoja | Qué demuestra |
//! | --- | --- |
//! | `servidor` | el camino bueno: cadena correcta, nombre correcto, fecha correcta |
//! | `caducado` | un certificado fuera de plazo no entra |
//! | `ajeno` | un certificado para otro nombre no entra |
//! | `intruso` | un certificado de una raíz que no se conoce no entra |
//!
//! Los ficheros son DER y van dentro del binario de pruebas con `include_bytes!`, así que la prueba
//! no depende del directorio desde el que se ejecute. Las claves privadas son de laboratorio y están
//! en el repositorio a propósito: sin ellas no hay servidor, y no protegen nada
//! (`rust/tools/correo-tls/generar-fixtures-tls.sh`).
//!
//! Lo que este servidor **no** es: no es un proveedor, no valida tokens, no tiene buzón. Es un
//! socket que contesta bytes preparados para comprobar qué manda el cliente y qué acepta.

#![allow(dead_code)]

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::Preparada;

/// La raíz sintética: lo único que el cliente de pruebas acepta además de `webpki-roots`… y, con
/// `Configuracion::de_pruebas`, lo único que acepta.
pub const CA_SINTETICA: &[u8] = include_bytes!("../../../../fixtures/correo/tls/ca.der");

/// Un par hoja+clave de laboratorio.
#[derive(Clone, Copy)]
pub struct Certificado {
    /// La hoja en DER.
    pub hoja: &'static [u8],
    /// La clave en DER (PKCS#8).
    pub clave: &'static [u8],
}

/// La hoja buena: `127.0.0.1` y `localhost`, firmada por la CA sintética, en plazo.
pub const SERVIDOR: Certificado = Certificado {
    hoja: include_bytes!("../../../../fixtures/correo/tls/servidor.der"),
    clave: include_bytes!("../../../../fixtures/correo/tls/servidor.clave.der"),
};

/// La misma dirección, la misma raíz, pero fuera de plazo (2019-2020).
pub const CADUCADO: Certificado = Certificado {
    hoja: include_bytes!("../../../../fixtures/correo/tls/caducado.der"),
    clave: include_bytes!("../../../../fixtures/correo/tls/caducado.clave.der"),
};

/// La misma raíz y en plazo, pero el certificado dice `otro.test`.
pub const AJENO: Certificado = Certificado {
    hoja: include_bytes!("../../../../fixtures/correo/tls/ajeno.der"),
    clave: include_bytes!("../../../../fixtures/correo/tls/ajeno.clave.der"),
};

/// La dirección buena, pero firmada por una raíz que el cliente no conoce.
pub const INTRUSO: Certificado = Certificado {
    hoja: include_bytes!("../../../../fixtures/correo/tls/intruso.der"),
    clave: include_bytes!("../../../../fixtures/correo/tls/intruso.clave.der"),
};

/// Un pedido tal como llegó al servidor.
#[derive(Debug, Clone)]
pub struct Peticion {
    /// La línea de pedido entera (`GET /ruta?consulta HTTP/1.1`).
    pub linea: String,
    /// Las cabeceras, en orden.
    pub cabeceras: Vec<(String, String)>,
    /// El cuerpo, si lo hubo.
    pub cuerpo: String,
}

impl Peticion {
    /// La ruta con su consulta.
    #[must_use]
    pub fn ruta(&self) -> &str {
        self.linea.split(' ').nth(1).unwrap_or_default()
    }

    /// Una cabecera, sin distinguir mayúsculas.
    #[must_use]
    pub fn cabecera(&self, nombre: &str) -> Option<&str> {
        let buscado = nombre.to_ascii_lowercase();
        self.cabeceras
            .iter()
            .find(|(clave, _)| clave.to_ascii_lowercase() == buscado)
            .map(|(_, valor)| valor.as_str())
    }
}

/// El servidor TLS de bucle local.
pub struct ServidorTls {
    base: String,
    peticiones: Arc<Mutex<Vec<Peticion>>>,
    fallos: Arc<AtomicUsize>,
}

impl ServidorTls {
    /// Levanta el servidor en un puerto efímero con esa hoja y ese manejador.
    ///
    /// El manejador recibe el pedido y devuelve estado, cabeceras y cuerpo. Se ejecuta en un hilo
    /// por conexión, así que el estado compartido va por `Arc<Mutex<_>>` dentro de la prueba.
    pub fn levantar<F>(certificado: Certificado, manejador: F) -> Self
    where
        F: Fn(&Peticion) -> Preparada + Send + Sync + 'static,
    {
        let cadena = vec![CertificateDer::from(certificado.hoja.to_vec())];
        let clave = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(certificado.clave.to_vec()));
        // El proveedor se dice aquí y no se busca: es `ring`, el mismo que lleva `reqwest` en este
        // workspace, y una prueba no debe depender del proveedor por defecto del proceso.
        let config = rustls::ServerConfig::builder_with_provider(proveedor())
            .with_safe_default_protocol_versions()
            .expect("las versiones de TLS del proveedor valen")
            .with_no_client_auth()
            .with_single_cert(cadena, clave)
            .expect("el certificado de laboratorio vale como hoja");
        let config = Arc::new(config);

        let escucha = TcpListener::bind("127.0.0.1:0").expect("se puede escuchar en bucle local");
        let direccion = escucha.local_addr().expect("tiene dirección");
        let peticiones = Arc::new(Mutex::new(Vec::new()));
        let fallos = Arc::new(AtomicUsize::new(0));
        let registro = Arc::clone(&peticiones);
        let cuenta = Arc::clone(&fallos);
        let manejador = Arc::new(manejador);
        std::thread::spawn(move || {
            for flujo in escucha.incoming().flatten() {
                let config = Arc::clone(&config);
                let registro = Arc::clone(&registro);
                let cuenta = Arc::clone(&cuenta);
                let manejador = Arc::clone(&manejador);
                std::thread::spawn(move || {
                    atender(flujo, &config, &manejador, &registro, &cuenta);
                });
            }
        });
        Self {
            base: format!("https://{direccion}"),
            peticiones,
            fallos,
        }
    }

    /// La base de las URLs, sin barra final (`https://127.0.0.1:PUERTO`).
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// La base con la versión de Graph, que es lo que espera el adaptador.
    #[must_use]
    pub fn base_graph(&self) -> String {
        format!("{}/v1.0", self.base)
    }

    /// Los pedidos que llegaron, en orden.
    #[must_use]
    pub fn peticiones(&self) -> Vec<Peticion> {
        self.peticiones
            .lock()
            .map(|guardia| guardia.clone())
            .unwrap_or_default()
    }

    /// Cuántos apretones de manos fallaron. Es la prueba de que el cliente rechazó el certificado
    /// **antes** de mandar nada.
    #[must_use]
    pub fn fallos_de_tls(&self) -> usize {
        self.fallos.load(Ordering::SeqCst)
    }
}

/// El proveedor criptográfico del servidor de pruebas.
///
/// Es `ring`, el mismo que arrastra `reqwest` en este workspace: un servidor de pruebas no debe
/// depender del proveedor por defecto del proceso ni del de otro crate. La función de `rustls` que
/// lo devuelve está marcada como obsoleta «porque no trae algoritmos post-cuánticos»; para un
/// socket de `127.0.0.1` que dura milisegundos eso no cambia nada, y usar el proveedor que sí trae
/// el cliente sería cambiar la prueba por la moda.
#[allow(deprecated)]
fn proveedor() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn atender<F>(
    flujo: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    manejador: &Arc<F>,
    registro: &Arc<Mutex<Vec<Peticion>>>,
    fallos: &Arc<AtomicUsize>,
) where
    F: Fn(&Peticion) -> Preparada + Send + Sync + 'static,
{
    let Ok(conexion) = rustls::ServerConnection::new(Arc::clone(config)) else {
        fallos.fetch_add(1, Ordering::SeqCst);
        return;
    };
    let mut flujo = rustls::StreamOwned::new(conexion, flujo);
    let Some(peticion) = leer_peticion(&mut flujo) else {
        // Sin pedido legible, lo que hubo fue un apretón de manos que no terminó: el cliente
        // verificó el certificado y dijo que no. Se cuenta y no se contesta nada.
        fallos.fetch_add(1, Ordering::SeqCst);
        return;
    };
    if let Ok(mut guardia) = registro.lock() {
        guardia.push(peticion.clone());
    }
    let (estado, cabeceras, cuerpo) = manejador(&peticion);
    let mut salida = format!("HTTP/1.1 {estado} {}\r\n", motivo(estado));
    for (nombre, valor) in cabeceras {
        let _ = write!(salida, "{nombre}: {valor}\r\n");
    }
    let _ = write!(
        salida,
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        cuerpo.len()
    );
    let _ = flujo.write_all(salida.as_bytes());
    let _ = flujo.write_all(cuerpo.as_bytes());
    let _ = flujo.flush();
}

fn motivo(estado: u16) -> &'static str {
    match estado {
        200 => "OK",
        302 | 301 | 307 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Estado",
    }
}

/// Lee un pedido HTTP/1.1 del flujo TLS: cabeza y cuerpo por `Content-Length`.
fn leer_peticion(flujo: &mut impl Read) -> Option<Peticion> {
    let mut datos = Vec::new();
    let mut trozo = [0u8; 4096];
    let fin = loop {
        if let Some(posicion) = buscar(&datos, b"\r\n\r\n") {
            break posicion + 4;
        }
        let leidos = flujo.read(&mut trozo).ok()?;
        if leidos == 0 {
            return None;
        }
        datos.extend_from_slice(&trozo[..leidos]);
        if datos.len() > 256 * 1024 {
            return None;
        }
    };
    let cabeza = String::from_utf8_lossy(&datos[..fin]).into_owned();
    let mut lineas = cabeza.split("\r\n");
    let linea = lineas.next()?.to_owned();
    if !linea.starts_with("GET ") && !linea.starts_with("POST ") && !linea.starts_with("PATCH ") {
        return None;
    }
    let mut cabeceras = Vec::new();
    for cabecera in lineas {
        if cabecera.is_empty() {
            continue;
        }
        let (nombre, valor) = cabecera.split_once(':')?;
        cabeceras.push((nombre.trim().to_owned(), valor.trim().to_owned()));
    }
    let largo: usize = cabeceras
        .iter()
        .find(|(nombre, _)| nombre.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, valor)| valor.parse().ok())
        .unwrap_or(0);
    let mut cuerpo = datos[fin..].to_vec();
    while cuerpo.len() < largo {
        let leidos = flujo.read(&mut trozo).ok()?;
        if leidos == 0 {
            break;
        }
        cuerpo.extend_from_slice(&trozo[..leidos]);
    }
    Some(Peticion {
        linea,
        cabeceras,
        cuerpo: String::from_utf8_lossy(&cuerpo).into_owned(),
    })
}

fn buscar(pajar: &[u8], aguja: &[u8]) -> Option<usize> {
    pajar
        .windows(aguja.len())
        .position(|ventana| ventana == aguja)
}
