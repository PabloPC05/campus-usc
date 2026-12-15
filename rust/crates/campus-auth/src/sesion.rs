//! La sesión del Campus: estados, autorización local explícita y el contrato opaco del transporte.
//!
//! Este módulo es el dueño de **cuándo** hay sesión, **de quién** es y **hasta cuándo** vale. No
//! habla con la red: el acceso oficial —la ventana en la web de la USC, la cuenta recordada— se
//! pide a un [`FlujoOficial`] inyectado, y lo que se guarda es lo que ese flujo devuelve. Esa
//! frontera es lo que permite probar todo el ciclo de vida sin Campus, sin navegador y sin
//! llavero, y lo que impide que un transporte HTTP decida por su cuenta que hay sesión.
//!
//! Reglas que este módulo sostiene, portadas del oráculo (#34) y de #40:
//!
//! * **Nada entra sin una persona.** [`Gestor::autorizar`] exige un [`Consentimiento`] local
//!   explícito, y el consentimiento del correo no sirve para el Campus: son dos conexiones con
//!   dos dueños. No hay ningún camino que abra un acceso «porque tocaba».
//! * **La sesión que se captura y la que hay.** Toda escritura comprueba, antes de guardar, que la
//!   generación no cambió mientras el flujo trabajaba: si alguien cerró sesión en medio, la
//!   respuesta se descarta en vez de revivir lo cerrado.
//! * **Caducada o revocada no se usan.** [`SesionAutorizada`] es la única puerta al secreto, lleva
//!   su vencimiento y su generación, y [`Gestor::con_sesion`] vuelve a comprobar la generación
//!   cuando la respuesta ya está: si la sesión cambió, la respuesta no vale.
//! * **Cuenta y generación van separadas.** La cuenta (`user_id` de Moodle) se guarda con la
//!   sesión, así que una sesión de otra cuenta nunca hereda la anterior ni su caché. Al olvidar o
//!   revocar se borran las dos cosas: lo viejo no se hereda.
//! * **Ni una contraseña, ni una cookie del navegador de nadie.** Lo que el flujo devuelve es la
//!   sesión que la web oficial emitió; este módulo no pide credenciales, no lee perfiles ajenos y
//!   no guarda nada fuera del llavero o del archivo privado del almacén.
//! * **Sin temporizadores.** No hay renovación de fondo, ni «keepalive», ni hilo que despierte:
//!   renovar es una llamada que alguien hace ([`Gestor::renovar`]) y, si no la hace, la sesión
//!   caduca y se dice.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::almacen::{Almacen, CLAVE_SESION, ErrorAlmacen, Origen, ruta_cerrojo};
use crate::archivo::escribir_privado;
use crate::cerrojo::Cerrojo;
use crate::generacion::{Generacion, Generaciones};
use crate::reloj::{Reloj, RelojSistema};
use crate::secreto::Secreto;

/// El nombre del archivo donde vive de quién es la sesión y hasta cuándo vale. No tiene secretos.
pub const NOMBRE_METADATOS: &str = "sesion.json";

/// La versión del formato de ese archivo.
pub const FORMATO_METADATOS: i64 = 2;

/// El motivo con el que se sube la generación al entrar.
pub const MOTIVO_ENTRADA: &str = "session_started";

/// El motivo de una renovación.
pub const MOTIVO_RENOVACION: &str = "session_renewed";

/// El motivo de un cierre local (`campus salir`), el que deja el estado en «revocada».
pub const MOTIVO_REVOCACION: &str = "session_revoked";

/// El motivo de olvidar la copia local sin tocar la del Campus.
pub const MOTIVO_OLVIDO: &str = "session_forgotten";

/// Segundos que se espera el cerrojo del archivo de metadatos.
const CERROJO_ESPERA: f64 = 5.0;

/// Segundos tras los que ese cerrojo se considera abandonado.
const CERROJO_ESTANCAMIENTO: f64 = 30.0;

/// De quién es la sesión, según Moodle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cuenta {
    /// El `userid` con el que Moodle firma los permisos.
    pub user_id: i64,
    /// El nombre visible, sin nada que identifique una credencial.
    pub etiqueta: String,
}

impl Cuenta {
    /// Una cuenta válida, o `None` si el `user_id` no sirve para separar nada.
    #[must_use]
    pub fn nueva(user_id: i64, etiqueta: &str) -> Option<Self> {
        if user_id <= 0 {
            return None;
        }
        Some(Self {
            user_id,
            etiqueta: etiqueta.trim().to_owned(),
        })
    }

