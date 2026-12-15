//! El canal de Graph sobre el mismo canal TLS: HTTP/1.1 compuesto a mano, un destino fijo y ningún
//! secreto a la vista.
//!
//! [`ConexionGraph`] implementa [`ConexionHttp`], la costura de `campus-mail`, que solo pide una
//! cosa: mandar el pedido con sus cabeceras y devolver estado, cabeceras y cuerpo sin
//! interpretarlos. Lo que hay que decidir aquí no lo decide `campus-mail`, y por eso está aquí:
//!
//! - **El destino es siempre `graph.microsoft.com:443`.** No es un parámetro: [`ConexionGraph`] lo
//!   fija al construirse y una URL con otro nombre de máquina, con `http://` (sin TLS) o con otro
//!   puerto se rechaza antes de abrir nada. La cabecera `Authorization` solo viaja a ese servidor.
//! - **Un 3xx es un error y no se sigue.** Devolverlo sería dejar que alguien lo siguiera, y
//!   seguirlo con la cabecera `Authorization` puesta es exactamente cómo se manda un token a otro
//!   sitio. Los demás estados se devuelven **tal cual**: el adaptador de Graph es quien traduce
//!   `401`, `429` y lo que venga.
//! - **`Retry-After` no se toca.** Se copia la cabecera y `RespuestaHttp::retry_after` la lee.
//! - **`Content-Length` no se cree.** Nunca se reserva memoria por lo que declare: se lee con el
//!   tope propio y, si declara un cuerpo corto, se dice. Un `Transfer-Encoding: chunked` no se
//!   adivina: es un error.
//! - **Una sesión por petición.** La fábrica es inyectable, así que la decisión es de quien la
//!   implemente, pero este canal abre, escribe, lee y cierra: no guarda una conexión abierta entre
//!   peticiones. Cuesta un saludo TLS por pedido y a cambio una conexión muerta no envenena la
//!   siguiente, que es la clase de fallo que aparece justo cuando hay una red de verdad en medio.
//! - **El `Debug` no enseña la `Authorization`.** La conexión no guarda el token —el pedido lo trae
//!   puesto y `PedidoHttp` ya lo redacta—, y el ejecutor que sí lo guarda lo tapa.
//!
//! ## Lo que este canal no puede hacer, y se dice
//!
//! - **No hay biblioteca TLS en este árbol.** La fábrica es una costura y lo único que hay para
//!   probarla son dobles: un guion en memoria y un socket de bucle local en las pruebas. Sin
//!   fábrica real no hay forma de llegar a `graph.microsoft.com`, y `FabricaBloqueada` es la
//!   implementación honesta de ese estado: [`ErrorTls::NoImplementado`] con su motivo.
//! - **Sin tiempos de espera.** `SesionTls` no los pide; un canal de verdad los pondrá en su
//!   implementación.
//! - **Sin adaptaciones por debajo** (compresión, `Expect: 100-continue`, reintentos): se manda una
//!   petición y se lee una respuesta.

use std::fmt;
use std::sync::Mutex;

use campus_mail::http::{ConexionHttp, HttpError, Metodo, PedidoHttp, RespuestaHttp, TokenAcceso};
use serde_json::json;

use crate::envio::{EjecutorEnvio, ErrorEnvio, EstadoEnvio, ModoEnvio, PlanEnvio, VistoDeDespacho};
use crate::tls::{Destino, ErrorTls, PoliticaTls, SesionTls, TROZO_MAXIMO};

/// El único servidor con el que habla esta conexión.
pub const HOST_GRAPH: &str = "graph.microsoft.com";

/// La ruta del único envío que este crate sabe componer.
pub const RUTA_ENVIO: &str = "/v1.0/me/sendMail";

/// El tope de la respuesta completa, en bytes.
///
/// La respuesta más grande que se espera es un adjunto: 10 MiB del contrato son 13,34 MiB en base64
/// más el JSON que lo envuelve. 32 MiB dejan ese hueco y no dejan que un servidor (o un guion) llene
/// la memoria con un `Content-Length` de broma.
pub const TOPE_RESPUESTA: usize = 32 * 1024 * 1024;

/// El puerto de Graph, escrito para la comprobación de la URL.
const PUERTO_GRAPH: &str = "443";

