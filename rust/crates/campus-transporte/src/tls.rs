//! El contrato del canal: TLS implícito, versión mínima y nombre comprobado.
//!
//! Este módulo **no hace TLS**. Lo que fija es qué tendría que cumplir un canal que lo hiciera, y lo
//! deja en tipos para que no se pueda cumplir «más o menos»: el destino lleva su puerto pegado, la
//! política arranca en TLS 1.2 y una negociación no puede decir que no verificó el certificado.
//!
//! Tres decisiones, con su motivo:
//!
//! 1. **TLS implícito, no `STARTTLS`.** La orden de subir a TLS viaja dentro de una conexión en
//!    claro, y quien esté en medio puede borrarla: el cliente no tiene forma de distinguir «este
//!    servidor no lo ofrece» de «alguien lo ha quitado». Con el 993 de IMAP y el 443 de Graph no hay
//!    nada que quitar porque no hay conexión en claro previa. Por eso aquí no hay ninguna ruta a
//!    texto claro ni a `STARTTLS`, y el puerto no se pide: lo pone el constructor.
//! 2. **El nombre del servidor se valida aquí.** El certificado se comprueba contra un nombre; si el
//!    nombre trae esquema, puerto o una IP, lo que se comprueba no es lo que se cree. Cada rechazo
//!    dice qué pasó, porque «no vale» no deja arreglarlo.
//! 3. **Un canal que negocia por debajo del mínimo no existe.** [`PoliticaTls`] nace en TLS 1.2 y
//!    [`Negociacion::certificado_verificado`] contesta siempre `true`: un canal que no verifica no
//!    se construye, y si algún día hace falta uno, será otro tipo y otra revisión, no un campo.
//!
//! Lo implementado hoy es solo lo sintético: [`TlsSintetico`], un canal de guion que **no hace
//! criptografía** y por eso no puede hablar con ningún servidor real, y [`TlsBloqueado`], que es la
//! verdad del estado del módulo: [`ErrorTls::NoImplementado`] con su motivo. La costura
//! [`SesionTls`] es donde entrará una biblioteca TLS auditada; mientras no la haya, aquí no hay canal
//! real y nada de este crate se anuncia como conectado.

use std::fmt;
use std::net::IpAddr;

/// La versión del protocolo que este contrato acepta.
///
/// No hay variante para TLS 1.1 ni para nada anterior, y no se puede añadir sin tocar este enum: el
/// orden de las variantes es el orden de las versiones, y de ahí sale [`Version::admite`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd)]
pub enum Version {
    /// TLS 1.2: el mínimo del contrato.
    Tls12,
    /// TLS 1.3.
    Tls13,
}

impl Version {
    /// Cómo se escribe en un mensaje.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Tls12 => "TLS 1.2",
            Self::Tls13 => "TLS 1.3",
        }
    }

    /// Si `otra` llega al menos a esta versión.
    ///
    /// Se pregunta al revés de como se lee: «la mínima admite la negociada». Así el rechazo por
    /// versión no compara números a mano en cada canal, que es donde se cuela el `<` invertido.
    #[must_use]
    pub fn admite(self, otra: Version) -> bool {
        otra >= self
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str(self.como_texto())
    }
}

/// El puerto de IMAP sobre TLS implícito.
pub const PUERTO_IMAP: u16 = 993;

/// El puerto de Microsoft Graph (HTTPS).
pub const PUERTO_GRAPH: u16 = 443;

/// El tope de un nombre de máquina: el de DNS, en bytes y sin el punto final.
const HOST_MAXIMO: usize = 253;

/// El servidor al que se abre un canal, con el puerto que le toca por su vía.
///
/// El puerto no es un parámetro: lo elige la vía. Un `imap` con el puerto 143 sería texto claro y un
/// `graph` con el 80 también, y ninguno de los dos se puede construir por accidente desde aquí.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destino {
    host: String,
    puerto: u16,
}

impl Destino {
    /// El servidor de IMAP, por el 993.
    ///
    /// # Errors
    ///
    /// [`ErrorTls::DestinoInvalido`] si el nombre no sirve para comprobar un certificado; el motivo
    /// dice cuál de las reglas se incumple.
    pub fn imap(host: impl Into<String>) -> Result<Self, ErrorTls> {
        Ok(Self {
            host: validar_nombre(&host.into())?,
            puerto: PUERTO_IMAP,
        })
    }

