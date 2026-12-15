//! La costura del token: entra desde la sesión, se usa y no se imprime.
//!
//! Este crate **no pide tokens**. No abre navegadores, no habla con Entra, no lee el llavero y no
//! guarda nada: recibe un [`ProveedorToken`] ya construido por quien sí puede hacerlo, y lo único que
//! hace con él es pedirle el token de una cuenta y comprobar que cubre el alcance que se va a usar.
//! Esa frontera es lo que permite probar todo el transporte sin una cuenta, sin consentimiento y sin
//! red, y lo que impide que el token acabe en un registro o en una respuesta.
//!
//! Reglas que están en los tipos y no en un comentario:
//!
//! - **[`TokenConcedido`] no imprime el token.** Su `Debug` lo tapa y no hay `Display` ni
//!   `Serialize`: no existe una forma accidental de volcarlo. El valor solo sale por
//!   [`TokenConcedido::token`], que es lo que necesita la cabecera `Authorization`.
//! - **[`Cuenta`] se valida al construirla.** Una dirección se normaliza a minúsculas y se rechaza
//!   con el motivo si no es una dirección: pedir el token de una cuenta que no es una cuenta es un
//!   error de quien llama, y se dice antes.
//! - **[`TokenConcedido::cubre`] compara con las cadenas de [`crate::proveedor`]**, no con una lista
//!   copiada: si el alcance mínimo cambia allí, aquí cambia solo. Y pregunta por **la vía** que se va
//!   a usar, porque las cadenas de IMAP y de Graph son distintas: un `Mail.Read` no cubre la lectura
//!   por IMAP, y darlo por bueno convertía un rechazo previsto en un intento de autenticación
//!   fallido contra el servidor.
//!
//! ## Lo que falta para que esto sea de verdad: el adaptador de `#45`
//!
//! Mientras la rama `rust/local-auth` (`#45`) no entre en este árbol, no hay de dónde sacar un token
//! y por eso aquí solo hay el proveedor de pruebas y el bloqueado. El día que entre, lo que hay que
//! escribir encima de su `Gestor` son diez líneas: pedir la sesión con `Gestor::con_sesion`, sacar
//! el secreto con `SesionAutorizada::con_secreto`, envolverlo en
//! [`campus_mail::http::TokenAcceso`], copiar su `expira_en` (segundos con decimales allí, enteros
//! aquí) y traducir sus errores: `SinSesion` y `Revocada` a [`ErrorToken::SinSesion`], `Caducada` a
//! [`ErrorToken::Caducado`], `Almacen` a [`ErrorToken::Llavero`] y `AmbitoAjeno` a
//! [`ErrorToken::SinConsentimiento`]. La forma, sin implementarla aquí porque ese crate no está en
//! este árbol y este fichero no puede depender de él:
//!
//! ```text
//! struct TokenDelGestor { gestor: Arc<Gestor>, alcances: Vec<&'static str> }
//!
//! impl ProveedorToken for TokenDelGestor {
//!     fn token(&self, cuenta: &Cuenta) -> Result<TokenConcedido, ErrorToken> {
//!         self.gestor
//!             .con_sesion(|sesion| {
//!                 (sesion.con_secreto(|secreto| secreto.exponer().to_owned()), sesion.expira_en())
//!             })
//!             .map_err(traducir_error_de_sesion)
//!             .map(|(valor, expira)| {
//!                 TokenConcedido::nuevo(
//!                     TokenAcceso::nuevo(valor),
//!                     expira.map(|segundos| segundos as u64),
//!                     self.alcances.clone(),
//!                 )
//!             })
//!     }
//! }
//! ```
//!
//! Y una comprobación que no se puede olvidar: la sesión del `Gestor` es del **Campus**, no del
//! correo (`Ambito::Correo` es otra cosa). Un token de correo se consiente aparte, y el adaptador
//! tiene que decir de cuál es la sesión que usa en vez de dar por hecho que la que hay vale.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use campus_mail::http::TokenAcceso;