/// La cabecera que no se copia del pedido: la pone esta conexión, y dos `Content-Length` distintos
/// son la forma más fácil de que el servidor lea un cuerpo que no es el que se escribió.
const CABECERAS_QUE_PONE_LA_CONEXION: [&str; 4] =
    ["content-length", "transfer-encoding", "host", "connection"];

/// Quien sabe abrir una sesión TLS contra el destino.
///
/// La sesión que devuelve **no está saludada**: `saludar` lo llama [`ConexionGraph`] con el destino
/// y la política que fija él, no la fábrica. Así una fábrica que se equivoque de servidor no puede
/// hacer que el pedido acabe en otro sitio, porque el nombre que se valida es el de esta conexión.
pub trait FabricaSesiones: Send + Sync {
    /// Abre una sesión sin saludar contra ese destino.
    ///
    /// # Errors
    ///
    /// Lo que diga la implementación: [`ErrorTls::NoImplementado`] si no hay biblioteca TLS,
    /// [`ErrorTls::ConexionRechazada`] si el servidor no contesta.
    fn abrir(&self, destino: &Destino) -> Result<Box<dyn SesionTls>, ErrorTls>;
}

/// La fábrica de hoy: no hay ninguna, y lo dice en cada intento.
///
/// Es la verdad del estado del módulo. Una fábrica que devolviera una sesión sin criptografía haría
/// que un pedido pareciera haber salido a Graph, y no ha salido a ningún sitio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FabricaBloqueada {
    motivo: &'static str,
}

impl FabricaBloqueada {
    /// Una fábrica bloqueada, con el motivo que se verá en cada error.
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

impl FabricaSesiones for FabricaBloqueada {
    fn abrir(&self, _destino: &Destino) -> Result<Box<dyn SesionTls>, ErrorTls> {
        Err(ErrorTls::NoImplementado(self.motivo))
    }
}

/// La conexión de Graph: HTTP/1.1 sobre el canal TLS, con el destino fijo.
pub struct ConexionGraph<F: FabricaSesiones> {
    fabrica: F,
    destino: Destino,
    politica: PoliticaTls,
}

impl<F: FabricaSesiones> ConexionGraph<F> {
    /// Una conexión sobre esa fábrica, contra `graph.microsoft.com:443` y con la política por
    /// defecto (TLS 1.2 como mínimo, sin ALPN).
    ///
    /// # Errors
    ///
    /// [`ErrorTls::DestinoInvalido`] si [`HOST_GRAPH`] dejara de ser un nombre de máquina válido.
    /// Con la constante de hoy no pasa, y no hay `unwrap` en la biblioteca: se devuelve el error.
    pub fn nueva(fabrica: F) -> Result<Self, ErrorTls> {
        Ok(Self {
            fabrica,
            destino: Destino::graph(HOST_GRAPH)?,
            politica: PoliticaTls::por_defecto(),
        })
    }

    /// Cambia la política del canal. El destino no se cambia: es la garantía de esta conexión.
    #[must_use]
    pub fn con_politica(mut self, politica: PoliticaTls) -> Self {
        self.politica = politica;
        self
    }

    /// El destino al que se abre cada sesión.
    #[must_use]
    pub fn destino(&self) -> &Destino {
        &self.destino
    }

    /// La fábrica, para poder contar desde fuera cuántas sesiones se abrieron.
    #[must_use]
    pub fn fabrica(&self) -> &F {
        &self.fabrica
    }
}

impl<F: FabricaSesiones> ConexionHttp for ConexionGraph<F> {
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
        // Ortografía de la URL y destino primero: si no es Graph por TLS, no se abre ni una sesión.
        let ruta = ruta_de(&pedido.url)?;
        let peticion = componer(pedido, &ruta)?;

        let mut sesion = self
            .fabrica
            .abrir(&self.destino)
            .map_err(|fallo| transporte(&fallo))?;
        let negociacion = match sesion.saludar(&self.destino, &self.politica) {
            Ok(negociacion) => negociacion,
            Err(fallo) => {
                let _ = sesion.cerrar();
                return Err(transporte(&fallo));
            }
        };
        if !negociacion.certificado_verificado() {
            let _ = sesion.cerrar();
            return Err(HttpError::Transporte(
                "el canal no ha verificado el certificado del servidor: no se manda nada"
                    .to_owned(),
            ));
        }
        let leido =
            escribir(sesion.as_mut(), &peticion).and_then(|()| leer_respuesta(sesion.as_mut()));
        // Se cierra pase lo que pase. Un error al despedirse no cambia lo que ya se leyó entero: la
        // conexión se va a cerrar igual al soltar la sesión.
        let _ = sesion.cerrar();
        let (estado, cabeceras, cuerpo) = leido?;