    /// El servidor de Graph, por el 443.
    ///
    /// # Errors
    ///
    /// [`ErrorTls::DestinoInvalido`], igual que [`Destino::imap`].
    pub fn graph(host: impl Into<String>) -> Result<Self, ErrorTls> {
        Ok(Self {
            host: validar_nombre(&host.into())?,
            puerto: PUERTO_GRAPH,
        })
    }

    /// El nombre tal como se dio, sin normalizar mayúsculas: quien compara nombres lo hace sin
    /// distinguirlas, porque DNS tampoco las distingue.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// El puerto de su vía.
    #[must_use]
    pub fn puerto(&self) -> u16 {
        self.puerto
    }
}

/// Un destino inválido, con el motivo dentro.
fn destino_invalido(motivo: impl Into<String>) -> ErrorTls {
    ErrorTls::DestinoInvalido {
        motivo: motivo.into(),
    }
}

/// Comprueba que el nombre sirve para validar un certificado, y lo devuelve tal cual.
///
/// No se normaliza nada (ni mayúsculas ni el punto final): lo que se valide después tiene que ser
/// exactamente lo que se escribió, o el certificado se comprobaría contra otro nombre.
fn validar_nombre(bruto: &str) -> Result<String, ErrorTls> {
    if bruto.trim().is_empty() {
        return Err(destino_invalido("el nombre del servidor está vacío"));
    }
    if bruto.chars().any(char::is_whitespace) {
        return Err(destino_invalido(
            "el nombre del servidor no puede traer espacios",
        ));
    }
    if bruto.chars().any(char::is_control) {
        return Err(destino_invalido(
            "el nombre del servidor no puede traer caracteres de control",
        ));
    }
    if bruto.len() > HOST_MAXIMO {
        return Err(destino_invalido(format!(
            "el nombre del servidor pasa de {HOST_MAXIMO} bytes: no es un nombre de máquina"
        )));
    }
    if !bruto.is_ascii() {
        return Err(destino_invalido(
            "el nombre del servidor tiene que ser ASCII: un nombre internacional va en su forma \
             punycode («xn--…»)",
        ));
    }
    if bruto.contains("://") {
        return Err(destino_invalido(
            "el nombre del servidor no trae esquema ni URL: solo el nombre \
             («outlook.office365.com»)",
        ));
    }
    if bruto.contains('/') {
        return Err(destino_invalido(
            "el nombre del servidor no puede traer barra: no es una ruta",
        ));
    }
    if bruto.contains(':') {
        return Err(destino_invalido(format!(
            "el nombre del servidor no puede traer dos puntos: el puerto lo fija este contrato \
             ({PUERTO_IMAP} en IMAP, {PUERTO_GRAPH} en Graph)"
        )));
    }
    // Parsear no abre nada: es la forma barata de saber si lo que hay es una IP literal, y una IP no
    // sirve porque el certificado se comprueba contra un nombre.
    if bruto.parse::<IpAddr>().is_ok() {
        return Err(destino_invalido(
            "el nombre del servidor no puede ser una dirección IP: el certificado se comprueba \
             contra un nombre",
        ));
    }
    Ok(bruto.to_owned())
}

/// Lo que se le exige a un canal antes de abrirlo.
///
/// Nace en TLS 1.2 y sin ALPN: pedir un protocolo de aplicación es una optimización, y por defecto
/// no se pide nada (así el servidor no puede rechazar el saludo por un ALPN que aquí no hace falta).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoliticaTls {
    version_minima: Version,
    alpn: Option<String>,
}

impl PoliticaTls {
    /// La política por defecto: TLS 1.2 como mínimo y sin ALPN.
    #[must_use]
    pub fn por_defecto() -> Self {
        Self {
            version_minima: Version::Tls12,
            alpn: None,
        }
    }

    /// Pide un ALPN. Una cadena vacía es no pedir ninguno, no pedir uno vacío.
    #[must_use]
    pub fn con_alpn(mut self, alpn: &str) -> Self {
        let limpio = alpn.trim();
        self.alpn = if limpio.is_empty() {
            None
        } else {
            Some(limpio.to_owned())
        };
        self
    }

