//! La única escritura del correo: un mensaje de prueba a una dirección propia, con aprobación y una vez.
//!
//! **Aquí no se ha enviado nada.** No hay servidor SMTP conectado ni Graph conectado, no hay token,
//! no hay socket y no hay buzón: el ejecutor que se usa hoy es [`EjecutorBloqueado`], que contesta
//! «bloqueado» con su motivo. Este módulo no decide **cuándo** se envía nada; decide **qué es
//! enviable**, y deja el envío en una costura ([`EjecutorEnvio`]) por la que, cuando haya permiso,
//! entrará una implementación de verdad.
//!
//! La forma del mensaje es la garantía:
//!
//! - [`MensajeDePrueba`] tiene cuatro campos: remitente, destinatario, asunto y cuerpo. **No hay
//!   CC, ni BCC, ni adjuntos.** La prohibición es estructural, no una comprobación que alguien pueda
//!   olvidar: no existe el campo donde poner una copia, así que no hay nada que validar ni que se
//!   pueda colar. Lo único que se comprueba es que nadie intente fabricar esa cabecera dentro de un
//!   campo de dirección (`CopiaProhibida`).
//! - [`planificar`] admite **un** destinatario, y solo si está en la [`AgendaPropia`] con
//!   `verificada = true`. Un campo que trae una lista no se parte: se rechaza entero.
//! - El asunto empieza por `[TEST]`, el cuerpo no está vacío y el conjunto (direcciones, asunto y
//!   cuerpo) no pasa de 64 KiB. Texto plano.
//! - La huella del plan es [`campus_mail::huella::sha1_hex`] sobre una cadena canónica en la que
//!   cada campo lleva su longitud delante. Cambiar una letra cambia la huella, y dos campos no se
//!   pueden confundir por concatenación.
//! - [`AprobacionDeEnvio`] liga una [`AprobacionHumana`] —que la interfaz emite después de enseñar
//!   el mensaje— a esa huella. [`despachar`] exige que coincidan y **gasta** el permiso con
//!   `ACCION_ENVIAR` antes de llamar al ejecutor, y le pasa un [`VistoDeDespacho`] que solo
//!   `despachar` puede construir: sin pasar por ahí, un ejecutor no se puede llamar.
//!
//! Y lo anterior, con el alcance que tiene de verdad, porque prometer de más es lo que había:
//!
//! - **Una aprobación no se reutiliza.** [`AprobacionDeEnvio`] no es `Clone` y la
//!   [`AprobacionHumana`] de dentro se gasta una sola vez. Eso ata un permiso a un plan; **no**
//!   impide que se emitan dos aprobaciones nuevas para el mismo plan, porque
//!   `AprobacionHumana::emitir` es público.
//! - **Un plan no se despacha dos veces en la vida de este proceso.** Cada ejecutor apunta las
//!   huellas que ya despachó y contesta [`ErrorEnvio::Repetido`] a la segunda, que es lo que cubre
//!   el caso de las dos aprobaciones nuevas. Esa memoria es del proceso: **no sobrevive a un
//!   reinicio**, y un proceso nuevo vuelve a admitir el mismo plan.
//! - **Un fallo no se reintenta.** El permiso se gasta antes de llamar al ejecutor y el ejecutor
//!   apunta la huella antes de tocar la red: un efecto ambiguo no se repite.
//!
//! `ModoEnvio::Produccion` no se puede planificar. No es un olvido ni una comodidad: no hay
//! consentimiento del tenant demostrado ni aplicación registrada, y sin eso un envío real a un
//! buzón real no está autorizado por nadie. Es el estado honesto; cuando el permiso exista, entrará
//! por la costura del ejecutor y por la agenda verificada, no levantando este rechazo a escondidas.

use std::fmt::Write as _;
use std::sync::Mutex;

use campus_mail::huella::sha1_hex;
use campus_mail::motor::{ACCION_ENVIAR, AprobacionHumana};
use serde_json::{Value, json};

/// El tope del mensaje completo: direcciones, asunto y cuerpo, en bytes.
///
/// Un mensaje de prueba no necesita más, y como no hay adjuntos el tope es del texto y solo del
/// texto. Se cuenta en bytes y no en caracteres porque lo que se mide al final es lo que viaja.
const TOPE_BYTES: usize = 64 * 1024;

/// La marca que tiene que llevar el asunto de un mensaje de prueba.
const MARCA_PRUEBA: &str = "[TEST]";

/// Las marcas de una cabecera de copia, para rechazar el intento de fabricarla dentro de una
/// dirección. No son la prohibición —la prohibición es que esos campos no existen—: son el rechazo
/// de la única vía que queda para colarlos, que es escribir la cabecera a mano.
const MARCAS_DE_COPIA: [&str; 2] = ["cc:", "bcc:"];