    /// La forma del contrato JSON.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({ "user_id": self.user_id, "label": self.etiqueta })
    }
}

/// Por dónde se obtuvo la sesión.
///
/// Los dos primeros son los caminos oficiales del oráculo (ventana y cuenta recordada). El tercero
/// es el del acceso **local** de la fase 2: un token REST de mínimo privilegio que una persona pega
/// en su propio equipo, sin navegador, sin cookies, sin OAuth y sin MFA. Es un método distinto a
/// propósito y no se disfraza de ninguno de los otros dos: un lector del contrato tiene que poder
/// saber que esta sesión no salió de una ventana de la USC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metodo {
    /// La ventana del navegador en la web oficial de la USC.
    VentanaOficial,
    /// La cuenta recordada, sin ventana.
    RenovacionSilenciosa,
    /// Un token REST de mínimo privilegio pegado en este equipo (`rust/docs/ACCESO-LOCAL.md`).
    TokenPegado,
}

impl Metodo {
    /// El nombre del contrato (`browser_window`, `silent_renewal`, `pasted_rest_token`).
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::VentanaOficial => "browser_window",
            Self::RenovacionSilenciosa => "silent_renewal",
            Self::TokenPegado => "pasted_rest_token",
        }
    }

    /// El método a partir de su nombre en el contrato.
    #[must_use]
    pub fn desde_texto(texto: &str) -> Option<Self> {
        match texto {
            "browser_window" => Some(Self::VentanaOficial),
            "silent_renewal" => Some(Self::RenovacionSilenciosa),
            "pasted_rest_token" => Some(Self::TokenPegado),
            _ => None,
        }
    }
}

/// De qué conexión es un consentimiento. Hay dos, y no se mezclan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ambito {
    /// El Campus Virtual.
    Campus,
    /// El correo de la USC, que es de su asistente y no de este módulo.
    Correo,
}

/// La autorización local explícita: quién la dio, cuándo y para qué.
///
/// No se puede construir por accidente ni desde una cadena vacía, y no hay `Default`: si un
/// llamante no tiene una, no puede llamar a [`Gestor::autorizar`]. Eso es el «autorización local
/// explícita» del contrato, en el sistema de tipos en vez de en un comentario.
#[derive(Debug, Clone, PartialEq)]
pub struct Consentimiento {
    por: String,
    concedido_en: f64,
    ambito: Ambito,
}

impl Consentimiento {
    /// El consentimiento de una persona delante del equipo, o `None` si no hay persona.
    #[must_use]
    pub fn local(por: &str, concedido_en: f64, ambito: Ambito) -> Option<Self> {
        let limpio = por.trim();
        if limpio.is_empty() {
            return None;
        }
        Some(Self {
            por: limpio.to_owned(),
            concedido_en,
            ambito,
        })
    }

    /// Para qué se dio.
    #[must_use]
    pub fn ambito(&self) -> Ambito {
        self.ambito
    }

    /// Cuándo se dio, en segundos desde la época.
    #[must_use]
    pub fn concedido_en(&self) -> f64 {
        self.concedido_en
    }

    /// La forma del contrato JSON: no lleva el valor de nada.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({
            "by": self.por,
            "granted_at": self.concedido_en,
            "scope": match self.ambito {
                Ambito::Campus => "campus",
                Ambito::Correo => "email",
            },
        })
    }
}

/// Qué puede hacer este equipo para entrar, sin abrir nada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disponibilidad {
    /// Si hay un camino oficial disponible aquí.
    pub disponible: bool,
    /// Por qué no lo hay (`no_browser`, `no_screen`, `no_flow`, …), o vacío.
    pub motivo: String,
    /// La misma razón, escrita para una persona. Vacía si el motivo ya se explica solo.
    pub detalle: String,
}

impl Disponibilidad {
    /// Un equipo que puede entrar por la ventana oficial.
    #[must_use]
    pub fn si() -> Self {
        Self {
            disponible: true,
            motivo: String::new(),
            detalle: String::new(),
        }
    }

    /// Un equipo que no puede, con el código del contrato como motivo.
    #[must_use]
    pub fn no(motivo: &str) -> Self {
        Self {
            disponible: false,
            motivo: motivo.to_owned(),
            detalle: String::new(),
        }
    }

    /// Un equipo que no puede, con el código y una frase que se entiende.
    #[must_use]
    pub fn no_con(motivo: &str, detalle: &str) -> Self {
        Self {
            disponible: false,
            motivo: motivo.to_owned(),
            detalle: detalle.to_owned(),
        }
    }
}

