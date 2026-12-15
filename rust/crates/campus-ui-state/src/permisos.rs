//! Permisos y aprobación humana de las escrituras.
//!
//! Esta crate **no** decide si una escritura es correcta: eso es del modelo de confirmación de
//! `campus-writes` (fase 3) y del oráculo Python. Lo que hace es lo que solo puede hacer la
//! interfaz: enseñar la petición a una persona y recoger un sí o un no. Las reglas que se
//! prueban aquí son las que evitan los dos fallos caros:
//!
//! * **No se aprueba a ciegas.** Sin vista previa (resumen y pares de la orden) no hay aprobación
//!   posible; rechazar sí se puede siempre.
//! * **Una aprobación, una escritura.** La petición se consume al decidirla: no hay forma de
//!   aprobar dos veces lo mismo porque la segunda vez ya no existe.
//! * **Caduca.** Pasado su momento, la petición no se puede aprobar aunque esté en pantalla, y
//!   nadie ha aprobado nada: el silencio es un no.
//! * **Nada de secretos en la petición.** Un par cuyo nombre suena a credencial se muestra
//!   redactado, por si quien la construyó se descuidó.

/// Un instante en segundos desde la época. Lo pone quien llama: aquí no hay reloj, para que las
/// pruebas sean deterministas.
pub type Momento = u64;

/// El identificador de una petición de escritura, tal como lo dio `campus-writes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IdPeticion(u64);

impl IdPeticion {
    /// Una petición con este número.
    #[must_use]
    pub fn nueva(numero: u64) -> Self {
        Self(numero)
    }

    /// El número, para el contrato.
    #[must_use]
    pub fn numero(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for IdPeticion {
    fn fmt(&self, destino: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(destino, "petición {}", self.0)
    }
}

/// Lo que la persona decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Veredicto {
    /// Adelante, con estos parámetros exactos.
    Aprobar,
    /// No.
    Rechazar,
}

impl Veredicto {
    /// La clave que viaja de vuelta al motor.
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Aprobar => "approve",
            Self::Rechazar => "reject",
        }
    }
}

/// Una petición de escritura, ya redactada para enseñarla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peticion {
    /// Su número, que vuelve al motor con la decisión.
    pub id: IdPeticion,
    /// La herramienta que escribiría (`enviar_mensaje`, …).
    pub herramienta: String,
    /// La frase corta: qué va a pasar.
    pub resumen: String,
    /// Los pares de la orden, en orden, ya redactados.
    pub detalle: Vec<(String, String)>,
    /// Hasta cuándo se puede aprobar. Después, no.
    pub valida_hasta: Momento,
}

impl Peticion {
    /// Una petición nueva. Los pares con nombre de credencial se redactan aquí, no en la cáscara.
    #[must_use]
    pub fn nueva(
        id: IdPeticion,
        herramienta: impl Into<String>,
        resumen: impl Into<String>,
        detalle: Vec<(String, String)>,
        valida_hasta: Momento,
    ) -> Self {
        Self {
            id,
            herramienta: herramienta.into(),
            resumen: resumen.into(),
            detalle: detalle
                .into_iter()
                .map(|(nombre, valor)| {
                    if parece_credencial(&nombre) {
                        (nombre, REDACTADO.to_owned())
                    } else {
                        (nombre, valor)
                    }
                })
                .collect(),
            valida_hasta,
        }
    }

    /// Si tiene lo mínimo para que alguien pueda decir que sí con conocimiento.
    #[must_use]
    pub fn tiene_vista_previa(&self) -> bool {
        !self.resumen.trim().is_empty() && !self.detalle.is_empty()
    }

    /// El nombre accesible de la petición: resumen y pares en una línea.
    #[must_use]
    pub fn nombre_accesible(&self) -> String {
        let pares = self
            .detalle
            .iter()
            .map(|(nombre, valor)| format!("{nombre}: {valor}"))
            .collect::<Vec<_>>()
            .join("; ");
        format!("{}. {pares}", self.resumen)
    }

    /// Si ya no se puede aprobar a esta hora.
    #[must_use]
    pub fn caducada(&self, ahora: Momento) -> bool {
        ahora > self.valida_hasta
    }
}

const REDACTADO: &str = "— (no se muestra)";

fn parece_credencial(nombre: &str) -> bool {
    let nombre = nombre.to_lowercase();
    [
        "token",
        "cookie",
        "password",
        "contrasena",
        "contraseña",
        "secret",
        "clave",
    ]
    .iter()
    .any(|sospecha| nombre.contains(sospecha))
}