/// Por qué un envío no se puede ni planificar ni despachar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorEnvio {
    /// El destinatario no está en la agenda de direcciones propias.
    #[error("el destinatario no está entre tus direcciones propias: no se envía a un tercero")]
    DestinatarioNoPropio,
    /// La dirección está en la agenda, pero nadie ha verificado que sea de quien dice.
    #[error("la dirección no está verificada: no se usa ni como destinatario ni como remitente")]
    DestinatarioSinVerificar,
    /// El remitente no está en la agenda: el mensaje sale de una dirección tuya o no sale.
    #[error(
        "el remitente no está entre tus direcciones propias: el mensaje sale de una cuenta tuya"
    )]
    RemitenteNoPropio,
    /// Un campo de dirección traía una lista, o algo que se le parece.
    #[error(
        "un campo de dirección lleva una sola dirección: ni listas, ni separadores, ni líneas \
         nuevas; una lista se rechaza entera, no se parte"
    )]
    VariosDestinatarios,
    /// Alguien intentó fabricar una cabecera de copia dentro de una dirección.
    #[error("no hay copia: ni CC ni BCC; un mensaje de prueba tiene un solo destinatario")]
    CopiaProhibida,
    /// Falta lo que hace reconocible un mensaje de prueba: la marca del asunto o un cuerpo.
    #[error("falta la marca de prueba: el asunto empieza por [TEST] y el cuerpo dice algo")]
    FaltaMarcaDePrueba,
    /// El mensaje completo pasa del tope.
    #[error(
        "el mensaje pasa del tope: como mucho {limite} bytes entre direcciones, asunto y cuerpo"
    )]
    DemasiadoGrande {
        /// El tope que se ha pasado, en bytes.
        limite: usize,
    },
    /// La aprobación es de otro contenido, o ya se gastó.
    #[error("la aprobación no es de este plan: la huella del mensaje no coincide con la aprobada")]
    AprobacionNoCoincide,
    /// La aprobación humana era para otra acción.
    #[error("la aprobación humana es de otra acción: un permiso para guardar un borrador no envía")]
    AprobacionDeOtraAccion,
    /// El ejecutor ya despachó un plan con esta misma huella.
    #[error("ese plan ya se despachó: un efecto ambiguo no se repite")]
    Repetido,
    /// El remitente del plan no es el buzón del que es el token.
    #[error(
        "el mensaje sale de una dirección que no es el buzón de esta cuenta: el token es de un \
         buzón y el servidor rechaza un envío desde otro"
    )]
    RemitenteDeOtroBuzon,
    /// Enviar de verdad a un buzón real no está autorizado todavía.
    #[error(
        "el envío en producción no está autorizado: no hay consentimiento del tenant demostrado \
         ni aplicación registrada, así que hoy solo se planifica y se despacha en modo prueba"
    )]
    ProduccionNoAutorizada,
    /// El ejecutor dice que no puede.
    #[error("el envío está bloqueado: {motivo}")]
    Bloqueado {
        /// Por qué no se puede enviar.
        motivo: String,
    },
}

impl ErrorEnvio {
    /// El código estable que la interfaz puede enseñar o sobre el que puede ramificar.
    ///
    /// Es ASCII y sin tildes a propósito: un código que viaja en un JSON no lleva acentos.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::DestinatarioNoPropio => "destinatario_no_propio",
            Self::DestinatarioSinVerificar => "destinatario_sin_verificar",
            Self::RemitenteNoPropio => "remitente_no_propio",
            Self::VariosDestinatarios => "varios_destinatarios",
            Self::CopiaProhibida => "copia_prohibida",
            Self::FaltaMarcaDePrueba => "falta_marca_de_prueba",
            Self::DemasiadoGrande { .. } => "demasiado_grande",
            Self::AprobacionNoCoincide => "aprobacion_no_coincide",
            Self::AprobacionDeOtraAccion => "aprobacion_de_otra_accion",
            Self::Repetido => "repetido",
            Self::RemitenteDeOtroBuzon => "remitente_de_otro_buzon",
            Self::ProduccionNoAutorizada => "produccion_no_autorizada",
            Self::Bloqueado { .. } => "bloqueado",
        }
    }
}

/// Una dirección que es tuya, con la prueba de que alguien la verificó y de dónde salió.
///
/// `verificada` no es una comodidad de la interfaz: [`planificar`] no usa una dirección sin
/// verificar, ni de remitente ni de destinatario. `origen` es informativo —para que la interfaz
/// pueda decir de dónde viene la dirección— y este módulo no decide nada con él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DireccionPropia {
    direccion: String,
    verificada: bool,
    origen: String,
}

