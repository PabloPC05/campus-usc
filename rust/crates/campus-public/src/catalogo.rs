//! Parser pendiente: lo porta la línea de fuentes públicas.

/// Por qué no se pudo leer una página pública.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorFuente(String);

impl ErrorFuente {
    /// Un error con un mensaje para leer.
    #[must_use]
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self(mensaje.into())
    }

    /// El mensaje, sin adornos.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ErrorFuente {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ErrorFuente {}