/// Por qué no se pudo aprobar. Rechazar no tiene veto: siempre se puede decir que no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Veto {
    /// No hay ninguna petición con ese número (o ya se decidió).
    Desconocida,
    /// Se decidió antes; una aprobación no vale dos veces.
    YaDecidida,
    /// Se acabó el tiempo: aprobar ahora sería aprobar sin persona delante.
    Caducada,
    /// No hay resumen ni pares: no se puede aprobar lo que no se ve.
    SinVistaPrevia,
}

impl Veto {
    /// Lo que se le dice a la persona.
    #[must_use]
    pub fn texto(self) -> &'static str {
        match self {
            Self::Desconocida => "Esa petición ya no existe. No se ha escrito nada.",
            Self::YaDecidida => {
                "Esa petición ya se había decidido. No se ha escrito nada dos veces."
            }
            Self::Caducada => {
                "La petición caducó. No se ha escrito nada: vuelve a pedirla y decídela a tiempo."
            }
            Self::SinVistaPrevia => {
                "La petición no trae vista previa, así que no se puede aprobar. Solo rechazarla."
            }
        }
    }
}

/// La decisión que vuelve al motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    /// De qué petición.
    pub id: IdPeticion,
    /// Qué se decidió.
    pub veredicto: Veredicto,
    /// Cuándo, para que el motor pueda comprobar su propia caducidad.
    pub momento: Momento,
}

/// Las peticiones que han llegado y las decisiones ya tomadas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bandeja {
    pendientes: Vec<Peticion>,
    decisiones: Vec<Decision>,
}

impl Bandeja {
    /// Una bandeja vacía. Es el estado normal: sin modelo de confirmación no hay escrituras.
    #[must_use]
    pub fn nueva() -> Self {
        Self::default()
    }

    /// Recibe una petición. Sustituye a la anterior con el mismo número si la hubiera.
    pub fn recibir(&mut self, peticion: Peticion) {
        self.pendientes
            .retain(|pendiente| pendiente.id != peticion.id);
        self.pendientes.push(peticion);
    }

    /// La petición que toca enseñar: la más antigua que siga viva.
    #[must_use]
    pub fn visible(&self, ahora: Momento) -> Option<&Peticion> {
        self.pendientes
            .iter()
            .find(|peticion| !peticion.caducada(ahora))
    }

    /// Cuántas quedan por decidir, caducadas incluidas hasta que se limpien.
    #[must_use]
    pub fn pendientes(&self) -> usize {
        self.pendientes.len()
    }

    /// Las decisiones tomadas, en orden.
    #[must_use]
    pub fn decisiones(&self) -> &[Decision] {
        &self.decisiones
    }

    /// Decide una petición. Aprobar puede fallar; rechazar no.
    ///
    /// # Errors
    /// Devuelve el [`Veto`] que lo impide: desconocida, ya decidida, caducada o sin vista previa.
    pub fn decidir(
        &mut self,
        id: IdPeticion,
        veredicto: Veredicto,
        ahora: Momento,
    ) -> Result<Decision, Veto> {
        if self.decisiones.iter().any(|decision| decision.id == id) {
            return Err(Veto::YaDecidida);
        }
        let Some(posicion) = self
            .pendientes
            .iter()
            .position(|peticion| peticion.id == id)
        else {
            return Err(Veto::Desconocida);
        };
        let peticion = self.pendientes[posicion].clone();
        if peticion.caducada(ahora) {
            self.pendientes.remove(posicion);
            return Err(Veto::Caducada);
        }
        if veredicto == Veredicto::Aprobar && !peticion.tiene_vista_previa() {
            return Err(Veto::SinVistaPrevia);
        }
        self.pendientes.remove(posicion);
        let decision = Decision {
            id,
            veredicto,
            momento: ahora,
        };
        self.decisiones.push(decision);
        Ok(decision)
    }