    /// Sube la versión mínima.
    ///
    /// Bajar no se puede: no hay constructor que acepte TLS 1.1 ni nada anterior, y esta es la única
    /// forma de mover el mínimo. Existe para que un despliegue que exija TLS 1.3 lo pida sin tocar
    /// este fichero, y para poder probar el rechazo por versión.
    #[must_use]
    pub fn con_version_minima(mut self, version: Version) -> Self {
        self.version_minima = version;
        self
    }

    /// La versión mínima que se acepta.
    #[must_use]
    pub fn version_minima(&self) -> Version {
        self.version_minima
    }

    /// El ALPN que se pide, si se pide alguno.
    #[must_use]
    pub fn alpn(&self) -> Option<&str> {
        self.alpn.as_deref()
    }
}

/// Lo que se acordó al saludar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Negociacion {
    /// La versión que se va a usar.
    pub version: Version,
    /// El protocolo de aplicación acordado, si se pidió alguno.
    pub alpn: Option<String>,
}

impl Negociacion {
    /// Si el certificado del servidor se comprobó contra el nombre del destino.
    ///
    /// Siempre `true`, y no es un descuido: un canal que no verifica no se construye, así que no hay
    /// ningún valor honesto que devolver distinto. Si algún día se quiere uno sin verificar, será
    /// otro tipo con otra revisión detrás, no un campo que valga `false`.
    #[must_use]
    pub fn certificado_verificado(&self) -> bool {
        true
    }
}

/// Por qué no se pudo abrir, usar o cerrar un canal.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorTls {
    /// El nombre del servidor no sirve para validar un certificado.
    #[error("el destino no vale: {motivo}")]
    DestinoInvalido {
        /// Qué regla se incumple.
        motivo: String,
    },
    /// El certificado no se comprobó y el canal se descartó.
    #[error("el certificado del servidor no se ha verificado: este canal no se usa")]
    CertificadoNoVerificado,
    /// El servidor acordó una versión por debajo del mínimo de la política.
    #[error("el servidor ha negociado {negociada}, por debajo del mínimo de la política")]
    VersionInsuficiente {
        /// La versión que el servidor propuso.
        negociada: Version,
    },
    /// El servidor no habla el ALPN que se le pidió.
    #[error("no se ha acordado el ALPN «{esperado}»")]
    AlpnNoAcordado {
        /// El protocolo que se pidió.
        esperado: String,
    },
    /// El certificado es de otro nombre.
    #[error(
        "el certificado es de «{esperado}», que no es el servidor al que se pidió el canal: el \
         nombre del destino tiene que coincidir"
    )]
    NombreNoCoincide {
        /// El nombre que el canal esperaba.
        esperado: String,
    },
    /// El servidor no quiso.
    #[error("la conexión se ha rechazado: {motivo}")]
    ConexionRechazada {
        /// Qué contestó el servidor.
        motivo: String,
    },
    /// No hay sesión que usar.
    #[error("la sesión no está abierta: hay que saludar antes, y no cerrarla antes de usarla")]
    SesionNoAbierta,
    /// El servidor cerró sin la despedida del protocolo.
    #[error("el servidor ha cerrado sin despedirse")]
    CierreInesperado,
    /// El trozo pedido pasa del tope del canal.
    #[error("el trozo pasa del tope de {limite} bytes")]
    DemasiadoGrande {
        /// El tope, en bytes.
        limite: usize,
    },
    /// No hay canal real y se dice.
    #[error("no está implementado: {0}")]
    NoImplementado(&'static str),
}

impl ErrorTls {
    /// Un texto corto y estable por variante, para que una interfaz lo traduzca ella misma.
    ///
    /// No lleva el detalle de cada caso (eso es [`std::fmt::Display`]): lo que devuelve aquí es lo
    /// que sirve para decidir un camino, no para enseñárselo a una persona.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::DestinoInvalido { .. } => "destino inválido",
            Self::CertificadoNoVerificado => "certificado no verificado",
            Self::VersionInsuficiente { .. } => "versión insuficiente",
            Self::AlpnNoAcordado { .. } => "alpn no acordado",
            Self::NombreNoCoincide { .. } => "el nombre no coincide",
            Self::ConexionRechazada { .. } => "conexión rechazada",
            Self::SesionNoAbierta => "sesión no abierta",
            Self::CierreInesperado => "cierre inesperado",
            Self::DemasiadoGrande { .. } => "trozo demasiado grande",
            Self::NoImplementado(_) => "no implementado",
        }
    }
}

