//! El llavero del sistema de verdad: Keychain, Administrador de credenciales y Secret Service.
//!
//! [`crate::almacen::Llavero`] es la costura; este módulo es la única implementación que habla con
//! el almacén del sistema operativo, y lo hace a través de `keyring` (una dependencia mantenida,
//! sin `unsafe` propio en este workspace). Nada de aquí toca el llavero de una persona cuando corre
//! bajo las pruebas: el binario de pruebas instala un constructor de credenciales de mentira antes
//! de crear la primera entrada, y a partir de ahí todo ocurre en memoria.
//!
//! # Qué se traduce y qué no
//!
//! `keyring::Error` es `#[non_exhaustive]` y su `Display` es de la crate: no se filtra al usuario.
//! Lo único que sale de aquí son las dos variantes de [`LlaveroError`]: «no está disponible» (el
//! llavero existe pero no deja entrar: un GNOME Keyring bloqueado, una sesión sin escritorio) y
//! «falló» (está y contestó mal). El valor de la credencial no aparece en ningún mensaje ni en el
//! `Debug` de los errores, porque nunca se formatea.
//!
//! # El almacén de mentira
//!
//! `keyring` cae en su almacén de mentira en silencio si para la plataforma no se compiló ningún
//! backend nativo: las entradas funcionarían, pero sin guardar nada en ningún sitio. Con la
//! política [`crate::almacen::Politica::SoloLlavero`] eso sería peor que un error, porque la sesión
//! se daría por guardada. Por eso [`LlaveroSistema::backend_compilado`] construye una entrada de
//! sonda —sin leer, escribir ni borrar nada— y mira de qué tipo es su credencial.
//!
//! Y cuando lo que hay es ese almacén de mentira, el mensaje de «no disponible» lo dice con esas
//! palabras —que el binario se compiló sin backend y no se guarda nada en ningún sitio— en vez de
//! nombrar un llavero del sistema que no existe: quien lo lea tiene que saber que no es cuestión de
//! desbloquear nada.

use crate::almacen::{Llavero, LlaveroError};

/// El servicio y el nombre de la entrada de sonda: inventados, y nunca leídos ni escritos.
const SERVICIO_DE_SONDA: &str = "campus-auth-sonda";
const NOMBRE_DE_SONDA: &str = "sonda";

/// El motivo que se enseña cuando el almacén del sistema no deja entrar.
///
/// A propósito no incluye el error de `keyring`: puede llevar rutas y detalles del sistema que no
/// le sirven a quien lo lee y que no se pueden prometer estables entre versiones.
const MOTIVO_SIN_ACCESO: &str = "el almacén del sistema no dio acceso a la credencial: puede estar bloqueado o no haber sesión de escritorio";

/// El motivo que se enseña cuando el «almacén» no es un almacén: el de mentira de `keyring`.
///
/// No es un llavero bloqueado ni un fallo del sistema, y decir «desbloquea el llavero» sería
/// mandar a alguien a arreglar algo que no existe. Lo que hay que arreglar es la compilación.
const MOTIVO_SIN_BACKEND: &str = "el binario se compiló sin backend de llavero y keyring usa su almacén de mentira: no se guarda nada en ningún sitio";

/// Qué implementación de `keyring` está detrás de este binario.
///
/// Se nombra explícitamente porque `keyring` elige el backend al compilar: si las features del
/// workspace cambiaran, la elección cambiaría sin que nadie lo pidiera, y con ella la política
/// [`crate::almacen::Politica::SoloLlavero`]. Este enum es lo que permite detectarlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// El Keychain de macOS (o de iOS).
    Keychain,
    /// El Administrador de credenciales de Windows.
    AdministradorDeCredenciales,
    /// Secret Service en Linux (GNOME Keyring, KWallet y compatibles).
    SecretService,
    /// El llavero del núcleo de Linux (`keyutils`), sin persistencia entre reinicios.
    Keyutils,
    /// El almacén de mentira de `keyring`: no guarda nada entre entradas ni entre procesos.
    AlmacenDeMentira,
    /// No se pudo ni construir la entrada de sonda: no se sabe qué hay detrás.
    Desconocido,
}