/// Lo que se le pide al flujo oficial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peticion {
    /// La cuenta que se espera, si se sabe (una renovación la conoce; la primera entrada no).
    pub cuenta_esperada: Option<Cuenta>,
    /// `login` o `renewal`, para que el flujo elija su camino.
    pub motivo: String,
}

impl Peticion {
    /// Una entrada nueva.
    #[must_use]
    pub fn entrada() -> Self {
        Self {
            cuenta_esperada: None,
            motivo: "login".to_owned(),
        }
    }

    /// Una renovación de la cuenta que ya estaba.
    #[must_use]
    pub fn renovacion(cuenta: Cuenta) -> Self {
        Self {
            cuenta_esperada: Some(cuenta),
            motivo: "renewal".to_owned(),
        }
    }
}

/// Lo que el flujo obtuvo: la sesión, de quién es (si se sabe) y por dónde entró.
///
/// La cuenta es opcional porque hay un camino —el token REST pegado— en el que **no se puede saber
/// sin preguntar al Campus**, y preguntarlo aquí sería abrir una petición de red en el único sitio
/// que está escrito para no hacer ninguna. Una sesión sin cuenta no hereda nada de nadie: la
/// primera lectura que sí hable con el Campus dirá de quién es, y hasta entonces el contrato dice
/// `account: null` en vez de inventarse un `user_id`.
pub struct SesionObtenida {
    secreto: Secreto,
    cuenta: Option<Cuenta>,
    metodo: Metodo,
    expira_en: Option<f64>,
}

impl std::fmt::Debug for SesionObtenida {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("SesionObtenida")
            .field("secreto", &self.secreto)
            .field("cuenta", &self.cuenta)
            .field("metodo", &self.metodo)
            .field("expira_en", &self.expira_en)
            .finish()
    }
}

impl SesionObtenida {
    /// Una sesión obtenida por un camino oficial. El secreto no puede estar vacío.
    #[must_use]
    pub fn nueva(
        secreto: impl Into<String>,
        cuenta: Cuenta,
        metodo: Metodo,
        expira_en: Option<f64>,
    ) -> Option<Self> {
        Self::con(secreto, Some(cuenta), metodo, expira_en)
    }

    /// Una sesión de la que todavía no se sabe de quién es (el token REST pegado).
    #[must_use]
    pub fn sin_cuenta(
        secreto: impl Into<String>,
        metodo: Metodo,
        expira_en: Option<f64>,
    ) -> Option<Self> {
        Self::con(secreto, None, metodo, expira_en)
    }

    fn con(
        secreto: impl Into<String>,
        cuenta: Option<Cuenta>,
        metodo: Metodo,
        expira_en: Option<f64>,
    ) -> Option<Self> {
        let secreto = Secreto::nuevo(secreto);
        if secreto.esta_vacio() {
            return None;
        }
        Some(Self {
            secreto,
            cuenta,
            metodo,
            expira_en,
        })
    }

    /// De quién es, si el flujo lo sabía sin preguntar al Campus.
    #[must_use]
    pub fn cuenta(&self) -> Option<&Cuenta> {
        self.cuenta.as_ref()
    }

    /// Por dónde se obtuvo.
    #[must_use]
    pub fn metodo(&self) -> Metodo {
        self.metodo
    }

    /// Hasta cuándo vale, si el Campus lo dijo.
    #[must_use]
    pub fn expira_en(&self) -> Option<f64> {
        self.expira_en
    }
}

/// Por qué el flujo oficial no pudo dar una sesión.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorAcceso {
    /// Este equipo no puede abrir el camino oficial.
    #[error("{0}")]
    NoDisponible(String),
    /// Se intentó y no terminó (la persona canceló, la ventana se cerró, el tiempo se agotó).
    #[error("{0}")]
    Rechazado(String),
}

/// El camino oficial, inyectado.
///
/// Implementarlo es lo que hace falta para usar un acceso de verdad: la ventana del navegador o la
/// cuenta recordada. Este crate no trae ninguno (`FlujoBloqueado`) porque el acceso real todavía no
/// está autorizado, y un adaptador bloqueado con un error explícito es mejor que uno que finge.
pub trait FlujoOficial: Send + Sync {
    /// Qué puede hacer este equipo, sin abrir nada y sin pedir nada.
    fn disponibilidad(&self) -> Disponibilidad;