/// El tope de un trozo: lo que se pide de una vez al canal y lo que se le entrega.
pub const TROZO_MAXIMO: usize = 16 * 1024;

/// Un canal abierto: se saluda una vez, se escribe, se lee y se cierra.
///
/// Es `Send` porque un canal pertenece a la conexión que lo abrió y tiene que poder cruzar de hilo
/// con ella; no se pide `Sync` porque media sesión no se comparte.
pub trait SesionTls: Send {
    /// Abre la sesión contra ese destino y acuerda versión y ALPN.
    ///
    /// # Errors
    ///
    /// [`ErrorTls::NombreNoCoincide`], [`ErrorTls::VersionInsuficiente`] o
    /// [`ErrorTls::AlpnNoAcordado`] si lo acordado no vale; lo que diga el transporte.
    fn saludar(
        &mut self,
        destino: &Destino,
        politica: &PoliticaTls,
    ) -> Result<Negociacion, ErrorTls>;

    /// Manda bytes.
    ///
    /// # Errors
    ///
    /// [`ErrorTls::SesionNoAbierta`] sin saludar o después de cerrar.
    fn escribir(&mut self, bytes: &[u8]) -> Result<(), ErrorTls>;

    /// Lee hasta `max` bytes. Menos de `max` no es un fallo: es que había menos.
    ///
    /// # Errors
    ///
    /// [`ErrorTls::SesionNoAbierta`] sin saludar o después de cerrar;
    /// [`ErrorTls::DemasiadoGrande`] si `max` pasa de [`TROZO_MAXIMO`].
    fn leer(&mut self, max: usize) -> Result<Vec<u8>, ErrorTls>;

    /// Cierra la sesión.
    ///
    /// # Errors
    ///
    /// [`ErrorTls::SesionNoAbierta`] si no había nada que cerrar.
    fn cerrar(&mut self) -> Result<(), ErrorTls>;
}

/// Junta las respuestas del guion en un solo flujo de bytes.
///
/// Se consume el `Vec` porque el guion no se guarda troceado: lo que el canal entrega es un flujo y
/// el troceo lo decide [`TROZO_MAXIMO`], no cómo venían las respuestas de origen.
fn aplanar(respuestas: Vec<String>) -> Vec<u8> {
    let mut guion = Vec::new();
    for respuesta in respuestas {
        guion.extend_from_slice(respuesta.as_bytes());
    }
    guion
}

/// Un canal de guion: **no es TLS** y no puede hablar con ningún servidor.
///
/// Lo que hace es obedecer el contrato para poder probarlo sin red, sin criptografía y sin una
/// biblioteca TLS: guarda lo que se escribe, entrega el guion que se le da en trozos de
/// [`TROZO_MAXIMO`] como mucho, y rechaza lo mismo que rechazaría un canal de verdad (un nombre que
/// no es el suyo, una versión por debajo del mínimo, un ALPN que no habla).
///
/// **No cifra nada y no verifica ningún certificado.** Es un doble de prueba, y llamarlo TLS sería
/// la clase de mentira que este crate evita.
///
/// La bandeja guarda lo que se le ha escrito, y después de un `AUTHENTICATE` eso es la credencial
/// XOAUTH2 en base64. Por eso el `Debug` es manual y la resume por longitud: el derivado imprimía
/// los bytes, y un `{:?}` del canal enseñaba el token.
pub struct TlsSintetico {
    servidor: String,
    guion: Vec<u8>,
    cursor: usize,
    bandeja: Vec<u8>,
    /// La versión que este guion alcanza: por defecto la mínima del contrato.
    version: Version,
    /// Los ALPN que el servidor del guion habla: ninguno, salvo que se declare.
    alpn: Vec<String>,
    abierta: bool,
}

