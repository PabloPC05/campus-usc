//! Aleatoriedad suficiente para lo que este crate necesita: que dos valores no se repitan.
//!
//! No es criptografía y no pretende serlo. El `nonce` de una generación de sesión y el token de un
//! cerrojo tienen que ser **nuevos**, no impredecibles: de ellos solo se pide que dos llamadas no
//! devuelvan lo mismo, para que una generación capturada no vuelva a coincidir por accidente.
//!
//! `std` no trae generador aleatorio y añadir una dependencia para treinta y dos caracteres sería
//! pagar un árbol entero por nada, así que se mezcla lo único que cambia de verdad entre llamadas:
//! un contador propio, el proceso, el reloj, y la semilla con la que se construye `RandomState`
//! (que sí viene de la entropía del sistema).

use std::collections::hash_map::RandomState;
use std::fmt::Write as _;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static CONTADOR: AtomicU64 = AtomicU64::new(0);

/// Devuelve `caracteres` dígitos hexadecimales distintos en cada llamada.
pub(crate) fn hex(caracteres: usize) -> String {
    let mut salida = String::with_capacity(caracteres + 16);
    while salida.len() < caracteres {
        let contador = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(contador);
        hasher.write_u32(std::process::id());
        if let Ok(transcurrido) = SystemTime::now().duration_since(UNIX_EPOCH) {
            hasher.write_u128(transcurrido.as_nanos());
        }
        let _ = write!(salida, "{:016x}", hasher.finish());
    }
    salida.truncate(caracteres);
    salida
}