    /// Intenta entrar y devuelve la sesión, o por qué no.
    fn obtener(&self, peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso>;
}

/// El flujo de este binario: bloqueado a propósito, con un error que se lee.
///
/// Port de `campus_usc_core.auth_flow`, del que aquí solo queda la costura: la escalera completa
/// (ventana, perfil aislado, exportador de Safari) es de la fase 2 y de su dueño. Lo que sí está
/// aquí es lo que la hace segura: el consentimiento local, la comprobación de generación, el
/// llavero y el estado con caducidad y revocación.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlujoBloqueado;

impl FlujoBloqueado {
    /// El flujo bloqueado.
    #[must_use]
    pub fn nuevo() -> Self {
        Self
    }
}

impl FlujoOficial for FlujoBloqueado {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad::no_con(
            "no_flow",
            "el adaptador está bloqueado a propósito y no se ha abierto nada (ver rust/docs/AUTH-SESION.md)",
        )
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        Err(ErrorAcceso::NoDisponible(
            "no hay un flujo de acceso oficial conectado en este binario: el adaptador está bloqueado a propósito y no se ha abierto nada (ver rust/docs/AUTH-SESION.md)".to_owned(),
        ))
    }
}

/// El estado de la conexión del Campus, con los nombres del contrato de #40.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Estado {
    /// No hay sesión guardada.
    SinSesion,
    /// Hay un intento en marcha.
    Autorizando,
    /// Hay sesión guardada y vale.
    Conectada,
    /// La sesión guardada ya no vale (venció).
    Caducada,
    /// La sesión se cerró o se revocó en este equipo.
    Revocada,
    /// El último intento no terminó; `codigo` dice por qué, sin secretos.
    Error {
        /// Un código estable del contrato (`no_browser`, `keyring_unavailable`, …).
        codigo: String,
    },
}

impl Estado {
    /// El nombre del contrato: `disconnected`, `connecting`, `connected`, `expired`, `error`.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::SinSesion | Self::Revocada => "disconnected",
            Self::Autorizando => "connecting",
            Self::Conectada => "connected",
            Self::Caducada => "expired",
            Self::Error { .. } => "error",
        }
    }

    /// La forma del contrato JSON, con el código cuando lo hay.
    #[must_use]
    pub fn como_json(&self) -> Value {
        match self {
            Self::Error { codigo } => json!({ "state": self.como_texto(), "code": codigo }),
            _ => json!({ "state": self.como_texto() }),
        }
    }
}

/// Lo que puede fallar al usar la sesión. Ni un mensaje lleva el valor de nada.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorSesion {
    /// No hay sesión guardada.
    #[error("No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.")]
    SinSesion,
    /// La sesión venció.
    #[error("La sesión guardada del Campus Virtual ya no vale. Vuelve a entrar para renovarla.")]
    Caducada,
    /// La sesión se cerró en este equipo.
    #[error("La sesión del Campus Virtual se cerró en este equipo. Vuelve a entrar.")]
    Revocada,
    /// El consentimiento es de la otra conexión.
    #[error("Ese consentimiento es del correo, no del Campus: cada conexión tiene su dueño.")]
    AmbitoAjeno,
    /// No hay una persona detrás del consentimiento.
    #[error("Hace falta una persona delante: no hay autorización local explícita para entrar.")]
    SinAutorizacionLocal,
    /// Este equipo no puede abrir el acceso oficial.
    #[error("Este equipo no puede abrir el acceso oficial: {detalle}.")]
    FlujoNoDisponible {
        /// El código del contrato (`no_browser`, `no_screen`, `no_flow`, …).
        motivo: String,
        /// La misma razón escrita para una persona.
        detalle: String,
    },
    /// Se intentó y no terminó.
    #[error("El acceso oficial no terminó: {detalle}.")]
    AccesoFallido {
        /// Qué dijo el flujo, sin secretos.
        detalle: String,
    },
    /// La sesión cambió mientras se trabajaba con ella.
    #[error(
        "La sesión cambió mientras se pedía: la respuesta es de una sesión que ya no existe y se descarta."
    )]
    GeneracionCambiada,
    /// No se pudo anotar de quién es la sesión ni hasta cuándo vale.
    #[error("No se pudo guardar la información de la sesión en este equipo.")]
    MetadatosNoEscribibles,
    /// El almacén de credenciales falló.
    #[error(transparent)]
    Almacen(#[from] ErrorAlmacen),
}

