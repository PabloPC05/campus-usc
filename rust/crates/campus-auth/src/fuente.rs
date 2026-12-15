//! La fuente de credencial del transporte HTTP: lo que #47 pregunta en cada petición.
//!
//! El transporte no decide si hay sesión: la pide. Aquí está el adaptador que contesta con la
//! credencial vigente —un token REST o la cookie de sesión con su contexto— y que respeta
//! vencimiento, revocación y la generación de la sesión sin entregar nunca el valor fuera de un
//! cierre.
//!
//! # La correspondencia con #47, campo por campo
//!
//! La rama `rust/academic-http` define su propia costura en `campus-auth::credencial`. Ese crate no
//! está en este árbol y no se importa —traería `reqwest`—, así que aquí se declara **la misma
//! forma** con los nombres de esta rama. La correspondencia, para que el integrador no improvise:
//!
//! | #47 (`credencial.rs`)                          | aquí                                         |
//! |------------------------------------------------|----------------------------------------------|
//! | `Credencial::TokenRest(Secreto)`               | [`CredencialDeSesion::Token`]                |
//! | `Credencial::Sesion { cookie, contexto }`      | [`CredencialDeSesion::Sesion`]               |
//! | `ContextoSesion::sesskey()` (privado)          | campo `sesskey` de [`CredencialDeSesion::Sesion`] |
//! | `ContextoSesion::user_id()`                    | campo `user_id` de [`CredencialDeSesion::Sesion`] |
//! | `modo()` (`Rest` / `Sesion`)                   | la variante: `Token` / `Sesion`              |
//! | `trait FuenteDeCredencial::credencial`         | [`FuenteDeCredencialDeSesion::credencial`]   |
//! | `TransporteError::SinSesion`                   | [`ErrorCredencial::SinSesion`]               |
//! | `TransporteError::CredencialRechazada`         | [`ErrorCredencial::Caducada`], [`ErrorCredencial::Revocada`] y [`ErrorCredencial::GeneracionCambiada`] |
//! | `CredencialFija` / `SinCredencial`             | [`FuenteFija`]                               |
//!
//! Dos diferencias que no son un olvido:
//!
//! * #47 guarda el contexto en un `ContextoSesion` con nombres visibles de cuenta y de sitio; aquí
//!   el contexto es `sesskey` + `user_id`, que es lo único que el motor de Moodle necesita para
//!   firmar una escritura, y los nombres visibles ya viven en [`crate::sesion::Cuenta::etiqueta`].
//! * #47 tiene un solo error de rechazo; aquí se separan tres, porque la sesión de esta rama sabe
//!   distinguir «venció» de «se revocó en este equipo» y de «cambió mientras la leías», y una
//!   interfaz que las confunde dice tres cosas distintas con la misma frase.
//!
//! # Reglas que esta fuente sostiene
//!
//! * **Se pregunta cada vez.** No hay caché de la credencial: cada llamada lee el almacén y
//!   comprueba la generación, así que una sesión cerrada en otro proceso deja de contestarse sin
//!   reiniciar nada.
//! * **La generación manda.** La sesión se captura con [`Gestor::sesion`] y se comprueba con
//!   [`crate::sesion::SesionAutorizada::sigue_vigente`] antes de contestar: si alguien cerró o renovó la sesión
//!   mientras se leía, la respuesta es de una sesión que ya no existe y se descarta. Ese es el
//!   hueco donde una cookie rotada podría revivir lo cerrado, y aquí se cierra.
//! * **Un `sesskey` vacío no es un secreto.** Si la sesión guardada no trajo contexto, el campo va
//!   vacío (`Secreto::esta_vacio`): significa «esta sesión solo sirve para leer», no «hay un
//!   `sesskey` que no quiero enseñarte». El transporte tiene que mirarlo antes de firmar una
//!   escritura.
//! * **La rotación se avisa, no se escribe.** Cuando la cookie guardada cambia entre dos llamadas
//!   la renovó otro —el [`Gestor`], o la ventana de otra orden—: la fuente llama a
//!   [`AvisoDeRotacion::rotada`] con el valor nuevo para que el transporte refresque su tarro de
//!   cookies, y **no** escribe nada. Persistir es cosa del [`Gestor`], que es el único que conoce
//!   la generación y el almacén.
//! * **Ni `Debug`, ni `Clone`, ni `Serialize` con valor.** [`CredencialDeSesion`] se imprime
//!   redactada y no se copia: mover el valor es explícito y solo lo hace quien va a usarlo.

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use crate::TransporteError;
use crate::credencial::{ContextoSesion, Credencial, FuenteDeCredencial};
// El cliente HTTP habla `redaccion::Secreto`; la sesión de este crate, `secreto::Secreto`. Son dos
// tipos distintos a propósito (uno sale hacia el formulario, el otro es el valor de una credencial),
// y el puente los convierte con el valor delante y en ningún sitio más.
use crate::redaccion::Secreto as SecretoDeRedaccion;
use crate::secreto::Secreto;
use crate::sesion::{ErrorSesion, Gestor};

