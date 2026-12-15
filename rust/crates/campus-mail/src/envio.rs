//! El envío: dos aprobaciones humanas distintas, modo de prueba y una clave que sobrevive al proceso.
//!
//! Enviar correo es el único efecto irreversible de este crate, y está construido como el oráculo
//! construye sus escrituras: **borrador primero, envío después**, con una aprobación para cada paso.
//! Las dos son de un solo uso y están atadas al contenido exacto que se enseñó, no a un nombre de
//! acción:
//!
//! ```text
//! Mensaje ──► AprobacionEnvio::pedir(aprobador, mensaje)   ← la persona ve de/para/asunto/texto
//!         ──► guardar_borrador ──► id del borrador           (efecto 1, idempotente por huella)
//!         ──► AprobacionEnvio::pedir(aprobador, envío)      ← la persona ve el borrador exacto
//!         ──► enviar(id) ──► 202                               (efecto 2, idempotente por huella)
//! ```
//!
//! Por qué así y no de una vez con `sendMail`: `sendMail` no devuelve el identificador del mensaje,
//! así que no habría forma de decir qué se envió ni de reintentar sin duplicar. Con borrador y
//! envío, el identificador es del proveedor y el reintento es un no-op: si la clave ya está
//! `enviado`, no se manda un segundo correo.
//!
//! **Modo de prueba.** [`PoliticaEnvio::de_prueba`] es la única política que existe, y no es un
//! modo laxo: exige que el remitente sea una dirección propia verificada, que **todos** los
//! destinatarios estén en una lista de direcciones propias verificadas, y **prohíbe `Cc` y `Cco`
//! por completo**. Un tercero no entra ni por una cabecera ni por un alias. La lista la compone una
//! persona, no el modelo: aquí no hay descubrimiento de contactos.
//!
//! **Idempotencia persistente.** [`RegistroEnvios`] es un registro en disco, de solo añadir, con una
//! línea por suceso. La clave es el digesto de la acción y su carga (`digesto_de` de
//! `campus-writes`, la misma regla con la que se firman las confirmaciones del Campus), así que las
//! dos mitades del producto hablan del mismo suceso con el mismo nombre. Un estado `en_curso` que no
//! llegó a confirmarse se marca `desconocido` y **no se reintenta**: un envío ambiguo es un envío que
//! puede haber ocurrido, y reintentarlo es mandar dos correos.
//!
//! Lo que este módulo **no** hace: no tiene lista de contactos, no lee la bandeja, no decide a quién
//! se puede escribir, no pide tokens y no se usa solo. Sin un [`Aprobador`] que responda
//! [`Decision::Aprobada`] no sale ni el borrador.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use campus_writes::aprobacion::{Aprobador, Decision, SolicitudAprobacion};
use campus_writes::digesto::{digesto_de, sha256_hex};
use serde_json::{Map, Value, json};

use crate::contrato::LIMITES;
use crate::http::{ConexionHttp, HttpError, PedidoHttp, RespuestaHttp, TokenAcceso};

/// La acción de guardar el borrador. Es la misma que usa [`crate::motor`].
pub const ACCION_GUARDAR_BORRADOR: &str = crate::motor::ACCION_GUARDAR_BORRADOR;
/// La acción de enviar el borrador. Es la misma que usa [`crate::motor`].
pub const ACCION_ENVIAR: &str = crate::motor::ACCION_ENVIAR;

/// El tope de destinatarios de un envío de prueba. Con dos direcciones propias basta para probar el
/// camino; más que eso ya no es una prueba, es un envío.
pub const MAX_DESTINATARIOS: usize = 3;

/// El tope de caracteres del asunto.
pub const MAX_ASUNTO: usize = 200;

/// Lo que se manda: remitente, destinatarios y texto. Nada más.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mensaje {
    de: String,
    para: Vec<String>,
    cc: Vec<String>,
    cco: Vec<String>,
    asunto: String,
    texto: String,
}

impl Mensaje {
    /// Un mensaje sin copias. Las copias se añaden con [`Mensaje::con_cc`], y en modo de prueba no
    /// se aceptan.
    #[must_use]
    pub fn nuevo(
        de: impl Into<String>,
        para: Vec<String>,
        asunto: impl Into<String>,
        texto: impl Into<String>,
    ) -> Self {
        Self {
            de: de.into(),
            para,
            cc: Vec::new(),
            cco: Vec::new(),
            asunto: asunto.into(),
            texto: texto.into(),
        }
    }

    /// Añade copias. Existen para que la política pueda **rechazarlas** con un motivo, no para
    /// usarlas.
    #[must_use]
    pub fn con_cc(mut self, cc: Vec<String>, cco: Vec<String>) -> Self {
        self.cc = cc;
        self.cco = cco;
        self
    }