impl TlsSintetico {
    /// Un canal con ese servidor y ese guion: cada respuesta del guion se entrega tal cual, una
    /// detrás de otra.
    #[must_use]
    pub fn con_guion(servidor: impl Into<String>, respuestas: Vec<String>) -> Self {
        Self {
            servidor: servidor.into().trim().to_owned(),
            guion: aplanar(respuestas),
            cursor: 0,
            bandeja: Vec::new(),
            version: Version::Tls12,
            alpn: Vec::new(),
            abierta: false,
        }
    }

    /// Declara qué versión alcanza este guion.
    ///
    /// Por defecto alcanza la mínima del contrato (TLS 1.2), que es lo que hace un servidor viejo:
    /// así se puede probar el rechazo por versión sin inventar un canal que negocie a la carta.
    #[must_use]
    pub fn con_version(mut self, version: Version) -> Self {
        self.version = version;
        self
    }

    /// Declara un ALPN que el servidor del guion habla. Sin declarar ninguno, no habla ninguno.
    #[must_use]
    pub fn acepta_alpn(mut self, alpn: &str) -> Self {
        let limpio = alpn.trim();
        if !limpio.is_empty() {
            self.alpn.push(limpio.to_owned());
        }
        self
    }

    /// Lo que se ha escrito por el canal, en orden.
    #[must_use]
    pub fn escrito(&self) -> Vec<u8> {
        self.bandeja.clone()
    }

    fn exigir_abierta(&self) -> Result<(), ErrorTls> {
        if self.abierta {
            Ok(())
        } else {
            Err(ErrorTls::SesionNoAbierta)
        }
    }
}

impl fmt::Debug for TlsSintetico {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Ni la bandeja ni el guion se imprimen: la bandeja lleva la credencial tal como se escribió
        // y el guion, lo que el servidor contestó. De los dos se dice cuánto ocupan, que es lo que
        // sirve para entender un fallo sin volcar un token.
        formateador
            .debug_struct("TlsSintetico")
            .field("servidor", &self.servidor)
            .field("guion_bytes", &self.guion.len())
            .field("cursor", &self.cursor)
            .field("bandeja_bytes", &self.bandeja.len())
            .field("version", &self.version)
            .field("alpn", &self.alpn)
            .field("abierta", &self.abierta)
            .finish()
    }
}

impl SesionTls for TlsSintetico {
    fn saludar(
        &mut self,
        destino: &Destino,
        politica: &PoliticaTls,
    ) -> Result<Negociacion, ErrorTls> {
        // DNS no distingue mayúsculas, así que la comprobación tampoco: el nombre que se valida en
        // el certificado es el mismo con otras mayúsculas.
        if !destino.host().eq_ignore_ascii_case(&self.servidor) {
            return Err(ErrorTls::NombreNoCoincide {
                esperado: self.servidor.clone(),
            });
        }
        if !politica.version_minima().admite(self.version) {
            return Err(ErrorTls::VersionInsuficiente {
                negociada: self.version,
            });
        }
        let alpn = match politica.alpn() {
            None => None,
            Some(pedido) => {
                if !self.alpn.iter().any(|hablado| hablado == pedido) {
                    return Err(ErrorTls::AlpnNoAcordado {
                        esperado: pedido.to_owned(),
                    });
                }
                Some(pedido.to_owned())
            }
        };
        // Un saludo abre una sesión nueva: el guion vuelve al principio y la bandeja se vacía, para
        // que dos pruebas seguidas sobre el mismo canal no se pisen.
        self.cursor = 0;
        self.bandeja.clear();
        self.abierta = true;
        Ok(Negociacion {
            version: self.version,
            alpn,
        })
    }

    fn escribir(&mut self, bytes: &[u8]) -> Result<(), ErrorTls> {
        self.exigir_abierta()?;
        // El mismo tope que en la lectura: un canal de este contrato no traga un trozo sin límite
        // por ninguna de las dos direcciones.
        if bytes.len() > TROZO_MAXIMO {
            return Err(ErrorTls::DemasiadoGrande {
                limite: TROZO_MAXIMO,
            });
        }
        self.bandeja.extend_from_slice(bytes);
        Ok(())
    }

