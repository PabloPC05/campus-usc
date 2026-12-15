//! El acceso **local**: el eslabón entre una credencial legítima y una sesión que el transporte
//! puede usar, sin abrir nada.
//!
//! Este módulo no trae un flujo de navegador, ni lee cookies, ni habla con el llavero del sistema,
//! ni hace OAuth, ni MFA, ni una sola petición de red. Lo que trae son las dos piezas que faltaban
//! para que la sesión y el transporte dejen de estar cada uno por su lado:
//!
//! 1. [`FlujoTokenPegado`] — un [`FlujoOficial`] de verdad, pero local: la sesión es un token REST
//!    de mínimo privilegio que una persona obtiene en su propia cuenta del Campus y pega en su
//!    terminal. Con él, [`Gestor::autorizar`](crate::sesion::Gestor::autorizar) hace lo de siempre
//!    (consentimiento local explícito, comprobación de generación, almacén, vencimiento) sin que
//!    haya que abrir ninguna costura nueva: el camino de guardar una sesión ya existía.
//! 2. [`FuenteDeSesion`] — la [`FuenteDeCredencial`] que el transporte HTTP ya sabía usar, atada al
//!    [`Gestor`]. Se consulta **en cada petición**, así que una sesión cerrada, caducada o revocada
//!    deja de viajar en la petición siguiente; y devuelve `SinSesion` cuando toca, en vez de borrar
//!    un archivo.
//!
//! Lo que **no** hace, a propósito, y está escrito aquí para que no se descubra leyendo el código:
//!
//! * **No copia el secreto hacia el cliente.** `Credencial` es opaca (`Debug` redactado, sin
//!   `Serialize`) y la única puerta al valor es un cierre (`Secreto::exponer`). Ni una herramienta
//!   devuelve una credencial porque ninguna la recibe.
//! * **No acepta una sesión que venga del entorno.** El almacén portado lee `USC_MOODLE_SESSION`, y
//!   esa costura es justo la que no puede quedar abierta en un binario que ahora sí habla con el
//!   Campus: una variable de entorno la pone cualquiera, incluido quien controla al modelo.
//!   [`FuenteDeSesion`] se niega, y el binario dice por qué en `doctor`.
//! * **No persiste una cookie rotada.** Moodle puede cambiar la cookie de sesión a mitad de una
//!   petición; el aviso se recoge ([`AvisoDeRotacion`]) y la cookie nueva se usa en la siguiente
//!   petición de este proceso, pero **no** se escribe en el almacén: `Gestor` no expone una
//!   operación de «sustituir el secreto de una sesión viva», y añadirla es decisión de su dueño.
//! * **No sabe de quién es la sesión** hasta que el Campus lo diga. Un token REST no lleva el
//!   `userid` dentro y averiguarlo es una petición de red, que es exactamente lo que este módulo no
//!   hace. La sesión se guarda con `account: null` en vez de inventarse una cuenta.
//! * **No es el login universal.** El token lo tiene que poder emitir el sitio, para esta cuenta y
//!   para este uso; si el Campus no lo emite, no hay camino por aquí. `rust/docs/ACCESO-SOPORTADO.md`
//!   dice qué está demostrado, qué depende del sitio y qué queda bloqueado.

use std::fmt;
use std::sync::{Arc, Mutex};

use crate::TransporteError;
use crate::almacen::{CLAVE_SESION, VARIABLE_SESION};
use crate::credencial::{ContextoSesion, Credencial, FuenteDeCredencial};
use crate::http::cliente::AvisoDeRotacion;
use crate::redaccion::Secreto as SecretoOpaco;
use crate::secreto::Secreto;
use crate::sesion::{
    Ambito, Consentimiento, Disponibilidad, ErrorAcceso, ErrorSesion, FlujoOficial, Gestor, Metodo,
    Peticion, SesionAutorizada, SesionObtenida,
};

/// Quien firma el consentimiento local de este camino: la persona que está en la terminal.
pub const POR_CONSENTIMIENTO: &str = "terminal";

/// El tope de un token pegado. Un token de webservice de Moodle son 32 caracteres; 512 deja sitio
/// para cualquier formato razonable y corta un pegado accidental de medio archivo.
pub const MAX_BYTES_TOKEN: usize = 512;