impl Backend {
    /// Si este backend es nativo de verdad: toca el almacén del sistema operativo.
    ///
    /// El de mentira de `keyring` no guarda nada y `Desconocido` es «no se pudo ni mirar»; ninguno
    /// de los dos toca el llavero de la persona que ejecuta las pruebas.
    #[must_use]
    pub fn es_nativo(self) -> bool {
        !matches!(self, Self::AlmacenDeMentira | Self::Desconocido)
    }

    /// La clave estable del backend (`keychain`, `credential_manager`, …), para el contrato JSON.
    ///
    /// No es texto para una persona: para eso está [`Backend::nombre`].
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Keychain => "keychain",
            Self::AdministradorDeCredenciales => "credential_manager",
            Self::SecretService => "secret_service",
            Self::Keyutils => "keyutils",
            Self::AlmacenDeMentira => "mock",
            Self::Desconocido => "unknown",
        }
    }

    /// El nombre legible del backend, el que se lee en un mensaje.
    #[must_use]
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Keychain => "Keychain (macOS)",
            Self::AdministradorDeCredenciales => "Administrador de credenciales (Windows)",
            Self::SecretService => "Secret Service / KWallet (Linux)",
            Self::Keyutils => "keyutils (Linux)",
            Self::AlmacenDeMentira => "almacén de mentira",
            Self::Desconocido => "llavero del sistema",
        }
    }

    /// El backend que le toca a este sistema operativo si `keyring` compiló el suyo.
    ///
    /// Es la respuesta *esperada* por plataforma, no la comprobada: para eso está
    /// [`LlaveroSistema::backend_compilado`], que mira lo que hay de verdad.
    #[must_use]
    pub fn de_sistema() -> Self {
        if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
            Self::Keychain
        } else if cfg!(target_os = "windows") {
            Self::AdministradorDeCredenciales
        } else if cfg!(target_os = "linux") {
            // Las features fijadas del workspace traen el combo `keyutils` + Secret Service: lo que
            // persiste entre reinicios es Secret Service, y es lo que se le dice a la persona.
            Self::SecretService
        } else {
            Self::Desconocido
        }
    }
}

/// El llavero del sistema operativo, a través de `keyring`.
///
/// Es sin estado salvo el backend que se decidió al construirlo: cada operación abre su propia
/// entrada (`keyring::Entry::new(servicio, nombre)`), que es lo que la crate espera. No guarda el
/// valor de nada, así que un `Debug` suyo no puede filtrar una credencial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlaveroSistema {
    backend: Backend,
}

impl LlaveroSistema {
    /// El llavero de este sistema.
    #[must_use]
    pub fn nuevo() -> Self {
        Self {
            backend: Backend::de_sistema(),
        }
    }

    /// Qué llavero dice este sistema que le toca.
    #[must_use]
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// El llavero del sistema **sólo si** `keyring` está en su almacén de mentira.
    ///
    /// Es el único constructor que puede usar una prueba. Devuelve `None` cuando detrás hay un
    /// backend nativo de verdad (Keychain, Credential Manager, Secret Service, keyutils) para que
    /// la prueba falle en vez de escribir en el llavero de la persona que ejecuta `cargo test`:
    /// pasó una vez, con una credencial sintética que acabó en el Keychain real y hubo que borrar a
    /// mano. Ver `docs/AUDIT-AUTH.md` § «Incidencia: pruebas contra el llavero real».
    #[must_use]
    pub fn nuevo_de_prueba() -> Option<Self> {
        // La sonda de `backend_compilado` mira el constructor que `keyring` tiene instalado de
        // verdad, no el `cfg` de la plataforma: es la única forma de saber si el almacén de mentira
        // está puesto.
        (Self::backend_compilado() == Backend::AlmacenDeMentira).then(Self::nuevo)
    }

