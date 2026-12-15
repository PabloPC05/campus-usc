//! El canal de IMAP sobre el canal TLS del crate: XOAUTH2 una vez, etiquetas y literales.
//!
//! [`CanalImapTls`] implementa [`CanalImap`], que es la costura que pide `campus-mail`: entra una
//! orden sin etiqueta y sale la respuesta **entera**. Lo que hay que hacer aquí no está en el
//! adaptador, y por eso está aquí:
//!
//! - **La etiqueta la pone el canal.** El adaptador compone `SELECT`, `UID SEARCH` y `UID FETCH`
//!   sin etiqueta; el canal le pone una, escribe y lee hasta la línea etiquetada. Y no compone
//!   ninguna orden por su cuenta: no manda `CAPABILITY`, ni `SELECT`, ni `IDLE`. Antes de la
//!   primera orden solo viaja el `AUTHENTICATE`.
//! - **La respuesta se junta hasta la línea etiquetada.** Los literales `{n}` son bytes, no líneas,
//!   y llegan troceados por el canal: se piden como mucho [`TROZO_MAXIMO`] de una vez (el tope del
//!   canal) y se acumulan con dos topes propios, [`TOPE_LITERAL`] y [`TOPE_RESPUESTA`]. Un literal
//!   que declare más de lo que ese tope permite es un error, no una lectura a ciegas.
//! - **Un `{n}` dentro de los bytes de otro literal no se interpreta.** El literal se consume por
//!   su cuenta y, cuando acaba, la línea sigue donde estaba; así un mensaje con un texto que parece
//!   un `{n}` dentro (o dos literales en la misma línea, que es lo que de verdad se anida) no
//!   desborda ni descoloca la lectura.
//! - **Una continuación `+` no es la respuesta final.** El bucle solo termina en la línea cuya
//!   primera palabra es la etiqueta; una `+` del servidor se salta.
//! - **Nada de texto claro.** El destino lo pone quien llama y tiene que ser el 993 de IMAP con TLS
//!   implícito: aquí no hay `STARTTLS` ni una ruta a claro, porque el puerto no se elige y la sesión
//!   que entra es una [`SesionTls`].
//! - **XOAUTH2 ocurre una vez, al abrir.** El token se pide al [`ProveedorToken`], se convierte en
//!   la respuesta SASL y se olvida: no se guarda en ningún campo, no se imprime y el `Debug` del
//!   canal no lo puede enseñar porque no lo tiene. Sin token no se saluda siquiera, y si el
//!   servidor rechaza el `AUTHENTICATE` el canal se cierra y **no se reintenta**: repetir una
//!   autenticación de efecto ambiguo es cómo se acaba con dos sesiones y dos rastros de auditoría.
//! - **La puerta mira la vía de este canal.** Lo concedido tiene que cubrir **todas** las cadenas de
//!   [`proveedor::alcances`]`(Via::Imap, Alcance::Lectura)`, no «el alcance de lectura de cualquier
//!   vía»: un token concedido solo para Graph (`Mail.Read`) no abre este canal. Si lo abriera, el
//!   rechazo llegaría del servidor y sería un intento de autenticación fallido —rastro de auditoría
//!   y una sesión abierta para nada— en vez de un error de aquí.
//! - **Una respuesta que no se entiende rompe el canal.** Si el análisis falla a mitad (un literal8,
//!   un tamaño imposible), los bytes leídos ya no se sabe a qué respuesta pertenecen: se marcan las
//!   dos cosas —el canal, roto, y la sesión, cerrada— y toda orden posterior falla sin escribir un
//!   solo byte. Seguir leyendo mezclaría la respuesta anterior con la siguiente, y un `NO` del
//!   servidor viajaría dentro de un `Ok`.
//! - **Lo abierto se cierra siempre.** Un fallo al escribir o al leer no sale con `?` dejando la
//!   sesión viva: se cierra antes de devolver el error, igual que en el rechazo del `AUTHENTICATE`.
//!   Una sesión TLS abierta sin dueño es un recurso y un rastro de conexión que nadie pidió.
//!
//! ## Lo que este canal no puede hacer, y se dice
//!
//! - **No hay biblioteca TLS en este árbol.** La sesión entra inyectada, y lo que hay para probar
//!   son dobles: [`crate::tls::TlsSintetico`] y, en las pruebas, un socket de bucle local. Ninguno
//!   hace criptografía, así que **este canal no puede hablar con `outlook.office365.com`**: no hay
//!   ruta de red real.
//! - **Se asume SASL-IR** (`AUTHENTICATE XOAUTH2 <respuesta>` en una sola línea). No se pide
//!   `CAPABILITY` para comprobarlo, así que un servidor que exija el intercambio en dos pasos
//!   contestaría `+` y este canal lo trata como un fallo de autenticación en vez de mandar el token
//!   otra vez. No se ha podido comprobar contra un servidor real: no hay ninguno al que llegar.
//! - **`CanalImap` devuelve `String`**, no `Vec<u8>`. Un literal con bytes que no sean UTF-8 válido
//!   pasa por `from_utf8_lossy` y sus bytes no sobreviven (los mensajes de un buzón de verdad son
//!   7 bits o base64, pero un 8 bits crudo se leería con pérdida). La costura correcta sería
//!   `Vec<u8>`, y eso es un cambio en `campus-mail` que aquí no se toca.
//! - **No hay tiempos de espera.** `SesionTls` no los pide y un canal que los necesite los pondrá en
//!   su implementación, no en este bucle.
//! - **No hay borrado seguro del token.** Sin `unsafe` ni una dependencia de borrado, el token en
//!   claro vive en el `String` de la respuesta SASL hasta que se suelta y la memoria del asignador
//!   no se limpia. Lo que sí está garantizado es lo que importa para que no se filtre: **este canal**
//!   no guarda el token en ningún campo, su `Debug` no lo tiene y ningún error lo repite. En los
//!   dobles de prueba sí queda: [`crate::tls::TlsSintetico`] apunta lo que se le escribe y, después
//!   del `AUTHENTICATE`, eso es la credencial en base64, así que su `Debug` es manual y resume la
//!   bandeja por longitud en vez de imprimirla. Decir «no hay campo donde quede» del doble sería
//!   falso, y por eso está escrito aquí.