    /// El remitente.
    #[must_use]
    pub fn de(&self) -> &str {
        &self.de
    }

    /// Los destinatarios.
    #[must_use]
    pub fn para(&self) -> &[String] {
        &self.para
    }

    /// El asunto.
    #[must_use]
    pub fn asunto(&self) -> &str {
        &self.asunto
    }

    /// La carga canónica del mensaje: lo que se digiere y lo que se enseña.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "de": self.de,
            "para": self.para,
            "cc": self.cc,
            "cco": self.cco,
            "asunto": self.asunto,
            "texto": self.texto,
        })
    }

    /// La huella del mensaje: SHA-256 de su carga canónica.
    #[must_use]
    pub fn huella(&self) -> String {
        sha256_hex(self.a_json().to_string().as_bytes())
    }

    /// La vista previa que se le enseña a la persona: exactamente el mensaje, sin adornos.
    #[must_use]
    pub fn vista_previa(&self) -> Value {
        self.a_json()
    }

    /// La carga de Graph para crear el borrador.
    fn a_graph(&self) -> Value {
        let mut cuerpo = Map::new();
        cuerpo.insert("subject".to_owned(), Value::String(self.asunto.clone()));
        cuerpo.insert(
            "body".to_owned(),
            json!({"contentType": "Text", "content": self.texto}),
        );
        cuerpo.insert("toRecipients".to_owned(), destinatarios(&self.para));
        if !self.cc.is_empty() {
            cuerpo.insert("ccRecipients".to_owned(), destinatarios(&self.cc));
        }
        if !self.cco.is_empty() {
            cuerpo.insert("bccRecipients".to_owned(), destinatarios(&self.cco));
        }
        Value::Object(cuerpo)
    }
}

fn destinatarios(direcciones: &[String]) -> Value {
    Value::Array(
        direcciones
            .iter()
            .map(|direccion| json!({"emailAddress": {"address": direccion}}))
            .collect(),
    )
}

/// Por qué no se envía.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnvioError {
    /// El remitente no es la dirección propia verificada.
    #[error("el remitente no es la dirección propia verificada de la prueba: {0}")]
    RemitenteNoVerificado(String),
    /// Un destinatario no está en la lista de direcciones propias verificadas.
    #[error("el destinatario no está verificado para la prueba: {0}")]
    DestinatarioNoVerificado(String),
    /// El envío lleva copias, y en modo de prueba no hay copias.
    #[error("un envío de prueba no lleva Cc ni Cco: {0} dirección(es)")]
    ConCopias(usize),
    /// Demasiados destinatarios.
    #[error("un envío de prueba va a {MAX_DESTINATARIOS} direcciones como mucho, no a {0}")]
    DemasiadosDestinatarios(usize),
    /// El asunto no vale.
    #[error("el asunto no vale: {0}")]
    AsuntoInvalido(String),
    /// El texto pasa del tope.
    #[error("el texto pasa del tope de {} bytes", LIMITES.cuerpo_bytes)]
    CuerpoDemasiadoGrande,
    /// Falta la aprobación, es de otro mensaje o ya se gastó.
    #[error("el envío necesita una aprobación humana del mensaje exacto: {0}")]
    SinAprobacion(String),
    /// La clave ya está en curso: hay un envío que no ha dicho cómo acabó.
    #[error("ya hay un envío en curso con esta huella: no se repite")]
    EnCurso,
    /// La clave quedó en un estado que no se puede reintentar.
    #[error("el envío quedó en estado desconocido: no se reintenta, se dice")]
    Desconocido,
    /// El registro no se pudo leer o escribir.
    #[error("el registro de envíos no se pudo usar: {0}")]
    Registro(String),
    /// El proveedor contestó algo que no es ni un id ni un «aceptado».
    #[error("el proveedor contestó {estado}")]
    Proveedor {
        /// El estado HTTP.
        estado: u16,
    },
    /// La respuesta no se pudo interpretar.
    #[error("la respuesta del proveedor no se entiende: {0}")]
    Respuesta(String),
}

/// A quién se le puede escribir cuando se está probando: a uno mismo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoliticaEnvio {
    remitente: String,
    verificados: Vec<String>,
}

