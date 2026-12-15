//! La costura con `campus-writes`: enseñar una escritura y recoger un sí o un no.
//!
//! Esta crate no escribe nada. El modelo de confirmación —vista previa, token, consumo
//! atómico— es de la línea de escrituras (fase 3, `docs/MIGRATION-PRIORITIES.md`); aquí solo hay
//! el sitio donde ese modelo pide una persona: [`Escrituras::peticion`] para saber si hay algo
//! que decidir y [`Escrituras::decidir`] para devolver la decisión.
//!
//! Las dos implementaciones que se envían son honestas con lo que hay hoy:
//!
//! * [`SoloLectura`] es la que usa la ventana por defecto: nunca hay petición, y cualquier
//!   decisión se rechaza. Con esta implementación **es imposible** que la ventana provoque una
//!   escritura.
//! * [`Demostracion`] enseña el diálogo con una petición inventada para poder verlo y probarlo.
//!   No hay ningún sitio donde escribir: su `decidir` solo apunta la decisión en memoria y se
//!   olvida al cerrar. La ventana lo dice en un aviso para que nadie confunda la demostración con
//!   una escritura real.

use campus_ui_state::{Bandeja, IdPeticion, Momento, Peticion, Veredicto, Veto};

/// Quien pide permiso para escribir y recibe la respuesta.
pub trait Escrituras: std::fmt::Debug {
    /// La petición que hay que decidir ahora, si hay alguna.
    fn peticion(&self) -> Option<Peticion>;

    /// Devuelve la decisión de la persona. El veto lo pone el modelo de confirmación, no la
    /// ventana: si la petición caducó o ya se decidió, se dice y no se escribe nada.
    fn decidir(&mut self, id: IdPeticion, veredicto: Veredicto, ahora: Momento)
    -> Result<(), Veto>;
}

/// La implementación por defecto: no hay escrituras, y no hay forma de aprobarlas.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoloLectura;

impl Escrituras for SoloLectura {
    fn peticion(&self) -> Option<Peticion> {
        None
    }

    fn decidir(
        &mut self,
        _id: IdPeticion,
        _veredicto: Veredicto,
        _ahora: Momento,
    ) -> Result<(), Veto> {
        Err(Veto::Desconocida)
    }
}

/// Una petición inventada para ver y probar el diálogo de aprobación. **No escribe nada.**
#[derive(Debug, Clone)]
pub struct Demostracion {
    bandeja: Bandeja,
    valida_hasta: Momento,
}

impl Demostracion {
    /// Una demostración con la petición que se enseña y hasta cuándo vale.
    #[must_use]
    pub fn nueva(valida_hasta: Momento) -> Self {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(Peticion::nueva(
            IdPeticion::nueva(1),
            "enviar_mensaje",
            "Enviar un mensaje a la profesora de ejemplo",
            vec![
                ("materia".to_owned(), "Materia de ejemplo".to_owned()),
                ("destinatario".to_owned(), "Docente de ejemplo".to_owned()),
                ("asunto".to_owned(), "Duda de la práctica 3".to_owned()),
                (
                    "cuerpo".to_owned(),
                    "Texto de ejemplo, sin datos de nadie.".to_owned(),
                ),
            ],
            valida_hasta,
        ));
        Self {
            bandeja,
            valida_hasta,
        }
    }

    /// Hasta cuándo vale la petición de la demostración.
    #[must_use]
    pub fn valida_hasta(&self) -> Momento {
        self.valida_hasta
    }

    /// Las decisiones que se han tomado (para las pruebas).
    #[must_use]
    pub fn decisiones(&self) -> &[campus_ui_state::Decision] {
        self.bandeja.decisiones()
    }
}

impl Default for Demostracion {
    fn default() -> Self {
        Self::nueva(4_102_444_800)
    }
}

impl Escrituras for Demostracion {
    fn peticion(&self) -> Option<Peticion> {
        // La hora de referencia es la de la propia petición: la demostración no tiene reloj.
        self.bandeja.visible(self.valida_hasta).cloned()
    }

    fn decidir(
        &mut self,
        id: IdPeticion,
        veredicto: Veredicto,
        ahora: Momento,
    ) -> Result<(), Veto> {
        self.bandeja.decidir(id, veredicto, ahora).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn con_solo_lectura_no_hay_peticion_y_no_se_aprueba_nada() {
        let mut escrituras = SoloLectura;
        assert!(escrituras.peticion().is_none());
        assert_eq!(
            escrituras.decidir(IdPeticion::nueva(1), Veredicto::Aprobar, 10),
            Err(Veto::Desconocida)
        );
    }

    #[test]
    fn la_demostracion_enseña_una_peticion_redactada_y_la_consume_al_decidir() {
        let mut escrituras = Demostracion::nueva(100);
        let peticion = escrituras.peticion().expect("hay una petición");
        assert_eq!(peticion.id.numero(), 1);
        assert!(peticion.tiene_vista_previa());
        assert!(
            escrituras
                .decidir(peticion.id, Veredicto::Aprobar, 10)
                .is_ok()
        );
        assert!(
            escrituras.peticion().is_none(),
            "aprobar consume la petición"
        );
        assert_eq!(
            escrituras.decidir(peticion.id, Veredicto::Aprobar, 11),
            Err(Veto::YaDecidida)
        );
        assert_eq!(escrituras.decisiones().len(), 1);
    }

    #[test]
    fn la_demostracion_no_aprueba_fuera_de_plazo() {
        let mut escrituras = Demostracion::nueva(100);
        let id = escrituras.peticion().expect("hay una petición").id;
        assert_eq!(
            escrituras.decidir(id, Veredicto::Aprobar, 101),
            Err(Veto::Caducada)
        );
        assert_eq!(escrituras.decisiones().len(), 0);
    }
}