use std::fmt;
use std::sync::{Arc, Mutex};

use campus_mail::codificacion::base64_codificar;
use campus_mail::imap::{CanalImap, ImapError};

use crate::proveedor::{self, Alcance, Via};
use crate::tls::{Destino, ErrorTls, PUERTO_IMAP, PoliticaTls, SesionTls, TROZO_MAXIMO, Version};
use crate::token::{Cuenta, ErrorToken, ProveedorToken, TokenConcedido};

/// El tope de un literal, en bytes.
///
/// El adjunto más grande que admite el contrato son 10 MiB (`campus_mail::contrato::LIMITES`), y
/// viaja dentro de un mensaje MIME en base64: 10 MiB son 13,34 MiB codificados, más cabeceras y
/// preámbulo. 16 MiB deja ese hueco y no deja juntar en memoria un literal de un gigabyte, que es lo
/// que un servidor (o un guion) puede declarar sin mandar nada.
pub const TOPE_LITERAL: usize = 16 * 1024 * 1024;

/// El tope de la respuesta completa de una orden, en bytes.
///
/// Es mayor que [`TOPE_LITERAL`] porque una respuesta puede traer varios literales en la misma
/// línea (el mensaje y sus cabeceras, por ejemplo), y aquí se guarda la respuesta entera.
pub const TOPE_RESPUESTA: usize = 24 * 1024 * 1024;

/// La raíz de la etiqueta. Se numera por orden para que dos respuestas seguidas no se confundan.
const RAIZ_ETIQUETA: &str = "a";

/// Por qué no se pudo abrir el canal.
///
/// Es distinto de [`ImapError`] a propósito: [`ImapError`] es de la costura de `campus-mail` y no
/// tiene dónde poner «no hay token» ni «este destino no es el 993». Abrir es otra cosa que mandar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorCanalImap {
    /// El canal TLS no se abrió, o falló al usarlo.
    #[error("el canal TLS ha fallado: {0}")]
    Tls(#[from] ErrorTls),
    /// No hay token con el que autenticarse.
    #[error("no hay token con el que autenticarse: {0}")]
    Token(#[from] ErrorToken),
    /// El destino no es el de IMAP sobre TLS implícito.
    #[error(
        "el destino trae el puerto {puerto} y este canal es el 993 de IMAP con TLS implícito: \
         otro puerto sería otra cosa"
    )]
    PuertoNoEsImap {
        /// El puerto que traía el destino.
        puerto: u16,
    },
    /// El servidor rechazó el XOAUTH2.
    #[error("el servidor ha rechazado el XOAUTH2: {motivo}")]
    Autenticacion {
        /// Qué contestó, sin el token dentro.
        motivo: String,
    },
    /// La respuesta no tiene la forma que IMAP manda.
    #[error("la respuesta de IMAP no se entiende: {motivo}")]
    Protocolo {
        /// Qué se esperaba y qué llegó, sin credenciales.
        motivo: String,
    },
}

