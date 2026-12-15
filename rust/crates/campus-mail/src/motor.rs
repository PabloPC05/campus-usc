//! La costura del motor: siete operaciones, solo lectura por defecto y escrituras tras aprobación.
//!
//! El motor **no hace OAuth**. Recibe un token de acceso ya conseguido por la interfaz —que es la
//! que tiene el llavero, el PKCE y el consentimiento— y devuelve datos que cumplen
//! [`crate::contrato`]. Esa separación es lo que hace que el motor sea portable y que un token no
//! circule por las herramientas.
//!
//! Dos reglas que este trait deja escritas y que ningún adaptador puede saltarse:
//!
//! 1. **Lectura por defecto.** [`MotorCorreo::lectura_disponible`] dice si el motor puede leer, y
//!    el estado del módulo lo publica tal cual. Un adaptador sin permiso no devuelve datos: falla.
//! 2. **Escritura solo con aprobación humana.** [`AprobacionHumana`] es un permiso de un solo uso
//!    que la interfaz emite después de enseñar qué se va a hacer. Sin él no hay borrador ni envío,
//!    ni siquiera contra un buzón sintético.
//!
//! Sobre esa aprobación, dos cosas dichas enteras, porque es fácil leer de más:
//!
//! * **La aprobación no es una barrera criptográfica.** [`AprobacionHumana::emitir`] es público y
//!   acepta cualquier acción: acredita que alguien pasó por el camino de la interfaz, no que una
//!   persona distinta del proceso lo aprobara. Quien pueda ejecutar código en este proceso puede
//!   fabricarse una. La barrera de verdad, hoy, es que no hay transporte real; cuando lo haya, la
//!   aprobación tendrá que venir de fuera del proceso (una ventana, una terminal con confirmación).
//! * **El resultado no lleva un campo «simulado».** Las claves de raíz del contrato están cerradas
//!   (`mensaje` y `enviado` para [`Operacion::Enviar`], `borrador` y `guardado_sin_enviar` para
//!   [`Operacion::Borrador`]), y añadir una clave rompería la paridad con el oráculo. Lo que
//!   distingue una escritura simulada de una real es **qué motor la atendió**, no un campo de la
//!   respuesta.

use serde_json::Value;

use crate::contrato::{Operacion, validar_respuesta};

/// Por qué no se pudo contestar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MotorError {
    /// No hay motor: el adaptador no está construido o no tiene su costura.
    #[error("no hay motor de correo")]
    SinMotor,
    /// El motor no tiene permiso para esa operación.
    #[error("el motor no tiene permiso para {operacion}")]
    SinPermiso {
        /// La operación que se pidió.
        operacion: Operacion,
    },
    /// El motor no puede con más.
    #[error("el motor no puede con más: {motivo}")]
    Limite {
        /// Qué tope se alcanzó.
        motivo: String,
    },
    /// El proveedor pide esperar.
    #[error("el proveedor pide esperar {segundos} s")]
    Throttled {
        /// Segundos que pide esperar el proveedor.
        segundos: u64,
    },
    /// El mensaje, la carpeta o el adjunto no está.
    #[error("no existe {que}")]
    NoExiste {
        /// Qué falta.
        que: String,
    },
    /// Faltó la aprobación humana para una escritura.
    #[error("una escritura necesita aprobación humana: {motivo}")]
    SinAprobacion {
        /// Por qué no vale la aprobación.
        motivo: String,
    },
    /// El proveedor contestó algo que el contrato no tiene cómo nombrar.
    #[error("el proveedor contestó {estado}")]
    Proveedor {
        /// El estado HTTP que devolvió.
        estado: u16,
    },
    /// El dato que devolvió el proveedor no cumple el contrato.
    #[error("la respuesta del motor no cumple el contrato: {0}")]
    Contrato(String),
}

impl MotorError {
    /// El código del contrato equivalente, para que la interfaz no invente uno.
    #[must_use]
    pub fn codigo(&self) -> crate::contrato::CodigoError {
        use crate::contrato::CodigoError;
        match self {
            Self::SinMotor => CodigoError::SinMotor,
            Self::SinPermiso { .. } => CodigoError::SinPermiso,
            Self::Limite { .. } => CodigoError::Limite,
            Self::Throttled { .. } => CodigoError::Throttled,
            Self::NoExiste { .. } => CodigoError::NoExiste,
            Self::SinAprobacion { .. } | Self::Contrato(_) | Self::Proveedor { .. } => {
                CodigoError::ContenidoInvalido
            }
        }
    }
}

/// La aprobación humana de una escritura: se emite al enseñar qué se hará y se gasta una vez.
///
/// No es un token que viaje por el cable: es un valor en memoria que la interfaz crea después de
/// que la persona lo haya visto. Se compara por el nombre de la acción, de forma que la aprobación
/// de «guardar borrador» no sirve para «enviar».
#[derive(Debug)]
pub struct AprobacionHumana {
    accion: &'static str,
    consumida: std::sync::atomic::AtomicBool,
}

/// La acción de guardar un borrador.
pub const ACCION_GUARDAR_BORRADOR: &str = "correo.guardar_borrador";
/// La acción de enviar un borrador ya guardado.
pub const ACCION_ENVIAR: &str = "correo.enviar";