impl PoliticaEnvio {
    /// La política de prueba: el remitente es una dirección propia y los destinatarios, una lista de
    /// direcciones propias verificadas por una persona.
    ///
    /// La lista no puede estar vacía y la compone alguien, no el código: sin verificados no hay
    /// prueba, y una dirección que no esté aquí no entra por mucho que se parezca a las de dentro.
    ///
    /// # Errors
    ///
    /// [`EnvioError::RemitenteNoVerificado`] si el remitente no es una de las direcciones
    /// verificadas, y [`EnvioError::DestinatarioNoVerificado`] si alguna de la lista no es una
    /// dirección con forma de dirección.
    pub fn de_prueba(
        remitente: impl Into<String>,
        verificados: Vec<String>,
    ) -> Result<Self, EnvioError> {
        let remitente = normalizar(&remitente.into());
        if verificados.is_empty() {
            return Err(EnvioError::RemitenteNoVerificado(
                "la lista de direcciones propias verificadas está vacía".to_owned(),
            ));
        }
        let mut limpios = Vec::with_capacity(verificados.len());
        for direccion in verificados {
            let direccion = normalizar(&direccion);
            if !parece_direccion(&direccion) {
                return Err(EnvioError::DestinatarioNoVerificado(direccion));
            }
            if !limpios.contains(&direccion) {
                limpios.push(direccion);
            }
        }
        if !limpios.contains(&remitente) {
            return Err(EnvioError::RemitenteNoVerificado(remitente));
        }
        Ok(Self {
            remitente,
            verificados: limpios,
        })
    }

    /// La dirección propia verificada que firma.
    #[must_use]
    pub fn remitente(&self) -> &str {
        &self.remitente
    }

    /// Las direcciones propias verificadas a las que se puede escribir.
    #[must_use]
    pub fn verificados(&self) -> &[String] {
        &self.verificados
    }

    /// Comprueba un mensaje antes de que salga nada.
    ///
    /// # Errors
    ///
    /// Cualquiera de [`EnvioError`]: remitente ajeno, destinatario no verificado, copias, exceso de
    /// destinatarios, asunto con saltos de línea o texto por encima del tope.
    pub fn validar(&self, mensaje: &Mensaje) -> Result<(), EnvioError> {
        if normalizar(mensaje.de()) != self.remitente {
            return Err(EnvioError::RemitenteNoVerificado(mensaje.de().to_owned()));
        }
        for direccion in mensaje.para() {
            let direccion = normalizar(direccion);
            if !parece_direccion(&direccion) || !self.verificados.contains(&direccion) {
                return Err(EnvioError::DestinatarioNoVerificado(direccion));
            }
        }
        let copias = mensaje.cc.len() + mensaje.cco.len();
        if copias > 0 {
            return Err(EnvioError::ConCopias(copias));
        }
        if mensaje.para.is_empty() {
            return Err(EnvioError::DemasiadosDestinatarios(0));
        }
        if mensaje.para.len() > MAX_DESTINATARIOS {
            return Err(EnvioError::DemasiadosDestinatarios(mensaje.para.len()));
        }
        if mensaje.asunto.trim().is_empty() {
            return Err(EnvioError::AsuntoInvalido("está vacío".to_owned()));
        }
        if mensaje.asunto.chars().count() > MAX_ASUNTO {
            return Err(EnvioError::AsuntoInvalido(format!(
                "pasa de {MAX_ASUNTO} caracteres"
            )));
        }
        if mensaje.asunto.chars().any(char::is_control) {
            return Err(EnvioError::AsuntoInvalido(
                "lleva un carácter de control: eso es una inyección de cabecera".to_owned(),
            ));
        }
        if mensaje.texto.len() > LIMITES.cuerpo_bytes {
            return Err(EnvioError::CuerpoDemasiadoGrande);
        }
        Ok(())
    }
}

/// Minúsculas y sin espacios: una dirección se compara normalizada, no como la escribió alguien.
fn normalizar(direccion: &str) -> String {
    direccion.trim().to_lowercase()
}

/// Si el texto tiene forma de dirección: una arroba, nada de nombres ni comas.
fn parece_direccion(direccion: &str) -> bool {
    if direccion.is_empty()
        || direccion.len() > 320
        || direccion
            .chars()
            .filter(|caracter| *caracter == '@')
            .count()
            != 1
    {
        return false;
    }
    if direccion
        .chars()
        .any(|caracter| caracter.is_whitespace() || caracter.is_control())
    {
        return false;
    }
    if direccion.contains(['<', '>', ',', ';', '"', '\\', '(', ')', ':', ' ']) {
        return false;
    }
    let (usuario, dominio) = direccion.split_once('@').unwrap_or(("", ""));
    !usuario.is_empty()
        && dominio.contains('.')
        && !dominio.starts_with('.')
        && !dominio.ends_with('.')
}

/// La aprobación de un envío: de un solo uso y atada al contenido exacto que se enseñó.
///
/// No es un token que viaje: es un valor en memoria, y solo lo emite un [`Aprobador`]. Cambiar una
/// letra del mensaje invalida la aprobación, y gastarla una vez no deja gastarla otra.
#[derive(Debug)]
pub struct AprobacionEnvio {
    accion: &'static str,
    huella: String,
    gastada: std::sync::atomic::AtomicBool,
}