impl ErrorSesion {
    /// Un código estable y sin secretos, para que una interfaz lo traduzca ella misma.
    #[must_use]
    pub fn codigo(&self) -> String {
        match self {
            Self::SinSesion => "no_session".to_owned(),
            Self::Caducada => "session_expired".to_owned(),
            Self::Revocada => "session_revoked".to_owned(),
            Self::AmbitoAjeno => "wrong_scope".to_owned(),
            Self::SinAutorizacionLocal => "needs_person".to_owned(),
            Self::FlujoNoDisponible { motivo, .. } => {
                if motivo.trim().is_empty() {
                    "flow_unavailable".to_owned()
                } else {
                    motivo.clone()
                }
            }
            Self::AccesoFallido { .. } => "cancelled".to_owned(),
            Self::GeneracionCambiada => "generation_changed".to_owned(),
            Self::MetadatosNoEscribibles => "state_unwritable".to_owned(),
            Self::Almacen(error) => error.codigo().to_owned(),
        }
    }

    /// Qué puede hacer una persona, con el vocabulario de #40 (o nada).
    #[must_use]
    pub fn accion(&self) -> &'static str {
        match self {
            Self::SinSesion | Self::Caducada | Self::Revocada => "renew_session",
            Self::SinAutorizacionLocal => "open_window",
            Self::GeneracionCambiada => "retry",
            Self::Almacen(error) => match error {
                ErrorAlmacen::LlaveroNoDisponible(_) | ErrorAlmacen::ArchivoPrivadoNoEscribible => {
                    "check_os_keyring"
                }
                _ => "",
            },
            Self::AmbitoAjeno
            | Self::FlujoNoDisponible { .. }
            | Self::AccesoFallido { .. }
            | Self::MetadatosNoEscribibles => "",
        }
    }

    /// El error como lo lee una interfaz: `{"code", "message", "action"}`, el contrato de #40.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({
            "code": self.codigo(),
            "message": self.to_string(),
            "action": self.accion(),
        })
    }
}

/// De quién es la sesión y hasta cuándo vale: lo que no cabe en el llavero.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadatos {
    /// La cuenta de la sesión guardada.
    pub cuenta: Option<Cuenta>,
    /// Por dónde se obtuvo.
    pub metodo: Option<Metodo>,
    /// Hasta cuándo vale, en segundos desde la época.
    pub expira_en: Option<f64>,
    /// Cuándo se obtuvo.
    pub obtenida_en: Option<f64>,
}

impl Metadatos {
    /// La forma del contrato JSON (sin secretos).
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({
            "account": self.cuenta.as_ref().map(Cuenta::como_json),
            "method": self.metodo.map(Metodo::como_texto),
            "expires_at": self.expira_en,
            "obtained_at": self.obtenida_en,
        })
    }

    fn a_documento(&self) -> Value {
        json!({
            "v": FORMATO_METADATOS,
            "account": self.cuenta.as_ref().map(|cuenta| json!({
                "user_id": cuenta.user_id,
                "label": cuenta.etiqueta,
            })),
            "method": self.metodo.map(Metodo::como_texto),
            "expires_at": self.expira_en,
            "obtained_at": self.obtenida_en,
        })
    }

    fn desde_documento(documento: &Value) -> Self {
        if documento.get("v").and_then(Value::as_i64) != Some(FORMATO_METADATOS) {
            return Self::default();
        }
        let cuenta = documento
            .get("account")
            .and_then(|cuenta| cuenta.get("user_id"))
            .and_then(Value::as_i64)
            .and_then(|user_id| {
                let etiqueta = documento
                    .get("account")
                    .and_then(|cuenta| cuenta.get("label"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                Cuenta::nueva(user_id, etiqueta)
            });
        Self {
            cuenta,
            metodo: documento
                .get("method")
                .and_then(Value::as_str)
                .and_then(Metodo::desde_texto),
            expira_en: documento.get("expires_at").and_then(Value::as_f64),
            obtenida_en: documento.get("obtained_at").and_then(Value::as_f64),
        }
    }
}

/// La sesión en vigor, con el secreto dentro y sin manera de imprimirlo.
///
/// Es el contrato opaco con el transporte: de aquí sale la identidad, la generación, el vencimiento
/// y —solo a través de un cierre— el valor. La interfaz gráfica no necesita nada más, y por eso
/// puede quedarse con el [`Generacion`] sin quedarse con la credencial.
pub struct SesionAutorizada {
    secreto: Secreto,
    cuenta: Option<Cuenta>,
    metodo: Option<Metodo>,
    expira_en: Option<f64>,
    obtenida_en: Option<f64>,
    generacion: Generacion,
}

impl std::fmt::Debug for SesionAutorizada {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("SesionAutorizada")
            .field("secreto", &self.secreto)
            .field("cuenta", &self.cuenta)
            .field("metodo", &self.metodo)
            .field("expira_en", &self.expira_en)
            .field("obtenida_en", &self.obtenida_en)
            .field("generacion", &self.generacion)
            .finish()
    }
}

