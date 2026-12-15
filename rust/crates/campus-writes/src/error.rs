//! Lo que puede salir mal antes de escribir, después de escribir y cuando no se sabe.
//!
//! La distinción importante no es «error de red» contra «error de Moodle», sino **si el efecto
//! pudo ocurrir**. Un fallo ambiguo no se devuelve como error: se devuelve como resultado con
//! `outcome: "unknown"` y `do_not_retry: true`, igual que el oráculo, porque el cliente tiene que
//! poder contarlo al usuario. Ver [`crate::motor`].

use thiserror::Error;

/// Por qué una escritura no se llevó a cabo, o por qué no se sabe si se llevó a cabo.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ErrorEscritura {
    /// Los argumentos no valen. Nada se ha leído, nada se ha escrito.
    #[error("{0}")]
    Peticion(String),
    /// La vista previa, repetida justo antes de ejecutar, dijo que Moodle ya no lo permite.
    /// Nada se ha escrito y el token no se gasta.
    #[error("{0}")]
    Permiso(String),
    /// El token no vale: caducado, gastado, de otra cuenta o de otros parámetros.
    #[error("{0}")]
    Confirmacion(String),
    /// El motor está en solo lectura y no ejecuta escrituras.
    #[error("Las escrituras están apagadas: este servidor solo anuncia las vistas previas.")]
    SoloLectura,
    /// La acción está bloqueada porque no hay seguridad probada para ella.
    #[error("{0}")]
    Bloqueada(String),
    /// No hay aprobación humana disponible en este proceso.
    #[error("La aprobación humana no está disponible en este proceso; no se ejecutó nada.")]
    AprobacionAusente,
    /// La persona que tenía que aprobar dijo que no.
    #[error("La escritura no fue aprobada; no se ejecutó nada: {0}")]
    AprobacionRechazada(String),
    /// El transporte falló antes de enviar nada, o el Campus no expuso esa función.
    #[error("{0}")]
    Proveedor(String),
    /// La clave de idempotencia no permite esta llamada: en curso, reutilizada o desconocida.
    #[error("{0}")]
    Idempotencia(String),
    /// Moodle contestó algo que no se puede interpretar sin adivinar. Antes de escribir, esto
    /// aborta; después de escribir, el resultado es desconocido y no se reintenta.
    #[error("{0}")]
    Protocolo(String),
    /// La entropía del sistema no está disponible, así que no se puede acuñar un token.
    #[error("No se pudo obtener entropía del sistema para acuñar el token: {0}")]
    Azar(String),
    /// La validación real no cubre esta acción, este curso o estos metadatos. Es la puerta de la
    /// allowlist 2025/2026, y no hay forma de saltarla desde una herramienta ni un argumento.
    #[error("{0}")]
    Validacion(String),
}

impl ErrorEscritura {
    /// Un código estable para que el integrador pueda ramificar sin mirar el texto.
    #[must_use]
    pub fn codigo(&self) -> &'static str {
        match self {
            Self::Peticion(_) => "peticion_invalida",
            Self::Permiso(_) => "sin_permiso",
            Self::Confirmacion(_) => "confirmacion_invalida",
            Self::SoloLectura => "solo_lectura",
            Self::Bloqueada(_) => "bloqueada",
            Self::AprobacionAusente => "aprobacion_ausente",
            Self::AprobacionRechazada(_) => "aprobacion_rechazada",
            Self::Proveedor(_) => "proveedor",
            Self::Idempotencia(_) => "idempotencia",
            Self::Protocolo(_) => "protocolo",
            Self::Azar(_) => "azar",
            Self::Validacion(_) => "validacion",
        }
    }
}