        if (300..400).contains(&estado) {
            return Err(HttpError::Transporte(format!(
                "el servidor ha contestado {estado}: una redirección no se sigue, porque la \
                 cabecera Authorization acabaría en otro sitio"
            )));
        }
        // Los demás estados se devuelven tal cual: traducirlos aquí le quitaría al adaptador de
        // Graph la información que necesita (`401`, `429` con su espera, `503`).
        Ok(RespuestaHttp {
            estado,
            cabeceras,
            cuerpo,
        })
    }
}

impl<F: FabricaSesiones> fmt::Debug for ConexionGraph<F> {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador
            .debug_struct("ConexionGraph")
            .field("destino", &self.destino)
            .field("politica", &self.politica)
            .field("fabrica", &"[inyectada]")
            .finish_non_exhaustive()
    }
}

/// La respuesta ya separada: estado, cabeceras y cuerpo.
type RespuestaEnPartes = (u16, Vec<(String, String)>, String);

/// Traduce un fallo del canal TLS al error de la costura HTTP.
fn transporte(fallo: &ErrorTls) -> HttpError {
    HttpError::Transporte(format!("no se ha podido usar el canal TLS: {fallo}"))
}

/// La ruta (con su consulta) de una URL que tenga que ir a Graph por el 443.
///
/// Se escribe a mano porque no hay cliente HTTP ni `url` en el árbol de dependencias, y aquí basta:
/// lo que se comprueba es lo que importa —esquema, nombre de máquina y puerto—, no la gramática
/// entera de una URL.
fn ruta_de(url: &str) -> Result<String, HttpError> {
    let bytes = url.as_bytes();
    if bytes
        .get(..8)
        .is_none_or(|prefijo| !prefijo.eq_ignore_ascii_case(b"https://"))
    {
        return Err(HttpError::Transporte(format!(
            "solo se habla https y esta URL no lo es: «{url}». Sin TLS no hay canal"
        )));
    }
    // Los ocho primeros bytes son ASCII, así que el octavo es frontera de carácter.
    let resto = url.get(8..).unwrap_or_default();
    let (autoridad, ruta) = match resto.find('/') {
        Some(posicion) => (
            resto.get(..posicion).unwrap_or_default(),
            resto.get(posicion..).unwrap_or("/"),
        ),
        None => (resto, "/"),
    };
    if autoridad.contains('@') {
        return Err(HttpError::Transporte(
            "la URL trae credenciales: la única credencial de este canal es la cabecera Authorization"
                .to_owned(),
        ));
    }
    let (host, puerto) = match autoridad.rsplit_once(':') {
        Some((host, puerto)) => (host, Some(puerto)),
        None => (autoridad, None),
    };
    if !host.eq_ignore_ascii_case(HOST_GRAPH) {
        return Err(HttpError::Transporte(format!(
            "este canal solo habla con {HOST_GRAPH}:{PUERTO_GRAPH} y se le ha pedido «{host}»"
        )));
    }
    if let Some(puerto) = puerto.filter(|puerto| *puerto != PUERTO_GRAPH) {
        return Err(HttpError::Transporte(format!(
            "el puerto de {HOST_GRAPH} es el {PUERTO_GRAPH} y la URL pide el «{puerto}»"
        )));
    }
    if ruta.contains('#') {
        return Err(HttpError::Transporte(
            "la URL trae fragmento: en una petición HTTP no va".to_owned(),
        ));
    }
    // Un espacio o un carácter de control en la ruta partiría la línea de pedido en dos, que es la
    // forma de colar una cabecera desde una URL.
    if let Some(byte) = ruta
        .bytes()
        .find(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    {
        return Err(HttpError::Transporte(format!(
            "la ruta de la URL lleva el byte {byte:#04x}, y una ruta no lleva espacios ni \
             caracteres de control: van codificados (%20)"
        )));
    }
    Ok(if ruta.is_empty() {
        "/".to_owned()
    } else {
        ruta.to_owned()
    })
}

/// Compone la petición HTTP/1.1 completa: línea de pedido, cabeceras, cuerpo.
fn componer(pedido: &PedidoHttp, ruta: &str) -> Result<Vec<u8>, HttpError> {
    let mut salida = String::with_capacity(512 + pedido.cuerpo.as_ref().map_or(0, String::len));
    salida.push_str(pedido.metodo.como_texto());
    salida.push(' ');
    salida.push_str(ruta);
    salida.push_str(" HTTP/1.1\r\nHost: ");
    salida.push_str(HOST_GRAPH);
    salida.push_str("\r\n");
    for (nombre, valor) in &pedido.cabeceras {
        if CABECERAS_QUE_PONE_LA_CONEXION
            .iter()
            .any(|fija| nombre.eq_ignore_ascii_case(fija))
        {
            continue;
        }
        // Un nombre de cabecera es un testigo (letras, dígitos y guiones) y un valor no lleva
        // saltos: con un `\r\n` dentro, una cabecera se convierte en dos.
        if nombre.is_empty()
            || !nombre
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(HttpError::Transporte(format!(
                "«{nombre}» no es un nombre de cabecera: solo letras, dígitos y guiones"
            )));
        }
        if valor.contains(['\r', '\n']) {
            return Err(HttpError::Transporte(format!(
                "la cabecera «{nombre}» lleva un salto de línea: detrás cabe otra cabecera"
            )));
        }
        salida.push_str(nombre);
        salida.push_str(": ");
        salida.push_str(valor);
        salida.push_str("\r\n");
    }
    if let Some(cuerpo) = &pedido.cuerpo {
        salida.push_str("Content-Length: ");
        salida.push_str(&cuerpo.len().to_string());
        salida.push_str("\r\n");
    }
    // Sin `keep-alive`: el final del cuerpo sin `Content-Length` es el cierre de la conexión, y así
    // no hay una conexión abierta esperando a la siguiente petición.
    salida.push_str("Connection: close\r\n\r\n");
    if let Some(cuerpo) = &pedido.cuerpo {
        salida.push_str(cuerpo);
    }
    Ok(salida.into_bytes())
}