impl AprobacionEnvio {
    /// Le pide a la persona que apruebe este mensaje exacto y, si dice que sí, devuelve la
    /// aprobación.
    ///
    /// La decisión la toma un [`Aprobador`] que el integrador conecta a su superficie humana; el
    /// modelo no tiene ninguna ruta hasta él. Sin aprobador, [`Decision::Ausente`]: no se envía
    /// nada.
    ///
    /// # Errors
    ///
    /// [`EnvioError::SinAprobacion`] si la persona rechaza o si no hay nadie a quien preguntar.
    pub fn pedir(
        aprobador: &dyn Aprobador,
        accion: &'static str,
        carga: &Value,
    ) -> Result<Self, EnvioError> {
        let huella = digesto_de(accion, carga);
        let solicitud = SolicitudAprobacion::nuevo(accion, carga.clone(), carga.clone());
        match aprobador.decidir(&solicitud) {
            Decision::Aprobada => Ok(Self {
                accion,
                huella,
                gastada: std::sync::atomic::AtomicBool::new(false),
            }),
            Decision::Rechazada(motivo) => Err(EnvioError::SinAprobacion(format!(
                "la persona dijo que no: {motivo}"
            ))),
            Decision::Ausente => Err(EnvioError::SinAprobacion(
                "no hay nadie a quien preguntar en esta superficie".to_owned(),
            )),
        }
    }

    /// La huella que aprobó, para poder decir qué se aprobó sin volver a enseñar el mensaje.
    #[must_use]
    pub fn huella(&self) -> &str {
        &self.huella
    }

    /// La acción aprobada.
    #[must_use]
    pub const fn accion(&self) -> &'static str {
        self.accion
    }

    /// Gasta la aprobación si es para esa acción y esa carga exactas.
    ///
    /// # Errors
    ///
    /// [`EnvioError::SinAprobacion`] si es de otra acción, si la carga cambió o si ya se gastó.
    pub fn consumir(&self, accion: &'static str, carga: &Value) -> Result<(), EnvioError> {
        if self.accion != accion {
            return Err(EnvioError::SinAprobacion(format!(
                "la aprobación es para {}, no para {accion}",
                self.accion
            )));
        }
        if self.huella != digesto_de(accion, carga) {
            return Err(EnvioError::SinAprobacion(
                "la carga cambió después de aprobarla: se vuelve a pedir".to_owned(),
            ));
        }
        if self.gastada.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(EnvioError::SinAprobacion(
                "la aprobación ya se gastó: se emite una nueva".to_owned(),
            ));
        }
        Ok(())
    }
}

/// El estado de una clave en el registro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EstadoEnvio {
    /// Se empezó y no consta que acabara: puede haber ocurrido.
    EnCurso,
    /// Consta que ocurrió, con el identificador que devolvió el proveedor.
    Enviado(String),
    /// Falló de una forma que no dice si ocurrió.
    Desconocido,
}

/// El registro persistente de envíos: una línea por suceso, de solo añadir.
///
/// El formato es JSON Lines (`{"huella": …, "estado": …}`), que aguanta un corte a media escritura
/// sin corromper lo anterior: al leer, una última línea incompleta se descarta. No es una base de
/// datos y no pretende serlo; es lo que hace que un reintento después de cerrar el proceso no mande
/// un segundo correo.
#[derive(Debug, Clone)]
pub struct RegistroEnvios {
    ruta: PathBuf,
}

