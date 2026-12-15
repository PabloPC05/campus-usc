//! Teclado y foco: la ventana se maneja sin ratón.
//!
//! El orden de foco no lo decide el toolkit, lo decide este módulo a partir de lo que hay en
//! pantalla. Así se puede probar sin ventana que Tab recorre todo, que Shift+Tab vuelve, que
//! Intro activa lo enfocado y que Escape cierra antes el diálogo que la ventana —que es el orden
//! que espera cualquiera que haya usado un diálogo en su vida.

/// Una tecla que la ventana entiende.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tecla {
    /// Tab: al siguiente control.
    Tabulador,
    /// Shift+Tab: al anterior.
    TabuladorAtras,
    /// Intro o Return: activa lo enfocado.
    Intro,
    /// Espacio: activa lo enfocado, como en un botón del sistema.
    Espacio,
    /// Escape: cierra lo que esté abierto, empezando por lo de arriba.
    Escape,
    /// Flecha abajo: siguiente, para quien navega con flechas.
    FlechaAbajo,
    /// Flecha arriba: anterior.
    FlechaArriba,
}

impl Tecla {
    /// La acción que provoca, si provoca alguna.
    #[must_use]
    pub fn accion(self) -> AccionTecla {
        match self {
            Self::Tabulador | Self::FlechaAbajo => AccionTecla::Siguiente,
            Self::TabuladorAtras | Self::FlechaArriba => AccionTecla::Anterior,
            Self::Intro | Self::Espacio => AccionTecla::Activar,
            Self::Escape => AccionTecla::Cancelar,
        }
    }
}

/// Lo que el teclado puede pedir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccionTecla {
    /// Mover el foco al siguiente control.
    Siguiente,
    /// Mover el foco al anterior.
    Anterior,
    /// Activar el control enfocado.
    Activar,
    /// Cerrar lo que esté abierto.
    Cancelar,
}

/// Qué control tiene el foco. Es una clave estable, no un índice: si cambian los botones entre
/// dos pintados, el foco no salta a otro sitio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdFoco {
    /// La acción principal.
    Principal,
    /// Una acción secundaria, por su clave del contrato.
    Secundaria(ClaveSecundaria),
    /// Aprobar la escritura que se está enseñando.
    Aprobar,
    /// Rechazar la escritura que se está enseñando.
    Rechazar,
    /// Abrir la configuración de la credencial. No necesita sesión: está en los tres modos.
    Configuracion,
    /// Volver de la configuración al estado de las conexiones.
    Volver,
    /// Cambiar entre claro y oscuro.
    Tema,
}

/// La clave de una acción secundaria, sin cadena: así `IdFoco` puede ser `Copy` y comparable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClaveSecundaria {
    /// Cerrar la sesión de este equipo.
    Salir,
    /// Probar la cuenta recordada.
    Reconectar,
    /// Descargar el navegador de acceso.
    DescargarNavegador,
    /// Cualquier otra que traiga el contrato; se distingue por su número de orden.
    Otra(u8),
}

impl ClaveSecundaria {
    /// Traduce la clave del contrato. Lo que no se conoce se queda como «otra» en su posición,
    /// que es lo que hace falta para que el foco no se pierda.
    #[must_use]
    pub fn desde_clave(clave: &str, posicion: u8) -> Self {
        match clave {
            "log_out" => Self::Salir,
            "reconnect" => Self::Reconectar,
            "install_browser" => Self::DescargarNavegador,
            _ => Self::Otra(posicion),
        }
    }
}

/// El anillo de foco de una pantalla.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Foco {
    orden: Vec<IdFoco>,
    actual: usize,
}

impl Foco {
    /// Un anillo nuevo, con el primer control enfocado. Si no hay controles, no hay foco.
    #[must_use]
    pub fn nuevo(orden: Vec<IdFoco>) -> Self {
        Self { orden, actual: 0 }
    }

    /// El anillo tal como está, en orden.
    #[must_use]
    pub fn orden(&self) -> &[IdFoco] {
        &self.orden
    }

    /// Qué está enfocado. `None` si no hay nada que enfocar.
    #[must_use]
    pub fn actual(&self) -> Option<IdFoco> {
        self.orden.get(self.actual).copied()
    }

    /// Si este control es el enfocado.
    #[must_use]
    pub fn es_actual(&self, id: IdFoco) -> bool {
        self.actual() == Some(id)
    }

    /// Ajusta el anillo sin perder el foco: si el control enfocado sigue estando, se queda donde
    /// esté; si no, se va al primero. Y si aparece un control nuevo y el foco no existía, se
    /// enfoca el primero en vez de dejar la ventana sin foco.
    pub fn ajustar(&mut self, orden: Vec<IdFoco>) {
        let enfocado = self.actual();
        self.orden = orden;
        self.actual = enfocado
            .and_then(|id| self.orden.iter().position(|candidato| *candidato == id))
            .unwrap_or(0);
    }

    /// Aplica una acción de teclado y dice qué control quedó enfocado.
    pub fn aplicar(&mut self, accion: AccionTecla) -> Option<IdFoco> {
        match accion {
            AccionTecla::Siguiente => self.mover(1),
            AccionTecla::Anterior => self.mover(-1),
            AccionTecla::Activar | AccionTecla::Cancelar => {}
        }
        self.actual()
    }

    /// Pone el foco en un control concreto, si está en el anillo.
    pub fn enfocar(&mut self, id: IdFoco) -> bool {
        match self.orden.iter().position(|candidato| *candidato == id) {
            Some(posicion) => {
                self.actual = posicion;
                true
            }
            None => false,
        }
    }

