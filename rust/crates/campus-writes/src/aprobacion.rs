//! La aprobación humana, fuera del LLM.
//!
//! El oráculo pide dos pasos: `preview_*` enseña exactamente lo que va a pasar y `*_ejecutar`
//! solo sigue con un token que el usuario aprobó. El token, solo, no basta: si el agente puede
//! llamar a las dos herramientas seguidas, aprobar lo hizo el agente. Por eso aquí la ejecución
//! pide además una [`Decision`] a un [`Aprobador`] que el integrador conecta a su superficie
//! humana —una ventana, una pregunta en la terminal, un botón— y que el modelo no puede alcanzar:
//! este crate **no** expone ninguna herramienta, argumento ni ruta para aprobar.
//!
//! Sin aprobador, [`AprobadorAusente`] responde [`Decision::Ausente`] y no se escribe nada. Es el
//! estado de un servidor MCP normal, que no tiene por dónde preguntar.

use serde_json::Value;

/// Lo que se le enseña a la persona antes de que decida.
///
/// `peticion` son los argumentos exactos y `contexto` es la vista previa recién repetida, la misma
/// sobre la que se calcula el digesto del token. Si la persona aprueba esto, aprueba exactamente
/// lo que se va a enviar.
#[derive(Debug, Clone, PartialEq)]
pub struct SolicitudAprobacion {
    accion: String,
    peticion: Value,
    contexto: Value,
}

impl SolicitudAprobacion {
    /// Construye la solicitud. El motor es quien la rellena; el integrador solo la lee.
    #[must_use]
    pub fn nuevo(accion: impl Into<String>, peticion: Value, contexto: Value) -> Self {
        Self {
            accion: accion.into(),
            peticion,
            contexto,
        }
    }

    /// El nombre de la herramienta que se quiere ejecutar.
    #[must_use]
    pub fn accion(&self) -> &str {
        &self.accion
    }

    /// Los argumentos exactos, como los envió el cliente.
    #[must_use]
    pub fn peticion(&self) -> &Value {
        &self.peticion
    }

    /// La vista previa exacta, repetida justo antes de escribir.
    #[must_use]
    pub fn contexto(&self) -> &Value {
        &self.contexto
    }
}

/// Lo que la persona decidió.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Adelante, con este payload.
    Aprobada,
    /// No, con el motivo que quiera dar.
    Rechazada(String),
    /// Aquí no hay nadie a quien preguntar.
    Ausente,
}

/// La superficie humana del integrador.
///
/// Tiene que ser rápida y no bloquear: el motor la llama con el cerrojo de escritura tomado.
pub trait Aprobador: Send + Sync {
    /// Decide sobre una solicitud concreta. No debe cachear decisiones por acción: cada payload es
    /// distinto y el contexto cambia.
    fn decidir(&self, solicitud: &SolicitudAprobacion) -> Decision;
}

/// El aprobador de un servidor que no tiene interfaz: nunca hay nadie.
#[derive(Debug, Clone, Copy, Default)]
pub struct AprobadorAusente;

impl Aprobador for AprobadorAusente {
    fn decidir(&self, _solicitud: &SolicitudAprobacion) -> Decision {
        Decision::Ausente
    }
}

/// Un aprobador que dice que sí y apunta lo que le enseñaron.
///
/// Existe para las pruebas y para el arnés: así se comprueba que la solicitud lleva la vista previa
/// exacta. Ninguna ruta del servidor lo usa.
#[derive(Debug, Default)]
pub struct AprobadorConcedido {
    solicitudes: std::sync::Mutex<Vec<SolicitudAprobacion>>,
}

impl AprobadorConcedido {
    /// El aprobador que concede todo.
    #[must_use]
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// Las solicitudes que ha visto, en orden.
    #[must_use]
    pub fn solicitudes(&self) -> Vec<SolicitudAprobacion> {
        self.solicitudes
            .lock()
            .expect("el aprobador de prueba no se envenena")
            .clone()
    }
}

impl Aprobador for AprobadorConcedido {
    fn decidir(&self, solicitud: &SolicitudAprobacion) -> Decision {
        self.solicitudes
            .lock()
            .expect("el aprobador de prueba no se envenena")
            .push(solicitud.clone());
        Decision::Aprobada
    }
}

/// Un aprobador que dice que no, para probar el camino de la negativa.
#[derive(Debug, Clone, Default)]
pub struct AprobadorNegado {
    motivo: String,
}

impl AprobadorNegado {
    /// Un aprobador que rechaza con este motivo.
    #[must_use]
    pub fn con_motivo(motivo: impl Into<String>) -> Self {
        Self {
            motivo: motivo.into(),
        }
    }
}

impl Aprobador for AprobadorNegado {
    fn decidir(&self, _solicitud: &SolicitudAprobacion) -> Decision {
        Decision::Rechazada(self.motivo.clone())
    }
}