/// Lee la respuesta: línea de estado, cabeceras y cuerpo, con el tope propio.
fn leer_respuesta(sesion: &mut dyn SesionTls) -> Result<RespuestaEnPartes, HttpError> {
    let mut datos: Vec<u8> = Vec::new();
    let mut rastreo = RastreoCabeceras::nuevo();
    let fin_cabeceras = loop {
        if let Some(posicion) = rastreo.buscar(&datos) {
            break posicion;
        }
        if !leer_mas(sesion, &mut datos)? {
            return Err(HttpError::Transporte(
                "el servidor ha cerrado antes de mandar las cabeceras".to_owned(),
            ));
        }
    };
    let cabecera_bruta = std::str::from_utf8(datos.get(..fin_cabeceras).unwrap_or_default())
        .map_err(|_| {
            HttpError::Transporte("las cabeceras de la respuesta no son ASCII".to_owned())
        })?;
    let mut lineas = cabecera_bruta.split("\r\n");
    let Some(estado_linea) = lineas.next() else {
        return Err(HttpError::Transporte(
            "la respuesta no trae línea de estado".to_owned(),
        ));
    };
    if !estado_linea.starts_with("HTTP/1.") {
        return Err(HttpError::Transporte(format!(
            "no es una respuesta HTTP/1.1: «{estado_linea}»"
        )));
    }
    let estado: u16 = estado_linea
        .split_whitespace()
        .nth(1)
        .and_then(|estado| estado.parse().ok())
        .ok_or_else(|| HttpError::Transporte(format!("estado ilegible en «{estado_linea}»")))?;
    let mut cabeceras: Vec<(String, String)> = Vec::new();
    for linea in lineas {
        let Some((nombre, valor)) = linea.split_once(':') else {
            continue;
        };
        let nombre = nombre.trim();
        if nombre.is_empty() {
            continue;
        }
        cabeceras.push((nombre.to_owned(), valor.trim().to_owned()));
    }
    if let Some((_, valor)) = cabeceras
        .iter()
        .find(|(nombre, _)| nombre.eq_ignore_ascii_case("transfer-encoding"))
        && valor.to_ascii_lowercase().contains("chunked")
    {
        // Sin implementar el troceado no se puede saber dónde acaba el cuerpo: se dice en vez de
        // devolver un JSON truncado que parecería otra cosa.
        return Err(HttpError::Transporte(
            "la respuesta viene troceada (Transfer-Encoding: chunked) y este canal no lo adivina"
                .to_owned(),
        ));
    }
    let declarado =
        match cabeceras
            .iter()
            .find(|(nombre, _)| nombre.eq_ignore_ascii_case("content-length"))
        {
            Some((_, valor)) => Some(valor.trim().parse::<usize>().map_err(|_| {
                HttpError::Transporte(format!("Content-Length ilegible: «{valor}»"))
            })?),
            None => None,
        };
    if declarado.is_some_and(|declarado| declarado > TOPE_RESPUESTA) {
        return Err(HttpError::Transporte(format!(
            "el servidor declara un cuerpo de {} bytes y el tope es {TOPE_RESPUESTA}",
            declarado.unwrap_or_default()
        )));
    }
    let mut cuerpo = datos.get(fin_cabeceras + 4..).unwrap_or_default().to_vec();
    match declarado {
        Some(declarado) => {
            while cuerpo.len() < declarado {
                if !leer_mas(sesion, &mut cuerpo)? {
                    return Err(HttpError::Transporte(format!(
                        "el cuerpo está cortado: declaraba {declarado} bytes y han llegado {}",
                        cuerpo.len()
                    )));
                }
            }
            // Si el servidor manda de más, se queda lo declarado: no se cree el número, pero
            // tampoco se lee hasta el cierre por si es una conexión que no cierra.
            cuerpo.truncate(declarado);
        }
        None => while leer_mas(sesion, &mut cuerpo)? {},
    }
    let cuerpo = String::from_utf8(cuerpo)
        .map_err(|_| HttpError::Transporte("el cuerpo de la respuesta no es UTF-8".to_owned()))?;
    Ok((estado, cabeceras, cuerpo))
}