impl ErrorCanalImap {
    /// Un texto corto y estable por variante, para que una interfaz lo traduzca ella misma.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::Tls(_) => "canal tls",
            Self::Token(_) => "sin token",
            Self::PuertoNoEsImap { .. } => "puerto que no es imap",
            Self::Autenticacion { .. } => "autenticación rechazada",
            Self::Protocolo { .. } => "respuesta no entendida",
        }
    }
}

/// Lo que se guarda de la sesión entre orden y orden: el canal y el contador de etiquetas.
///
/// No hay campo para el token: se usa durante la apertura y se suelta. Lo que no está no se puede
/// imprimir ni volcar por descuido.
struct Estado {
    sesion: Box<dyn SesionTls>,
    contador: u32,
    /// Lo que ya se leyó del canal y todavía no se ha gastado: los bytes que venían detrás de la
    /// línea etiquetada. `SesionTls` no sabe devolver bytes, así que si no se guardan aquí se
    /// pierden, y una lectura que traiga dos respuestas perdería la segunda.
    reserva: Vec<u8>,
    /// Por qué el canal ya no sirve, si se rompió. Un fallo a mitad de una respuesta deja bytes sin
    /// analizar en el flujo: la orden siguiente leería los de esta y mezclaría dos respuestas, así
    /// que el canal se marca, se cierra la sesión y no se vuelve a escribir por él.
    roto: Option<String>,
}

/// El canal de IMAP sobre TLS, autenticado con XOAUTH2 una sola vez.
pub struct CanalImapTls {
    estado: Mutex<Estado>,
    destino: Destino,
    cuenta: Cuenta,
    version: Version,
}

impl CanalImapTls {
    /// Abre el canal: pide el token, saluda por TLS y se autentica con XOAUTH2.
    ///
    /// El token se pide **antes** de saludar a propósito: sin token no hay nada que autenticar y una
    /// conexión abierta que no se puede usar es un saludo que se le regala al servidor.
    ///
    /// # Errors
    ///
    /// [`ErrorCanalImap::PuertoNoEsImap`] si el destino no es el 993; [`ErrorCanalImap::Token`] si
    /// el proveedor no da token o el que da no cubre la lectura por IMAP —no se abre nada—;
    /// [`ErrorCanalImap::Tls`] si el saludo o la escritura fallan; [`ErrorCanalImap::Autenticacion`]
    /// si el servidor rechaza el XOAUTH2 o pide la respuesta en un segundo paso; y
    /// [`ErrorCanalImap::Protocolo`] si la respuesta al `AUTHENTICATE` no se entiende.
    // Se acepta el aviso de «no se consume»: la política y el proveedor entran por valor porque son
    // la configuración del canal, y quedarse con una copia de la política no diría nada mejor.
    #[allow(clippy::needless_pass_by_value)]
    pub fn abrir(
        mut sesion: Box<dyn SesionTls>,
        destino: Destino,
        politica: PoliticaTls,
        proveedor: Arc<dyn ProveedorToken>,
        cuenta: Cuenta,
    ) -> Result<Self, ErrorCanalImap> {
        if destino.puerto() != PUERTO_IMAP {
            // Nada se ha abierto todavía en lo que a IMAP se refiere, pero el canal TLS ya está en la
            // mano: se cierra, porque una sesión sin dueño es un descriptor filtrado.
            let _ = sesion.cerrar();
            return Err(ErrorCanalImap::PuertoNoEsImap {
                puerto: destino.puerto(),
            });
        }
        let concedido = match proveedor.token(&cuenta) {
            Ok(concedido) => concedido,
            Err(fallo) => {
                let _ = sesion.cerrar();
                return Err(ErrorCanalImap::Token(fallo));
            }
        };
        // La puerta mira la vía de este canal y pide todas sus cadenas, no «el alcance de lectura de
        // cualquier vía»: un token solo de Graph no autentica este buzón. Se dice antes de saludar,
        // porque mandarlo para que lo rechace el servidor convierte un rechazo previsto en un intento
        // de autenticación fallido, que es lo que queda en la auditoría del tenant.
        if let Some(alcance) = alcance_que_falta(&concedido) {
            let _ = sesion.cerrar();
            return Err(ErrorCanalImap::Token(ErrorToken::SinAlcance { alcance }));
        }
        let negociacion = match sesion.saludar(&destino, &politica) {
            Ok(negociacion) => negociacion,
            Err(fallo) => {
                // Un fallo al saludar deja una sesión a medias: se cierra y lo que se devuelve es
                // el fallo del saludo, no el del cierre, que no aporta nada.
                let _ = sesion.cerrar();
                return Err(ErrorCanalImap::Tls(fallo));
            }
        };
        if !negociacion.certificado_verificado() {
            // `Negociacion` contesta siempre `true`, así que hoy esto no se cumple nunca; está aquí
            // para que un canal futuro que no verifique no pueda pasar por este constructor.
            let _ = sesion.cerrar();
            return Err(ErrorCanalImap::Tls(ErrorTls::CertificadoNoVerificado));
        }

        // La respuesta SASL de XOAUTH2: `user=<buzón>` y `auth=Bearer <token>`, separados por
        // `\x01` y cerrados con otro `\x01`. `cabecera_autorizacion` ya devuelve el `Bearer …`, así
        // que solo falta la palabra `auth=`. El token en claro vive en este `String` y se suelta al
        // salir del bloque; no hay borrado seguro sin `unsafe` ni una dependencia de borrado, y se
        // dice en la documentación del módulo en vez de prometerlo.
        let respuesta_sasl = {
            let carga = format!(
                "user={}\x01auth={}\x01\x01",
                cuenta.buzon(),
                concedido.token().cabecera_autorizacion()
            );
            let codificada = base64_codificar(carga.as_bytes());
            drop(carga);
            codificada
        };
        drop(concedido);
        let etiqueta = etiqueta_de(1);
        let mut orden = Vec::with_capacity(respuesta_sasl.len() + 64);
        orden.extend_from_slice(etiqueta.as_bytes());
        orden.extend_from_slice(b" AUTHENTICATE XOAUTH2 ");
        orden.extend_from_slice(respuesta_sasl.as_bytes());
        orden.extend_from_slice(b"\r\n");

        // Desde aquí la sesión está abierta: salga como salga la autenticación —escritura, lectura,
        // protocolo o rechazo del servidor—, se cierra antes de devolver el error. Un `?` en medio
        // dejaba viva una sesión TLS sin dueño, que es un recurso y un rastro de conexión que nadie
        // pidió.
        match autenticar(sesion.as_mut(), &orden, &etiqueta) {
            Ok(reserva) => Ok(Self {
                estado: Mutex::new(Estado {
                    sesion,
                    contador: 1,
                    reserva,
                    roto: None,
                }),
                destino,
                cuenta,
                version: negociacion.version,
            }),
            Err(fallo) => {
                let _ = sesion.cerrar();
                Err(fallo)
            }
        }
    }