/// El texto con el que se rechaza una sesión que venga del entorno.
pub const TEXTO_SESION_EN_EL_ENTORNO: &str = "No se usa una sesión que venga del entorno (USC_MOODLE_SESSION): este programa solo habla \
     con el Campus con la credencial que está en el almacén de este equipo. Consigue un token REST \
     con el procedimiento que describe rust/docs/ACCESO-SOPORTADO.md.";

/// Por qué un token pegado no sirve. Los textos son fijos y no repiten lo que se pegó.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TokenInvalido {
    /// No hay nada que guardar.
    #[error(
        "El token está vacío: pega un token REST del Campus Virtual (el de mínimo privilegio) y \
         vuelve a intentarlo."
    )]
    Vacio,
    /// Se pegó más de una cosa, o una con espacios.
    #[error(
        "El token pegado lleva espacios, saltos de línea o caracteres de control: tiene que ser \
         una sola palabra sin espacios."
    )]
    ConEspacios,
    /// Un token del Campus es ASCII; cualquier otra cosa es otra cosa.
    #[error(
        "El token pegado tiene caracteres que no son ASCII: un token del Campus no los lleva, y \
         esto parece otra cosa."
    )]
    NoAscii,
    /// Un pegado accidental de algo enorme.
    #[error("El token pegado pasa de {MAX_BYTES_TOKEN} bytes: eso no es un token del Campus.")]
    DemasiadoLargo,
}

/// Un token REST de mínimo privilegio, validado y opaco.
///
/// Se construye con [`TokenPegado::nueva`], que es la única puerta: valida y guarda el valor detrás
/// de [`Secreto`]. No hay `Display`, el `Debug` dice `<redactado>` y **no hay forma de leer el
/// valor desde fuera de este crate**: quien lo necesita para autenticarse es el flujo de aquí al
/// lado, no un llamante.
#[derive(Clone)]
pub struct TokenPegado {
    valor: Secreto,
}

impl TokenPegado {
    /// Valida el texto que alguien pegó y lo envuelve.
    ///
    /// Se recortan los espacios de los extremos (pegar con un salto de línea final es lo normal);
    /// lo de dentro no se toca ni se normaliza, porque un token se manda tal cual.
    ///
    /// # Errors
    ///
    /// Devuelve [`TokenInvalido`] si está vacío, si lleva espacios o caracteres de control por el
    /// medio, si no es ASCII o si pasa de [`MAX_BYTES_TOKEN`] bytes.
    pub fn nueva(texto: &str) -> Result<Self, TokenInvalido> {
        let limpio = texto.trim();
        if limpio.is_empty() {
            return Err(TokenInvalido::Vacio);
        }
        if limpio.len() > MAX_BYTES_TOKEN {
            return Err(TokenInvalido::DemasiadoLargo);
        }
        if !limpio.is_ascii() {
            return Err(TokenInvalido::NoAscii);
        }
        if limpio
            .chars()
            .any(|caracter| caracter.is_whitespace() || caracter.is_ascii_control())
        {
            return Err(TokenInvalido::ConEspacios);
        }
        Ok(Self {
            valor: Secreto::nuevo(limpio),
        })
    }

    /// El secreto, solo para el flujo de este módulo.
    fn secreto(&self) -> &Secreto {
        &self.valor
    }
}

impl fmt::Debug for TokenPegado {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str("TokenPegado(<redactado>)")
    }
}

/// El consentimiento local explícito para entrar en el Campus, que es lo que [`Gestor::autorizar`]
/// exige y no se puede fabricar por accidente.
///
/// `concedido_en` es la marca de tiempo en segundos desde la época, y entra como argumento para que
/// el llamante use el reloj inyectado del resto del programa en vez de leer el del sistema aquí.
#[must_use]
pub fn consentimiento_local(concedido_en: f64) -> Option<Consentimiento> {
    Consentimiento::local(POR_CONSENTIMIENTO, concedido_en, Ambito::Campus)
}

/// El flujo de acceso local: la «sesión obtenida» es el token que una persona acaba de pegar.
///
/// Implementa [`FlujoOficial`] para no tener que abrir ninguna costura nueva en [`Gestor`], y dice
/// la verdad en lo que se puede decir sin red: este equipo **sí** puede entrar por aquí
/// ([`Disponibilidad::si`]), el método es [`Metodo::TokenPegado`] —no una ventana de la USC— y no se
/// conoce vencimiento porque Moodle no lo publica junto al token. Quien quiera saber si el token
/// vale lo sabrá en la primera lectura: si el Campus lo rechaza, el transporte devuelve
/// `CredencialRechazada` y la persona pega otro.
#[derive(Clone)]
pub struct FlujoTokenPegado {
    token: TokenPegado,
}