impl DireccionPropia {
    /// Da de alta una dirección propia.
    ///
    /// # Errors
    ///
    /// [`ErrorEnvio::VariosDestinatarios`] si no es exactamente una dirección (lista, separadores,
    /// espacios, líneas nuevas); [`ErrorEnvio::CopiaProhibida`] si trae una cabecera de copia;
    /// [`ErrorEnvio::DestinatarioNoPropio`] si le falta la forma de una dirección.
    ///
    /// El fallo de forma se cuenta con `DestinatarioNoPropio` porque el enum de errores está cerrado
    /// y no tiene una variante de «dirección mal escrita»; lo que sí queda claro en el texto es que
    /// esa cadena no sirve como dirección propia.
    pub fn nueva(
        direccion: impl Into<String>,
        verificada: bool,
        origen: impl Into<String>,
    ) -> Result<Self, ErrorEnvio> {
        let direccion = direccion.into();
        validar_direccion(&direccion)?;
        Ok(Self {
            direccion,
            verificada,
            origen: origen.into(),
        })
    }

    /// La dirección tal como se dio de alta.
    #[must_use]
    pub fn direccion(&self) -> &str {
        &self.direccion
    }

    /// Si alguien comprobó que esa dirección es de quien dice.
    #[must_use]
    pub fn verificada(&self) -> bool {
        self.verificada
    }

    /// De dónde salió la dirección, para el registro de la interfaz.
    #[must_use]
    pub fn origen(&self) -> &str {
        &self.origen
    }
}

/// La agenda de direcciones propias: las únicas a las que se puede enviar la prueba.
///
/// Una agenda vacía es un caso normal, no un error: sin direcciones verificadas no hay envío, y
/// [`planificar`] lo dirá con `DestinatarioNoPropio`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgendaPropia {
    direcciones: Vec<DireccionPropia>,
}

impl AgendaPropia {
    /// Una agenda con esas direcciones.
    #[must_use]
    pub fn nueva(direcciones: impl IntoIterator<Item = DireccionPropia>) -> Self {
        Self {
            direcciones: direcciones.into_iter().collect(),
        }
    }

    /// Una agenda sin nada: no se puede enviar a ninguna parte.
    #[must_use]
    pub fn vacia() -> Self {
        Self {
            direcciones: Vec::new(),
        }
    }

    /// Busca una dirección propia **y verificada**.
    ///
    /// # Errors
    ///
    /// [`ErrorEnvio::DestinatarioNoPropio`] si no está en la agenda;
    /// [`ErrorEnvio::DestinatarioSinVerificar`] si está pero sin verificar. Devolver `Ok` para una
    /// dirección sin verificar sería el error caro: el llamante creería que puede usarla.
    pub fn admitida(&self, direccion: &str) -> Result<&DireccionPropia, ErrorEnvio> {
        let propia = self
            .buscar(direccion)
            .ok_or(ErrorEnvio::DestinatarioNoPropio)?;
        if !propia.verificada {
            return Err(ErrorEnvio::DestinatarioSinVerificar);
        }
        Ok(propia)
    }

    /// Cuántas direcciones tiene la agenda, verificadas o no.
    #[must_use]
    pub fn cuantas(&self) -> usize {
        self.direcciones.len()
    }

    /// La búsqueda sin juicio: está o no está. `planificar` la usa para poder distinguir «no está»
    /// de «está sin verificar», y para dar el error que corresponde al remitente.
    fn buscar(&self, direccion: &str) -> Option<&DireccionPropia> {
        self.direcciones
            .iter()
            .find(|propia| propia.direccion.eq_ignore_ascii_case(direccion))
    }
}

/// En qué modo se envía. Hoy solo existe uno, y no es una limitación de la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModoEnvio {
    /// Mensaje de prueba a una dirección propia. Es lo único que se planifica.
    Prueba,
    /// Envío real. No se planifica: no está autorizado.
    Produccion,
}

impl ModoEnvio {
    /// El texto estable del modo, sin tildes porque viaja en JSON.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Prueba => "prueba",
            Self::Produccion => "produccion",
        }
    }
}

/// El mensaje que se puede enviar: cuatro campos, y ninguno más.
///
/// Aquí está la mitad estructural de la garantía. No hay `cc`, ni `bcc`, ni `adjuntos`, ni
/// `reply_to`: lo que no existe no se puede rellenar por descuido, y añadir uno obliga a tocar este
/// tipo y todas sus pruebas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MensajeDePrueba {
    de: String,
    para: String,
    asunto: String,
    cuerpo: String,
}