/// Con qué se habla con el Campus, ya resuelto.
///
/// Las dos variantes llevan el valor dentro de un [`Secreto`]: se puede transportar y comparar,
/// pero no imprimir, ni serializar, ni clonar.
pub enum CredencialDeSesion {
    /// Un token de webservice de mínimo privilegio: el camino REST.
    ///
    /// Esta rama no guarda tokens (lo que guarda en `moodle-session` es la sesión de navegador), así
    /// que quien produce esta variante es una fuente fija o un despliegue con token; el adaptador
    /// [`FuenteDelGestor`] no la devuelve nunca.
    Token(Secreto),
    /// La cookie de sesión y el contexto que Moodle exige para firmar.
    Sesion {
        /// La cookie de Moodle, tal cual la manda el navegador.
        cookie: Secreto,
        /// El `sesskey` de esa misma sesión; vacío si la sesión no trajo contexto.
        sesskey: Secreto,
        /// El `userid` que firma los permisos, o `0` si la sesión no dice de quién es.
        user_id: i64,
    },
}

impl std::fmt::Debug for CredencialDeSesion {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Token(_) => formateador.write_str("CredencialDeSesion::Token(<redactado>)"),
            Self::Sesion {
                cookie,
                sesskey,
                user_id,
            } => {
                let sesskey = if sesskey.esta_vacio() {
                    "<sin contexto>"
                } else {
                    "<redactado>"
                };
                formateador
                    .debug_struct("CredencialDeSesion::Sesion")
                    .field("cookie", cookie)
                    .field("sesskey", &sesskey)
                    .field("user_id", user_id)
                    .finish()
            }
        }
    }
}

/// Por qué no hay credencial que dar. Ningún mensaje lleva el valor de nada.
///
/// Los códigos son los mismos que los de [`ErrorSesion::codigo`] para las cuatro condiciones que
/// comparten nombre, así que una interfaz no tiene que aprender dos vocabularios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ErrorCredencial {
    /// No hay nada guardado: el caso de un `campus` recién instalado.
    #[error("No hay ninguna credencial de sesión que dar: este equipo no ha entrado todavía.")]
    SinSesion,
    /// La sesión guardada venció.
    #[error("La credencial de la sesión ya no vale: la sesión caducó.")]
    Caducada,
    /// La sesión se cerró en este equipo.
    #[error("La sesión se cerró en este equipo y su credencial ya no se entrega.")]
    Revocada,
    /// La sesión cambió mientras se leía la credencial.
    #[error("La sesión cambió mientras se leía la credencial: la que había ya no es esta.")]
    GeneracionCambiada,
}