impl AprobacionHumana {
    /// Una aprobación para esa acción, recién emitida.
    #[must_use]
    pub fn emitir(accion: &'static str) -> Self {
        Self {
            accion,
            consumida: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// La acción aprobada.
    #[must_use]
    pub fn accion(&self) -> &'static str {
        self.accion
    }

    /// Gasta la aprobación si es para esa acción y no se había gastado.
    ///
    /// # Errors
    ///
    /// [`MotorError::SinAprobacion`] si la aprobación es de otra acción o ya se usó: un envío
    /// duplicado es exactamente lo que este tipo existe para impedir.
    pub fn consumir(&self, accion: &'static str) -> Result<(), MotorError> {
        if self.accion != accion {
            return Err(MotorError::SinAprobacion {
                motivo: format!("la aprobación es para {}, no para {accion}", self.accion),
            });
        }
        if self
            .consumida
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(MotorError::SinAprobacion {
                motivo: "la aprobación ya se gastó: se emite una nueva".to_owned(),
            });
        }
        Ok(())
    }
}

/// Lo que la interfaz le puede pedir a un motor de correo.
///
/// Es síncrona a propósito, como [`campus_auth::TransporteCampus`]: el adaptador que tenga E/S
/// envuelve su propio runtime y esta costura no cambia.
pub trait MotorCorreo: Send + Sync {
    /// Las carpetas de la cuenta, con alias estables.
    ///
    /// # Errors
    ///
    /// Lo que diga el adaptador; el resultado se valida contra el contrato.
    fn carpetas(&self, cuenta: &str) -> Result<Value, MotorError>;

    /// Una página de la búsqueda.
    ///
    /// # Errors
    ///
    /// [`MotorError::Contrato`] si el adaptador devolvió algo que no cumple el contrato.
    fn buscar(&self, solicitud: &Value) -> Result<Value, MotorError>;

    /// Un mensaje con su cuerpo, ya saneado y marcado como no confiable.
    ///
    /// # Errors
    ///
    /// [`MotorError::NoExiste`] si el `id` no está.
    fn leer(&self, solicitud: &Value) -> Result<Value, MotorError>;

    /// El hilo de un mensaje.
    ///
    /// # Errors
    ///
    /// [`MotorError::NoExiste`] si el `id` no está.
    fn hilo(&self, solicitud: &Value) -> Result<Value, MotorError>;

    /// Un adjunto, solo cuando se pide explícitamente.
    ///
    /// # Errors
    ///
    /// [`MotorError::NoExiste`] si el índice no está.
    fn adjunto(&self, solicitud: &Value) -> Result<Value, MotorError>;

    /// Guarda un borrador. **Solo con aprobación humana**, y simulado por defecto.
    ///
    /// # Errors
    ///
    /// [`MotorError::SinAprobacion`] sin aprobación; [`MotorError::SinPermiso`] si el motor es de
    /// solo lectura.
    fn borrador(
        &self,
        solicitud: &Value,
        aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError>;

    /// Envía un borrador ya guardado. **Solo con aprobación humana**, y simulado por defecto.
    ///
    /// # Errors
    ///
    /// [`MotorError::SinAprobacion`] sin aprobación; [`MotorError::SinPermiso`] si el motor es de
    /// solo lectura.
    fn enviar(&self, solicitud: &Value, aprobacion: &AprobacionHumana)
    -> Result<Value, MotorError>;

    /// Si el motor puede leer. Es lo que el estado del módulo publica, sin adornos.
    fn lectura_disponible(&self) -> bool;

    /// Si el motor puede escribir, y solo con aprobación. Por defecto, no.
    fn escritura_disponible(&self) -> bool {
        false
    }
}

/// Ejecuta una operación contra un motor y comprueba el contrato de la respuesta.
///
/// Es el único camino que la interfaz debería usar: un adaptador que se salte esto no puede
/// llamarse conforme. Las escrituras no entran aquí a propósito —necesitan una
/// [`AprobacionHumana`] que no se puede fabricar por nombre de operación—.
///
/// # Errors
///
/// Lo que devuelva el motor, más [`MotorError::Contrato`] si la respuesta no cumple el contrato.
pub fn ejecutar_lectura(
    motor: &dyn MotorCorreo,
    operacion: Operacion,
    solicitud: &Value,
) -> Result<Value, MotorError> {
    if !motor.lectura_disponible() {
        return Err(MotorError::SinPermiso { operacion });
    }
    let respuesta = match operacion {
        Operacion::Carpetas => {
            let cuenta = solicitud
                .get("cuenta")
                .and_then(Value::as_str)
                .unwrap_or_default();
            motor.carpetas(cuenta)
        }
        Operacion::Buscar => motor.buscar(solicitud),
        Operacion::Leer => motor.leer(solicitud),
        Operacion::Hilo => motor.hilo(solicitud),
        Operacion::Adjunto => motor.adjunto(solicitud),
        Operacion::Borrador | Operacion::Enviar => {
            return Err(MotorError::SinAprobacion {
                motivo: "guardar y enviar necesitan una aprobación humana explícita".to_owned(),
            });
        }
    }?;
    validar_respuesta(operacion, &respuesta)
        .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
    Ok(respuesta)
}