impl MensajeDePrueba {
    /// Compone el mensaje. No valida: validar es trabajo de [`planificar`], y así un mensaje mal
    /// puesto se puede describir en un error en vez de no poder construirse.
    #[must_use]
    pub fn nuevo(
        de: impl Into<String>,
        para: impl Into<String>,
        asunto: impl Into<String>,
        cuerpo: impl Into<String>,
    ) -> Self {
        Self {
            de: de.into(),
            para: para.into(),
            asunto: asunto.into(),
            cuerpo: cuerpo.into(),
        }
    }

    /// De qué dirección sale.
    #[must_use]
    pub fn de(&self) -> &str {
        &self.de
    }

    /// A qué dirección va: una, y propia.
    #[must_use]
    pub fn para(&self) -> &str {
        &self.para
    }

    /// El asunto, que empieza por `[TEST]`.
    #[must_use]
    pub fn asunto(&self) -> &str {
        &self.asunto
    }

    /// El cuerpo en texto plano.
    #[must_use]
    pub fn cuerpo(&self) -> &str {
        &self.cuerpo
    }
}

/// Un mensaje ya validado, con la huella que lo identifica y el modo en que se planificó.
///
/// No se construye a mano: la única forma es [`planificar`], porque un plan es la afirmación de que
/// ese contenido pasó los rechazos. No guarda los adjuntos porque no existen.
///
/// Guarda el modo aunque hoy solo se construya con [`ModoEnvio::Prueba`]: el camino de envío tiene que
/// poder comprobar el modo **del plan**, y leerlo de un valor que el propio plan fabrica con una
/// constante (el `modo` de [`PlanEnvio::como_json`]) no comprobaba nada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEnvio {
    huella: String,
    mensaje: MensajeDePrueba,
    modo: ModoEnvio,
}

impl PlanEnvio {
    /// La huella del contenido exacto: cuarenta caracteres hexadecimales en minúscula.
    #[must_use]
    pub fn huella(&self) -> &str {
        &self.huella
    }

    /// El mensaje que se va a enviar.
    #[must_use]
    pub fn mensaje(&self) -> &MensajeDePrueba {
        &self.mensaje
    }

    /// El modo con el que se planificó. Hoy siempre [`ModoEnvio::Prueba`].
    #[must_use]
    pub fn modo(&self) -> ModoEnvio {
        self.modo
    }

    /// El plan como dato, para enseñarlo antes de pedir la aprobación.
    ///
    /// `real: false` no es una promesa de futuro: es lo que este módulo puede afirmar hoy. El plan no
    /// lleva campo de copia ni de adjunto porque no existen, y por eso el JSON tampoco los lleva.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({
            "huella": self.huella,
            "de": self.mensaje.de,
            "para": self.mensaje.para,
            "asunto": self.mensaje.asunto,
            "cuerpo": self.mensaje.cuerpo,
            "cuerpo_bytes": self.mensaje.cuerpo.len(),
            "tope_bytes": TOPE_BYTES,
            "modo": self.modo.como_texto(),
            "real": false,
        })
    }
}

/// Valida el mensaje y devuelve el plan, o el motivo por el que no hay nada que enviar.
///
/// # Errors
///
/// [`ErrorEnvio::ProduccionNoAutorizada`] en modo producción, antes de mirar nada más: si el modo no
/// está autorizado, lo demás da igual; [`ErrorEnvio::VariosDestinatarios`] o
/// [`ErrorEnvio::CopiaProhibida`] si el campo del destinatario no trae exactamente una dirección;
/// [`ErrorEnvio::DestinatarioNoPropio`] y [`ErrorEnvio::RemitenteNoPropio`] si alguna de las dos
/// direcciones no está en la agenda;
/// [`ErrorEnvio::DestinatarioSinVerificar`] si está sin verificar (también el remitente: el enum
/// cerrado no tiene una variante aparte para eso, y el texto lo dice);
/// [`ErrorEnvio::FaltaMarcaDePrueba`] si el asunto no empieza por `[TEST]` o el cuerpo está vacío —la
/// misma variante para los dos casos, porque el enum no lleva el detalle—; y
/// [`ErrorEnvio::DemasiadoGrande`] si el total pasa de 64 KiB.
pub fn planificar(
    agenda: &AgendaPropia,
    modo: ModoEnvio,
    mensaje: MensajeDePrueba,
) -> Result<PlanEnvio, ErrorEnvio> {
    if matches!(modo, ModoEnvio::Produccion) {
        return Err(ErrorEnvio::ProduccionNoAutorizada);
    }

    // La forma se comprueba antes de comparar con la agenda: una lista se rechaza entera y no llega
    // ni a mirarse, que es lo que impide que «uno de los dos» acabe siendo válido por accidente.
    // Al remitente no se le repite la comprobación: si viene mal escrito no está en la agenda, y el
    // error que corresponde entonces es `RemitenteNoPropio`.
    validar_direccion(mensaje.para())?;
    let destinatario = agenda
        .buscar(mensaje.para())
        .ok_or(ErrorEnvio::DestinatarioNoPropio)?;
    if !destinatario.verificada() {
        return Err(ErrorEnvio::DestinatarioSinVerificar);
    }
    let remitente = agenda
        .buscar(mensaje.de())
        .ok_or(ErrorEnvio::RemitenteNoPropio)?;
    if !remitente.verificada() {
        return Err(ErrorEnvio::DestinatarioSinVerificar);
    }

    if !mensaje.asunto().starts_with(MARCA_PRUEBA) {
        return Err(ErrorEnvio::FaltaMarcaDePrueba);
    }
    // Un cuerpo de espacios es un cuerpo vacío a efectos de lo que se lee al otro lado.
    if mensaje.cuerpo().trim().is_empty() {
        return Err(ErrorEnvio::FaltaMarcaDePrueba);
    }

    let total = [
        mensaje.de(),
        mensaje.para(),
        mensaje.asunto(),
        mensaje.cuerpo(),
    ]
    .iter()
    .fold(0usize, |suma, campo| suma.saturating_add(campo.len()));
    if total > TOPE_BYTES {
        return Err(ErrorEnvio::DemasiadoGrande { limite: TOPE_BYTES });
    }

    let huella = sha1_hex(
        cadena_canonica([
            mensaje.de(),
            mensaje.para(),
            mensaje.asunto(),
            mensaje.cuerpo(),
        ])
        .as_bytes(),
    );
    Ok(PlanEnvio {
        huella,
        mensaje,
        modo,
    })
}