/// Lo que separa las cabeceras del cuerpo en una respuesta HTTP/1.1.
const FIN_DE_CABECERAS: &[u8] = b"\r\n\r\n";

/// Busca `FIN_DE_CABECERAS` en un búfer que va creciendo, sin volver a empezar desde el principio.
///
/// Guarda hasta dónde ha mirado. Al crecer el búfer, un terminador nuevo solo puede empezar en los
/// últimos `FIN_DE_CABECERAS.len() - 1` bytes que ya estaban: uno que venga partido entre dos trozos
/// empieza antes del final del trozo anterior, y ninguno entero puede aparecer antes de lo ya
/// explorado. Volver a empezar en cada trozo costaría O(n²) —con el tope de 32 MiB, alrededor de un
/// segundo de reloj para contestar «esto no son cabeceras»—, así que el desplazamiento se guarda.
///
/// Es público porque las pruebas de integración tienen que poder contar cuántos bytes se exploran.
/// Sin el contador, la única forma de comprobar que la búsqueda no se repite sería medir el reloj, y
/// una prueba de tiempo es una prueba que falla en la máquina de al lado.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RastreoCabeceras {
    /// Dónde puede empezar el próximo terminador que aún no se ha descartado.
    desde: usize,
    /// Bytes explorados desde el principio: la medida que se comprueba en las pruebas.
    explorado: usize,
}

impl RastreoCabeceras {
    /// Un rastreo que aún no ha mirado nada.
    #[must_use]
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// Busca el terminador en lo que se lleva leído. `None` si todavía no está entero.
    ///
    /// Cuando lo encuentra se devuelve y no se vuelve a llamar: un terminador que ya está no cambia
    /// de sitio porque el búfer crezca, y el bucle de lectura corta ahí.
    pub fn buscar(&mut self, datos: &[u8]) -> Option<usize> {
        let ventana = datos.get(self.desde..).unwrap_or_default();
        self.explorado = self.explorado.saturating_add(ventana.len());
        let encontrado = ventana
            .windows(FIN_DE_CABECERAS.len())
            .position(|trozo| trozo == FIN_DE_CABECERAS);
        if let Some(posicion) = encontrado {
            return Some(self.desde + posicion);
        }
        // Solo quedan sin mirar los últimos bytes de `datos`, que no bastan para formar el
        // terminador. Un terminador partido entre dos trozos empieza ahí, así que ahí se vuelve a
        // mirar cuando el búfer crezca: ni se pierde el partido ni se repite lo ya explorado.
        self.desde = datos.len().saturating_sub(FIN_DE_CABECERAS.len() - 1);
        None
    }