use crate::proveedor::{self, Alcance, Via};

/// La longitud máxima de una dirección de correo, en bytes: la que se usa de hecho para un buzón.
const BUZON_MAXIMO: usize = 254;

/// La cuenta cuyo buzón se va a leer o en el que se va a enviar.
///
/// Se valida al construirla y se normaliza a minúsculas: dos formas de escribir la misma cuenta no
/// pueden acabar siendo dos cuentas para el proveedor de tokens.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cuenta {
    buzon: String,
}

impl Cuenta {
    /// La cuenta de ese buzón, con la dirección normalizada y comprobada.
    ///
    /// # Errors
    ///
    /// [`ErrorToken::Bloqueado`] con el motivo, porque el enum del contrato no tiene una variante de
    /// «dirección inválida» y no se inventa una aquí: lo que se dice es que este buzón no se puede
    /// pedir, y por qué.
    pub fn nueva(buzon: impl Into<String>) -> Result<Self, ErrorToken> {
        let bruto = buzon.into();
        if bruto.trim().is_empty() {
            return Err(buzon_invalido("la dirección está vacía"));
        }
        if bruto.chars().any(char::is_whitespace) {
            return Err(buzon_invalido("la dirección no puede traer espacios"));
        }
        if bruto.chars().any(char::is_control) {
            return Err(buzon_invalido(
                "la dirección no puede traer caracteres de control",
            ));
        }
        if bruto.len() > BUZON_MAXIMO {
            return Err(buzon_invalido(format!(
                "la dirección pasa de {BUZON_MAXIMO} bytes"
            )));
        }
        if bruto.matches('@').count() != 1 {
            return Err(buzon_invalido("una dirección tiene una sola arroba"));
        }
        let Some((usuario, dominio)) = bruto.split_once('@') else {
            return Err(buzon_invalido("una dirección tiene una sola arroba"));
        };
        if usuario.is_empty() {
            return Err(buzon_invalido("falta lo que va delante de la arroba"));
        }
        if dominio.is_empty() {
            return Err(buzon_invalido("falta el dominio detrás de la arroba"));
        }
        if dominio.starts_with('.') || dominio.ends_with('.') || !dominio.contains('.') {
            return Err(buzon_invalido(
                "el dominio tiene que traer un punto y no puede empezar ni acabar en él",
            ));
        }
        Ok(Self {
            buzon: bruto.to_lowercase(),
        })
    }

    /// La dirección, ya en minúsculas.
    #[must_use]
    pub fn buzon(&self) -> &str {
        &self.buzon
    }
}

/// Una dirección que no se puede pedir, con el motivo dentro.
fn buzon_invalido(motivo: impl Into<String>) -> ErrorToken {
    ErrorToken::Bloqueado {
        motivo: motivo.into(),
    }
}

/// El token que se concedió, con lo que cubre y hasta cuándo.
///
/// Envuelve un [`TokenAcceso`], que ya trae su `Debug` redactado, y añade la caducidad y los
/// alcances concedidos. No hay `Display` ni `Serialize`: el valor del token solo sale por
/// [`TokenConcedido::token`].
pub struct TokenConcedido {
    token: TokenAcceso,
    expira_en: Option<u64>,
    alcances: Vec<&'static str>,
}

impl TokenConcedido {
    /// Un token concedido con sus alcances.
    ///
    /// Los alcances son las cadenas de [`crate::proveedor`]: se guardan como estáticas porque son
    /// constantes del contrato, no texto que venga del proveedor.
    #[must_use]
    pub fn nuevo(token: TokenAcceso, expira_en: Option<u64>, alcances: Vec<&'static str>) -> Self {
        Self {
            token,
            expira_en,
            alcances,
        }
    }

    /// El token, para la cabecera `Authorization` y para nada más.
    #[must_use]
    pub fn token(&self) -> &TokenAcceso {
        &self.token
    }