    fn leer(&mut self, max: usize) -> Result<Vec<u8>, ErrorTls> {
        self.exigir_abierta()?;
        if max > TROZO_MAXIMO {
            return Err(ErrorTls::DemasiadoGrande {
                limite: TROZO_MAXIMO,
            });
        }
        let resto = if let Some(resto) = self.guion.get(self.cursor..) {
            resto
        } else {
            &[]
        };
        let cuantos = max.min(resto.len());
        let trozo = resto.get(..cuantos).unwrap_or(&[]).to_vec();
        self.cursor = self.cursor.saturating_add(trozo.len());
        Ok(trozo)
    }

    fn cerrar(&mut self) -> Result<(), ErrorTls> {
        self.exigir_abierta()?;
        self.abierta = false;
        Ok(())
    }
}

/// El canal de hoy: no hay ninguno, y lo dice con su motivo en cada llamada.
///
/// Es la implementación honesta del estado del módulo. Un adaptador que devolviera datos sin canal
/// parecería conectado, y este crate no anuncia lo que no tiene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlsBloqueado {
    motivo: &'static str,
}

impl TlsBloqueado {
    /// Un canal bloqueado, con el motivo que se verá en cada error.
    ///
    /// El motivo es `&'static str` porque viaja dentro de [`ErrorTls::NoImplementado`], que no
    /// reserva memoria. Un motivo se escribe una vez, en el sitio donde se decide el bloqueo.
    #[must_use]
    pub fn nuevo(motivo: &'static str) -> Self {
        Self { motivo }
    }

    /// El motivo del bloqueo.
    #[must_use]
    pub fn motivo(&self) -> &'static str {
        self.motivo
    }
}

impl SesionTls for TlsBloqueado {
    fn saludar(
        &mut self,
        _destino: &Destino,
        _politica: &PoliticaTls,
    ) -> Result<Negociacion, ErrorTls> {
        Err(ErrorTls::NoImplementado(self.motivo))
    }

    fn escribir(&mut self, _bytes: &[u8]) -> Result<(), ErrorTls> {
        Err(ErrorTls::NoImplementado(self.motivo))
    }

    fn leer(&mut self, _max: usize) -> Result<Vec<u8>, ErrorTls> {
        Err(ErrorTls::NoImplementado(self.motivo))
    }

