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
    if let Some(fijado) = std::env::var(VARIABLE_RELOJ)
        .ok()
        .and_then(|valor| valor.trim().parse::<i64>().ok())
    {
        return fijado;
    }
    del_sistema()
}

fn del_sistema() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duracion| {
            i64::try_from(duracion.as_secs()).unwrap_or(i64::MAX)
        })
}