    /// La cuenta con la que se autenticó el canal.
    #[must_use]
    pub fn cuenta(&self) -> &Cuenta {
        &self.cuenta
    }

    /// El destino al que se abrió.
    #[must_use]
    pub fn destino(&self) -> &Destino {
        &self.destino
    }

    /// La versión de TLS que se negoció.
    #[must_use]
    pub fn version(&self) -> Version {
        self.version
    }
}

impl CanalImap for CanalImapTls {
    fn mandar(&self, orden: &str) -> Result<String, ImapError> {
        if orden.trim().is_empty() {
            return Err(ImapError::Protocolo(
                "una orden vacía no se manda".to_owned(),
            ));
        }
        // Un salto de línea en la orden es una segunda orden escrita a mano. No hay ninguna razón
        // legítima para uno: los literales de las órdenes no se usan aquí (el adaptador pide con
        // `BODY.PEEK[...]`, que no lleva cuerpo).
        if orden.contains('\r') || orden.contains('\n') {
            return Err(ImapError::Protocolo(
                "una orden no puede llevar saltos de línea: detrás cabe otra orden".to_owned(),
            ));
        }
        let mut estado = self.estado.lock().map_err(|_| {
            ImapError::Canal("el canal está envenenado: la sesión no se puede usar".to_owned())
        })?;
        // Un canal roto no se vuelve a tocar. Lo que se leyó de la respuesta anterior sigue en el
        // flujo y no se sabe dónde acaba: escribir otra orden haría que su respuesta se mezclara con
        // los restos de la primera, y un `NO` de aquella viajaría dentro del `Ok` de esta.
        if let Some(motivo) = &estado.roto {
            return Err(ImapError::Canal(format!(
                "el canal está roto: {motivo}. La sesión se cerró y no se manda nada más por él; hay \
                 que abrir otro"
            )));
        }
        let Estado {
            sesion,
            contador,
            reserva,
            roto,
        } = &mut *estado;
        *contador = contador.wrapping_add(1);
        let etiqueta = etiqueta_de(*contador);
        let mut linea = Vec::with_capacity(orden.len() + etiqueta.len() + 3);
        linea.extend_from_slice(etiqueta.as_bytes());
        linea.push(b' ');
        linea.extend_from_slice(orden.as_bytes());
        linea.extend_from_slice(b"\r\n");
        let respuesta = escribir(sesion.as_mut(), &linea)
            .map_err(Fallo::Canal)
            .and_then(|()| recibir(sesion.as_mut(), reserva, &etiqueta));
        let respuesta = match respuesta {
            Ok(respuesta) => respuesta,
            Err(fallo) => {
                let error = fallo.imap();
                // Cualquier fallo deja el canal a medias —un fallo de escritura pudo mandar media
                // orden; uno de lectura deja bytes sin analizar—, así que se cierra la sesión y el
                // canal queda marcado. El motivo se copia porque es lo único que explica a la orden
                // siguiente por qué no se manda.
                let _ = sesion.cerrar();
                reserva.clear();
                *roto = Some(error.to_string());
                return Err(error);
            }
        };
        // La costura devuelve `String`: se intenta UTF-8 estricto y, si no lo es, se lee con
        // pérdida en vez de fallar una orden que sí llegó (ver la nota del módulo).
        Ok(match String::from_utf8(respuesta) {
            Ok(texto) => texto,
            Err(fallo) => String::from_utf8_lossy(fallo.as_bytes()).into_owned(),
        })
    }
}

