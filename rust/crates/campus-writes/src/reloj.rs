//! El reloj, inyectado.
//!
//! Un TTL que se lee del reloj del sistema no se puede probar sin dormir, y dormir en una prueba
//! es una prueba que a veces falla. El motor pide segundos monótonos a este trait; el oráculo hace
//! lo mismo con `time.monotonic`.

use std::sync::Mutex;
use std::time::Instant;

/// Segundos monótonos desde un origen arbitrario. Solo importan las diferencias.
pub trait Reloj: Send + Sync {
    /// Segundos transcurridos desde el origen del reloj.
    fn monotono(&self) -> f64;
}

/// El reloj del proceso: [`Instant`], que no retrocede ni cambia con el huso horario.
#[derive(Debug)]
pub struct RelojDelSistema {
    origen: Instant,
}

impl RelojDelSistema {
    /// Arranca el reloj en este instante.
    #[must_use]
    pub fn nuevo() -> Self {
        Self {
            origen: Instant::now(),
        }
    }
}

impl Default for RelojDelSistema {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Reloj for RelojDelSistema {
    fn monotono(&self) -> f64 {
        self.origen.elapsed().as_secs_f64()
    }
}

/// Un reloj que solo se mueve cuando la prueba lo mueve.
///
/// Es público porque las pruebas de integración y el arnés de paridad necesitan caducar un token
/// sin esperar cinco minutos. En un servidor real no se usa.
#[derive(Debug)]
pub struct RelojManual {
    segundos: Mutex<f64>,
}

impl RelojManual {
    /// Un reloj parado en los segundos indicados.
    #[must_use]
    pub fn en(segundos: f64) -> Self {
        Self {
            segundos: Mutex::new(segundos),
        }
    }

    /// Avanza el reloj.
    pub fn avanzar(&self, segundos: f64) {
        let mut actual = self
            .segundos
            .lock()
            .expect("el reloj manual no se envenena");
        *actual += segundos;
    }
}

impl Default for RelojManual {
    fn default() -> Self {
        Self::en(0.0)
    }
}

impl Reloj for RelojManual {
    fn monotono(&self) -> f64 {
        *self
            .segundos
            .lock()
            .expect("el reloj manual no se envenena")
    }
}