/// El permiso de un envío: la aprobación humana, atada a la huella del plan.
///
/// No es `Clone`, y [`despachar`] se lleva el permiso por valor: **un permiso concreto no se usa dos
/// veces**. Lo que este tipo no puede impedir es que se emitan dos permisos nuevos para el mismo
/// plan —[`AprobacionDeEnvio::emitir`] y `AprobacionHumana::emitir` son públicos, y quien ejecute
/// código en este proceso puede fabricarse los dos—, así que el segundo envío lo corta el ejecutor
/// con [`ErrorEnvio::Repetido`], que solo recuerda lo despachado mientras viva el proceso.
#[derive(Debug)]
pub struct AprobacionDeEnvio {
    huella: String,
    humana: AprobacionHumana,
}

impl AprobacionDeEnvio {
    /// Ata la aprobación humana —que la interfaz emite tras enseñar el plan— a la huella del plan.
    ///
    /// # Errors
    ///
    /// [`ErrorEnvio::AprobacionDeOtraAccion`] si la aprobación humana es de otra acción. Este es el
    /// único sitio donde esa distinción se puede hacer con el nombre de la acción; una vez emitida
    /// el permiso, lo que queda por comprobar es la huella.
    pub fn emitir(plan: &PlanEnvio, humana: AprobacionHumana) -> Result<Self, ErrorEnvio> {
        if humana.accion() != ACCION_ENVIAR {
            return Err(ErrorEnvio::AprobacionDeOtraAccion);
        }
        Ok(Self {
            huella: plan.huella().to_owned(),
            humana,
        })
    }

    /// La huella del plan aprobado.
    #[must_use]
    pub fn huella(&self) -> &str {
        &self.huella
    }
}

/// Qué pasó con el envío.
///
/// `Enviado` solo lo puede contestar un ejecutor que hable con un proveedor. En este árbol el único
/// que lo intenta habla por un canal de pruebas, así que un `Enviado` de aquí **no prueba que un
/// correo saliera**: prueba que el ejecutor aceptó un 202. La frase importa porque el estado viaja
/// al JSON que lee una persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EstadoEnvio {
    /// Se hizo todo el camino contra un ejecutor sintético: no salió nada.
    Simulado,
    /// No se intentó, y se dice por qué.
    Bloqueado {
        /// El motivo, tal como lo da el ejecutor.
        motivo: String,
    },
    /// El ejecutor dice que salió (un 202 de Graph, en el único ejecutor que lo mira). Con un canal
    /// de pruebas, eso no es una prueba de entrega.
    Enviado,
}

impl EstadoEnvio {
    /// El texto estable del estado, sin tildes porque viaja en JSON.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::Simulado => "simulado",
            Self::Bloqueado { .. } => "bloqueado",
            Self::Enviado => "enviado",
        }
    }
}

/// Lo que queda de un despacho: la huella, a quién iba y qué dijo el ejecutor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultadoEnvio {
    estado: EstadoEnvio,
    huella: String,
    destinatario: String,
}

