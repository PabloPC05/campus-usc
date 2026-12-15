//! Los fallos, dichos en español y con lo que se puede hacer.
//!
//! Es el catálogo de #40 (`campus_usc_core.onboarding.presenter.FAILURES`) con las mismas
//! palabras. La regla que se prueba aquí es la que importa: **solo `no_browser` propone
//! descargar algo**; el resto se arregla de otra forma o no se arregla. Ofrecer una descarga de
//! 160 MB que no va a resolver el problema es peor que decir que no hay arreglo.

/// Lo que se puede hacer después de un fallo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arreglo {
    /// Descargar el navegador de acceso. Solo lo propone `no_browser`.
    DescargarNavegador,
    /// Abrir la ventana oficial de acceso.
    AbrirVentana,
    /// Volver a intentarlo.
    Reintentar,
}

impl Arreglo {
    /// El texto del botón que ofrece el arreglo.
    #[must_use]
    pub fn texto(self) -> &'static str {
        match self {
            Self::DescargarNavegador => "Descargar el navegador de acceso",
            Self::AbrirVentana => "Abrir la ventana de acceso",
            Self::Reintentar => "Reintentar",
        }
    }

    /// La clave del contrato.
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::DescargarNavegador => "descargar_navegador",
            Self::AbrirVentana => "abrir_ventana",
            Self::Reintentar => "reintentar",
        }
    }
}

/// Un fallo, ya contado: qué pasó, por qué y qué se puede hacer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallo {
    /// El código del motor, tal cual. Se muestra si no hay explicación mejor.
    pub codigo: String,
    /// La frase corta del título.
    pub titulo: String,
    /// La explicación de dos o tres líneas.
    pub explicacion: String,
    /// El arreglo ofrecido, si hay uno.
    pub arreglo: Option<Arreglo>,
}

impl Fallo {
    /// El fallo que corresponde a un código del motor. Un código nuevo no se inventa: se cuenta
    /// con su código a la vista para que se pueda reportar.
    #[must_use]
    pub fn desde_codigo(codigo: &str) -> Self {
        let codigo = codigo.trim();
        if codigo.starts_with("safari") {
            return Self {
                codigo: codigo.to_owned(),
                titulo: "El navegador personal no dio la sesión".to_owned(),
                explicacion: "Safari no respondió o no tenía una sesión válida. No se ha guardado \
                              nada; la ventana oficial sigue disponible."
                    .to_owned(),
                arreglo: Some(Arreglo::AbrirVentana),
            };
        }
        match Self::catalogo(codigo) {
            Some((titulo, explicacion, arreglo)) => Self {
                codigo: codigo.to_owned(),
                titulo: titulo.to_owned(),
                explicacion: explicacion.to_owned(),
                arreglo,
            },
            None => Self {
                codigo: codigo.to_owned(),
                titulo: "No se pudo entrar".to_owned(),
                explicacion: "El acceso falló por un motivo que esta versión no sabe explicar. \
                              El código está abajo."
                    .to_owned(),
                arreglo: Some(Arreglo::Reintentar),
            },
        }
    }

    /// Un fallo de la propia ventana, no del motor: algo que la cáscara detectó antes de pedir.
    #[must_use]
    pub fn propio(motivo: &str) -> Self {
        Self {
            codigo: "interfaz".to_owned(),
            titulo: "La ventana no pudo completar la orden".to_owned(),
            explicacion: motivo.to_owned(),
            arreglo: Some(Arreglo::Reintentar),
        }
    }

    /// Un fallo de una escritura con las escrituras apagadas. No es un error del Campus: es una
    /// negativa de esta instalación, y se dice así.
    #[must_use]
    pub fn escrituras_apagadas() -> Self {
        Self {
            codigo: "escrituras_apagadas".to_owned(),
            titulo: "Esta instalación no escribe en el Campus".to_owned(),
            explicacion: "Solo lee. Mensajes, entregas y cuestionarios no se tocan, y activar las \
                          escrituras es una decisión aparte que no se toma desde esta ventana."
                .to_owned(),
            arreglo: None,
        }
    }

    /// El texto completo, para una etiqueta accesible o para el registro.
    #[must_use]
    pub fn texto(&self) -> String {
        format!("{}: {}", self.titulo, self.explicacion)
    }