    /// Qué backend ha usado `keyring` de verdad, sin tocar el almacén.
    ///
    /// Construye una entrada de sonda con un servicio y un nombre inventados y mira de qué tipo es
    /// su credencial: si es la de mentira, ningún backend nativo se compiló para esta plataforma.
    /// **No** llama a `get`, `set` ni `delete`: construir una credencial no accede al almacén en
    /// ninguna de las implementaciones nativas.
    ///
    /// Si ni siquiera se puede construir la entrada, [`Backend::Desconocido`]: no hay nada que
    /// prometer.
    #[must_use]
    pub fn backend_compilado() -> Backend {
        let Ok(entrada) = keyring::Entry::new(SERVICIO_DE_SONDA, NOMBRE_DE_SONDA) else {
            return Backend::Desconocido;
        };
        if entrada
            .get_credential()
            .is::<keyring::mock::MockCredential>()
        {
            Backend::AlmacenDeMentira
        } else {
            Backend::de_sistema()
        }
    }

    /// Si `keyring` acabó en su almacén de mentira, que no guarda nada.
    #[must_use]
    pub fn es_de_mentira() -> bool {
        Self::backend_compilado() == Backend::AlmacenDeMentira
    }

    /// La entrada de `keyring` para ese servicio y ese nombre.
    fn entrada(servicio: &str, nombre: &str) -> Result<keyring::Entry, LlaveroError> {
        keyring::Entry::new(servicio, nombre).map_err(|error| traducir(&error))
    }
}

impl Llavero for LlaveroSistema {
    fn plataforma(&self) -> &'static str {
        self.backend.nombre()
    }

    fn leer(&self, servicio: &str, nombre: &str) -> Result<Option<String>, LlaveroError> {
        match Self::entrada(servicio, nombre)?.get_password() {
            Ok(valor) => Ok(Some(valor)),
            // No tener credencial no es un fallo: es que este equipo no ha entrado nunca.
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(traducir(&error)),
        }
    }

    fn escribir(&self, servicio: &str, nombre: &str, valor: &str) -> Result<(), LlaveroError> {
        Self::entrada(servicio, nombre)?
            .set_password(valor)
            .map_err(|error| traducir(&error))
    }

    fn borrar(&self, servicio: &str, nombre: &str) -> Result<(), LlaveroError> {
        match Self::entrada(servicio, nombre)?.delete_credential() {
            // Borrar lo que no está deja las cosas como estaban, que es lo que se pedía.
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(traducir(&error)),
        }
    }
}

/// Traduce un error de `keyring` a la costura de este crate.
///
/// «Sin acceso al almacén» es una condición que la política de escritorio tiene que saber
/// distinguir: se le dice a la persona que desbloquee el llavero en vez de dar el fallo por raro.
/// Todo lo demás —plataforma rota, codificación imposible, atributo demasiado largo— es un fallo
/// del almacén, y el mensaje no lleva el error original.
fn traducir(error: &keyring::Error) -> LlaveroError {
    if matches!(error, keyring::Error::NoStorageAccess(_)) {
        return sin_acceso();
    }
    LlaveroError::Fallo
}

/// «No hay acceso», contando **qué** hay detrás: el llavero del sistema o el almacén de mentira.
///
/// Si el backend compilado es el de mentira, el mensaje no nombra la plataforma: nombrar el
/// Keychain en un binario que no lo tiene haría creer que el problema es un llavero bloqueado
/// cuando el problema es que la credencial no se guarda en ninguna parte.
fn sin_acceso() -> LlaveroError {
    if LlaveroSistema::es_de_mentira() {
        return LlaveroError::NoDisponible {
            plataforma: Backend::AlmacenDeMentira.nombre(),
            motivo: MOTIVO_SIN_BACKEND,
        };
    }
    LlaveroError::NoDisponible {
        plataforma: Backend::de_sistema().nombre(),
        motivo: MOTIVO_SIN_ACCESO,
    }
}