impl RegistroEnvios {
    /// Abre (o crea) el registro en esa ruta.
    ///
    /// # Errors
    ///
    /// [`EnvioError::Registro`] si la ruta no se puede crear o leer.
    pub fn abrir(ruta: impl Into<PathBuf>) -> Result<Self, EnvioError> {
        let registro = Self { ruta: ruta.into() };
        if let Some(padre) = registro.ruta.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(padre).map_err(|fallo| {
                EnvioError::Registro(format!("no se pudo crear el directorio: {fallo}"))
            })?;
        }
        if !registro.ruta.exists() {
            std::fs::File::create(&registro.ruta).map_err(|fallo| {
                EnvioError::Registro(format!("no se pudo crear el registro: {fallo}"))
            })?;
        }
        Ok(registro)
    }

    /// Dónde está el registro.
    #[must_use]
    pub fn ruta(&self) -> &Path {
        &self.ruta
    }

    /// El estado de una clave, tal como quedó la última vez.
    ///
    /// # Errors
    ///
    /// [`EnvioError::Registro`] si el registro no se puede leer.
    pub fn estado(&self, huella: &str) -> Result<Option<EstadoEnvio>, EnvioError> {
        let texto = std::fs::read_to_string(&self.ruta).map_err(|fallo| {
            EnvioError::Registro(format!("no se pudo leer el registro: {fallo}"))
        })?;
        let mut estado = None;
        for linea in texto.lines() {
            let Ok(valor) = serde_json::from_str::<Value>(linea) else {
                // Una línea a medias de un corte: se descarta, no se interpreta.
                continue;
            };
            if valor.get("huella").and_then(Value::as_str) != Some(huella) {
                continue;
            }
            estado = match valor.get("estado").and_then(Value::as_str) {
                Some("en_curso") => Some(EstadoEnvio::EnCurso),
                Some("enviado") => Some(EstadoEnvio::Enviado(
                    valor
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                )),
                Some("desconocido") => Some(EstadoEnvio::Desconocido),
                _ => estado,
            };
        }
        Ok(estado)
    }

    /// Reserva la clave antes del efecto.
    ///
    /// # Errors
    ///
    /// [`EnvioError::EnCurso`] si ya hay un envío con esa huella sin desenlace,
    /// [`EnvioError::Desconocido`] si quedó en un estado que no se reintenta, y
    /// [`EnvioError::Registro`] si no se puede escribir.
    pub fn reservar(&self, huella: &str) -> Result<(), EnvioError> {
        match self.estado(huella)? {
            None => self.anotar(huella, "en_curso", ""),
            Some(EstadoEnvio::Enviado(_) | EstadoEnvio::Desconocido) => {
                Err(EnvioError::Desconocido)
            }
            Some(EstadoEnvio::EnCurso) => Err(EnvioError::EnCurso),
        }
    }

    /// Anota que la clave acabó bien.
    ///
    /// # Errors
    ///
    /// [`EnvioError::Registro`] si no se puede escribir.
    pub fn confirmar(&self, huella: &str, identificador: &str) -> Result<(), EnvioError> {
        self.anotar(huella, "enviado", identificador)
    }

    /// Anota que la clave quedó en un estado que no dice si ocurrió.
    ///
    /// # Errors
    ///
    /// [`EnvioError::Registro`] si no se puede escribir.
    pub fn desconocer(&self, huella: &str) -> Result<(), EnvioError> {
        self.anotar(huella, "desconocido", "")
    }

    fn anotar(&self, huella: &str, estado: &str, identificador: &str) -> Result<(), EnvioError> {
        let mut linea = Map::new();
        linea.insert("huella".to_owned(), Value::String(huella.to_owned()));
        linea.insert("estado".to_owned(), Value::String(estado.to_owned()));
        if !identificador.is_empty() {
            linea.insert("id".to_owned(), Value::String(identificador.to_owned()));
        }
        let mut texto = Value::Object(linea).to_string();
        texto.push('\n');
        let mut fichero = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.ruta)
            .map_err(|fallo| {
                EnvioError::Registro(format!("no se pudo abrir para añadir: {fallo}"))
            })?;
        fichero.write_all(texto.as_bytes()).map_err(|fallo| {
            EnvioError::Registro(format!("no se pudo añadir al registro: {fallo}"))
        })
    }
}

/// El enviador de Graph: borrador, aprobación y envío, por esa costura.
pub struct EnviadorGraph<C: ConexionHttp> {
    conexion: C,
    base: String,
    token: TokenAcceso,
    politica: PoliticaEnvio,
    registro: RegistroEnvios,
}

impl<C: ConexionHttp> std::fmt::Debug for EnviadorGraph<C> {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("EnviadorGraph")
            .field("base", &self.base)
            .field("politica", &self.politica)
            .field("registro", &self.registro.ruta())
            .finish_non_exhaustive()
    }
}

impl<C: ConexionHttp> EnviadorGraph<C> {
    /// Un enviador para esa base, ese token y esa política.
    #[must_use]
    pub fn nuevo(
        conexion: C,
        base: impl Into<String>,
        token: TokenAcceso,
        politica: PoliticaEnvio,
        registro: RegistroEnvios,
    ) -> Self {
        Self {
            conexion,
            base: base.into().trim_end_matches('/').to_owned(),
            token,
            politica,
            registro,
        }
    }

    /// La política que aplica.
    #[must_use]
    pub const fn politica(&self) -> &PoliticaEnvio {
        &self.politica
    }

    /// La huella de un borrador: la del mensaje que se va a guardar.
    #[must_use]
    pub fn huella_de_borrador(mensaje: &Mensaje) -> String {
        digesto_de(ACCION_GUARDAR_BORRADOR, &mensaje.a_json())
    }