    /// Los bytes que se han explorado desde el principio, contando el solape de cada vuelta.
    #[must_use]
    pub fn explorado(&self) -> usize {
        self.explorado
    }
}

/// Escribe todos los bytes, en trozos que no pasen del tope del canal.
fn escribir(sesion: &mut dyn SesionTls, bytes: &[u8]) -> Result<(), HttpError> {
    for trozo in bytes.chunks(TROZO_MAXIMO) {
        sesion
            .escribir(trozo)
            .map_err(|fallo| HttpError::Transporte(format!("no se pudo escribir: {fallo}")))?;
    }
    Ok(())
}

/// Pide otro trozo al canal y lo acumula. Devuelve `false` si el servidor cerró.
///
/// El tope se aplica aquí, que es el único sitio por el que pasan los bytes.
fn leer_mas(sesion: &mut dyn SesionTls, datos: &mut Vec<u8>) -> Result<bool, HttpError> {
    let trozo = sesion
        .leer(TROZO_MAXIMO)
        .map_err(|fallo| HttpError::Transporte(format!("no se pudo leer: {fallo}")))?;
    if trozo.is_empty() {
        return Ok(false);
    }
    if datos
        .len()
        .checked_add(trozo.len())
        .is_none_or(|total| total > TOPE_RESPUESTA)
    {
        return Err(HttpError::Transporte(format!(
            "la respuesta pasa del tope de {TOPE_RESPUESTA} bytes"
        )));
    }
    datos.extend_from_slice(&trozo);
    Ok(true)
}

/// El pedido `POST /v1.0/me/sendMail` de un plan de envío de prueba.
///
/// El JSON es el de Graph y no lleva más que lo que el plan tiene: `message.subject`,
/// `message.body` en texto, `toRecipients` con **una** dirección y `from` con el remitente del plan.
/// Ni `cc` ni `bcc`: el plan no los tiene, así que aquí no hay de dónde sacarlos.
///
/// `from` va puesto porque la ruta es `/me/sendMail` y el buzón del token manda desde sí mismo si no
/// se le dice otra cosa: sin este campo, el remitente aprobado —el que la huella cubre— se quedaba en
/// casa y se enviaba desde otro. **El token tiene que ser del buzón que va en `from`**: Graph rechaza
/// con un `403` (`ErrorSendAsDenied`) un `from` que no sea el buzón autenticado, así que el pedido no
/// se manda si el remitente del plan no es el buzón del token; de eso se encarga el ejecutor, que es
/// el único que sabe de qué buzón es su token.
///
/// # Errors
///
/// [`ErrorEnvio::ProduccionNoAutorizada`] si el plan no declara el modo prueba. Hoy un
/// [`PlanEnvio`] solo se puede construir con [`crate::envio::planificar`], que rechaza producción,
/// así que este rechazo no tiene caso alcanzable: está para que un constructor futuro no lo salte
/// en silencio. Se compara con `plan.modo()`, que es el modo que el plan guarda, y no con el campo
/// `modo` de su JSON, que el propio plan fabrica y por tanto no podía ser otra cosa que la constante.
pub fn pedido_de_envio(plan: &PlanEnvio, token: &TokenAcceso) -> Result<PedidoHttp, ErrorEnvio> {
    if plan.modo() != ModoEnvio::Prueba {
        return Err(ErrorEnvio::ProduccionNoAutorizada);
    }
    let mensaje = plan.mensaje();
    let cuerpo = json!({
        "message": {
            "subject": mensaje.asunto(),
            "body": {
                "contentType": "text",
                "content": mensaje.cuerpo(),
            },
            "from": {
                "emailAddress": { "address": mensaje.de() },
            },
            "toRecipients": [
                { "emailAddress": { "address": mensaje.para() } },
            ],
        },
    });
    Ok(PedidoHttp {
        metodo: Metodo::Post,
        url: format!("https://{HOST_GRAPH}{RUTA_ENVIO}"),
        cabeceras: vec![
            ("Authorization".to_owned(), token.cabecera_autorizacion()),
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ],
        cuerpo: Some(cuerpo.to_string()),
    })
}