impl SesionAutorizada {
    /// De quién es, si se sabe.
    #[must_use]
    pub fn cuenta(&self) -> Option<&Cuenta> {
        self.cuenta.as_ref()
    }

    /// Por dónde se obtuvo, si se sabe.
    #[must_use]
    pub fn metodo(&self) -> Option<Metodo> {
        self.metodo
    }

    /// Hasta cuándo vale, si el Campus lo dijo.
    #[must_use]
    pub fn expira_en(&self) -> Option<f64> {
        self.expira_en
    }

    /// La generación con la que se capturó: se compara antes de fiarse de una respuesta.
    #[must_use]
    pub fn generacion(&self) -> &Generacion {
        &self.generacion
    }

    /// Si la sesión sigue siendo la misma que cuando se capturó.
    #[must_use]
    pub fn sigue_vigente(&self, generaciones: &Generaciones) -> bool {
        !generaciones.cambio_desde(&self.generacion)
    }

    /// El único camino al valor: un cierre que lo recibe y no puede quedárselo.
    pub fn con_secreto<T>(&self, uso: impl FnOnce(&Secreto) -> T) -> T {
        uso(&self.secreto)
    }
}

/// El gestor de la sesión: el almacén, las generaciones y el reloj.
pub struct Gestor {
    almacen: Arc<Almacen>,
    generaciones: Arc<Generaciones>,
    reloj: Arc<dyn Reloj>,
    metadatos: Option<PathBuf>,
}

impl std::fmt::Debug for Gestor {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("Gestor")
            .field("almacen", &self.almacen)
            .field("generaciones", &self.generaciones.ruta())
            .field("metadatos", &self.metadatos)
            .finish_non_exhaustive()
    }
}

impl Gestor {
    /// El gestor de este equipo, tal y como lo describe el entorno.
    #[must_use]
    pub fn desde_entorno() -> Self {
        let almacen = Almacen::desde_entorno();
        let metadatos = almacen
            .ruta_archivo()
            .map(|ruta| ruta.with_file_name(NOMBRE_METADATOS));
        Self {
            almacen: Arc::new(almacen),
            generaciones: Arc::new(Generaciones::desde_entorno()),
            reloj: Arc::new(RelojSistema),
            metadatos,
        }
    }

    /// Un gestor con todo inyectado: lo que usan las pruebas y lo que usará la ventana.
    #[must_use]
    pub fn nuevo(
        almacen: Arc<Almacen>,
        generaciones: Arc<Generaciones>,
        reloj: Arc<dyn Reloj>,
    ) -> Self {
        let metadatos = almacen
            .ruta_archivo()
            .map(|ruta| ruta.with_file_name(NOMBRE_METADATOS));
        Self {
            almacen,
            generaciones,
            reloj,
            metadatos,
        }
    }

    /// El almacén de credenciales.
    #[must_use]
    pub fn almacen(&self) -> &Arc<Almacen> {
        &self.almacen
    }

    /// Las generaciones.
    #[must_use]
    pub fn generaciones(&self) -> &Arc<Generaciones> {
        &self.generaciones
    }

    /// El estado de la conexión del Campus.
    #[must_use]
    pub fn estado(&self) -> Estado {
        self.estado_con(false)
    }

    /// El estado, con un intento en marcha o sin él.
    #[must_use]
    pub fn estado_con(&self, intento_en_curso: bool) -> Estado {
        if intento_en_curso {
            return Estado::Autorizando;
        }
        if self.almacen.donde(CLAVE_SESION) == Origen::Ninguno {
            return if self.generaciones.motivo_actual() == MOTIVO_REVOCACION {
                Estado::Revocada
            } else {
                Estado::SinSesion
            };
        }
        if self.ha_caducado() {
            return Estado::Caducada;
        }
        Estado::Conectada
    }

    /// De quién es la sesión guardada y hasta cuándo vale (sin secretos).
    #[must_use]
    pub fn metadatos(&self) -> Metadatos {
        let Some(ruta) = self.metadatos.as_deref() else {
            return Metadatos::default();
        };
        let Ok(texto) = std::fs::read_to_string(ruta) else {
            return Metadatos::default();
        };
        let Ok(documento) = serde_json::from_str::<Value>(&texto) else {
            return Metadatos::default();
        };
        Metadatos::desde_documento(&documento)
    }