    /// La huella de un envío: el borrador **y** el mensaje, para que aprobar uno no apruebe otro.
    #[must_use]
    pub fn huella_de_envio(identificador: &str, mensaje: &Mensaje) -> String {
        digesto_de(ACCION_ENVIAR, &Self::carga_de_envio(identificador, mensaje))
    }

    fn carga_de_envio(identificador: &str, mensaje: &Mensaje) -> Value {
        json!({"borrador": identificador, "mensaje": mensaje.a_json()})
    }

    fn url(&self, ruta: &str) -> String {
        format!("{}/{}", self.base, ruta.trim_start_matches('/'))
    }

    fn pedir(&self, pedido: PedidoHttp) -> Result<RespuestaHttp, EnvioError> {
        let pedido = pedido.con_cabecera("Authorization", self.token.cabecera_autorizacion());
        self.conexion.enviar(&pedido).map_err(|fallo| match fallo {
            HttpError::Redireccion { estado, destino } => EnvioError::Respuesta(format!(
                "el proveedor redirigió ({estado}) a {destino} y no se sigue"
            )),
            HttpError::Json(motivo)
            | HttpError::Politica(motivo)
            | HttpError::Limite(motivo)
            | HttpError::Transporte(motivo)
            | HttpError::Peticion(motivo) => EnvioError::Respuesta(motivo),
        })
    }