impl FlujoTokenPegado {
    /// El flujo de un token ya validado.
    #[must_use]
    pub fn nuevo(token: TokenPegado) -> Self {
        Self { token }
    }
}

impl fmt::Debug for FlujoTokenPegado {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str("FlujoTokenPegado(<redactado>)")
    }
}

impl FlujoOficial for FlujoTokenPegado {
    fn disponibilidad(&self) -> Disponibilidad {
        // No hay ventana que abrir ni pantalla que mirar: lo único que hace falta es el token, y
        // está. Decir «no disponible» aquí sería negar el único camino que este programa tiene.
        Disponibilidad::si()
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        SesionObtenida::sin_cuenta(self.token.secreto().exponer(), Metodo::TokenPegado, None)
            .ok_or_else(|| ErrorAcceso::Rechazado("el token está vacío".to_owned()))
    }
}

/// Con qué se hablará con el Campus cuando haya sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    /// Un token REST de mínimo privilegio: el camino del acceso local.
    TokenRest,
    /// La cookie de una sesión de navegador y su contexto (`sesskey` y `userid`).
    SesionNavegador,
}

/// La única fuente de credencial del proceso: el almacén de la sesión, consultado en cada petición.
///
/// Es la costura que pide el transporte ([`FuenteDeCredencial`]) y la que avisa de una cookie rotada
/// ([`AvisoDeRotacion`]), en el mismo objeto a propósito: una sola fuente, un solo sitio donde se
/// decide si hay sesión, y ninguna copia del secreto viviendo en otro sitio que el almacén (y, si
/// Moodle rota, este objeto mientras dure el proceso).
pub struct FuenteDeSesion {
    gestor: Arc<Gestor>,
    tipo: Tipo,
    contexto: Option<ContextoSesion>,
    rotada: Mutex<Option<SecretoOpaco>>,
}

impl fmt::Debug for FuenteDeSesion {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador
            .debug_struct("FuenteDeSesion")
            .field("gestor", &self.gestor)
            .field("tipo", &self.tipo)
            .field("contexto", &self.contexto)
            .field(
                "cookie_rotada",
                &self.rotada.lock().is_ok_and(|cookie| cookie.is_some()),
            )
            .finish()
    }
}

impl FuenteDeSesion {
    /// La fuente del acceso local: el almacén tiene un token REST.
    #[must_use]
    pub fn token(gestor: Arc<Gestor>) -> Self {
        Self {
            gestor,
            tipo: Tipo::TokenRest,
            contexto: None,
            rotada: Mutex::new(None),
        }
    }

    /// La fuente de una sesión de navegador, con el contexto que sacó quien la obtuvo.
    ///
    /// El contexto (`sesskey` y `userid`) **no** está en el almacén y no se escribe en ningún sitio:
    /// vive en memoria mientras dure el proceso, porque es lo que el motor AJAX necesita y lo que
    /// este crate no sabe sacar del HTML. Es la costura para un flujo de navegador que todavía no
    /// existe; el binario de hoy no la usa (no hay navegador autorizado).
    #[must_use]
    pub fn sesion(gestor: Arc<Gestor>, contexto: ContextoSesion) -> Self {
        Self {
            gestor,
            tipo: Tipo::SesionNavegador,
            contexto: Some(contexto),
            rotada: Mutex::new(None),
        }
    }

    /// El modo de credencial de esta fuente.
    #[must_use]
    pub fn tipo(&self) -> Tipo {
        self.tipo
    }

    /// Si ya se ha recogido una cookie rotada en este proceso.
    #[must_use]
    pub fn hay_cookie_rotada(&self) -> bool {
        self.rotada.lock().is_ok_and(|cookie| cookie.is_some())
    }

    /// El almacén que hay debajo, para que el binario diga dónde está la credencial sin leerla.
    #[must_use]
    pub fn gestor(&self) -> &Arc<Gestor> {
        &self.gestor
    }