impl ResultadoEnvio {
    /// El estado del ejecutor.
    #[must_use]
    pub fn estado(&self) -> &EstadoEnvio {
        &self.estado
    }

    /// La huella del plan que se despachó.
    #[must_use]
    pub fn huella(&self) -> &str {
        &self.huella
    }

    /// El destinatario: el del plan, no el que diga el ejecutor.
    #[must_use]
    pub fn destinatario(&self) -> &str {
        &self.destinatario
    }

    /// El resultado como dato. `real` significa «el ejecutor contestó [`EstadoEnvio::Enviado`]», no
    /// «un buzón recibió esto»: el único canal que existe es de pruebas. El `motivo` aparece solo
    /// cuando está bloqueado.
    #[must_use]
    pub fn como_json(&self) -> Value {
        let mut valor = json!({
            "estado": self.estado.como_texto(),
            "huella": self.huella,
            "destinatario": self.destinatario,
            "real": self.estado == EstadoEnvio::Enviado,
        });
        if let EstadoEnvio::Bloqueado { motivo } = &self.estado {
            valor["motivo"] = Value::String(motivo.clone());
        }
        valor
    }
}

/// El testigo de que este envío pasó por [`despachar`].
///
/// Su constructor es privado del crate, así que fuera de aquí no hay forma de fabricar uno: llamar a
/// [`EjecutorEnvio::enviar`] por cuenta propia **no compila**, y la comprobación de la huella y el
/// gasto de la aprobación dejan de ser una convención que hay que recordar.
///
/// No lleva datos: acredita el camino, no el contenido del mensaje. Por eso tampoco es `Clone` —una
/// aprobación gastada no se duplica— y por eso el ejecutor puede recibirlo prestado sin mirarlo.
#[derive(Debug)]
pub struct VistoDeDespacho {
    /// Campo privado a propósito: cierra la construcción desde fuera del crate.
    _testigo: (),
}

impl VistoDeDespacho {
    /// El testigo que [`despachar`] le entrega al ejecutor, y que solo este módulo puede construir.
    pub(crate) fn nuevo() -> Self {
        Self { _testigo: () }
    }
}

/// La costura por la que sale un mensaje. Es lo único que hay que implementar para tener transporte.
///
/// Un ejecutor real tendrá que hablar SMTP o Graph, y hoy no existe ninguno: los dos de este crate
/// son sintéticos y uno de ellos ni lo intenta. Lo que la costura **no** deja decidir es el cuándo ni
/// el permiso: `despachar` ya gastó la aprobación cuando llama aquí, y el [`VistoDeDespacho`] que
/// recibe es la prueba de que se pasó por ahí.
///
/// El ejecutor es también quien tiene el estado que impide repetir un plan. Lo que se le pide es que
/// apunte la huella antes de hacer el efecto y conteste [`ErrorEnvio::Repetido`] a la segunda.
pub trait EjecutorEnvio: Send + Sync {
    /// Intenta el envío una vez, con el testigo de haber pasado por [`despachar`].
    ///
    /// # Errors
    ///
    /// [`ErrorEnvio::Repetido`] si este ejecutor ya despachó un plan con esta huella;
    /// [`ErrorEnvio::Bloqueado`] si no se puede ni intentar. Un fallo se propaga tal cual, sin
    /// reintento: repetir un envío de efecto ambiguo es como se manda dos veces un correo.
    fn enviar(&self, plan: &PlanEnvio, visto: &VistoDeDespacho) -> Result<EstadoEnvio, ErrorEnvio>;
}

/// Cuántas huellas recuerda el registro de despachos del proceso.
///
/// Es una ventana, no un archivo: lo que hay que garantizar es que un plan no se mande dos veces
/// mientras el proceso vive, y una sesión de trabajo no llega a tantos envíos. Se acota porque un
/// registro que crece sin límite es una fuga lenta en un proceso que dura días.
const MAXIMO_HUELLAS_RECORDADAS: usize = 128;

/// Las huellas que este proceso ya despachó.
struct RegistroDeDespachos {
    huellas: std::collections::VecDeque<String>,
}

static DESPACHADOS: std::sync::OnceLock<std::sync::Mutex<RegistroDeDespachos>> =
    std::sync::OnceLock::new();