impl fmt::Debug for CanalImapTls {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        // No hay campo de token que redactar: no se guarda. Lo que se enseña es a quién se abrió,
        // para quién y con qué versión de TLS.
        formateador
            .debug_struct("CanalImapTls")
            .field("destino", &self.destino)
            .field("cuenta", &self.cuenta)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// La etiqueta de la orden número `numero`.
fn etiqueta_de(numero: u32) -> String {
    format!("{RAIZ_ETIQUETA}{numero}")
}

/// El primer alcance de lectura **por IMAP** que al token concedido le falta, si le falta alguno.
///
/// Se piden todas las cadenas de [`proveedor::alcances`]`(Via::Imap, Alcance::Lectura)` una por una,
/// en vez de preguntar «¿cubre la lectura?»: con la vía dentro, un token concedido solo para Graph
/// deja de pasar por el canal de IMAP, que es lo que se quiere. Y se devuelve cuál falta, para que el
/// error diga qué pedir y no solo que no.
fn alcance_que_falta(concedido: &TokenConcedido) -> Option<&'static str> {
    proveedor::alcances(Via::Imap, Alcance::Lectura)
        .into_iter()
        .find(|necesario| !concedido.alcances().contains(necesario))
}

/// Por qué no se pudo juntar una respuesta.
///
/// Se queda en privado porque cada sitio lo traduce a su error: [`ImapError`] al mandar una orden y
/// [`ErrorCanalImap`] al abrir el canal.
#[derive(Debug, PartialEq, Eq)]
enum Fallo {
    /// El canal falló al leer.
    Canal(ErrorTls),
    /// El servidor cerró antes de la línea etiquetada.
    Cerrado,
    /// La respuesta no tiene la forma que IMAP manda.
    Protocolo(String),
}

impl Fallo {
    fn imap(self) -> ImapError {
        match self {
            Self::Canal(fallo) => ImapError::Canal(fallo.to_string()),
            Self::Cerrado => ImapError::Canal(
                "el servidor ha cerrado el canal antes de la línea etiquetada".to_owned(),
            ),
            Self::Protocolo(motivo) => ImapError::Protocolo(motivo),
        }
    }

    fn apertura(self) -> ErrorCanalImap {
        match self {
            Self::Canal(fallo) => ErrorCanalImap::Tls(fallo),
            Self::Cerrado => ErrorCanalImap::Protocolo {
                motivo: "el servidor ha cerrado el canal antes de contestar al AUTHENTICATE"
                    .to_owned(),
            },
            Self::Protocolo(motivo) => ErrorCanalImap::Protocolo { motivo },
        }
    }
}

