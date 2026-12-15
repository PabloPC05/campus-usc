//! Entropía para acuñar tokens.
//!
//! Un token de confirmación tiene que ser impredecible: es lo único que separa «el usuario aprobó
//! esto» de «el modelo se inventó un token». Se pide al sistema operativo y se inyecta para que
//! las pruebas sean deterministas.

use std::sync::Mutex;

use crate::error::ErrorEscritura;

/// Bytes aleatorios del sistema.
pub trait FuenteAzar: Send + Sync {
    /// Rellena el destino entero o falla.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Azar`] si el sistema operativo no puede dar entropía.
    fn rellenar(&self, destino: &mut [u8]) -> Result<(), ErrorEscritura>;
}

/// La fuente real: `getrandom`, que en macOS es `getentropy`, en Windows `BCryptGenRandom` y en
/// Linux `getrandom(2)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct AzarDelSistema;

impl FuenteAzar for AzarDelSistema {
    fn rellenar(&self, destino: &mut [u8]) -> Result<(), ErrorEscritura> {
        getrandom::fill(destino).map_err(|error| ErrorEscritura::Azar(error.to_string()))
    }
}

/// Una fuente que repite los bytes que le den, en orden.
///
/// Público para pruebas: así un token es predecible y el test compara el texto exacto. Un servidor
/// real nunca debe usar esto, y por eso no hay ninguna ruta que lo haga sin nombrarlo.
#[derive(Debug)]
pub struct AzarFijo {
    bytes: Vec<u8>,
    posicion: Mutex<usize>,
}

impl AzarFijo {
    /// Una fuente que devuelve `bytes` una y otra vez, en ciclo.
    #[must_use]
    pub fn con(bytes: Vec<u8>) -> Self {
        assert!(!bytes.is_empty(), "hace falta al menos un byte de azar");
        Self {
            bytes,
            posicion: Mutex::new(0),
        }
    }
}

impl FuenteAzar for AzarFijo {
    fn rellenar(&self, destino: &mut [u8]) -> Result<(), ErrorEscritura> {
        let mut posicion = self
            .posicion
            .lock()
            .expect("la fuente de azar no se envenena");
        for byte in destino.iter_mut() {
            *byte = self.bytes[*posicion % self.bytes.len()];
            *posicion += 1;
        }
        Ok(())
    }
}