    /// Cuándo caduca, en segundos desde la época, si el proveedor lo dijo.
    #[must_use]
    pub fn expira_en(&self) -> Option<u64> {
        self.expira_en
    }

    /// Los alcances concedidos, tal como los nombró el proveedor.
    #[must_use]
    pub fn alcances(&self) -> &[&str] {
        &self.alcances
    }

    /// Si el token cubre el mínimo de esa vía para ese alcance.
    ///
    /// Se compara con [`crate::proveedor::alcances`], que es la lista del contrato, y se compara
    /// contra la vía que se le dice: las cadenas de IMAP y de Graph son distintas, así que un token
    /// de `Mail.Read` no cubre la lectura por IMAP ni al revés. Sin la vía, «cubre la lectura» sería
    /// verdad para un token que no sirve para el canal que se va a abrir, y el rechazo llegaría del
    /// servidor como un intento de autenticación fallido en vez de quedarse aquí.
    ///
    /// De envío se piden también las dos cadenas de la vía: en este contrato no hay envío sin
    /// lectura.
    #[must_use]
    pub fn cubre(&self, via: Via, alcance: Alcance) -> bool {
        proveedor::alcances(via, alcance)
            .into_iter()
            .all(|necesario| self.alcances.contains(&necesario))
    }
}

impl fmt::Debug for TokenConcedido {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador
            .debug_struct("TokenConcedido")
            .field("token", &"[redactado]")
            .field("expira_en", &self.expira_en)
            .field("alcances", &self.alcances)
            .finish()
    }
}

/// Quien sabe conseguir el token de una cuenta. Lo implementa la sesión, no este crate.
pub trait ProveedorToken: Send + Sync {
    /// El token de esa cuenta, o por qué no lo hay.
    ///
    /// # Errors
    ///
    /// Lo que diga la implementación: [`ErrorToken::SinSesion`] si no hay sesión,
    /// [`ErrorToken::Caducado`] si la que hay venció, [`ErrorToken::SinConsentimiento`] si el tenant
    /// no lo dio, [`ErrorToken::Llavero`] si no se pudo leer el llavero.
    fn token(&self, cuenta: &Cuenta) -> Result<TokenConcedido, ErrorToken>;
}

/// Por qué no hay token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorToken {
    /// No hay sesión de la que sacarlo.
    #[error("no hay una sesión que pueda dar un token: entra primero")]
    SinSesion,
    /// La sesión venció.
    #[error("la sesión ha caducado: hay que volver a entrar")]
    Caducado,
    /// El tenant no ha dado el permiso.
    #[error("el tenant no ha consentido este permiso: {detalle}")]
    SinConsentimiento {
        /// Qué dijo el proveedor, sin secretos.
        detalle: String,
    },
    /// Al token le falta un alcance.
    #[error("al token le falta el alcance {alcance}")]
    SinAlcance {
        /// El alcance que falta.
        alcance: &'static str,
    },
    /// No se pudo leer el llavero del sistema.
    #[error("no se ha podido leer el llavero del sistema: {motivo}")]
    Llavero {
        /// Qué dijo el llavero, sin secretos.
        motivo: String,
    },
    /// El proveedor de tokens está bloqueado a propósito.
    #[error("este proveedor de tokens está bloqueado: {motivo}")]
    Bloqueado {
        /// El motivo del bloqueo.
        motivo: String,
    },
}

impl ErrorToken {
    /// Un texto corto y estable por variante, para que una interfaz lo traduzca ella misma.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::SinSesion => "sin sesión",
            Self::Caducado => "caducado",
            Self::SinConsentimiento { .. } => "sin consentimiento",
            Self::SinAlcance { .. } => "sin alcance",
            Self::Llavero { .. } => "llavero",
            Self::Bloqueado { .. } => "bloqueado",
        }
    }
}