    /// Entra en el Campus por el camino oficial, con autorización local explícita.
    ///
    /// # Errors
    ///
    /// [`ErrorSesion::AmbitoAjeno`] si el consentimiento es del correo,
    /// [`ErrorSesion::FlujoNoDisponible`] si este equipo no puede abrir el acceso,
    /// [`ErrorSesion::AccesoFallido`] si se intentó y no terminó,
    /// [`ErrorSesion::GeneracionCambiada`] si la sesión cambió mientras se trabajaba, y los errores
    /// del almacén.
    pub fn autorizar(
        &self,
        flujo: &dyn FlujoOficial,
        consentimiento: &Consentimiento,
    ) -> Result<SesionAutorizada, ErrorSesion> {
        self.abrir(flujo, consentimiento, &Peticion::entrada(), MOTIVO_ENTRADA)
    }

    /// Renueva la sesión que ya está, también por el camino oficial.
    ///
    /// Renovar no es «mantener viva»: no hay temporizadores, y una renovación de algo caducado o
    /// inexistente es un error, no una entrada nueva disfrazada.
    ///
    /// # Errors
    ///
    /// Las de [`Gestor::autorizar`], más [`ErrorSesion::SinSesion`] y [`ErrorSesion::Caducada`].
    pub fn renovar(
        &self,
        flujo: &dyn FlujoOficial,
        consentimiento: &Consentimiento,
    ) -> Result<SesionAutorizada, ErrorSesion> {
        let cuenta = match self.estado() {
            // Una sesión sin cuenta es un token pegado: no hay nada que renovar, porque el token no
            // caduca en este equipo (no se conoce su vencimiento) y volver a pegarlo es la orden.
            Estado::Conectada => match self.metadatos().cuenta {
                Some(cuenta) => cuenta,
                None => {
                    return Err(ErrorSesion::FlujoNoDisponible {
                        motivo: "not_renewable".to_owned(),
                        detalle: "la sesión guardada es un token pegado y no se renueva sola: \
                                  pega uno nuevo con «campus-mcp-rs acceso»"
                            .to_owned(),
                    });
                }
            },
            Estado::Caducada => return Err(ErrorSesion::Caducada),
            Estado::Revocada => return Err(ErrorSesion::Revocada),
            Estado::Autorizando | Estado::SinSesion | Estado::Error { .. } => {
                return Err(ErrorSesion::SinSesion);
            }
        };
        self.abrir(
            flujo,
            consentimiento,
            &Peticion::renovacion(cuenta),
            MOTIVO_RENOVACION,
        )
    }

    /// La sesión guardada, o por qué no se puede usar.
    ///
    /// # Errors
    ///
    /// [`ErrorSesion::SinSesion`] si no hay nada guardado, [`ErrorSesion::Caducada`] si venció, y
    /// los errores del almacén.
    pub fn sesion(&self) -> Result<SesionAutorizada, ErrorSesion> {
        if self.estado() == Estado::Revocada {
            return Err(ErrorSesion::Revocada);
        }
        let secreto = self
            .almacen
            .leer(CLAVE_SESION)?
            .ok_or(ErrorSesion::SinSesion)?;
        if self.ha_caducado() {
            return Err(ErrorSesion::Caducada);
        }
        let metadatos = self.metadatos();
        Ok(SesionAutorizada {
            secreto,
            cuenta: metadatos.cuenta,
            metodo: metadatos.metodo,
            expira_en: metadatos.expira_en,
            obtenida_en: metadatos.obtenida_en,
            generacion: self.generaciones.actual(),
        })
    }

    /// Usa la sesión y descarta la respuesta si la sesión cambió por el camino.
    ///
    /// Es la costura que el transporte HTTP debe usar: captura la generación, deja trabajar, y
    /// vuelve a comprobarla. Una respuesta de una sesión que ya no existe no se devuelve.
    ///
    /// # Errors
    ///
    /// Las de [`Gestor::sesion`], más [`ErrorSesion::GeneracionCambiada`].
    pub fn con_sesion<T>(
        &self,
        uso: impl FnOnce(&SesionAutorizada) -> T,
    ) -> Result<T, ErrorSesion> {
        let sesion = self.sesion()?;
        let capturada = sesion.generacion().clone();
        let salida = uso(&sesion);
        if self.generaciones.cambio_desde(&capturada) {
            return Err(ErrorSesion::GeneracionCambiada);
        }
        Ok(salida)
    }

    /// Cierra la sesión en este equipo: la credencial se borra y toda respuesta en vuelo caduca.
    ///
    /// # Errors
    ///
    /// [`ErrorSesion::Almacen`] si el llavero existe y no dejó borrar. La generación sube antes de
    /// borrar, así que la sesión deja de valer aunque el borrado falle.
    pub fn revocar(&self) -> Result<(), ErrorSesion> {
        self.cerrar(MOTIVO_REVOCACION)
    }

