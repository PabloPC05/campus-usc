//! El acceso oficial interactivo: la persona entra por la web de la USC, en su equipo.
//!
//! Implementa [`crate::sesion::FlujoOficial`] componiendo tres piezas inyectadas —abrir la página
//! oficial en un perfil dedicado, recoger la sesión de ese perfil, y validarla contra el sitio— sin
//! capturar contraseñas, sin leer el navegador personal, sin automatizar MFA y sin reusar OAuth de
//! nadie. Donde no hay mecanismo legítimo, el flujo lo dice y no inventa una vía.
//!
//! Lo que este módulo **no** hace, y no es un olvido:
//!
//! * No pide usuario, contraseña ni segundo factor. Eso lo escribe la persona en la página de la
//!   USC; aquí no hay ni un campo donde meterlo, ni un teclado que simular.
//! * No lee el perfil del navegador personal de nadie. La única ruta que conoce es la que abrió
//!   este intento ([`Apertura`]): si [`RecogerSesion`] necesita algo más, no puede pedírselo a este
//!   flujo, porque no lo tiene.
//! * No inventa el camino. [`Mecanismo`] enumera los que se consideran legítimos y dice cuáles
//!   existen hoy; el que no existe no se simula.
//! * No duerme con temporizadores propios. La espera es una pieza inyectada ([`Espera`]), así que
//!   una prueba recorre el bucle entero sin que pase un segundo de verdad.
//!
//! El flujo compone, no sustituye: la sesión que devuelve es la que [`RecogerSesion`] encontró en el
//! perfil dedicado, con la cuenta y el vencimiento que trajera. Este módulo no rellena huecos: no
//! hay ninguna rama en la que se devuelva una sesión vacía ni en la que se invente un `expira_en`.

use std::path::PathBuf;
use std::sync::Arc;

use crate::reloj::{Reloj, RelojSistema};
use crate::sesion::{Disponibilidad, ErrorAcceso, FlujoOficial, Peticion, SesionObtenida};

/// Cuánto se espera a que la persona termine de entrar, si nadie dice otra cosa.
pub const LIMITE_POR_DEFECTO: f64 = 300.0;

/// Cada cuánto se mira si ya hay sesión en el perfil dedicado, si nadie dice otra cosa.
pub const PASO_POR_DEFECTO: f64 = 0.25;

/// El motivo estable de «se acabó el tiempo y no hubo sesión».
pub const MOTIVO_TIEMPO_AGOTADO: &str =
    "tiempo agotado esperando a que termines de entrar en la web de la USC";

/// El motivo estable de «la sesión que apareció es de otra cuenta».
pub const MOTIVO_CUENTA_DISTINTA: &str =
    "la sesión que apareció es de otra cuenta y no se usa ni se guarda";

/// El código del contrato cuando no hay ninguna vía legítima conectada.
pub const MOTIVO_SIN_MECANISMO: &str = "no_flow";

/// Cómo se obtiene la sesión, de los caminos que se consideran legítimos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mecanismo {
    /// La web oficial de la USC en un navegador, con un perfil dedicado de esta aplicación.
    VentanaOficial,
    /// Un servicio de fichas del proveedor (OAuth 2.0 / OIDC), si la universidad publicara uno
    /// utilizable por esta aplicación. Hoy no existe y no se simula que exista.
    ServicioDeFichas,
}

impl Mecanismo {
    /// El nombre corto del mecanismo, para mensajes y documentos.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::VentanaOficial => "ventana_oficial",
            Self::ServicioDeFichas => "servicio_de_fichas",
        }
    }

    /// Si ese camino existe hoy, con independencia de que este binario lo tenga conectado.
    ///
    /// La ventana oficial existe: es la web de la USC, que ya está. Un servicio de fichas para esta
    /// aplicación no existe, y por eso [`Mecanismo::ServicioDeFichas`] contesta que no: pedir uno
    /// con credenciales de la aplicación sería inventarse un cliente que la universidad no autorizó.
    #[must_use]
    pub fn disponible_hoy(self) -> bool {
        matches!(self, Self::VentanaOficial)
    }
}