    fn cookie(&self, sesion: &SesionAutorizada) -> SecretoOpaco {
        if let Ok(rotada) = self.rotada.lock()
            && let Some(cookie) = rotada.as_ref()
        {
            return cookie.clone();
        }
        sesion.con_secreto(|secreto| SecretoOpaco::nuevo(con_prefijo(secreto.exponer())))
    }
}

impl FuenteDeCredencial for FuenteDeSesion {
    fn credencial(&self) -> Result<Credencial, TransporteError> {
        if sesion_en_el_entorno() {
            return Err(TransporteError::Configuracion(
                TEXTO_SESION_EN_EL_ENTORNO.to_owned(),
            ));
        }
        let sesion = self.gestor.sesion().map_err(error_del_gestor)?;
        let credencial = match self.tipo {
            Tipo::TokenRest => sesion.con_secreto(|secreto| {
                Credencial::TokenRest(SecretoOpaco::nuevo(secreto.exponer()))
            }),
            Tipo::SesionNavegador => Credencial::Sesion {
                cookie: self.cookie(&sesion),
                contexto: self.contexto.clone().ok_or_else(|| {
                    TransporteError::Configuracion(
                        "La sesión de navegador no trae su contexto (`sesskey` y `userid`): no se \
                         puede hablar por AJAX sin él."
                            .to_owned(),
                    )
                })?,
            },
        };
        // La generación se vuelve a mirar **después** de leer el secreto: si alguien cerró sesión
        // mientras se leía, esta credencial es de una sesión que ya no existe y no se entrega.
        if !sesion.sigue_vigente(self.gestor.generaciones()) {
            return Err(TransporteError::CredencialRechazada);
        }
        Ok(credencial)
    }
}

impl AvisoDeRotacion for FuenteDeSesion {
    fn cookie_rotada(&self, cookie: &SecretoOpaco) {
        // Un token REST no rota: si el Campus manda una cookie, no hay dónde ponerla y no se
        // guarda. Solo una fuente de sesión de navegador tiene una cookie que sustituir.
        if self.tipo != Tipo::SesionNavegador || cookie.esta_vacio() {
            return;
        }
        if let Ok(mut rotada) = self.rotada.lock() {
            *rotada = Some(SecretoOpaco::nuevo(con_prefijo(cookie.exponer())));
        }
    }
}

/// La cookie tal y como la espera Moodle en la cabecera (`MoodleSession=…`).
///
/// El aviso de rotación entrega el valor a secas; el almacén guarda lo que se le dio. Las dos formas
/// se aceptan y se normalizan aquí, en un solo sitio.
fn con_prefijo(cookie: &str) -> String {
    if cookie.starts_with("MoodleSession=") {
        cookie.to_owned()
    } else {
        format!("MoodleSession={cookie}")
    }
}

/// Si el entorno trae una sesión del Campus (`USC_MOODLE_SESSION`), que este camino no usa.
#[must_use]
pub fn sesion_en_el_entorno() -> bool {
    hay_sesion_en_el_entorno(std::env::var(VARIABLE_SESION).ok().as_deref())
}

/// La misma decisión con el valor ya leído, para poder probarla sin tocar el entorno del proceso.
#[must_use]
pub fn hay_sesion_en_el_entorno(valor: Option<&str>) -> bool {
    valor.is_some_and(|valor| !valor.trim().is_empty())
}

/// De un fallo del gestor al fallo del transporte, sin inventar familia.
///
/// `SinSesion` y `Revocada` son lo mismo para quien pregunta: no hay credencial que mandar.
/// `Caducada` es distinto (había una y venció) y tiene su propia frase en el oráculo. Un almacén
/// roto se dice como error de configuración con el texto fijo del almacén, que no lleva el valor.
fn error_del_gestor(error: ErrorSesion) -> TransporteError {
    match error {
        ErrorSesion::SinSesion | ErrorSesion::Revocada => TransporteError::SinSesion,
        ErrorSesion::Caducada => TransporteError::SesionCaducada,
        ErrorSesion::GeneracionCambiada => TransporteError::CredencialRechazada,
        otro => TransporteError::Configuracion(otro.to_string()),
    }
}