    /// Olvida la copia local sin decir nada al Campus (lo que el oráculo llama «olvidar»).
    ///
    /// # Errors
    ///
    /// Las mismas que [`Gestor::revocar`].
    pub fn olvidar(&self) -> Result<(), ErrorSesion> {
        self.cerrar(MOTIVO_OLVIDO)
    }

    fn cerrar(&self, motivo: &str) -> Result<(), ErrorSesion> {
        // Primero la generación: lo que esté en vuelo deja de valer antes de tocar la credencial.
        self.generaciones.nueva_generacion(motivo);
        let borrado = self.almacen.borrar(CLAVE_SESION);
        // Lo viejo no se hereda: ni la cuenta ni el vencimiento sobreviven al cierre.
        self.borrar_metadatos();
        borrado.map_err(ErrorSesion::Almacen)
    }

    fn abrir(
        &self,
        flujo: &dyn FlujoOficial,
        consentimiento: &Consentimiento,
        peticion: &Peticion,
        motivo: &str,
    ) -> Result<SesionAutorizada, ErrorSesion> {
        if consentimiento.ambito() != Ambito::Campus {
            return Err(ErrorSesion::AmbitoAjeno);
        }
        // Lo que hay ahora mismo: si la sesión cambia mientras el flujo trabaja, la respuesta que
        // traiga es de una sesión que ya no existe.
        let capturada = self.generaciones.actual();
        let disponibilidad = flujo.disponibilidad();
        if !disponibilidad.disponible {
            return Err(ErrorSesion::FlujoNoDisponible {
                detalle: if disponibilidad.detalle.is_empty() {
                    disponibilidad.motivo.clone()
                } else {
                    disponibilidad.detalle
                },
                motivo: disponibilidad.motivo,
            });
        }
        let obtenida = flujo.obtener(peticion).map_err(|error| match error {
            ErrorAcceso::NoDisponible(detalle) => ErrorSesion::FlujoNoDisponible {
                motivo: "flow_unavailable".to_owned(),
                detalle,
            },
            ErrorAcceso::Rechazado(detalle) => ErrorSesion::AccesoFallido { detalle },
        })?;
        if self.generaciones.cambio_desde(&capturada) {
            return Err(ErrorSesion::GeneracionCambiada);
        }
        let metadatos = Metadatos {
            cuenta: obtenida.cuenta().cloned(),
            metodo: Some(obtenida.metodo()),
            expira_en: obtenida.expira_en(),
            obtenida_en: Some(self.reloj.ahora()),
        };
        // Los metadatos primero: si no se pueden anotar, no se guarda una sesión que no se sabría
        // de quién es.
        self.escribir_metadatos(&metadatos)?;
        if let Err(error) = self
            .almacen
            .guardar(CLAVE_SESION, obtenida.secreto.exponer())
        {
            self.borrar_metadatos();
            return Err(ErrorSesion::Almacen(error));
        }
        let generacion = self.generaciones.nueva_generacion(motivo);
        Ok(SesionAutorizada {
            secreto: obtenida.secreto,
            cuenta: metadatos.cuenta,
            metodo: metadatos.metodo,
            expira_en: metadatos.expira_en,
            obtenida_en: metadatos.obtenida_en,
            generacion,
        })
    }

    fn ha_caducado(&self) -> bool {
        self.metadatos()
            .expira_en
            .is_some_and(|expira| self.reloj.ahora() >= expira)
    }

    fn escribir_metadatos(&self, metadatos: &Metadatos) -> Result<(), ErrorSesion> {
        let Some(ruta) = self.metadatos.as_deref() else {
            return Err(ErrorSesion::MetadatosNoEscribibles);
        };
        let _cerrojo = Cerrojo::nueva(ruta_cerrojo(ruta))
            .con_limites(CERROJO_ESTANCAMIENTO, CERROJO_ESPERA)
            .tomar();
        escribir_privado(ruta, &metadatos.a_documento().to_string())
            .map_err(|_| ErrorSesion::MetadatosNoEscribibles)
    }

    fn borrar_metadatos(&self) {
        let Some(ruta) = self.metadatos.as_deref() else {
            return;
        };
        let _cerrojo = Cerrojo::nueva(ruta_cerrojo(ruta))
            .con_limites(CERROJO_ESTANCAMIENTO, CERROJO_ESPERA)
            .tomar();
        let _ = std::fs::remove_file(ruta);
    }
}