/// Se autentica con XOAUTH2 sobre una sesión ya saludada y devuelve la reserva que quedó leída.
///
/// No cierra la sesión: de eso se encarga [`CanalImapTls::abrir`], que es el único sitio donde se
/// sabe si había algo que cerrar. Así un mismo fallo no se cierra dos veces ni se olvida una vez.
fn autenticar(
    sesion: &mut dyn SesionTls,
    orden: &[u8],
    etiqueta: &str,
) -> Result<Vec<u8>, ErrorCanalImap> {
    escribir(sesion, orden)?;
    let mut reserva = Vec::new();
    let respuesta = recibir(sesion, &mut reserva, etiqueta).map_err(Fallo::apertura)?;
    if una_continuacion(&respuesta) {
        // El servidor pide el token en un segundo paso. Mandarlo otra vez cuando ya se mandó una vez
        // es justo lo que no se hace con una credencial: se cierra (lo hace quien llama) y se dice.
        return Err(ErrorCanalImap::Autenticacion {
            motivo: "el servidor pide la respuesta SASL en un segundo paso («+») y este canal no \
                     repite el token"
                .to_owned(),
        });
    }
    let estado = estado_de_la_linea_final(&respuesta, etiqueta);
    // El estado se compara sin distinguir mayúsculas: el protocolo las escribe en mayúscula, pero
    // quien decide es el valor, no la caja.
    if !estado.is_some_and(|estado| estado.eq_ignore_ascii_case("OK")) {
        // Del rechazo no se copia el texto del servidor: un servidor puede devolver lo que le llegó,
        // y lo que le llegó es la credencial. Se cuenta el estado, y nada más.
        return Err(ErrorCanalImap::Autenticacion {
            motivo: format!(
                "ha contestado «{}» al AUTHENTICATE XOAUTH2",
                estado.unwrap_or("(sin estado legible)")
            ),
        });
    }
    Ok(reserva)
}

/// Junta la respuesta de una orden hasta la línea etiquetada.
///
/// Lo que venía detrás de esa línea se queda en `reserva` para la orden siguiente: pedir al canal
/// «hasta el tope» puede traer dos respuestas enteras, y tirar la segunda perdería una orden.
fn recibir(
    sesion: &mut dyn SesionTls,
    reserva: &mut Vec<u8>,
    etiqueta: &str,
) -> Result<Vec<u8>, Fallo> {
    let mut respuesta: Vec<u8> = std::mem::take(reserva);
    // Dónde empieza la línea que se está juntando. Después de los bytes de un literal la línea
    // sigue donde acabó el literal, no en el siguiente salto de línea.
    let mut cursor = 0usize;
    // Bytes que faltan por consumir de un literal ya declarado. Mientras no sea cero, lo que llegue
    // son bytes de ese literal: ahí no se busca ni la etiqueta ni otro `{n}`.
    let mut literal = 0usize;
    // La búsqueda del terminador recuerda por dónde iba: volver a empezarla en cada trozo costaba el
    // cuadrado de lo leído, con el mutex de la sesión tomado.
    let mut rastreo = RastreoLineas::nuevo();
    loop {
        if literal > 0 {
            if respuesta.len().saturating_sub(cursor) >= literal {
                cursor += literal;
                literal = 0;
                // La línea continúa donde acabó el literal: ahí es donde puede empezar su terminador
                // (y no en el `\r\n` que el propio literal pudiera llevar dentro).
                rastreo.saltar_a(cursor);
                continue;
            }
            leer_mas(sesion, &mut respuesta)?;
            continue;
        }
        match rastreo.buscar(&respuesta) {
            Some(fin) => {
                let (es_final, declarado) = {
                    let linea = respuesta.get(cursor..fin).unwrap_or(&[]);
                    let es_final = es_de_etiqueta(linea, etiqueta);
                    let declarado = if es_final { 0 } else { literal_de(linea)? };
                    (es_final, declarado)
                };
                cursor = fin + 2;
                if es_final {
                    *reserva = respuesta.split_off(cursor);
                    return Ok(respuesta);
                }
                literal = declarado;
            }
            None => leer_mas(sesion, &mut respuesta)?,
        }
    }
}

/// Pide otro trozo al canal y lo acumula, con el tope de la respuesta.
fn leer_mas(sesion: &mut dyn SesionTls, respuesta: &mut Vec<u8>) -> Result<(), Fallo> {
    let trozo = sesion.leer(TROZO_MAXIMO).map_err(Fallo::Canal)?;
    if trozo.is_empty() {
        return Err(Fallo::Cerrado);
    }
    if respuesta
        .len()
        .checked_add(trozo.len())
        .is_none_or(|total| total > TOPE_RESPUESTA)
    {
        return Err(Fallo::Protocolo(format!(
            "la respuesta pasa del tope de {TOPE_RESPUESTA} bytes"
        )));
    }
    respuesta.extend_from_slice(&trozo);
    Ok(())
}

