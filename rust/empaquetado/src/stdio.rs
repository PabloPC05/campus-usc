//! El cliente mínimo de stdio que usa el verificador.
//!
//! No habla MCP «de verdad»: habla lo justo para comprobar que el binario empaquetado se comporta
//! como el piloto —saluda, negocia la revisión, lista sus herramientas, contesta una llamada y sale
//! con 0 al cerrarle la entrada— y para ver que stdout no lleva una sola línea que no sea JSON-RPC.
//!
//! Cada lectura tiene límite de tiempo: si el binario se cuelga, la verificación falla y mata el
//! proceso en vez de esperar a que GitHub Actions agote los 25 minutos del trabajo.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Lo que llega del hilo lector.
enum Linea {
    Texto(String),
    Fin,
    Rotura(String),
}

/// Una sesión contra un servidor MCP arrancado por stdio.
#[derive(Debug)]
pub(crate) struct Sesion {
    binario: PathBuf,
    hijo: Child,
    entrada: Option<ChildStdin>,
    lineas: Receiver<Linea>,
    leidas: Vec<String>,
}

impl Sesion {
    /// Arranca el binario con el entorno dado y empieza a leer su stdout en otro hilo.
    ///
    /// # Errors
    ///
    /// Si el binario no se puede ejecutar.
    pub(crate) fn arrancar(binario: &Path, entorno: &[(String, String)]) -> Result<Self, String> {
        let mut orden = Command::new(binario);
        for (clave, valor) in entorno {
            orden.env(clave, valor);
        }
        let mut hijo = orden
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("no se pudo ejecutar {}: {error}", binario.display()))?;
        let salida = hijo
            .stdout
            .take()
            .ok_or_else(|| "el hijo no tiene stdout".to_owned())?;
        let entrada = hijo.stdin.take();
        let (emisor, receptor) = mpsc::channel();
        thread::spawn(move || {
            let mut lector = BufReader::new(salida);
            loop {
                let mut linea = String::new();
                match lector.read_line(&mut linea) {
                    Ok(0) => {
                        let _ = emisor.send(Linea::Fin);
                        break;
                    }
                    Ok(_) => {
                        if emisor.send(Linea::Texto(linea)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = emisor.send(Linea::Rotura(error.to_string()));
                        break;
                    }
                }
            }
        });
        Ok(Self {
            binario: binario.to_path_buf(),
            hijo,
            entrada,
            lineas: receptor,
            leidas: Vec::new(),
        })
    }

    /// Las líneas crudas que ha escrito el servidor en stdout, en orden.
    #[must_use]
    pub(crate) fn leidas(&self) -> &[String] {
        &self.leidas
    }

    /// Envía una petición y devuelve su respuesta.
    ///
    /// # Errors
    ///
    /// Si el servidor no contesta a tiempo, contesta algo que no es JSON o cierra stdout.
    pub(crate) fn peticion(&mut self, valor: &Value, limite: Duration) -> Result<Value, String> {
        self.enviar(valor)?;
        let crudo = self.siguiente(limite)?;
        serde_json::from_str(&crudo).map_err(|error| {
            format!(
                "{} escribió en stdout algo que no es JSON ({error}): {crudo}",
                self.binario.display()
            )
        })
    }

    /// Envía una notificación (sin `id`, sin respuesta).
    ///
    /// # Errors
    ///
    /// Si la entrada ya está cerrada o el hijo no la acepta.
    pub(crate) fn notificar(&mut self, valor: &Value) -> Result<(), String> {
        self.enviar(valor)
    }

    fn enviar(&mut self, valor: &Value) -> Result<(), String> {
        let entrada = self
            .entrada
            .as_mut()
            .ok_or_else(|| "la entrada de la sesión ya está cerrada".to_owned())?;
        let mut texto = serde_json::to_string(valor)
            .map_err(|error| format!("no se pudo serializar la petición: {error}"))?;
        texto.push('\n');
        entrada
            .write_all(texto.as_bytes())
            .and_then(|()| entrada.flush())
            .map_err(|error| format!("no se pudo escribir en el servidor: {error}"))
    }

    fn siguiente(&mut self, limite: Duration) -> Result<String, String> {
        match self.lineas.recv_timeout(limite) {
            Ok(Linea::Texto(linea)) => {
                let limpia = linea.trim_end().to_owned();
                self.leidas.push(limpia.clone());
                Ok(limpia)
            }
            Ok(Linea::Fin) => Err(format!(
                "{} cerró stdout antes de contestar",
                self.binario.display()
            )),
            Ok(Linea::Rotura(error)) => Err(format!("error leyendo stdout: {error}")),
            Err(RecvTimeoutError::Timeout) => Err(format!(
                "{} no contestó en {limite:?}",
                self.binario.display()
            )),
            Err(RecvTimeoutError::Disconnected) => {
                Err("el hilo lector terminó sin dejar línea".to_owned())
            }
        }
    }

    /// Cierra la entrada del servidor, que es lo que hace un cliente al terminar.
    pub(crate) fn cerrar_entrada(&mut self) {
        self.entrada = None;
    }

    /// Espera a que el proceso termine, con límite.
    ///
    /// # Errors
    ///
    /// Si no termina a tiempo (y entonces se le mata) o si `wait` falla.
    pub(crate) fn esperar(&mut self, limite: Duration) -> Result<ExitStatus, String> {
        let arranque = Instant::now();
        loop {
            match self.hijo.try_wait() {
                Ok(Some(estado)) => return Ok(estado),
                Ok(None) => {
                    if arranque.elapsed() >= limite {
                        let _ = self.hijo.kill();
                        let _ = self.hijo.wait();
                        return Err(format!(
                            "{} no terminó en {limite:?} al cerrarle la entrada",
                            self.binario.display()
                        ));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(format!("no se pudo esperar al hijo: {error}")),
            }
        }
    }
}

impl Drop for Sesion {
    fn drop(&mut self) {
        self.entrada = None;
        if matches!(self.hijo.try_wait(), Ok(None)) {
            let _ = self.hijo.kill();
            let _ = self.hijo.wait();
        }
    }
}