impl ErrorCredencial {
    /// Un código estable y sin secretos, el del contrato de #40.
    #[must_use]
    pub fn codigo(self) -> &'static str {
        match self {
            Self::SinSesion => "no_session",
            Self::Caducada => "session_expired",
            Self::Revocada => "session_revoked",
            Self::GeneracionCambiada => "generation_changed",
        }
    }

    /// El error como lo lee una interfaz: `{"code", "message", "action"}`.
    #[must_use]
    pub fn como_json(self) -> Value {
        json!({
            "code": self.codigo(),
            "message": self.to_string(),
            "action": self.accion(),
        })
    }

    /// Qué puede hacer una persona, con el vocabulario de #40 (o nada).
    fn accion(self) -> &'static str {
        match self {
            Self::SinSesion | Self::Caducada | Self::Revocada => "renew_session",
            Self::GeneracionCambiada => "retry",
        }
    }

    /// El error de sesión que corresponde a esta fuente.
    ///
    /// Los errores del almacén (un llavero que no contesta) se cuentan como [`Self::SinSesion`]: el
    /// transporte no puede distinguirlos —no hay credencial que dar en ninguno de los dos casos— y
    /// no hay que confesarle al de fuera qué almacén falló.
    fn de_sesion(error: &ErrorSesion) -> Self {
        match error {
            ErrorSesion::Caducada => Self::Caducada,
            ErrorSesion::Revocada => Self::Revocada,
            ErrorSesion::GeneracionCambiada => Self::GeneracionCambiada,
            _ => Self::SinSesion,
        }
    }
}

/// De dónde sale la credencial vigente en cada petición.
///
/// Se llama en cada llamada al Campus **y** en cada reintento: implementarlo es lo único que hay que
/// hacer para conectar una fuente real.
pub trait FuenteDeCredencialDeSesion: Send + Sync {
    /// La credencial vigente, o por qué no hay ninguna.
    ///
    /// # Errors
    ///
    /// [`ErrorCredencial::SinSesion`] cuando no hay nada guardado, [`ErrorCredencial::Caducada`] y
    /// [`ErrorCredencial::Revocada`] cuando lo que hay ya no vale, y
    /// [`ErrorCredencial::GeneracionCambiada`] cuando la sesión cambió a mitad de la lectura.
    fn credencial(&self) -> Result<CredencialDeSesion, ErrorCredencial>;
}

/// El `sesskey` de la sesión, copiado dentro del cierre que lo lee y de ningún otro sitio.
fn clonar_contexto(contexto: Option<&Secreto>) -> Option<Secreto> {
    contexto.cloned()
}

/// A quién se le cuenta que la cookie guardada cambió: el tarro del transporte.
///
/// La fuente no persiste nada; solo avisa. Quien escriba es el [`Gestor`], y por eso este trait no
/// recibe más que el valor nuevo.
pub trait AvisoDeRotacion: Send + Sync {
    /// La cookie que hay ahora, distinta de la que se entregó la vez anterior.
    ///
    /// # Errors
    ///
    /// Lo que decida quien recibe el aviso: si al transporte ya no le sirve la credencial, lo dice
    /// con un [`ErrorCredencial`] y se propaga tal cual.
    fn rotada(&self, nueva: &Secreto) -> Result<(), ErrorCredencial>;
}

/// La fuente de un `campus` de verdad: la sesión del [`Gestor`], con su generación.
pub struct FuenteDelGestor {
    gestor: Arc<Gestor>,
    rotacion: Option<Arc<dyn AvisoDeRotacion>>,
    /// La última cookie entregada. **No es una caché**: no se usa para contestar —cada llamada lee
    /// el almacén—, solo para saber si lo que hay ahora es distinto de lo que se dio la vez
    /// anterior.
    ultima: Mutex<Option<Secreto>>,
}

impl std::fmt::Debug for FuenteDelGestor {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("FuenteDelGestor")
            .field("gestor", &self.gestor)
            .field("rotacion", &self.rotacion.is_some())
            .field(
                "entregada",
                &self.ultima.lock().is_ok_and(|ultima| ultima.is_some()),
            )
            .finish()
    }
}

impl FuenteDelGestor {
    /// La fuente del gestor, sin aviso de rotación.
    #[must_use]
    pub fn nueva(gestor: Arc<Gestor>) -> Self {
        Self {
            gestor,
            rotacion: None,
            ultima: Mutex::new(None),
        }
    }