/// Dónde va la búsqueda del terminador de línea dentro de lo que se lleva leído.
///
/// Antes de la línea etiquetada la respuesta puede tardar megabytes sin un solo `\r\n`. Volver a
/// buscar desde el principio en cada trozo cuesta O(n²) —con el mutex de la sesión tomado, o sea con
/// el canal entero parado—; esto guarda por dónde iba y solo vuelve a mirar el último byte, que es
/// donde puede empezar un terminador partido entre dos trozos.
#[derive(Debug, Default)]
pub struct RastreoLineas {
    /// Desde dónde puede empezar un terminador que aún no se ha descartado.
    desde: usize,
    /// Bytes explorados desde el principio: la medida que comprueban las pruebas.
    explorado: usize,
}

impl RastreoLineas {
    /// Un rastreo que todavía no ha mirado nada.
    #[must_use]
    pub fn nuevo() -> Self {
        Self::default()
    }

    /// La posición del primer `\r\n` que empieza en `desde` o después, si ya está entero.
    pub fn buscar(&mut self, datos: &[u8]) -> Option<usize> {
        let ventana = datos.get(self.desde..).unwrap_or_default();
        self.explorado = self.explorado.saturating_add(ventana.len());
        if let Some(posicion) = ventana.windows(2).position(|par| par == b"\r\n") {
            let fin = self.desde + posicion;
            // La línea que acaba ahí está gastada: la siguiente empieza detrás del terminador, y sin
            // esto se volvería a mirar lo ya leído en cada línea.
            self.desde = fin + 2;
            return Some(fin);
        }
        // Solo quedan sin mirar los últimos bytes, que no bastan para formar el terminador. Si el
        // trozo acaba en el `\r`, el `\n` llega en el siguiente: ahí se vuelve a mirar, y así no se
        // pierde un terminador partido entre dos trozos.
        self.desde = datos.len().saturating_sub(1);
        None
    }

    /// La línea sigue en `posicion`, porque delante venían los bytes de un literal.
    pub fn saltar_a(&mut self, posicion: usize) {
        self.desde = self.desde.max(posicion);
    }

    /// Los bytes que se han explorado, contando el solape de cada vuelta.
    #[must_use]
    pub fn explorado(&self) -> usize {
        self.explorado
    }
}

/// Si esa línea es la final: su primera palabra es la etiqueta.
fn es_de_etiqueta(linea: &[u8], etiqueta: &str) -> bool {
    linea.starts_with(etiqueta.as_bytes()) && linea.get(etiqueta.len()) == Some(&b' ')
}

/// Los bytes que declara un literal al final de la línea, o cero si no lleva ninguno.
///
/// Un `{…}` que no sea un número se trata como texto y no como literal: un nombre de carpeta o un
/// asunto pueden acabar en llave sin que eso sea un literal, y confundirlos rompería la lectura.
fn literal_de(linea: &[u8]) -> Result<usize, Fallo> {
    if linea.last() != Some(&b'}') {
        return Ok(0);
    }
    let Some(abre) = linea.iter().rposition(|byte| *byte == b'{') else {
        return Ok(0);
    };
    let Some(dentro) = linea.get(abre + 1..linea.len().saturating_sub(1)) else {
        return Ok(0);
    };
    if dentro.last() == Some(&b'+') {
        // `{n+}` es un literal8: no se sabe cuántos bytes son sin entenderlo, y adivinar es peor
        // que fallar.
        return Err(Fallo::Protocolo(
            "literal8 («{n+}»): este canal no lo entiende y no adivina su tamaño".to_owned(),
        ));
    }
    if dentro.is_empty() || !dentro.iter().all(u8::is_ascii_digit) {
        return Ok(0);
    }
    let texto = std::str::from_utf8(dentro)
        .map_err(|_| Fallo::Protocolo("el tamaño del literal no es un número ASCII".to_owned()))?;
    let longitud = texto.parse::<usize>().map_err(|_| {
        Fallo::Protocolo(format!(
            "el literal «{{{texto}}}» declara más bytes de los que caben en un entero"
        ))
    })?;
    if longitud > TOPE_LITERAL {
        return Err(Fallo::Protocolo(format!(
            "el literal pide {longitud} bytes y el tope de este canal es {TOPE_LITERAL}"
        )));
    }
    Ok(longitud)
}

/// Si la respuesta trae una línea de continuación `+`.
fn una_continuacion(respuesta: &[u8]) -> bool {
    respuesta
        .split(|byte| *byte == b'\n')
        .any(|linea| linea.first() == Some(&b'+'))
}

/// La palabra de estado de la línea final (`OK`, `NO`, `BAD`).
fn estado_de_la_linea_final<'a>(respuesta: &'a [u8], etiqueta: &str) -> Option<&'a str> {
    let texto = std::str::from_utf8(respuesta).ok()?;
    texto
        .lines()
        .find(|linea| es_de_etiqueta(linea.as_bytes(), etiqueta))?
        .split_whitespace()
        .nth(1)
}