/// Dónde está la credencial, sin leerla: lo que `doctor` puede contar de la sesión.
///
/// Es un envoltorio fino sobre el almacén para que el binario no tenga que saber que existe
/// [`crate::almacen::Origen`]; el valor no se toca en ningún caso.
#[must_use]
pub fn origen_de_la_credencial(gestor: &Gestor) -> crate::almacen::Origen {
    gestor.almacen().donde(CLAVE_SESION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_token_pegado_no_imprime_su_valor() {
        let token = TokenPegado::nueva("token-sintetico-0123456789").expect("token válido");
        let texto = format!("{token:?}");
        assert_eq!(texto, "TokenPegado(<redactado>)");
        assert!(!texto.contains("sintetico"));
        let flujo = FlujoTokenPegado::nuevo(token);
        assert_eq!(format!("{flujo:?}"), "FlujoTokenPegado(<redactado>)");
    }

    #[test]
    fn se_recortan_los_extremos_pero_nada_mas() {
        let token = TokenPegado::nueva("  token-sintetico\n").expect("token válido");
        assert_eq!(token.secreto().exponer(), "token-sintetico");
    }

    #[test]
    fn un_token_vacio_no_entra() {
        for texto in ["", "   ", "\n\t "] {
            assert_eq!(TokenPegado::nueva(texto).err(), Some(TokenInvalido::Vacio));
        }
    }

    #[test]
    fn un_pegado_con_espacios_por_el_medio_no_entra() {
        for texto in ["token uno", "token\ttotro", "MoodleSession=abc; otro=1"] {
            assert_eq!(
                TokenPegado::nueva(texto).err(),
                Some(TokenInvalido::ConEspacios),
                "{texto}"
            );
        }
    }

    #[test]
    fn un_token_que_no_es_ascii_no_entra() {
        assert_eq!(
            TokenPegado::nueva("token-con-ñ").err(),
            Some(TokenInvalido::NoAscii)
        );
    }

    #[test]
    fn un_token_larguisimo_no_entra() {
        let largo = "a".repeat(MAX_BYTES_TOKEN + 1);
        assert_eq!(
            TokenPegado::nueva(&largo).err(),
            Some(TokenInvalido::DemasiadoLargo)
        );
        let justo = "a".repeat(MAX_BYTES_TOKEN);
        assert!(TokenPegado::nueva(&justo).is_ok());
    }

    #[test]
    fn el_flujo_declara_que_este_equipo_si_puede_entrar() {
        let flujo = FlujoTokenPegado::nuevo(TokenPegado::nueva("token-sintetico").unwrap());
        let disponibilidad = flujo.disponibilidad();
        assert!(disponibilidad.disponible);
        assert!(!Disponibilidad::no("no_flow").disponible);
    }

    #[test]
    fn la_sesion_del_flujo_no_trae_cuenta_pero_si_metodo() {
        let flujo = FlujoTokenPegado::nuevo(
            TokenPegado::nueva("token-sintetico-0123456789").expect("token válido"),
        );
        let obtenida = flujo
            .obtener(&Peticion::entrada())
            .expect("el flujo local siempre contesta");
        assert!(obtenida.cuenta().is_none());
        assert_eq!(obtenida.metodo(), Metodo::TokenPegado);
        assert_eq!(obtenida.metodo().como_texto(), "pasted_rest_token");
        assert_eq!(obtenida.expira_en(), None);
        assert!(!format!("{obtenida:?}").contains("sintetico"));
    }

    #[test]
    fn el_metodo_pegado_va_y_vuelve_del_contrato() {
        assert_eq!(
            Metodo::desde_texto("pasted_rest_token"),
            Some(Metodo::TokenPegado)
        );
        assert_eq!(Metodo::TokenPegado.como_texto(), "pasted_rest_token");
    }

    #[test]
    fn el_entorno_solo_cuenta_si_trae_algo() {
        assert!(!hay_sesion_en_el_entorno(None));
        assert!(!hay_sesion_en_el_entorno(Some("")));
        assert!(!hay_sesion_en_el_entorno(Some("   ")));
        assert!(hay_sesion_en_el_entorno(Some("MoodleSession=algo")));
    }

    #[test]
    fn la_cookie_rotada_se_normaliza_con_su_prefijo() {
        assert_eq!(con_prefijo("nueva"), "MoodleSession=nueva");
        assert_eq!(con_prefijo("MoodleSession=nueva"), "MoodleSession=nueva");
    }

    #[test]
    fn un_consentimiento_local_es_del_campus() {
        let consentimiento = consentimiento_local(1_765_000_000.0).expect("hay consentimiento");
        assert_eq!(consentimiento.ambito(), Ambito::Campus);
    }
}