/// El proveedor de pruebas: un token fijo, con sus alcances y su caducidad si se le da.
///
/// Es lo que usan las pruebas del transporte para hablar con un buzón sintético sin ninguna sesión
/// de verdad. **No pide nada y no comprueba nada**: quien lo construye decide qué concede, y por eso
/// no está en el camino de producción.
pub struct ProveedorFijo {
    token: String,
    alcances: Vec<&'static str>,
    caduca_en: Option<u64>,
}

impl ProveedorFijo {
    /// Un proveedor que concede ese token con esos alcances.
    #[must_use]
    pub fn nuevo(token: impl Into<String>, alcances: Vec<&'static str>) -> Self {
        Self {
            token: token.into(),
            alcances,
            caduca_en: None,
        }
    }

    /// Le pone caducidad, en segundos desde la época. Un instante que ya pasó da
    /// [`ErrorToken::Caducado`], que es exactamente lo que tiene que pasar.
    #[must_use]
    pub fn caduca_en(mut self, instante: u64) -> Self {
        self.caduca_en = Some(instante);
        self
    }
}

impl fmt::Debug for ProveedorFijo {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador
            .debug_struct("ProveedorFijo")
            .field("token", &"[redactado]")
            .field("alcances", &self.alcances)
            .field("caduca_en", &self.caduca_en)
            .finish()
    }
}

impl ProveedorToken for ProveedorFijo {
    fn token(&self, _cuenta: &Cuenta) -> Result<TokenConcedido, ErrorToken> {
        if let Some(instante) = self.caduca_en
            && ahora() >= instante
        {
            return Err(ErrorToken::Caducado);
        }
        Ok(TokenConcedido::nuevo(
            TokenAcceso::nuevo(self.token.clone()),
            self.caduca_en,
            self.alcances.clone(),
        ))
    }
}

/// El proveedor bloqueado: no hay ninguno de verdad todavía, y lo dice en cada llamada.
///
/// Es la verdad del estado del módulo mientras `#45` no esté en este árbol. Un proveedor que
/// devolviera un token sin sesión dejaría que el transporte pareciera conectado, y no lo está.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProveedorBloqueado {
    motivo: String,
}

impl ProveedorBloqueado {
    /// Un proveedor bloqueado, con su motivo.
    #[must_use]
    pub fn nuevo(motivo: impl Into<String>) -> Self {
        Self {
            motivo: motivo.into(),
        }
    }

    /// El motivo del bloqueo.
    #[must_use]
    pub fn motivo(&self) -> &str {
        &self.motivo
    }
}

impl ProveedorToken for ProveedorBloqueado {
    fn token(&self, _cuenta: &Cuenta) -> Result<TokenConcedido, ErrorToken> {
        Err(ErrorToken::Bloqueado {
            motivo: self.motivo.clone(),
        })
    }
}

