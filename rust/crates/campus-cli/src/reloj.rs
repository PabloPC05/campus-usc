//! El reloj del servidor, con una sola puerta de entrada para poder congelarlo.
//!
//! `list_pending_work` depende de «ahora»: qué está retrasado y qué cae dentro de los próximos
//! `days`. Ese «ahora» no puede ser una llamada escondida a `SystemTime::now()` en el despacho,
//! porque entonces el dorado del oráculo no se podría reproducir. Se inyecta desde aquí, y la
//! variable `CAMPUS_USC_RS_AHORA` lo congela para pruebas y para el arnés de paridad.

use std::time::{SystemTime, UNIX_EPOCH};

/// La variable de entorno que congela el reloj, en segundos UTC.
pub(crate) const VARIABLE_RELOJ: &str = "CAMPUS_USC_RS_AHORA";

/// La marca de tiempo UTC en segundos que el servidor usa como «ahora».
#[must_use]
pub(crate) fn ahora() -> i64 {
    interpretar(std::env::var(VARIABLE_RELOJ).ok().as_deref()).unwrap_or_else(del_sistema)
}

/// El valor de la variable, si de verdad es un entero en segundos.
///
/// Va aparte de [`ahora`] para poder probarlo sin escribir el entorno del proceso, que en Rust
/// 2024 es `unsafe` y este workspace lo prohíbe. Una variable vacía, con espacios o con basura
/// no congela nada: se cae al reloj del sistema, que es lo que espera quien no la puso.
fn interpretar(valor: Option<&str>) -> Option<i64> {
    valor?.trim().parse::<i64>().ok()
}

fn del_sistema() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duracion| {
            i64::try_from(duracion.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_entero_congela_el_reloj_aunque_venga_con_espacios() {
        assert_eq!(interpretar(Some("  1765000000\n")), Some(1_765_000_000));
        assert_eq!(interpretar(Some("0")), Some(0));
        assert_eq!(interpretar(Some("-1")), Some(-1));
    }

    #[test]
    fn lo_que_no_es_un_entero_no_congela_nada() {
        for valor in [
            None,
            Some(""),
            Some("   "),
            Some("mañana"),
            Some("1.5"),
            Some("1765000000s"),
        ] {
            assert!(interpretar(valor).is_none(), "{valor:?} no es un entero");
        }
    }
}