/// El ejecutor de envío sobre la conexión de Graph.
///
/// **Solo un `202` es un envío aceptado.** Cualquier otro estado es un error con su código: Graph
/// devuelve `202 Accepted` para `sendMail` porque no hay nada que devolver, y un `200` o un `201`
/// de esta ruta no significan «enviado».
///
/// Guarda el buzón del que es el token porque el remitente del plan tiene que ser ese: la ruta es
/// `/me/sendMail`, y un `from` distinto del buzón autenticado se contesta con un `403`. Comprobarlo
/// aquí no es redundante con el servidor, es no gastar un pedido para averiguarlo.
///
/// Y guarda las huellas que ya despachó. Es lo único que impide que dos aprobaciones nuevas y frescas
/// del mismo plan manden el mismo correo dos veces; la memoria es del proceso y **no sobrevive a un
/// reinicio**.
pub struct EjecutorEnvioGraph<C: ConexionHttp> {
    conexion: C,
    token: TokenAcceso,
    buzon: String,
    despachados: Mutex<Vec<String>>,
}

impl<C: ConexionHttp> EjecutorEnvioGraph<C> {
    /// Un ejecutor que manda por esa conexión, con ese token y desde ese buzón.
    ///
    /// `buzon` es la dirección del buzón al que pertenece el token: el `from` de todo plan que este
    /// ejecutor acepte. Se pide en el constructor y no se averigua después porque averiguarlo es una
    /// petición a Graph, y sin este dato el ejecutor enviaría desde un buzón que no ha comprobado.
    #[must_use]
    pub fn nuevo(conexion: C, token: TokenAcceso, buzon: impl Into<String>) -> Self {
        Self {
            conexion,
            token,
            buzon: buzon.into(),
            despachados: Mutex::new(Vec::new()),
        }
    }

    /// Apunta la huella al admitir el plan; si ya estaba, no se despacha otra vez.
    ///
    /// Se apunta **antes** de tocar la red a propósito: si el pedido sale y la respuesta se pierde,
    /// el efecto es ambiguo y repetirlo es cómo se manda un correo dos veces. Un intento fallido
    /// también queda apuntado, y eso es lo que se quiere.
    fn apuntar(&self, huella: &str) -> Result<(), ErrorEnvio> {
        let mut despachados = self
            .despachados
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if despachados.iter().any(|vista| vista.as_str() == huella) {
            return Err(ErrorEnvio::Repetido);
        }
        despachados.push(huella.to_owned());
        Ok(())
    }
}

impl<C: ConexionHttp> EjecutorEnvio for EjecutorEnvioGraph<C> {
    fn enviar(
        &self,
        plan: &PlanEnvio,
        _visto: &VistoDeDespacho,
    ) -> Result<EstadoEnvio, ErrorEnvio> {
        // El remitente aprobado tiene que ser el buzón del token: si no, Graph contesta `403` y el
        // envío no se hace. Se dice antes de componer nada.
        if !plan.mensaje().de().eq_ignore_ascii_case(&self.buzon) {
            return Err(ErrorEnvio::RemitenteDeOtroBuzon);
        }
        let pedido = pedido_de_envio(plan, &self.token)?;
        self.apuntar(plan.huella())?;
        let respuesta = self
            .conexion
            .enviar(&pedido)
            .map_err(|fallo| ErrorEnvio::Bloqueado {
                motivo: format!("no se ha podido mandar el pedido: {fallo}"),
            })?;
        if respuesta.estado == 202 {
            return Ok(EstadoEnvio::Enviado);
        }
        // `ErrorEnvio` no tiene una variante de «el proveedor contestó esto»: el enum está cerrado
        // en `envio.rs` y no se toca desde aquí. Se dice con la que hay y con el código dentro,
        // que es lo que hace falta para saber qué pasó.
        Err(ErrorEnvio::Bloqueado {
            motivo: format!(
                "el proveedor ha contestado {} y solo un 202 es un envío aceptado",
                respuesta.estado
            ),
        })
    }
}

impl<C: ConexionHttp> fmt::Debug for EjecutorEnvioGraph<C> {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `TokenAcceso` imprime `[redactado]`: el token no sale por aquí ni aunque se pida.
        formateador
            .debug_struct("EjecutorEnvioGraph")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}