/// Lo que el flujo le pide a quien abre el navegador. Sin contraseña, sin usuario y sin MFA:
/// eso lo escribe la persona en la página oficial.
#[derive(Debug, Clone, PartialEq)]
pub struct Apertura {
    /// Identificador opaco del intento. No lleva nada de la persona ni de su cuenta.
    pub intento: String,
    /// El perfil DEDICADO de esta aplicación (nunca el del navegador personal).
    pub perfil: PathBuf,
    /// La URL oficial, sin parámetros de credencial.
    pub url: String,
    /// Cuándo se abrió, en segundos desde la época.
    pub abierta_en: f64,
}

/// Abre la web oficial en un navegador con un perfil dedicado.
///
/// Quien lo implemente es el único que sabe de navegadores y de ventanas; este crate no trae
/// ninguno. El contrato es corto y estricto: el perfil que se use tiene que ser uno dedicado a esta
/// aplicación, y la URL, la oficial, sin nada que se parezca a una credencial.
pub trait AbrirOficial: Send + Sync {
    /// Qué puede hacer este equipo, sin abrir nada.
    fn disponibilidad(&self) -> Disponibilidad;

    /// Abre la web oficial una vez y devuelve por dónde seguir.
    ///
    /// # Errors
    ///
    /// [`ErrorAcceso::NoDisponible`] si el equipo no puede abrir nada, y [`ErrorAcceso::Rechazado`]
    /// si se intentó y no se pudo.
    fn abrir(&self, peticion: &Peticion) -> Result<Apertura, ErrorAcceso>;
}

/// Recoge la sesión del perfil dedicado del intento. `Ok(None)` = todavía no ha terminado.
///
/// No recibe nombre de navegador, ni ruta de perfil por defecto, ni nada que permita leer el
/// navegador personal: solo la [`Apertura`] que abrió este flujo.
pub trait RecogerSesion: Send + Sync {
    /// La sesión, si ya está, o `None` si la persona sigue entrando.
    ///
    /// # Errors
    ///
    /// [`ErrorAcceso::Rechazado`] si el intento se acabó por su cuenta (la persona canceló, la
    /// ventana se cerró): no es un fallo del programa y se propaga tal cual.
    fn recoger(
        &self,
        apertura: &Apertura,
        ahora: f64,
    ) -> Result<Option<SesionObtenida>, ErrorAcceso>;
}

/// Comprueba contra el sitio que la sesión vale y de quién es, antes de guardarla.
///
/// Si para validar hace falta el `sesskey` de la sesión (Moodle lo pide para las escrituras), está
/// en [`SesionObtenida::contexto`]; la cookie, en [`SesionObtenida::con_secreto`]. Fuera de esos dos
/// cierres, el validador no puede quedarse con el valor.
pub trait ValidarSesion: Send + Sync {
    /// Que la sesión sirve y es de quien dice.
    ///
    /// # Errors
    ///
    /// [`ErrorAcceso::Rechazado`] si el sitio no la acepta o la cuenta no cuadra.
    fn validar(&self, sesion: &SesionObtenida) -> Result<(), ErrorAcceso>;
}

/// La espera, inyectada: la biblioteca no duerme con temporizadores propios en las pruebas.
pub trait Espera: Send + Sync {
    /// Espera los segundos que se le piden.
    fn dormir(&self, segundos: f64);
}

/// La espera de verdad: `std::thread::sleep`.
#[derive(Debug, Clone, Copy, Default)]
pub struct EsperaReal;

impl Espera for EsperaReal {
    fn dormir(&self, segundos: f64) {
        // Un plazo no positivo o imposible no se duerme: dormir «nada» es no dormir, y pasar un
        // valor así a `Duration` haría entrar en pánico a un bucle que solo estaba esperando.
        if segundos.is_finite() && segundos > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(segundos));
        }
    }
}

/// Una espera que no espera: para pruebas y para recorrer el bucle sin reloj de pared.
#[derive(Debug, Clone, Copy, Default)]
pub struct EsperaNula;