    /// La misma fuente, avisando a `aviso` cuando la cookie guardada cambie sola.
    #[must_use]
    pub fn con_rotacion(mut self, aviso: Arc<dyn AvisoDeRotacion>) -> Self {
        self.rotacion = Some(aviso);
        self
    }

    /// Avisa de la cookie nueva si cambió respecto de la última entrega, y no escribe nada.
    ///
    /// Se llama **después** de comprobar la generación: avisar de la rotación de una sesión que ya
    /// no existe es darle al que persiste una cookie vieja con la que no debe quedarse.
    fn avisar_rotacion(&self, cookie: &Secreto) -> Result<(), ErrorCredencial> {
        let Some(aviso) = self.rotacion.as_ref() else {
            return Ok(());
        };
        let mut ultima = self.ultima.lock().unwrap_or_else(PoisonError::into_inner);
        // La primera entrega no es una rotación: solo se apunta lo que se dio.
        let habia = ultima.is_some();
        let cambio = ultima.as_ref() != Some(cookie);
        if cambio {
            *ultima = Some(cookie.clone());
        }
        drop(ultima);
        if cambio && habia {
            aviso.rotada(cookie)?;
        }
        Ok(())
    }
}

impl FuenteDeCredencialDeSesion for FuenteDelGestor {
    fn credencial(&self) -> Result<CredencialDeSesion, ErrorCredencial> {
        // Se lee en cada llamada: aquí no hay credencial guardada en memoria.
        let sesion = self
            .gestor
            .sesion()
            .map_err(|error| ErrorCredencial::de_sesion(&error))?;
        // El valor y el contexto salen de sus dos cierres: ni una copia de más fuera de ellos.
        let cookie = sesion.con_secreto(Secreto::clone);
        let sesskey = sesion
            .con_contexto_secreto(clonar_contexto)
            .unwrap_or_else(|| Secreto::nuevo(String::new()));
        let user_id = sesion.cuenta().map_or(0, |cuenta| cuenta.user_id);
        // Primero la generación y después el aviso, y en ese orden por una razón: si la sesión
        // cambió mientras se leía, no se entrega nada y —esto es lo que importa— no se avisa a
        // nadie de una rotación de una sesión que ya no existe. Avisar primero dejaría al que
        // persiste con la cookie de una sesión cerrada.
        if !sesion.sigue_vigente(self.gestor.generaciones()) {
            return Err(ErrorCredencial::GeneracionCambiada);
        }
        // El aviso va con la sesión ya comprobada y antes de entregar el valor: quien lo reciba
        // refresca su tarro de cookies sabiendo que lo que se le da es lo de ahora, y la fuente no
        // escribe nada.
        self.avisar_rotacion(&cookie)?;
        Ok(CredencialDeSesion::Sesion {
            cookie,
            sesskey,
            user_id,
        })
    }
}

/// Lo que una [`FuenteFija`] contesta siempre.
#[derive(Debug)]
enum ContenidoFijo {
    /// Siempre el mismo token.
    Token(Secreto),
    /// Siempre la misma sesión.
    Sesion {
        cookie: Secreto,
        sesskey: Secreto,
        user_id: i64,
    },
    /// Siempre que no hay sesión.
    SinSesion,
}

/// Una fuente que siempre contesta lo mismo: para pruebas y para un despliegue con token fijo.
///
/// Es el doble de [`FuenteDelGestor`]: no lee ningún almacén, así que una prueba de transporte no
/// necesita llavero, ni sesión, ni Campus.
pub struct FuenteFija {
    contenido: ContenidoFijo,
}

impl std::fmt::Debug for FuenteFija {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("FuenteFija")
            .field(
                "contenido",
                &match self.contenido {
                    ContenidoFijo::Token(_) => "token",
                    ContenidoFijo::Sesion { .. } => "sesion",
                    ContenidoFijo::SinSesion => "sin_sesion",
                },
            )
            .finish()
    }
}