/// Reserva la huella en el registro del proceso; [`ErrorEnvio::Repetido`] si ya estaba.
///
/// El registro es del **proceso**, no del ejecutor, y es a propósito: la garantía que se promete es
/// que un plan no se manda dos veces mientras el proceso vive, y un ejecutor construido por envío
/// perdería esa memoria en cada llamada. Se apunta **al admitir**, antes de cualquier efecto: si el
/// pedido sale y la respuesta se pierde, el resultado es ambiguo y repetirlo es cómo se manda un
/// correo dos veces. No sobrevive a un reinicio, y eso también se dice.
pub(crate) fn reservar_huella(huella: &str) -> Result<(), ErrorEnvio> {
    let registro = DESPACHADOS.get_or_init(|| {
        std::sync::Mutex::new(RegistroDeDespachos {
            huellas: std::collections::VecDeque::new(),
        })
    });
    let mut registro = registro
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if registro.huellas.iter().any(|vista| vista == huella) {
        return Err(ErrorEnvio::Repetido);
    }
    if registro.huellas.len() == MAXIMO_HUELLAS_RECORDADAS {
        registro.huellas.pop_front();
    }
    registro.huellas.push_back(huella.to_owned());
    Ok(())
}

/// Un ejecutor que apunta la huella y no habla con nadie. Devuelve [`EstadoEnvio::Simulado`].
///
/// Apuntar la huella es lo que permite comprobar que un despacho llegó al ejecutor sin que se haya
/// mandado nada, y es además la memoria con la que rechaza el segundo despacho del mismo plan. No hay
/// red: no hay ni dónde.
#[derive(Debug, Default)]
pub struct EjecutorSintetico {
    enviados: Mutex<Vec<String>>,
}

impl EjecutorSintetico {
    /// Un ejecutor sintético sin envíos apuntados.
    #[must_use]
    pub fn nuevo() -> Self {
        Self {
            enviados: Mutex::new(Vec::new()),
        }
    }

    /// Las huellas que han llegado, en orden.
    #[must_use]
    pub fn enviados(&self) -> Vec<String> {
        // Un candado envenenado significa que otra prueba falló dentro; los datos siguen siendo un
        // `Vec` consistente, así que se recuperan en vez de convertir el fallo ajeno en pánico aquí.
        let apunte = self
            .enviados
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        apunte.clone()
    }
}

impl EjecutorEnvio for EjecutorSintetico {
    fn enviar(
        &self,
        plan: &PlanEnvio,
        _visto: &VistoDeDespacho,
    ) -> Result<EstadoEnvio, ErrorEnvio> {
        // La guarda es el registro del proceso: dos aprobaciones nuevas y frescas del mismo plan, o
        // dos ejecutores distintos, no mandan el mismo correo dos veces. El permiso reutilizado lo
        // corta antes `AprobacionHumana::consumir`.
        reservar_huella(plan.huella())?;
        let mut apunte = self
            .enviados
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // La lista es para poder mirar qué llegó, no para decidir: se acota igual que el registro.
        if apunte.len() == MAXIMO_HUELLAS_RECORDADAS {
            apunte.remove(0);
        }
        apunte.push(plan.huella().to_owned());
        Ok(EstadoEnvio::Simulado)
    }
}

/// Un ejecutor que no envía y lo dice. **Es lo que se usa hoy.**
///
/// No es un `todo!()` disfrazado: es la respuesta correcta mientras no haya consentimiento del
/// tenant ni aplicación registrada, y su motivo se enseña al usuario tal cual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EjecutorBloqueado {
    motivo: String,
}

impl EjecutorBloqueado {
    /// Un ejecutor bloqueado con su motivo.
    #[must_use]
    pub fn nuevo(motivo: impl Into<String>) -> Self {
        Self {
            motivo: motivo.into(),
        }
    }
}

impl EjecutorEnvio for EjecutorBloqueado {
    fn enviar(
        &self,
        _plan: &PlanEnvio,
        _visto: &VistoDeDespacho,
    ) -> Result<EstadoEnvio, ErrorEnvio> {
        // `Ok` con estado bloqueado y no `Err`: el despacho se completó y lo que hay que contar es
        // un estado, no un fallo del camino.
        //
        // Este ejecutor no apunta huellas porque no hace ningún efecto: repetir un despacho contra
        // él no manda nada dos veces, y negarse a la segunda solo añadiría un error donde lo que hay
        // es el mismo «bloqueado» de siempre.
        Ok(EstadoEnvio::Bloqueado {
            motivo: self.motivo.clone(),
        })
    }
}