impl Espera for EsperaNula {
    fn dormir(&self, _segundos: f64) {}
}

/// El acceso oficial interactivo: abrir, recoger, validar, esperar.
///
/// Las tres piezas del camino son inyectadas y solo la validación es opcional, porque hay despliegues
/// donde el sitio no ofrece una comprobación barata; abrir y recoger no lo son, porque un flujo que
/// no abre nada o que no recoge nada no es un flujo.
pub struct AccesoInteractivo {
    abrir: Arc<dyn AbrirOficial>,
    recoger: Arc<dyn RecogerSesion>,
    validador: Option<Arc<dyn ValidarSesion>>,
    espera: Arc<dyn Espera>,
    limite_segundos: f64,
    paso_segundos: f64,
    reloj: Arc<dyn Reloj>,
}

impl std::fmt::Debug for AccesoInteractivo {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("AccesoInteractivo")
            .field("validador", &self.validador.is_some())
            .field("limite_segundos", &self.limite_segundos)
            .field("paso_segundos", &self.paso_segundos)
            .finish_non_exhaustive()
    }
}

impl AccesoInteractivo {
    /// El acceso con las dos piezas imprescindibles: abrir y recoger.
    ///
    /// Todo lo demás tiene un valor por defecto razonable ([`LIMITE_POR_DEFECTO`],
    /// [`PASO_POR_DEFECTO`], la espera real y el reloj del sistema) que se cambia con los
    /// constructores encadenados.
    #[must_use]
    pub fn nuevo(abrir: Arc<dyn AbrirOficial>, recoger: Arc<dyn RecogerSesion>) -> Self {
        Self {
            abrir,
            recoger,
            validador: None,
            espera: Arc::new(EsperaReal),
            limite_segundos: LIMITE_POR_DEFECTO,
            paso_segundos: PASO_POR_DEFECTO,
            reloj: Arc::new(RelojSistema),
        }
    }

    /// Comprueba la sesión contra el sitio antes de devolverla.
    #[must_use]
    pub fn con_validador(mut self, validador: Arc<dyn ValidarSesion>) -> Self {
        self.validador = Some(validador);
        self
    }

    /// Cambia cómo se espera entre intentos.
    #[must_use]
    pub fn con_espera(mut self, espera: Arc<dyn Espera>) -> Self {
        self.espera = espera;
        self
    }

    /// Cambia el tiempo máximo de espera.
    ///
    /// Un valor que no sirve para acotar (negativo, cero, infinito o `NaN`) se guarda como `0.0`:
    /// el bucle sigue dando una oportunidad a [`RecogerSesion`] y termina. Un límite imposible no
    /// puede convertirse en un bucle sin fin.
    #[must_use]
    pub fn con_limite(mut self, segundos: f64) -> Self {
        self.limite_segundos = if segundos.is_finite() && segundos > 0.0 {
            segundos
        } else {
            0.0
        };
        self
    }

    /// Cambia el reloj del que sale el `ahora` que se le pasa a [`RecogerSesion`].
    #[must_use]
    pub fn con_reloj(mut self, reloj: Arc<dyn Reloj>) -> Self {
        self.reloj = reloj;
        self
    }

    /// Lo que hay que hacer con la sesión recogida antes de entregarla: cuenta y validación.
    fn aceptar(
        &self,
        peticion: &Peticion,
        sesion: SesionObtenida,
    ) -> Result<SesionObtenida, ErrorAcceso> {
        // Separación de cuenta: una renovación conoce la cuenta que espera, y la sesión de otra
        // persona no la sustituye ni se toca. Se rechaza en vez de reintentar, porque insistir con
        // una sesión ajena es justo lo que no se hace. Una sesión sin cuenta —un token pegado— no
        // puede confirmar que sea la que se esperaba, así que tampoco pasa esta puerta.
        if let Some(esperada) = &peticion.cuenta_esperada
            && sesion.cuenta() != Some(esperada)
        {
            return Err(ErrorAcceso::Rechazado(MOTIVO_CUENTA_DISTINTA.to_owned()));
        }
        if let Some(validador) = self.validador.as_ref() {
            validador.validar(&sesion)?;
        }
        Ok(sesion)
    }
}