    fn mover(&mut self, paso: isize) {
        if self.orden.is_empty() {
            self.actual = 0;
            return;
        }
        let largo = isize::try_from(self.orden.len()).unwrap_or(isize::MAX);
        let actual = isize::try_from(self.actual).unwrap_or(0);
        let siguiente = (actual + paso).rem_euclid(largo);
        self.actual = usize::try_from(siguiente).unwrap_or(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anillo() -> Foco {
        Foco::nuevo(vec![
            IdFoco::Principal,
            IdFoco::Secundaria(ClaveSecundaria::Salir),
            IdFoco::Tema,
        ])
    }

    #[test]
    fn tab_recorre_y_da_la_vuelta() {
        let mut foco = anillo();
        assert_eq!(foco.actual(), Some(IdFoco::Principal));
        assert_eq!(
            foco.aplicar(Tecla::Tabulador.accion()),
            Some(IdFoco::Secundaria(ClaveSecundaria::Salir))
        );
        assert_eq!(foco.aplicar(AccionTecla::Siguiente), Some(IdFoco::Tema));
        assert_eq!(
            foco.aplicar(AccionTecla::Siguiente),
            Some(IdFoco::Principal)
        );
    }

    #[test]
    fn shift_tab_va_hacia_atras_y_da_la_vuelta() {
        let mut foco = anillo();
        assert_eq!(
            foco.aplicar(Tecla::TabuladorAtras.accion()),
            Some(IdFoco::Tema)
        );
        assert_eq!(
            foco.aplicar(AccionTecla::Anterior),
            Some(IdFoco::Secundaria(ClaveSecundaria::Salir))
        );
    }

    #[test]
    fn las_flechas_hacen_lo_mismo_que_tab_para_quien_no_usa_tab() {
        let mut foco = anillo();
        assert_eq!(
            foco.aplicar(Tecla::FlechaAbajo.accion()),
            Some(IdFoco::Secundaria(ClaveSecundaria::Salir))
        );
        assert_eq!(
            foco.aplicar(Tecla::FlechaArriba.accion()),
            Some(IdFoco::Principal)
        );
    }

    #[test]
    fn intro_y_espacio_activan_y_escape_cancela() {
        assert_eq!(Tecla::Intro.accion(), AccionTecla::Activar);
        assert_eq!(Tecla::Espacio.accion(), AccionTecla::Activar);
        assert_eq!(Tecla::Escape.accion(), AccionTecla::Cancelar);
    }

    #[test]
    fn ajustar_no_pierde_el_foco_si_el_control_sigue() {
        let mut foco = anillo();
        foco.enfocar(IdFoco::Tema);
        foco.ajustar(vec![IdFoco::Principal, IdFoco::Tema]);
        assert_eq!(foco.actual(), Some(IdFoco::Tema));
    }

    #[test]
    fn ajustar_cae_al_primero_si_el_control_desaparece() {
        let mut foco = anillo();
        foco.enfocar(IdFoco::Secundaria(ClaveSecundaria::Salir));
        foco.ajustar(vec![IdFoco::Principal, IdFoco::Tema]);
        assert_eq!(foco.actual(), Some(IdFoco::Principal));
    }

    #[test]
    fn un_anillo_vacio_no_tiene_foco_y_no_se_cuelga() {
        let mut foco = Foco::nuevo(Vec::new());
        assert_eq!(foco.actual(), None);
        assert_eq!(foco.aplicar(AccionTecla::Siguiente), None);
        assert_eq!(foco.aplicar(AccionTecla::Anterior), None);
    }

    #[test]
    fn la_clave_del_contrato_se_traduce_a_un_id_de_foco() {
        assert_eq!(
            ClaveSecundaria::desde_clave("log_out", 0),
            ClaveSecundaria::Salir
        );
        assert_eq!(
            ClaveSecundaria::desde_clave("reconnect", 1),
            ClaveSecundaria::Reconectar
        );
        assert_eq!(
            ClaveSecundaria::desde_clave("install_browser", 2),
            ClaveSecundaria::DescargarNavegador
        );
        assert_eq!(
            ClaveSecundaria::desde_clave("use_safari", 3),
            ClaveSecundaria::Otra(3)
        );
    }

    #[test]
    fn ir_y_volver_de_la_configuracion_son_controles_distintos_y_estables() {
        let ida = Foco::nuevo(vec![IdFoco::Configuracion, IdFoco::Tema]);
        let vuelta = Foco::nuevo(vec![IdFoco::Volver, IdFoco::Tema]);
        assert_ne!(IdFoco::Configuracion, IdFoco::Volver);
        assert_eq!(ida.orden()[0], IdFoco::Configuracion);
        assert_eq!(vuelta.orden()[0], IdFoco::Volver);
        // Al cambiar de pantalla, el foco que ya no existe cae al primero de la nueva: nunca se
        // queda una ventana sin foco.
        let mut foco = Foco::nuevo(vec![IdFoco::Configuracion, IdFoco::Tema]);
        foco.enfocar(IdFoco::Configuracion);
        foco.ajustar(vec![IdFoco::Volver, IdFoco::Tema]);
        assert_eq!(foco.actual(), Some(IdFoco::Volver));
    }

    #[test]
    fn un_solo_control_se_enfoca_a_si_mismo_para_siempre() {
        let mut foco = Foco::nuevo(vec![IdFoco::Principal]);
        assert_eq!(
            foco.aplicar(AccionTecla::Siguiente),
            Some(IdFoco::Principal)
        );
        assert_eq!(foco.aplicar(AccionTecla::Anterior), Some(IdFoco::Principal));
    }
}