impl FuenteFija {
    /// La fuente con una credencial ya resuelta.
    #[must_use]
    pub fn nueva(credencial: CredencialDeSesion) -> Self {
        let contenido = match credencial {
            CredencialDeSesion::Token(token) => ContenidoFijo::Token(token),
            CredencialDeSesion::Sesion {
                cookie,
                sesskey,
                user_id,
            } => ContenidoFijo::Sesion {
                cookie,
                sesskey,
                user_id,
            },
        };
        Self { contenido }
    }

    /// La fuente de un token REST, que es el caso más corto de escribir.
    #[must_use]
    pub fn con_token(token: impl Into<String>) -> Self {
        Self {
            contenido: ContenidoFijo::Token(Secreto::nuevo(token)),
        }
    }

    /// La fuente de una sesión de navegador, con su `sesskey` y su `userid`.
    #[must_use]
    pub fn con_sesion(cookie: impl Into<String>, sesskey: impl Into<String>, user_id: i64) -> Self {
        Self {
            contenido: ContenidoFijo::Sesion {
                cookie: Secreto::nuevo(cookie),
                sesskey: Secreto::nuevo(sesskey),
                user_id,
            },
        }
    }

    /// La fuente de un equipo que no ha entrado nunca: siempre [`ErrorCredencial::SinSesion`].
    #[must_use]
    pub fn sin_sesion() -> Self {
        Self {
            contenido: ContenidoFijo::SinSesion,
        }
    }
}

impl FuenteDeCredencialDeSesion for FuenteFija {
    fn credencial(&self) -> Result<CredencialDeSesion, ErrorCredencial> {
        match &self.contenido {
            ContenidoFijo::Token(token) => Ok(CredencialDeSesion::Token(token.clone())),
            ContenidoFijo::Sesion {
                cookie,
                sesskey,
                user_id,
            } => Ok(CredencialDeSesion::Sesion {
                cookie: cookie.clone(),
                sesskey: sesskey.clone(),
                user_id: *user_id,
            }),
            ContenidoFijo::SinSesion => Err(ErrorCredencial::SinSesion),
        }
    }
}

/// El puente al cliente HTTP: la sesión del gestor vista como la credencial que pide
/// [`crate::http::ClienteHttp`].
///
/// Son dos costuras y no una porque el cliente HTTP se escribió contra [`Credencial`] —token o
/// cookie con contexto— y la sesión de este crate habla [`CredencialDeSesion`], que además distingue
/// los tres motivos de rechazo. Sin este puente, una sesión guardada por el gestor no podía llegar
/// al transporte de verdad, y el corte vertical no existía: había piezas y ninguna unida.
///
/// Lo que el puente **no** hace: no cachea nada (cada llamada vuelve a preguntar al gestor, con su
/// comprobación de generación), no escribe y no inventa una sesión cuando no la hay —el error de la
/// fuente se traduce y se propaga—.
impl FuenteDeCredencial for FuenteDelGestor {
    fn credencial(&self) -> Result<Credencial, TransporteError> {
        let credencial =
            FuenteDeCredencialDeSesion::credencial(self).map_err(|error| match error {
                ErrorCredencial::SinSesion => TransporteError::SinSesion,
                ErrorCredencial::Caducada | ErrorCredencial::Revocada => {
                    TransporteError::SesionCaducada
                }
                ErrorCredencial::GeneracionCambiada => TransporteError::GeneracionCambiada,
            })?;
        Ok(match credencial {
            CredencialDeSesion::Token(secreto) => {
                Credencial::TokenRest(SecretoDeRedaccion::nuevo(secreto.exponer()))
            }
            CredencialDeSesion::Sesion {
                cookie,
                sesskey,
                user_id,
            } => Credencial::Sesion {
                cookie: SecretoDeRedaccion::nuevo(cookie.exponer()),
                contexto: ContextoSesion::nuevo(
                    SecretoDeRedaccion::nuevo(sesskey.exponer()),
                    user_id,
                ),
            },
        })
    }
}