    /// Tira las caducadas y devuelve cuántas eran. No genera decisiones: caducar no es decidir.
    pub fn limpiar(&mut self, ahora: Momento) -> usize {
        let antes = self.pendientes.len();
        self.pendientes.retain(|peticion| !peticion.caducada(ahora));
        antes - self.pendientes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peticion(id: u64, valida_hasta: Momento) -> Peticion {
        Peticion::nueva(
            IdPeticion::nueva(id),
            "enviar_mensaje",
            "Enviar un mensaje a la profesora",
            vec![
                ("destinatario".to_owned(), "docente de ejemplo".to_owned()),
                ("asunto".to_owned(), "Duda de la práctica 3".to_owned()),
            ],
            valida_hasta,
        )
    }

    #[test]
    fn aprobar_devuelve_una_decision_y_consume_la_peticion() {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(peticion(7, 100));
        let decision = bandeja
            .decidir(IdPeticion::nueva(7), Veredicto::Aprobar, 10)
            .expect("debería aprobarse");
        assert_eq!(decision.veredicto, Veredicto::Aprobar);
        assert_eq!(decision.id, IdPeticion::nueva(7));
        assert_eq!(bandeja.pendientes(), 0);
        assert!(bandeja.visible(10).is_none());
    }

    #[test]
    fn la_misma_peticion_no_se_aprueba_dos_veces() {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(peticion(7, 100));
        assert!(
            bandeja
                .decidir(IdPeticion::nueva(7), Veredicto::Aprobar, 10)
                .is_ok()
        );
        assert_eq!(
            bandeja.decidir(IdPeticion::nueva(7), Veredicto::Aprobar, 11),
            Err(Veto::YaDecidida)
        );
        assert_eq!(bandeja.decisiones().len(), 1);
    }

    #[test]
    fn caducada_no_se_aprueba_y_no_queda_una_peticion_viva() {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(peticion(7, 100));
        assert_eq!(
            bandeja.decidir(IdPeticion::nueva(7), Veredicto::Aprobar, 101),
            Err(Veto::Caducada)
        );
        assert_eq!(bandeja.pendientes(), 0);
        assert_eq!(bandeja.decisiones().len(), 0);
    }

    #[test]
    fn una_peticion_caducada_no_se_enseña() {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(peticion(7, 100));
        assert!(
            bandeja.visible(100).is_some(),
            "justo en el límite sigue viva"
        );
        assert!(bandeja.visible(101).is_none());
        assert_eq!(bandeja.limpiar(101), 1);
        assert_eq!(bandeja.pendientes(), 0);
    }

    #[test]
    fn sin_vista_previa_no_se_aprueba_pero_si_se_rechaza() {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(Peticion::nueva(
            IdPeticion::nueva(9),
            "enviar_mensaje",
            "",
            Vec::new(),
            100,
        ));
        assert_eq!(
            bandeja.decidir(IdPeticion::nueva(9), Veredicto::Aprobar, 10),
            Err(Veto::SinVistaPrevia)
        );
        assert_eq!(
            bandeja
                .decidir(IdPeticion::nueva(9), Veredicto::Rechazar, 10)
                .map(|decision| decision.veredicto),
            Ok(Veredicto::Rechazar)
        );
    }

    #[test]
    fn un_id_desconocido_no_decide_nada() {
        let mut bandeja = Bandeja::nueva();
        assert_eq!(
            bandeja.decidir(IdPeticion::nueva(1), Veredicto::Aprobar, 0),
            Err(Veto::Desconocida)
        );
        assert_eq!(bandeja.decisiones().len(), 0);
    }

    #[test]
    fn un_par_con_nombre_de_credencial_se_ve_redactado() {
        let peticion = Peticion::nueva(
            IdPeticion::nueva(3),
            "enviar_mensaje",
            "Enviar un mensaje",
            vec![
                ("token".to_owned(), "wstoken=secreto123".to_owned()),
                ("cookie".to_owned(), "MoodleSession=secreto123".to_owned()),
                ("asunto".to_owned(), "Duda".to_owned()),
            ],
            100,
        );
        let texto = peticion.nombre_accesible();
        assert!(!texto.contains("secreto123"), "{texto}");
        assert!(texto.contains("asunto: Duda"));
        assert!(texto.contains(REDACTADO));
    }

    #[test]
    fn recibir_dos_veces_el_mismo_numero_no_duplica() {
        let mut bandeja = Bandeja::nueva();
        bandeja.recibir(peticion(7, 100));
        bandeja.recibir(peticion(7, 200));
        assert_eq!(bandeja.pendientes(), 1);
        assert_eq!(
            bandeja.visible(150).map(|peticion| peticion.valida_hasta),
            Some(200)
        );
    }

    #[test]
    fn el_texto_de_cada_veto_dice_que_no_se_ha_escrito_nada() {
        for veto in [
            Veto::Desconocida,
            Veto::YaDecidida,
            Veto::Caducada,
            Veto::SinVistaPrevia,
        ] {
            let texto = veto.texto();
            assert!(
                texto.contains("No se ha escrito nada") || texto.contains("no se puede aprobar"),
                "{texto}"
            );
        }
    }
}