impl FlujoOficial for AccesoInteractivo {
    fn disponibilidad(&self) -> Disponibilidad {
        self.abrir.disponibilidad()
    }

    /// Abre una vez, espera a que la persona entre y devuelve lo que aparezca en el perfil dedicado.
    ///
    /// # Errors
    ///
    /// [`ErrorAcceso::NoDisponible`] si este equipo no puede abrir el camino oficial (y entonces no
    /// se abre nada), y [`ErrorAcceso::Rechazado`] si el tiempo se agota, si la sesión es de otra
    /// cuenta, si el validador no la acepta o si el intento se canceló. En ninguno de esos casos se
    /// devuelve una sesión.
    fn obtener(&self, peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        let disponibilidad = self.abrir.disponibilidad();
        if !disponibilidad.disponible {
            return Err(ErrorAcceso::NoDisponible(texto_de(&disponibilidad)));
        }
        // Una sola apertura por intento: reintentar la ventana por detrás de la persona no es
        // esperar, es otra cosa.
        let apertura = self.abrir.abrir(peticion)?;
        let inicio = self.reloj.ahora();
        // El paso nunca es cero, pero se acota por si alguien lo cambiara: un paso nulo haría que
        // el tope de abajo no avanzara.
        let paso = if self.paso_segundos > 0.0 {
            self.paso_segundos
        } else {
            PASO_POR_DEFECTO
        };
        let mut esperado = 0.0_f64;
        loop {
            let ahora = self.reloj.ahora();
            if let Some(sesion) = self.recoger.recoger(&apertura, ahora)? {
                return self.aceptar(peticion, sesion);
            }
            // Dos topes y no uno: el reloj inyectado y el tiempo que este bucle dice haber
            // esperado. Con un reloj parado y una espera nula, el bucle termina igual.
            if ahora - inicio >= self.limite_segundos || esperado >= self.limite_segundos {
                return Err(ErrorAcceso::Rechazado(MOTIVO_TIEMPO_AGOTADO.to_owned()));
            }
            self.espera.dormir(paso);
            esperado += paso;
        }
    }
}

/// El flujo que dice que no, con motivo, cuando no hay vía legítima.
///
/// Es el sustituto documentado de [`crate::sesion::FlujoBloqueado`] para quien compone el binario:
/// mismo «no», con el inventario de mecanismos a la vista. Ni abre una ventana, ni toca un perfil,
/// ni pide nada.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProveedorBloqueado;

impl ProveedorBloqueado {
    /// El flujo bloqueado.
    #[must_use]
    pub fn nuevo() -> Self {
        Self
    }

    /// La frase que explica qué falta, sin prometer nada.
    fn detalle() -> String {
        format!(
            "ningún mecanismo legítimo está conectado en este binario ({} existe hoy pero no se ha abierto nada; {} no existe): el adaptador está bloqueado a propósito y no se ha abierto nada (ver rust/docs/AUTH-SESION.md)",
            Mecanismo::VentanaOficial.como_texto(),
            Mecanismo::ServicioDeFichas.como_texto()
        )
    }
}

impl FlujoOficial for ProveedorBloqueado {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad::no_con(MOTIVO_SIN_MECANISMO, &Self::detalle())
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        Err(ErrorAcceso::NoDisponible(format!(
            "{} ({MOTIVO_SIN_MECANISMO})",
            Self::detalle()
        )))
    }
}

/// El motivo de una [`Disponibilidad::no`] como mensaje, con el detalle si lo hay.
fn texto_de(disponibilidad: &Disponibilidad) -> String {
    let motivo = disponibilidad.motivo.trim();
    let detalle = disponibilidad.detalle.trim();
    match (motivo.is_empty(), detalle.is_empty()) {
        (false, false) => format!("{detalle} ({motivo})"),
        (false, true) => motivo.to_owned(),
        (true, false) => detalle.to_owned(),
        (true, true) => "este equipo no puede abrir el acceso oficial".to_owned(),
    }
}