/// Escribe todos los bytes, en trozos que no pasen del tope del canal.
fn escribir(sesion: &mut dyn SesionTls, bytes: &[u8]) -> Result<(), ErrorTls> {
    for trozo in bytes.chunks(TROZO_MAXIMO) {
        sesion.escribir(trozo)?;
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn una_llave_que_no_es_un_numero_no_es_un_literal() {
        // Un nombre de carpeta o un asunto pueden acabar en llave sin ser un literal.
        assert_eq!(
            literal_de(b"* LIST (\\HasNoChildren) \"/\" \"Notas {}\""),
            Ok(0)
        );
        assert_eq!(literal_de(b"* LIST () \"/\" \"Notas {a}\""), Ok(0));
        assert_eq!(literal_de(b"* 1 FETCH (UID 7 BODY[] {12}"), Ok(12));
    }

    #[test]
    fn un_literal_por_encima_del_tope_se_rechaza_sin_leerlo() {
        // El `{n}` que declara un literal va al final de la línea: detrás vienen sus bytes.
        let grande = format!("* 1 FETCH (BODY[] {{{}}}", TOPE_LITERAL + 1);
        match literal_de(grande.as_bytes()) {
            Err(Fallo::Protocolo(motivo)) => assert!(motivo.contains("tope"), "{motivo}"),
            otro => panic!("un literal de más del tope no se acepta: {otro:?}"),
        }
        // Y un número que no cabe en un entero tampoco desborda: se dice.
        match literal_de(b"* 1 FETCH (BODY[] {18446744073709551616}") {
            Err(Fallo::Protocolo(motivo)) => assert!(motivo.contains("caben"), "{motivo}"),
            otro => panic!("un literal imposible no se acepta: {otro:?}"),
        }
    }

    #[test]
    fn la_etiqueta_se_compara_por_palabra_y_no_por_prefijo() {
        assert!(es_de_etiqueta(b"a1 OK hecha", "a1"));
        assert!(es_de_etiqueta(b"a1 NO", "a1"));
        // `a12` empieza por `a1`, pero no es la etiqueta `a1`.
        assert!(!es_de_etiqueta(b"a12 OK hecha", "a1"));
        assert!(!es_de_etiqueta(b"* 1 OK", "a1"));
    }

    #[test]
    fn una_continuacion_se_ve_aunque_no_sea_la_primera_linea() {
        assert!(una_continuacion(b"+ listo\r\n"));
        assert!(una_continuacion(b"* 1 FETCH\r\n+ mas\r\n"));
        assert!(!una_continuacion(b"* 1 FETCH\r\na1 OK\r\n"));
    }

    #[test]
    fn buscar_el_terminador_no_cuesta_el_cuadrado_de_lo_leido() {
        // Cuatro mebibytes sin un solo `\r\n`, que es el caso que costaba O(n²) porque la búsqueda
        // volvía a empezar en cada trozo. Se cuentan los bytes explorados en vez de mirar el reloj:
        // un reloj haría la prueba dependiente de la máquina.
        let total = 4 * 1024 * 1024;
        let datos = vec![b'x'; total];
        let mut rastreo = RastreoLineas::nuevo();
        let mut leido = 0usize;
        let mut vueltas = 0usize;
        while leido < total {
            leido = (leido + TROZO_MAXIMO).min(total);
            vueltas += 1;
            assert_eq!(rastreo.buscar(datos.get(..leido).unwrap_or_default()), None);
        }
        // El margen es la única vuelta que se repite: el último byte de cada trozo, por si el
        // terminador cae partido entre dos.
        assert!(
            rastreo.explorado() <= leido + vueltas,
            "se han explorado {} bytes para {leido} leídos en {vueltas} vueltas: eso es el cuadrado \
             de lo leído, no una pasada",
            rastreo.explorado()
        );
    }

    #[test]
    fn un_terminador_partido_entre_dos_trozos_no_se_pierde() {
        let mut rastreo = RastreoLineas::nuevo();
        // El primer trozo acaba en el `\r`: el `\n` todavía no ha llegado, así que no hay terminador
        // y no se puede dar por perdido.
        assert_eq!(rastreo.buscar(b"a1 OK\r"), None);
        assert_eq!(rastreo.buscar(b"a1 OK\r\n"), Some(5));
        // Y la línea siguiente se busca detrás del terminador ya gastado, no desde el principio.
        assert_eq!(rastreo.buscar(b"a1 OK\r\notra\r\n"), Some(11));
    }
}