/// Despacha un plan aprobado contra un ejecutor, **una sola vez**.
///
/// # Errors
///
/// [`ErrorEnvio::AprobacionNoCoincide`] si la huella aprobada no es la del plan, o si la aprobación
/// humana ya se gastó (el enum está cerrado y no lleva el motivo, así que los dos casos se cuentan
/// igual: en ambos, ese permiso no autoriza este envío). Lo que devuelva el ejecutor se propaga, y
/// eso incluye [`ErrorEnvio::Repetido`].
///
/// El plan y la aprobación entran por valor a propósito: es lo que hace que el permiso no se pueda
/// reutilizar. El ejecutor recibe además un [`VistoDeDespacho`] que solo esta función construye, de
/// modo que llamarlo por su cuenta no compila. Lo que **no** se puede escribir aquí es la promesa de
/// que un plan no se envía dos veces: dos aprobaciones nuevas y frescas para el mismo plan se pueden
/// emitir, y quien las corta es el ejecutor con [`ErrorEnvio::Repetido`] mientras viva el proceso.
#[allow(clippy::needless_pass_by_value)]
pub fn despachar(
    plan: PlanEnvio,
    aprobacion: AprobacionDeEnvio,
    ejecutor: &dyn EjecutorEnvio,
) -> Result<ResultadoEnvio, ErrorEnvio> {
    if aprobacion.huella() != plan.huella() {
        return Err(ErrorEnvio::AprobacionNoCoincide);
    }
    // Se gasta antes de llamar al ejecutor: gastarlo después dejaría que un fallo del ejecutor
    // dejara el permiso vivo, y el reintento de un envío es justo lo que no se hace.
    aprobacion
        .humana
        .consumir(ACCION_ENVIAR)
        .map_err(|_| ErrorEnvio::AprobacionNoCoincide)?;

    let estado = ejecutor.enviar(&plan, &VistoDeDespacho::nuevo())?;
    Ok(ResultadoEnvio {
        estado,
        huella: plan.huella().to_owned(),
        destinatario: plan.mensaje().para().to_owned(),
    })
}

/// La cadena canónica de la huella: cada campo con su longitud delante y su salto detrás.
///
/// Sin las longitudes, mover una letra del asunto al cuerpo daría la misma concatenación y dos
/// mensajes distintos compartirían aprobación; con ellas, cada campo queda cerrado y no hay forma de
/// construir dos contenidos distintos con la misma cadena. La primera línea separa este uso del hash
/// de cualquier otro del crate, que comparte función.
fn cadena_canonica(campos: [&str; 4]) -> String {
    let mut salida = String::new();
    salida.push_str("campus-transporte/envio/1\n");
    for campo in campos {
        let _ = write!(salida, "{}:", campo.len());
        salida.push_str(campo);
        salida.push('\n');
    }
    salida
}

/// Comprueba que una cadena es una sola dirección y nada más.
///
/// El orden importa: primero el intento de copia —que es el que tiene nombre propio en el enum—,
/// luego lo que hace imposible saber cuántas direcciones hay (líneas nuevas, comas, espacios), y
/// solo al final la forma.
fn validar_direccion(direccion: &str) -> Result<(), ErrorEnvio> {
    let minusculas = direccion.to_ascii_lowercase();
    if MARCAS_DE_COPIA
        .iter()
        .any(|marca| minusculas.contains(marca))
    {
        return Err(ErrorEnvio::CopiaProhibida);
    }
    if direccion.chars().any(|caracter| {
        caracter == ',' || caracter == ';' || caracter.is_whitespace() || caracter.is_control()
    }) || direccion.contains(['"', '<', '>', ':'])
    {
        return Err(ErrorEnvio::VariosDestinatarios);
    }
    let (local, dominio) = direccion
        .split_once('@')
        .ok_or(ErrorEnvio::DestinatarioNoPropio)?;
    if local.is_empty() || dominio.is_empty() || dominio.contains('@') || !dominio.contains('.') {
        return Err(ErrorEnvio::DestinatarioNoPropio);
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_cadena_canonica_cierra_cada_campo() {
        // Los mismos bytes repartidos de otra forma no pueden dar la misma cadena.
        let uno = cadena_canonica(["a", "b@usc.test", "[TEST] ab", "c"]);
        let otro = cadena_canonica(["a", "b@usc.test", "[TEST] a", "bc"]);
        assert_ne!(uno, otro);
        // Y el mismo contenido da la misma cadena, siempre.
        assert_eq!(uno, cadena_canonica(["a", "b@usc.test", "[TEST] ab", "c"]));
    }

    #[test]
    fn la_direccion_se_valida_por_partes() {
        assert!(validar_direccion("alumno@usc.test").is_ok());
        // Mayúsculas no son un problema: el dominio no distingue y la agenda compara igual.
        assert!(validar_direccion("Alumno@USC.test").is_ok());
        // Lo que sí es un problema, en el orden en que se comprueba.
        assert_eq!(
            validar_direccion("alumno@usc.test\r\nCc: otro@usc.test").unwrap_err(),
            ErrorEnvio::CopiaProhibida
        );
        assert_eq!(
            validar_direccion("alumno@usc.test, otro@usc.test").unwrap_err(),
            ErrorEnvio::VariosDestinatarios
        );
        assert_eq!(
            validar_direccion("alumno").unwrap_err(),
            ErrorEnvio::DestinatarioNoPropio
        );
    }
}