    fn catalogo(codigo: &str) -> Option<(&'static str, &'static str, Option<Arreglo>)> {
        Some(match codigo {
            "no_browser" => (
                "No hay navegador para abrir la ventana de acceso",
                "Este equipo no tiene Chrome, Edge, Brave ni el navegador incluido. Puedes \
                 descargar el navegador de acceso (unos 160 MB, solo para entrar) o entrar desde \
                 otro equipo.",
                Some(Arreglo::DescargarNavegador),
            ),
            "no_screen" => (
                "Aquí no hay pantalla donde abrir la ventana",
                "El acceso con ventana necesita una pantalla. En un servidor solo funciona \
                 mientras la cuenta siga recordada, y para eso hay que entrar antes desde un \
                 equipo con pantalla.",
                None,
            ),
            "needs_person" => (
                "Hace falta una persona delante",
                "Se intentó la cuenta recordada y no bastó. Abre la ventana de acceso para \
                 escribir la contraseña y aceptar el aviso del móvil en la web oficial.",
                Some(Arreglo::AbrirVentana),
            ),
            "timed_out" => (
                "Se acabó el tiempo de la ventana de acceso",
                "Nadie terminó el acceso a tiempo. Vuelve a intentarlo y ten a mano el móvil para \
                 el aviso de dos pasos.",
                Some(Arreglo::Reintentar),
            ),
            "window_failed" => (
                "La ventana de acceso se cerró o no se pudo manejar",
                "No se guardó nada. Vuelve a intentarlo; si se repite, cierra las demás ventanas \
                 del navegador de acceso y prueba otra vez.",
                Some(Arreglo::Reintentar),
            ),
            "cancelled" => (
                "Acceso cancelado",
                "No se guardó ninguna sesión. Puedes volver a entrar cuando quieras.",
                Some(Arreglo::Reintentar),
            ),
            "keyring_unavailable" => (
                "No hay un llavero del sistema donde guardar la sesión",
                "Esta instalación no guarda la sesión en un archivo de texto. Abre o desbloquea el \
                 llavero del sistema (Llavero de macOS, Administrador de credenciales de Windows) \
                 y vuelve a intentarlo: no se ha guardado nada.",
                None,
            ),
            "browser_install_failed" => (
                "No se pudo descargar el navegador de acceso",
                "La descarga no terminó. Comprueba la conexión y vuelve a intentarlo; también \
                 puedes entrar desde un equipo que ya tenga Chrome, Edge o Brave.",
                Some(Arreglo::Reintentar),
            ),
            "busy" => (
                "Ya hay un intento en marcha",
                "Espera a que termine el que está abierto; no se ha lanzado un segundo.",
                None,
            ),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_no_browser_propone_descargar_algo() {
        let codigos = [
            "no_browser",
            "no_screen",
            "needs_person",
            "timed_out",
            "window_failed",
            "cancelled",
            "keyring_unavailable",
            "browser_install_failed",
            "safari_failed",
            "busy",
            "codigo_que_no_existe",
        ];
        for codigo in codigos {
            let fallo = Fallo::desde_codigo(codigo);
            let propone_descarga = fallo.arreglo == Some(Arreglo::DescargarNavegador);
            assert_eq!(
                propone_descarga,
                codigo == "no_browser",
                "el código {codigo} no debería proponer una descarga"
            );
            assert!(!fallo.titulo.is_empty(), "{codigo} sin título");
            assert!(!fallo.explicacion.is_empty(), "{codigo} sin explicación");
        }
    }

    #[test]
    fn un_codigo_desconocido_conserva_su_codigo_y_no_inventa_una_explicacion() {
        let fallo = Fallo::desde_codigo("motor_nuevo_2027");
        assert_eq!(fallo.codigo, "motor_nuevo_2027");
        assert!(fallo.explicacion.contains("no sabe explicar"));
        assert_eq!(fallo.arreglo, Some(Arreglo::Reintentar));
    }

    #[test]
    fn los_fallos_de_safari_no_arrastran_el_catalogo() {
        for codigo in ["safari_missing", "safari_empty", "safari_unavailable"] {
            let fallo = Fallo::desde_codigo(codigo);
            assert_eq!(fallo.codigo, codigo);
            assert!(fallo.titulo.contains("navegador personal"));
            assert_eq!(fallo.arreglo, Some(Arreglo::AbrirVentana));
        }
    }

    #[test]
    fn un_fallo_no_lleva_rutas_ni_secretos() {
        for codigo in ["no_browser", "no_screen", "interfaz", ""] {
            let fallo = Fallo::desde_codigo(codigo);
            let texto = fallo.texto();
            assert!(!texto.contains("/Users/"), "{texto}");
            assert!(!texto.contains("token"), "{texto}");
            assert!(!texto.contains("cookie"), "{texto}");
        }
    }

    #[test]
    fn la_negativa_de_escrituras_no_ofrece_arreglo() {
        let fallo = Fallo::escrituras_apagadas();
        assert_eq!(fallo.codigo, "escrituras_apagadas");
        assert!(fallo.arreglo.is_none());
        assert!(fallo.titulo.contains("no escribe"));
    }
}
