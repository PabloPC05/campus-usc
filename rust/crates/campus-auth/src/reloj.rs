//! El reloj, inyectable.
//!
//! Todo lo que este crate escribe en disco lleva una marca de tiempo —cuándo se guardó una
//! credencial, cuándo cambió la generación, hasta cuándo vale una sesión— y comparar esas marcas
//! es parte del contrato: «el archivo privado es más nuevo que el llavero», «la sesión caducó».
//! Por eso el reloj se inyecta: una prueba no puede depender de que pasen dos segundos de verdad,
//! y una máquina con el reloj mal puesto tiene que poder reproducirse.
//!
//! La unidad es la del oráculo Python: segundos desde la época con decimales (`time.time()`), que
//! es lo que hay en `credenciales.json` desde #34. Cambiarla rompería la lectura de los archivos
//! que ya existen.

use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::{SystemTime, UNIX_EPOCH};

/// De dónde sale «ahora».
pub trait Reloj: Send + Sync {
    /// Segundos desde la época, con decimales.
    fn ahora(&self) -> f64;
}

/// El reloj del sistema.
#[derive(Debug, Clone, Copy, Default)]
pub struct RelojSistema;

impl Reloj for RelojSistema {
    fn ahora(&self) -> f64 {
        segundos_de(SystemTime::now())
    }
}

/// Un instante como segundos desde la época, con la unidad del oráculo.
///
/// Los segundos desde 1970 no llegan a 2^53 en ninguna fecha razonable, así que el `f64` los
/// representa exactos; el lint avisa de una pérdida que aquí no puede ocurrir.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn segundos_de(instante: SystemTime) -> f64 {
    instante
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |transcurrido| {
            transcurrido.as_secs() as f64 + f64::from(transcurrido.subsec_nanos()) / 1_000_000_000.0
        })
}

/// Un reloj que solo se mueve cuando se le dice, para las pruebas.
#[derive(Debug)]
pub struct RelojFijo {
    segundos: Mutex<f64>,
}

impl RelojFijo {
    /// Un reloj parado en `segundos` desde la época.
    #[must_use]
    pub fn en(segundos: f64) -> Self {
        Self {
            segundos: Mutex::new(segundos),
        }
    }

    /// Adelanta el reloj `segundos` (nunca hacia atrás: eso no es un reloj, es un error).
    pub fn avanzar(&self, segundos: f64) {
        let mut actual = self.segundos.lock().unwrap_or_else(PoisonError::into_inner);
        *actual += segundos.max(0.0);
    }
}

impl Reloj for RelojFijo {
    fn ahora(&self) -> f64 {
        *self.segundos.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