    fn cerrar(&mut self) -> Result<(), ErrorTls> {
        Err(ErrorTls::NoImplementado(self.motivo))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn canal() -> TlsSintetico {
        TlsSintetico::con_guion("outlook.office365.com", vec!["+OK listo\r\n".to_owned()])
    }

    fn destino() -> Destino {
        match Destino::imap("outlook.office365.com") {
            Ok(destino) => destino,
            Err(fallo) => panic!("el destino de las pruebas tiene que valer: {fallo}"),
        }
    }

    #[test]
    fn la_version_minima_admite_lo_que_no_baja_de_ella() {
        assert!(Version::Tls12.admite(Version::Tls12));
        assert!(Version::Tls12.admite(Version::Tls13));
        // Y al revés no: 1.3 como mínimo no admite una negociación en 1.2.
        assert!(!Version::Tls13.admite(Version::Tls12));
        assert_eq!(Version::Tls13.como_texto(), "TLS 1.3");
    }

    #[test]
    fn el_puerto_lo_fija_la_via_y_no_se_pide() {
        let imap = Destino::imap("outlook.office365.com");
        assert!(imap.is_ok());
        assert_eq!(imap.as_ref().map(Destino::puerto), Ok(PUERTO_IMAP));
        let graph = Destino::graph("graph.microsoft.com");
        assert_eq!(graph.as_ref().map(Destino::puerto), Ok(PUERTO_GRAPH));
        assert_eq!(
            imap.as_ref().map(Destino::host),
            Ok("outlook.office365.com")
        );
    }

    #[test]
    fn el_nombre_se_conserva_tal_cual_porque_el_certificado_se_comprueba_contra_el() {
        let destino = Destino::imap("Outlook.Office365.com");
        assert_eq!(
            destino.as_ref().map(Destino::host),
            Ok("Outlook.Office365.com")
        );
    }

    #[test]
    fn la_politica_nace_en_tls_12_y_sin_alpn() {
        let politica = PoliticaTls::por_defecto();
        assert_eq!(politica.version_minima(), Version::Tls12);
        assert_eq!(politica.alpn(), None);
        // Un ALPN vacío es no pedir ninguno, no pedir uno vacío.
        assert_eq!(politica.clone().con_alpn("  ").alpn(), None);
        assert_eq!(politica.con_alpn("imap").alpn(), Some("imap"));
    }

    #[test]
    fn el_bloqueado_dice_su_motivo_en_cada_llamada() {
        let mut bloqueado = TlsBloqueado::nuevo("no hay biblioteca TLS auditada");
        assert_eq!(bloqueado.motivo(), "no hay biblioteca TLS auditada");
        let error = bloqueado.saludar(&destino(), &PoliticaTls::por_defecto());
        assert_eq!(
            error,
            Err(ErrorTls::NoImplementado("no hay biblioteca TLS auditada"))
        );
        if let Err(fallo) = error {
            assert_eq!(fallo.como_texto(), "no implementado");
            assert!(fallo.to_string().contains("no hay biblioteca TLS auditada"));
        }
        assert!(bloqueado.escribir(b"x").is_err());
        assert!(bloqueado.leer(16).is_err());
        assert!(bloqueado.cerrar().is_err());
    }

    #[test]
    fn la_negociacion_nunca_dice_que_no_verifico() {
        let negociacion = Negociacion {
            version: Version::Tls13,
            alpn: None,
        };
        assert!(negociacion.certificado_verificado());
    }

    #[test]
    fn un_trozo_de_cero_bytes_no_es_un_fallo() {
        let mut canal = canal();
        assert!(
            canal
                .saludar(&destino(), &PoliticaTls::por_defecto())
                .is_ok()
        );
        assert_eq!(canal.leer(0), Ok(Vec::new()));
        // Y no ha consumido nada del guion: lo que sigue se lee entero.
        assert_eq!(canal.leer(TROZO_MAXIMO), Ok(b"+OK listo\r\n".to_vec()));
        // Al final del guion, cero bytes: es lo que hace una lectura sin más datos.
        assert_eq!(canal.leer(TROZO_MAXIMO), Ok(Vec::new()));
    }

    #[test]
    fn el_destino_invalido_dice_que_regla_se_incumple() {
        let casos = [
            ("", "vacío"),
            ("   ", "vacío"),
            ("outlook office365.com", "espacios"),
            ("outlook\u{7}office365.com", "control"),
            ("imaps://outlook.office365.com", "esquema"),
            ("outlook.office365.com/buzon", "barra"),
            ("outlook.office365.com:993", "dos puntos"),
            ("127.0.0.1", "IP"),
            ("ünïcode.test", "ASCII"),
        ];
        for (bruto, esperado) in casos {
            match Destino::imap(bruto) {
                Ok(destino) => panic!("«{bruto}» no debería valer: {destino:?}"),
                Err(ErrorTls::DestinoInvalido { motivo }) => {
                    assert!(
                        motivo.contains(esperado),
                        "«{bruto}» debería decir «{esperado}», dice «{motivo}»"
                    );
                }
                Err(otro) => panic!("«{bruto}» debería ser un destino inválido, es {otro:?}"),
            }
        }
        let largo = "a".repeat(HOST_MAXIMO + 1);
        match Destino::graph(&largo) {
            Err(ErrorTls::DestinoInvalido { motivo }) => {
                assert!(motivo.contains("253"), "{motivo}");
            }
            otro => panic!("un nombre de más de 253 bytes no vale: {otro:?}"),
        }
        // El tope no se pasa de largo por abajo: el de 253 bytes exactos entra.
        assert!(Destino::graph("a".repeat(HOST_MAXIMO)).is_ok());
    }

    #[test]
    fn el_error_de_destino_se_declara_con_su_texto_corto() {
        let error = ErrorTls::DestinoInvalido {
            motivo: "el nombre del servidor está vacío".to_owned(),
        };
        assert_eq!(error.como_texto(), "destino inválido");
        assert!(error.to_string().contains("está vacío"));
    }
}