/// Los segundos desde la época. Un reloj anterior a 1970 se trata como cero, que caduca todo: es la
/// decisión conservadora, porque un reloj roto no puede alargar la vida de un token.
fn ahora() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duracion| duracion.as_secs())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::proveedor::{GRAPH_ENVIO, GRAPH_LECTURA, IMAP_ENVIO, IMAP_LECTURA};

    /// Un token marcado, para poder buscar su valor en cualquier texto que se imprima.
    const MARCA: &str = "TOKEN-QUE-NO-DEBE-SALIR-7f3a";

    fn cuenta() -> Cuenta {
        match Cuenta::nueva("alumno@usc.test") {
            Ok(cuenta) => cuenta,
            Err(fallo) => panic!("la cuenta de las pruebas tiene que valer: {fallo}"),
        }
    }

    #[test]
    fn una_direccion_se_valida_y_se_normaliza_a_minusculas() {
        let cuenta = Cuenta::nueva("Alumno.USC@usc.TEST");
        assert_eq!(
            cuenta.as_ref().map(Cuenta::buzon),
            Ok("alumno.usc@usc.test")
        );
    }

    #[test]
    fn una_direccion_que_no_lo_es_se_rechaza_con_su_motivo() {
        let casos = [
            ("", "vacía"),
            ("   ", "vacía"),
            ("alumno arroba usc.test", "espacios"),
            ("alumno@@usc.test", "una sola arroba"),
            ("alumno@usc", "un punto"),
            ("alumno@.test", "un punto"),
            ("@usc.test", "delante de la arroba"),
            ("alumno@", "el dominio"),
        ];
        for (bruto, esperado) in casos {
            match Cuenta::nueva(bruto) {
                Ok(cuenta) => panic!("«{bruto}» no debería valer: {cuenta:?}"),
                Err(ErrorToken::Bloqueado { motivo }) => {
                    assert!(
                        motivo.contains(esperado),
                        "«{bruto}» debería decir «{esperado}», dice «{motivo}»"
                    );
                }
                Err(otro) => panic!("«{bruto}» debería ser un buzón inválido, es {otro:?}"),
            }
        }
        let largo = format!("{}@usc.test", "a".repeat(BUZON_MAXIMO));
        match Cuenta::nueva(&largo) {
            Err(ErrorToken::Bloqueado { motivo }) => assert!(motivo.contains("254"), "{motivo}"),
            otro => panic!("una dirección de más de 254 bytes no vale: {otro:?}"),
        }
    }

    #[test]
    fn el_token_no_aparece_en_el_debug_de_lo_concedido() {
        let concedido = TokenConcedido::nuevo(
            TokenAcceso::nuevo(MARCA),
            Some(1_800_000_000),
            vec![IMAP_LECTURA],
        );
        let texto = format!("{concedido:?}");
        assert!(!texto.contains(MARCA), "{texto}");
        assert!(texto.contains("[redactado]"), "{texto}");
        assert!(texto.contains("1800000000"), "{texto}");
        assert!(texto.contains(IMAP_LECTURA), "{texto}");
        assert_eq!(concedido.expira_en(), Some(1_800_000_000));
        assert_eq!(concedido.alcances(), &[IMAP_LECTURA]);
        // Y el valor sigue estando donde tiene que estar: en la cabecera.
        assert_eq!(
            concedido.token().cabecera_autorizacion(),
            format!("Bearer {MARCA}")
        );
    }

    #[test]
    fn el_debug_del_proveedor_fijo_tampoco_ensena_el_token() {
        let proveedor = ProveedorFijo::nuevo(MARCA, vec![IMAP_LECTURA]);
        let texto = format!("{proveedor:?}");
        assert!(!texto.contains(MARCA), "{texto}");
        assert!(texto.contains("[redactado]"), "{texto}");
    }

    #[test]
    fn un_token_cubrelo_que_le_concedieron_y_nada_mas() {
        let lectura = TokenConcedido::nuevo(TokenAcceso::nuevo(MARCA), None, vec![IMAP_LECTURA]);
        assert!(lectura.cubre(Via::Imap, Alcance::Lectura));
        // Para enviar hace falta también el de envío, y no lo tiene.
        assert!(!lectura.cubre(Via::Imap, Alcance::Envio));
        // Y la lectura de Graph no la cubre: las cadenas de una vía no valen para la otra.
        assert!(!lectura.cubre(Via::Graph, Alcance::Lectura));

        let envio = TokenConcedido::nuevo(
            TokenAcceso::nuevo(MARCA),
            None,
            vec![IMAP_LECTURA, IMAP_ENVIO],
        );
        assert!(envio.cubre(Via::Imap, Alcance::Lectura));
        assert!(envio.cubre(Via::Imap, Alcance::Envio));
        assert!(!envio.cubre(Via::Graph, Alcance::Envio));

        // Un token de Graph no cubre lo que pide IMAP, aunque el alcance se llame igual en las dos.
        let otro = TokenConcedido::nuevo(TokenAcceso::nuevo(MARCA), None, vec![GRAPH_LECTURA]);
        assert!(otro.cubre(Via::Graph, Alcance::Lectura));
        assert!(!otro.cubre(Via::Imap, Alcance::Lectura));
        assert!(!otro.cubre(Via::Graph, Alcance::Envio));
        let grafo_completo = TokenConcedido::nuevo(
            TokenAcceso::nuevo(MARCA),
            None,
            vec![GRAPH_LECTURA, GRAPH_ENVIO],
        );
        assert!(grafo_completo.cubre(Via::Graph, Alcance::Envio));
        assert!(!grafo_completo.cubre(Via::Imap, Alcance::Envio));

        // Con nada concedido no cubre nada.
        let vacio = TokenConcedido::nuevo(TokenAcceso::nuevo(MARCA), None, Vec::new());
        assert!(!vacio.cubre(Via::Imap, Alcance::Lectura));
        assert!(!vacio.cubre(Via::Graph, Alcance::Lectura));
    }

    #[test]
    fn un_token_caducado_da_caducado_antes_de_entregarse() {
        // El instante 0 ya pasó siempre: el reloj de las pruebas solo tendría que ser anterior a
        // 1970 para que esto dejara de caducar.
        let proveedor = ProveedorFijo::nuevo(MARCA, vec![IMAP_LECTURA]).caduca_en(0);
        match proveedor.token(&cuenta()) {
            Err(ErrorToken::Caducado) => {}
            otro => panic!("un token de 1970 tiene que estar caducado: {otro:?}"),
        }

        // Y uno que caduca dentro de una hora se entrega, con su caducidad.
        match ProveedorFijo::nuevo(MARCA, vec![IMAP_LECTURA])
            .caduca_en(ahora() + 3_600)
            .token(&cuenta())
        {
            Ok(concedido) => assert!(
                concedido
                    .expira_en()
                    .is_some_and(|instante| instante > ahora())
            ),
            Err(fallo) => panic!("un token de dentro de una hora tendría que valer: {fallo}"),
        }
    }

    #[test]
    fn un_alcance_que_falta_se_dice_con_su_cadena() {
        /// Un proveedor que solo concede lectura: lo mínimo del contrato, sin envío.
        struct SoloLectura;

        impl ProveedorToken for SoloLectura {
            fn token(&self, _cuenta: &Cuenta) -> Result<TokenConcedido, ErrorToken> {
                let concedido =
                    TokenConcedido::nuevo(TokenAcceso::nuevo(MARCA), None, vec![IMAP_LECTURA]);
                if concedido.cubre(Via::Imap, Alcance::Envio) {
                    Ok(concedido)
                } else {
                    Err(ErrorToken::SinAlcance {
                        alcance: IMAP_ENVIO,
                    })
                }
            }
        }

        let error = SoloLectura.token(&cuenta()).map(|_| ());
        assert_eq!(
            error,
            Err(ErrorToken::SinAlcance {
                alcance: IMAP_ENVIO
            })
        );
        if let Err(fallo) = error {
            assert_eq!(fallo.como_texto(), "sin alcance");
            assert!(fallo.to_string().contains(IMAP_ENVIO));
        }
    }

    #[test]
    fn el_bloqueado_dice_su_motivo_y_no_da_token() {
        let proveedor = ProveedorBloqueado::nuevo("la sesión de #45 no está en este árbol");
        assert_eq!(proveedor.motivo(), "la sesión de #45 no está en este árbol");
        let error = proveedor.token(&cuenta()).map(|_| ());
        assert_eq!(
            error,
            Err(ErrorToken::Bloqueado {
                motivo: "la sesión de #45 no está en este árbol".to_owned()
            })
        );
        if let Err(fallo) = error {
            assert_eq!(fallo.como_texto(), "bloqueado");
            assert!(fallo.to_string().contains("#45"));
        }
    }
}
