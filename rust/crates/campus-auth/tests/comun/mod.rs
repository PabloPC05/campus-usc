//! Utilidades compartidas por las pruebas: ni red, ni llavero del sistema, ni Campus.
//!
//! Todo lo que estas pruebas tocan está en una carpeta temporal propia y en un llavero de memoria.
//! La sesión que se guarda es una cadena inventada: no hay ninguna credencial real, ni se ha
//! copiado ninguna, y ninguna prueba habla con la USC ni con un servidor de correo.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use campus_auth::almacen::{Almacen, Politica};
use campus_auth::reloj::{Reloj, RelojFijo};
use campus_auth::sesion::{
    Cuenta, Disponibilidad, ErrorAcceso, FlujoOficial, Metodo, Peticion, SesionObtenida,
};

static CONTADOR: AtomicU32 = AtomicU32::new(0);

/// Una carpeta temporal única para una prueba.
pub(crate) fn carpeta(etiqueta: &str) -> PathBuf {
    let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
    let nanosecond = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |transcurrido| transcurrido.subsec_nanos());
    let ruta = std::env::temp_dir().join(format!(
        "campus-auth-{etiqueta}-{}-{unico}-{nanosecond}",
        std::process::id()
    ));
    std::fs::create_dir_all(&ruta).expect("no se pudo crear la carpeta temporal");
    ruta
}

/// El entorno no puede dar credenciales: si lo diera, la prueba mediría otra cosa.
pub(crate) fn sin_credencial_de_entorno() {
    assert!(
        std::env::var("USC_MOODLE_SESSION").is_err(),
        "esta prueba necesita USC_MOODLE_SESSION sin definir"
    );
}

/// Un almacén con rutas, política y reloj puestos a mano.
pub(crate) fn almacen(
    llavero: Arc<campus_auth::almacen::LlaveroMemoria>,
    politica: Politica,
    archivo: PathBuf,
    reloj: Arc<RelojFijo>,
) -> Almacen {
    Almacen::nuevo(llavero, politica, Some(archivo), reloj)
}

/// Un flujo oficial de mentira: devuelve lo que se le dice, sin abrir nada.
pub(crate) struct FlujoFalso {
    /// Si este equipo puede entrar.
    pub(crate) disponible: bool,
    /// El motivo cuando no puede.
    pub(crate) motivo: String,
    /// La sesión que devuelve, si la hay.
    pub(crate) sesion: Option<(String, Cuenta, Metodo, Option<f64>)>,
    /// El fallo que devuelve, si lo hay.
    pub(crate) fallo: Option<ErrorAcceso>,
}

impl FlujoFalso {
    /// Un flujo que entra con una sesión inventada para `cuenta`.
    pub(crate) fn con_sesion(secreto: &str, cuenta: Cuenta) -> Self {
        Self {
            disponible: true,
            motivo: String::new(),
            sesion: Some((secreto.to_owned(), cuenta, Metodo::VentanaOficial, None)),
            fallo: None,
        }
    }

    /// Un flujo que entra, con vencimiento.
    pub(crate) fn que_caduca_en(secreto: &str, cuenta: Cuenta, expira_en: f64) -> Self {
        Self {
            disponible: true,
            motivo: String::new(),
            sesion: Some((
                secreto.to_owned(),
                cuenta,
                Metodo::VentanaOficial,
                Some(expira_en),
            )),
            fallo: None,
        }
    }

    /// Un equipo que no puede abrir el acceso oficial.
    pub(crate) fn sin_ventana(motivo: &str) -> Self {
        Self {
            disponible: false,
            motivo: motivo.to_owned(),
            sesion: None,
            fallo: None,
        }
    }
}

impl FlujoOficial for FlujoFalso {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad {
            disponible: self.disponible,
            motivo: self.motivo.clone(),
            detalle: String::new(),
        }
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        if let Some(fallo) = self.fallo.clone() {
            return Err(fallo);
        }
        let (secreto, cuenta, metodo, expira_en) = self
            .sesion
            .clone()
            .expect("el flujo falso sin sesión debería traer un fallo");
        SesionObtenida::nueva(secreto, cuenta, metodo, expira_en)
            .ok_or_else(|| ErrorAcceso::Rechazado("sesión vacía".to_owned()))
    }
}

/// La cuenta sintética que usa el piloto: `userid = 4242`, que no existe en la USC.
pub(crate) fn cuenta_sintetica() -> Cuenta {
    Cuenta::nueva(4242, "Alumno de mentira").expect("la cuenta sintética es válida")
}

/// El reloj que usan casi todas las pruebas.
pub(crate) fn reloj() -> Arc<RelojFijo> {
    Arc::new(RelojFijo::en(1_765_000_000.0))
}

/// El reloj, como `Arc<dyn Reloj>`.
pub(crate) fn reloj_generico() -> Arc<dyn Reloj> {
    reloj()
}