    /// Guarda el borrador y devuelve su identificador.
    ///
    /// # Errors
    ///
    /// Lo que diga [`PoliticaEnvio::validar`], [`EnvioError::SinAprobacion`] si la aprobación no es
    /// para este mensaje, [`EnvioError::EnCurso`]/[`EnvioError::Desconocido`] si la clave ya existe,
    /// y [`EnvioError::Proveedor`] si el proveedor contesta otra cosa que un `201`.
    pub fn guardar_borrador(
        &self,
        mensaje: &Mensaje,
        aprobacion: &AprobacionEnvio,
    ) -> Result<String, EnvioError> {
        self.politica.validar(mensaje)?;
        aprobacion.consumir(ACCION_GUARDAR_BORRADOR, &mensaje.a_json())?;
        let huella = Self::huella_de_borrador(mensaje);
        if let Some(EstadoEnvio::Enviado(identificador)) = self.registro.estado(&huella)? {
            // Ya se guardó: se devuelve el mismo borrador en vez de crear otro.
            return Ok(identificador);
        }
        self.registro.reservar(&huella)?;
        let cuerpo = mensaje.a_graph().to_string();
        let pedido = PedidoHttp {
            metodo: crate::http::Metodo::Post,
            url: self.url("me/messages"),
            cabeceras: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            cuerpo: Some(cuerpo),
        };
        let respuesta = self.pedir(pedido);
        let respuesta = match respuesta {
            Ok(respuesta) => respuesta,
            Err(fallo) => {
                self.registro.desconocer(&huella)?;
                return Err(fallo);
            }
        };
        if respuesta.estado != 201 {
            self.registro.desconocer(&huella)?;
            return Err(EnvioError::Proveedor {
                estado: respuesta.estado,
            });
        }
        let identificador = respuesta
            .json()
            .ok()
            .and_then(|valor| {
                valor
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .ok_or(EnvioError::Respuesta(
                "el borrador no trae identificador".to_owned(),
            ))?;
        self.registro.confirmar(&huella, &identificador)?;
        Ok(identificador)
    }

    /// Envía un borrador ya guardado y devuelve la respuesta del contrato.
    ///
    /// # Errors
    ///
    /// [`EnvioError::SinAprobacion`] si la aprobación no es para este envío exacto,
    /// [`EnvioError::EnCurso`]/[`EnvioError::Desconocido`] si la clave ya existe —un envío ambiguo no
    /// se reintenta—, y [`EnvioError::Proveedor`] si el proveedor contesta otra cosa que un `202`.
    pub fn enviar(
        &self,
        identificador: &str,
        mensaje: &Mensaje,
        aprobacion: &AprobacionEnvio,
    ) -> Result<Value, EnvioError> {
        self.politica.validar(mensaje)?;
        let carga = Self::carga_de_envio(identificador, mensaje);
        aprobacion.consumir(ACCION_ENVIAR, &carga)?;
        let huella = Self::huella_de_envio(identificador, mensaje);
        match self.registro.estado(&huella)? {
            Some(EstadoEnvio::Enviado(_)) => {
                // Ya consta que salió: se dice que salió y no se manda otra vez.
                return Ok(json!({"mensaje": identificador, "enviado": true}));
            }
            Some(EstadoEnvio::Desconocido) => return Err(EnvioError::Desconocido),
            Some(EstadoEnvio::EnCurso) => return Err(EnvioError::EnCurso),
            None => {}
        }
        self.registro.reservar(&huella)?;
        let pedido = PedidoHttp {
            metodo: crate::http::Metodo::Post,
            url: self.url(&format!("me/messages/{identificador}/send")),
            cabeceras: Vec::new(),
            cuerpo: None,
        };
        match self.pedir(pedido) {
            Ok(respuesta) if respuesta.estado == 202 => {
                self.registro.confirmar(&huella, identificador)?;
                Ok(json!({"mensaje": identificador, "enviado": true}))
            }
            Ok(respuesta) => {
                // Un no rotundo del proveedor no deja el envío en el aire: se puede volver a pedir
                // con una aprobación nueva. Un `5xx` sí es ambiguo… salvo que el proveedor contestó
                // y por tanto no lo aceptó; aun así, el estado de la clave se queda en desconocido
                // para no reintentar a ciegas.
                self.registro.desconocer(&huella)?;
                Err(EnvioError::Proveedor {
                    estado: respuesta.estado,
                })
            }
            Err(fallo) => {
                self.registro.desconocer(&huella)?;
                Err(fallo)
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use campus_writes::aprobacion::AprobadorAusente;

    const PROPIA: &str = "alumno-propio@usc.test";

    fn politica() -> PoliticaEnvio {
        PoliticaEnvio::de_prueba(
            PROPIA,
            vec![PROPIA.to_owned(), "segunda-propia@usc.test".to_owned()],
        )
        .expect("la política de prueba se construye")
    }

    /// Un directorio temporal único con un nombre que valga en los tres sistemas.
    ///
    /// El nombre se compone de ASCII, dígitos y guiones a propósito: `{:?}` de un `SystemTime`
    /// produce `SystemTime { tv_sec: … }`, y en Windows un `:` en un nombre de fichero es
    /// «The directory name is invalid» (error 267). Se vio en la matriz de CI, no en macOS.
    fn directorio_temporal(nombre: &str) -> std::path::PathBuf {
        static CONTADOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let turno = CONTADOR.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "campus-correo-{nombre}-{}-{turno}",
            std::process::id()
        ))
    }

    fn mensaje() -> Mensaje {
        Mensaje::nuevo(PROPIA, vec![PROPIA.to_owned()], "Prueba", "Hola.")
    }

    #[test]
    fn sin_aprobador_no_se_aprueba_nada() {
        let fallo = AprobacionEnvio::pedir(&AprobadorAusente, ACCION_ENVIAR, &mensaje().a_json())
            .expect_err("sin superficie humana no hay aprobación");
        assert!(matches!(fallo, EnvioError::SinAprobacion(_)), "{fallo:?}");
    }

    #[test]
    fn una_aprobacion_solo_vale_para_el_mensaje_que_se_enseno() {
        let aprobacion = AprobacionEnvio {
            accion: ACCION_ENVIAR,
            huella: digesto_de(ACCION_ENVIAR, &mensaje().a_json()),
            gastada: std::sync::atomic::AtomicBool::new(false),
        };
        let otro = Mensaje::nuevo(
            PROPIA,
            vec![PROPIA.to_owned()],
            "Prueba",
            "Hola, pero distinto.",
        );
        let fallo = aprobacion
            .consumir(ACCION_ENVIAR, &otro.a_json())
            .expect_err("otro texto es otro mensaje");
        assert!(matches!(fallo, EnvioError::SinAprobacion(_)), "{fallo:?}");
        // Y la buena sí vale… una vez.
        assert!(
            aprobacion
                .consumir(ACCION_ENVIAR, &mensaje().a_json())
                .is_ok()
        );
        assert!(
            aprobacion
                .consumir(ACCION_ENVIAR, &mensaje().a_json())
                .is_err()
        );
    }

    #[test]
    fn la_aprobacion_de_borrador_no_sirve_para_enviar() {
        let aprobacion = AprobacionEnvio {
            accion: ACCION_GUARDAR_BORRADOR,
            huella: digesto_de(ACCION_GUARDAR_BORRADOR, &mensaje().a_json()),
            gastada: std::sync::atomic::AtomicBool::new(false),
        };
        let fallo = aprobacion
            .consumir(ACCION_ENVIAR, &mensaje().a_json())
            .expect_err("son dos acciones distintas");
        assert!(matches!(fallo, EnvioError::SinAprobacion(_)), "{fallo:?}");
    }

    #[test]
    fn un_tercero_no_entra_ni_por_el_remitente_ni_por_el_destinatario_ni_por_copia() {
        let politica = politica();
        let ajeno = Mensaje::nuevo(PROPIA, vec!["tercero@usc.test".to_owned()], "Hola", "…");
        assert!(matches!(
            politica.validar(&ajeno),
            Err(EnvioError::DestinatarioNoVerificado(_))
        ));
        let otro_remitente =
            Mensaje::nuevo("tercero@usc.test", vec![PROPIA.to_owned()], "Hola", "…");
        assert!(matches!(
            politica.validar(&otro_remitente),
            Err(EnvioError::RemitenteNoVerificado(_))
        ));
        let con_copia = Mensaje::nuevo(PROPIA, vec![PROPIA.to_owned()], "Hola", "…")
            .con_cc(vec!["tercero@usc.test".to_owned()], Vec::new());
        assert!(matches!(
            politica.validar(&con_copia),
            Err(EnvioError::ConCopias(1))
        ));
    }

    #[test]
    fn un_nombre_con_una_direccion_dentro_no_pasa_por_direccion() {
        let politica = politica();
        let disfrazado = Mensaje::nuevo(PROPIA, vec![format!("Alguien <{PROPIA}>")], "Hola", "…");
        assert!(matches!(
            politica.validar(&disfrazado),
            Err(EnvioError::DestinatarioNoVerificado(_))
        ));
    }

    #[test]
    fn el_asunto_no_lleva_saltos_de_linea_ni_pasa_del_tope() {
        let politica = politica();
        let inyectado = Mensaje::nuevo(
            PROPIA,
            vec![PROPIA.to_owned()],
            "Hola\r\nCco: a@b.test",
            "…",
        );
        assert!(matches!(
            politica.validar(&inyectado),
            Err(EnvioError::AsuntoInvalido(_))
        ));
        let largo = Mensaje::nuevo(
            PROPIA,
            vec![PROPIA.to_owned()],
            "a".repeat(MAX_ASUNTO + 1),
            "…",
        );
        assert!(matches!(
            politica.validar(&largo),
            Err(EnvioError::AsuntoInvalido(_))
        ));
    }

    #[test]
    fn la_lista_vacia_no_es_una_politica() {
        let fallo = PoliticaEnvio::de_prueba(PROPIA, Vec::new())
            .expect_err("sin direcciones verificadas no hay prueba");
        assert!(matches!(fallo, EnvioError::RemitenteNoVerificado(_)));
        let fallo = PoliticaEnvio::de_prueba(PROPIA, vec!["otra@usc.test".to_owned()])
            .expect_err("el remitente tiene que estar entre las verificadas");
        assert!(matches!(fallo, EnvioError::RemitenteNoVerificado(_)));
    }

    #[test]
    fn el_registro_reserva_una_vez_y_no_reintenta_lo_ambiguo() {
        let directorio = directorio_temporal("registro");
        let registro =
            RegistroEnvios::abrir(directorio.join("envios.jsonl")).expect("el registro se crea");
        let huella = "huella-de-prueba";
        assert_eq!(registro.estado(huella).expect("se lee"), None);
        registro.reservar(huella).expect("la primera reserva pasa");
        assert!(matches!(
            registro.reservar(huella),
            Err(EnvioError::EnCurso)
        ));
        registro.desconocer(huella).expect("se anota");
        assert!(matches!(
            registro.reservar(huella),
            Err(EnvioError::Desconocido)
        ));
        assert_eq!(
            registro.estado(huella).expect("se lee"),
            Some(EstadoEnvio::Desconocido)
        );
        let _ = std::fs::remove_dir_all(&directorio);
    }

    #[test]
    fn una_linea_a_medias_no_rompe_el_registro() {
        let directorio = directorio_temporal("corte");
        let ruta = directorio.join("envios.jsonl");
        std::fs::create_dir_all(&directorio).expect("directorio temporal");
        std::fs::write(
            &ruta,
            "{\"huella\":\"a\",\"estado\":\"enviado\",\"id\":\"1\"}\n{\"huella\":\"b\",\"est",
        )
        .expect("se escribe el corte");
        let registro = RegistroEnvios::abrir(&ruta).expect("el registro se abre");
        assert_eq!(
            registro.estado("a").expect("se lee"),
            Some(EstadoEnvio::Enviado("1".to_owned()))
        );
        assert_eq!(registro.estado("b").expect("se lee"), None);
        let _ = std::fs::remove_dir_all(&directorio);
    }

    #[test]
    fn dos_huellas_distintas_son_dos_sucesos() {
        let primero = Mensaje::nuevo(PROPIA, vec![PROPIA.to_owned()], "Uno", "…");
        let segundo = Mensaje::nuevo(PROPIA, vec![PROPIA.to_owned()], "Dos", "…");
        assert_ne!(primero.huella(), segundo.huella());
        assert_eq!(primero.huella(), primero.clone().huella());
        assert_eq!(primero.huella().len(), 64);
    }
}
