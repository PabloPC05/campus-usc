//! El adaptador síncrono: [`TransporteCampus`] encima del cliente `reqwest`.
//!
//! La costura es síncrona y no se toca (ver [`crate::TransporteCampus`]). Para cumplirla sin
//! arrastrar un runtime al dominio, el cliente async vive en un hilo propio con un runtime de un
//! solo hilo, y cada llamada síncrona manda un trabajo y espera la respuesta. Consecuencias, todas
//! buscadas:
//!
//! - **No hay `block_on` dentro de `tokio`**: llamar a este transporte desde una tarea `tokio`
//!   funciona, no revienta con «cannot start a runtime from within a runtime».
//! - **Un hilo, una petición a la vez**: Moodle atiende una petición por sesión a la vez, así que
//!   serializar aquí no cuesta nada que el Campus no costara ya.
//! - **Sin keepalive artificial**: el hilo duerme en `recv` hasta que hay trabajo. No hay latidos,
//!   ni temporizadores, ni una conexión que se mantenga despierta a propósito.
//!
//! Para quien ya está en `async` —el servidor MCP— el camino bueno es [`super::ClienteHttp`],
//! que no bloquea. Este tipo existe para que el trait congelado siga sirviendo.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::cliente::ClienteHttp;
use crate::{Identidad, TransporteCampus, TransporteError};

/// Un trabajo para el hilo del runtime, con su buzón de vuelta.
enum Trabajo {
    /// Pedir la identidad de la cuenta.
    Identidad(Sender<Result<Identidad, TransporteError>>),
    /// El `status()` del oráculo.
    Estado {
        refrescar: bool,
        respuesta: Sender<Result<Value, TransporteError>>,
    },
    /// Invocar una función webservice.
    Invocar {
        funcion: String,
        argumentos: Value,
        respuesta: Sender<Result<Value, TransporteError>>,
    },
    /// Descargar los bytes de un fichero.
    Descargar {
        url: String,
        max_bytes: usize,
        respuesta: Sender<Result<super::cliente::BytesDescargados, TransporteError>>,
    },
}

/// El transporte HTTP con la cara síncrona que espera el dominio.
pub struct TransporteHttp {
    cliente: Arc<ClienteHttp>,
    trabajos: Mutex<Option<Sender<Trabajo>>>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for TransporteHttp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransporteHttp")
            .field("cliente", &self.cliente)
            .finish_non_exhaustive()
    }
}

impl TransporteHttp {
    /// Envuelve un cliente ya construido en un hilo con su runtime.
    ///
    /// # Errors
    ///
    /// [`TransporteError::Configuracion`] si no se puede crear el hilo o el runtime; en un sistema
    /// con hilos eso no pasa, pero prometerlo sin comprobarlo sería mentir.
    pub fn nuevo(cliente: Arc<ClienteHttp>) -> Result<Self, TransporteError> {
        let (envio, recepcion) = std::sync::mpsc::channel::<Trabajo>();
        let en_el_hilo = Arc::clone(&cliente);
        let hilo = std::thread::Builder::new()
            .name("campus-http".to_owned())
            .spawn(move || atender(&en_el_hilo, &recepcion))
            .map_err(|error| {
                TransporteError::Configuracion(format!("no se pudo crear el hilo: {error}"))
            })?;
        Ok(Self {
            cliente,
            trabajos: Mutex::new(Some(envio)),
            hilo: Some(hilo),
        })
    }

    /// El cliente async que hay debajo, para quien prefiera no bloquear.
    #[must_use]
    pub fn cliente(&self) -> &Arc<ClienteHttp> {
        &self.cliente
    }

    fn enviar(&self, trabajo: Trabajo) -> Result<(), TransporteError> {
        let guardia = self.trabajos.lock().map_err(|_| {
            TransporteError::Configuracion("el canal del transporte está envenenado".to_owned())
        })?;
        match guardia.as_ref() {
            Some(envio) => envio.send(trabajo).map_err(|_| {
                TransporteError::Configuracion("el hilo del transporte ya no atiende".to_owned())
            }),
            None => Err(TransporteError::Configuracion(
                "el transporte ya se cerró".to_owned(),
            )),
        }
    }
}

impl TransporteCampus for TransporteHttp {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let (envio, recepcion) = std::sync::mpsc::channel();
        self.enviar(Trabajo::Identidad(envio))?;
        recibir(&recepcion)
    }

    fn metodo(&self) -> crate::MetodoAcceso {
        match self.cliente.metodo() {
            Ok(crate::credencial::Modo::Sesion) => crate::MetodoAcceso::SesionHttp,
            _ => crate::MetodoAcceso::WebserviceRest,
        }
    }

    fn estado(&self, refrescar: bool) -> Result<Value, TransporteError> {
        let (envio, recepcion) = std::sync::mpsc::channel();
        self.enviar(Trabajo::Estado {
            refrescar,
            respuesta: envio,
        })?;
        recibir(&recepcion)
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        let (envio, recepcion) = std::sync::mpsc::channel();
        self.enviar(Trabajo::Invocar {
            funcion: funcion.to_owned(),
            argumentos: argumentos.clone(),
            respuesta: envio,
        })?;
        recibir(&recepcion)
    }

    fn descargar(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<super::cliente::BytesDescargados, TransporteError> {
        let (envio, recepcion) = std::sync::mpsc::channel();
        self.enviar(Trabajo::Descargar {
            url: url.to_owned(),
            max_bytes,
            respuesta: envio,
        })?;
        match recepcion.recv() {
            Ok(resultado) => resultado,
            Err(_) => Err(TransporteError::Configuracion(
                "el hilo del transporte no devolvió nada".to_owned(),
            )),
        }
    }
}

impl Drop for TransporteHttp {
    fn drop(&mut self) {
        // Cerrar el canal hace que el hilo termine su `recv` y salga del bucle; sin este paso el
        // hilo seguiría vivo hasta que el proceso acabara.
        if let Ok(mut guardia) = self.trabajos.lock() {
            guardia.take();
        }
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

fn recibir<T>(recepcion: &Receiver<Result<T, TransporteError>>) -> Result<T, TransporteError> {
    match recepcion.recv() {
        Ok(resultado) => resultado,
        Err(_) => Err(TransporteError::Configuracion(
            "el hilo del transporte no devolvió nada".to_owned(),
        )),
    }
}

/// El bucle del hilo: un runtime de un solo hilo que atiende trabajos hasta que se cierra el canal.
fn atender(cliente: &ClienteHttp, recepcion: &Receiver<Trabajo>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        // Sin runtime no se puede atender: se cierra el canal para que las llamadas fallen con un
        // mensaje claro en vez de esperar para siempre.
        return;
    };
    while let Ok(trabajo) = recepcion.recv() {
        match trabajo {
            Trabajo::Identidad(respuesta) => {
                let _ = respuesta.send(runtime.block_on(cliente.identidad()));
            }
            Trabajo::Estado {
                refrescar,
                respuesta,
            } => {
                let _ = respuesta.send(runtime.block_on(cliente.estado(refrescar)));
            }
            Trabajo::Invocar {
                funcion,
                argumentos,
                respuesta,
            } => {
                let resultado = runtime.block_on(cliente.invocar(&funcion, &argumentos));
                let _ = respuesta.send(resultado);
            }
            Trabajo::Descargar {
                url,
                max_bytes,
                respuesta,
            } => {
                let resultado = runtime.block_on(cliente.descargar(&url, max_bytes));
                let _ = respuesta.send(resultado);
            }
        }
    }
}
