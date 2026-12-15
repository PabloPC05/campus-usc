//! Los dos adaptadores del motor sobre el canal TLS, con dobles que no cifran nada.
//!
//! **Ninguna prueba de este fichero habla con un servidor real.** Lo que hay al otro lado son tres
//! cosas, y cada una se llama por su nombre:
//!
//! - un **guion en memoria** (`CanalDeGuion`) que entrega los bytes de uno en uno o de siete en
//!   siete, para que el troceado se ejerza a propósito y no por suerte;
//! - un **socket de bucle local** (`CanalDeBucle`, `127.0.0.1` con un puerto efímero): es red de
//!   verdad, pero **no es TLS** —no cifra y no verifica ningún certificado—, y solo habla con la
//!   propia máquina. Sirve para lo único que un guion en memoria no puede probar: que el canal junta
//!   literales y respuestas que llegan partidas por un socket;
//! - una **fábrica bloqueada**, que es la verdad del módulo: no hay biblioteca TLS en este árbol, así
//!   que ningún adaptador puede llegar a `outlook.office365.com` ni a `graph.microsoft.com`.
//!
//! Así que estas pruebas dicen qué hacen los adaptadores con los bytes que les llegan, y no dicen
//! nada de un proveedor, de un tenant ni de un buzón. Que pasen no es «está conectado».

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use campus_mail::codificacion::base64_codificar;
use campus_mail::graph::Grafo;
use campus_mail::http::{ConexionHttp, PedidoHttp, TokenAcceso};
use campus_mail::imap::{CanalImap, Imap, ImapError};
use campus_mail::motor::{ACCION_ENVIAR, AprobacionHumana, MotorCorreo, MotorError};
use campus_transporte::envio::{
    AgendaPropia, AprobacionDeEnvio, DireccionPropia, ErrorEnvio, EstadoEnvio, MensajeDePrueba,
    ModoEnvio, PlanEnvio, despachar, planificar,
};
use campus_transporte::graph_tls::{
    ConexionGraph, EjecutorEnvioGraph, FabricaBloqueada, FabricaSesiones, HOST_GRAPH,
    pedido_de_envio,
};
use campus_transporte::imap_tls::{CanalImapTls, ErrorCanalImap, TOPE_LITERAL};
use campus_transporte::proveedor::{GRAPH_LECTURA, IMAP_LECTURA};
use campus_transporte::tls::{
    Destino, ErrorTls, Negociacion, PoliticaTls, SesionTls, TROZO_MAXIMO, TlsBloqueado,
    TlsSintetico, Version,
};
use campus_transporte::token::{
    Cuenta, ErrorToken, ProveedorBloqueado, ProveedorFijo, ProveedorToken, TokenConcedido,
};
use serde_json::json;

/// El servidor del guion: el dominio reservado `.test`, que no existe ni se resuelve.
const SERVIDOR: &str = "outlook.usc.test";
const CUENTA: &str = "alumno@usc.test";
/// El token marcado, para poder buscarlo en cualquier texto que se imprima.
const MARCA: &str = "TOKEN-QUE-NO-DEBE-SALIR-7f3a";

// ---------------------------------------------------------------------------------------------
// Dobles de la costura: un guion en memoria y un socket de bucle local.
// ---------------------------------------------------------------------------------------------

/// La bandeja de un doble: lo que se le ha escrito, compartido con la prueba.
type Bandeja = Arc<Mutex<Vec<u8>>>;

/// Una sesión de pruebas con lo que la prueba necesita mirar después de usarla.
type ConApuntes = (Box<dyn SesionTls>, Arc<Apuntes>, Bandeja);

/// Los contadores de un doble, para poder afirmar desde la prueba qué hizo el canal.
#[derive(Debug, Default)]
struct Apuntes {
    saludos: AtomicUsize,
    lecturas: AtomicUsize,
    escrituras: AtomicUsize,
    cierres: AtomicUsize,
}

impl Apuntes {
    fn cuantos(contador: &AtomicUsize) -> usize {
        contador.load(Ordering::SeqCst)
    }
}

/// El guion de una sesión de pruebas: los bytes que el canal entregará y lo que se le escriba.
struct CanalDeGuion {
    servidor: String,
    guion: Vec<u8>,
    cursor: usize,
    /// Cuántos bytes entrega como mucho de una vez. Es lo que hace que el troceado sea una prueba y
    /// no una casualidad.
    trozo: usize,
    abierta: bool,
    apuntes: Arc<Apuntes>,
    escrito: Arc<Mutex<Vec<u8>>>,
}

/// Una sesión de pruebas, con los apuntes y la bandeja que la prueba necesita mirar después.
fn sesion_de_guion(
    servidor: &str,
    guion: &str,
    trozo: usize,
    apuntes: Arc<Apuntes>,
    escrito: Bandeja,
) -> Box<dyn SesionTls> {
    Box::new(CanalDeGuion {
        servidor: servidor.to_owned(),
        guion: guion.as_bytes().to_vec(),
        cursor: 0,
        trozo: trozo.max(1),
        abierta: false,
        apuntes,
        escrito,
    })
}

/// Una sesión de guion con sus apuntes y su bandeja, para las pruebas que no necesitan compartirlos.
fn canal_de_guion(servidor: &str, guion: &str, trozo: usize) -> ConApuntes {
    let apuntes = Arc::new(Apuntes::default());
    let escrito = Arc::new(Mutex::new(Vec::new()));
    let sesion = sesion_de_guion(
        servidor,
        guion,
        trozo,
        Arc::clone(&apuntes),
        Arc::clone(&escrito),
    );
    (sesion, apuntes, escrito)
}

/// Lo que se ha escrito por ese canal, como texto.
fn escrito_de(bandeja: &Arc<Mutex<Vec<u8>>>) -> String {
    bandeja
        .lock()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

impl SesionTls for CanalDeGuion {
    fn saludar(
        &mut self,
        destino: &Destino,
        politica: &PoliticaTls,
    ) -> Result<Negociacion, ErrorTls> {
        // El nombre se comprueba como lo haría un canal de verdad: si la prueba pidiera otro
        // servidor, esto falla en vez de entregar el guion como si nada.
        if !destino.host().eq_ignore_ascii_case(&self.servidor) {
            return Err(ErrorTls::NombreNoCoincide {
                esperado: self.servidor.clone(),
            });
        }
        if !politica.version_minima().admite(Version::Tls12) {
            return Err(ErrorTls::VersionInsuficiente {
                negociada: Version::Tls12,
            });
        }
        self.apuntes.saludos.fetch_add(1, Ordering::SeqCst);
        self.cursor = 0;
        self.abierta = true;
        Ok(Negociacion {
            version: Version::Tls12,
            alpn: politica.alpn().map(str::to_owned),
        })
    }

    fn escribir(&mut self, bytes: &[u8]) -> Result<(), ErrorTls> {
        if !self.abierta {
            return Err(ErrorTls::SesionNoAbierta);
        }
        if bytes.len() > TROZO_MAXIMO {
            return Err(ErrorTls::DemasiadoGrande {
                limite: TROZO_MAXIMO,
            });
        }
        self.apuntes.escrituras.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut bandeja) = self.escrito.lock() {
            bandeja.extend_from_slice(bytes);
        }
        Ok(())
    }

    fn leer(&mut self, max: usize) -> Result<Vec<u8>, ErrorTls> {
        if !self.abierta {
            return Err(ErrorTls::SesionNoAbierta);
        }
        if max > TROZO_MAXIMO {
            return Err(ErrorTls::DemasiadoGrande {
                limite: TROZO_MAXIMO,
            });
        }
        self.apuntes.lecturas.fetch_add(1, Ordering::SeqCst);
        let resto = self.guion.get(self.cursor..).unwrap_or_default();
        let cuantos = max.min(self.trozo).min(resto.len());
        let trozo = resto.get(..cuantos).unwrap_or_default().to_vec();
        self.cursor += trozo.len();
        Ok(trozo)
    }

    fn cerrar(&mut self) -> Result<(), ErrorTls> {
        if !self.abierta {
            return Err(ErrorTls::SesionNoAbierta);
        }
        self.apuntes.cierres.fetch_add(1, Ordering::SeqCst);
        self.abierta = false;
        Ok(())
    }
}

/// Un canal de pruebas **sobre TCP de bucle local**.
///
/// No es TLS: no cifra nada, no verifica ningún certificado y solo habla con `127.0.0.1`. Es el
/// doble que hace falta para que el troceado y los literales se ejerzan contra un socket de verdad,
/// que es donde un canal se rompe de una forma que la memoria no reproduce.
struct CanalDeBucle {
    servidor: String,
    flujo: TcpStream,
}

impl CanalDeBucle {
    fn nueva(servidor: &str, direccion: &str) -> Result<Self, ErrorTls> {
        let flujo = TcpStream::connect(direccion).map_err(|fallo| ErrorTls::ConexionRechazada {
            motivo: format!("no se pudo conectar a {direccion}: {fallo}"),
        })?;
        // Un tope de espera para que una prueba rota falle en vez de colgarse para siempre.
        flujo
            .set_read_timeout(Some(Duration::from_secs(10)))
            .map_err(|fallo| ErrorTls::ConexionRechazada {
                motivo: format!("no se pudo poner el tope de espera: {fallo}"),
            })?;
        Ok(Self {
            servidor: servidor.to_owned(),
            flujo,
        })
    }
}

impl SesionTls for CanalDeBucle {
    fn saludar(
        &mut self,
        destino: &Destino,
        politica: &PoliticaTls,
    ) -> Result<Negociacion, ErrorTls> {
        // Lo que aquí no hay es cifrado ni certificado; lo que sí se comprueba es el nombre, igual
        // que en un canal de verdad.
        if !destino.host().eq_ignore_ascii_case(&self.servidor) {
            return Err(ErrorTls::NombreNoCoincide {
                esperado: self.servidor.clone(),
            });
        }
        if !politica.version_minima().admite(Version::Tls12) {
            return Err(ErrorTls::VersionInsuficiente {
                negociada: Version::Tls12,
            });
        }
        Ok(Negociacion {
            version: Version::Tls12,
            alpn: politica.alpn().map(str::to_owned),
        })
    }

    fn escribir(&mut self, bytes: &[u8]) -> Result<(), ErrorTls> {
        if bytes.len() > TROZO_MAXIMO {
            return Err(ErrorTls::DemasiadoGrande {
                limite: TROZO_MAXIMO,
            });
        }
        self.flujo
            .write_all(bytes)
            .and_then(|()| self.flujo.flush())
            .map_err(|fallo| ErrorTls::ConexionRechazada {
                motivo: format!("no se pudo escribir: {fallo}"),
            })
    }

    fn leer(&mut self, max: usize) -> Result<Vec<u8>, ErrorTls> {
        if max > TROZO_MAXIMO {
            return Err(ErrorTls::DemasiadoGrande {
                limite: TROZO_MAXIMO,
            });
        }
        // Una lectura de socket devuelve lo que haya: eso es justo lo que se quiere probar.
        let mut buzon = vec![0u8; max];
        match self.flujo.read(&mut buzon) {
            Ok(0) => Ok(Vec::new()),
            Ok(leidos) => {
                buzon.truncate(leidos);
                Ok(buzon)
            }
            Err(fallo) => Err(ErrorTls::ConexionRechazada {
                motivo: format!("no se pudo leer: {fallo}"),
            }),
        }
    }

    fn cerrar(&mut self) -> Result<(), ErrorTls> {
        self.flujo
            .shutdown(Shutdown::Both)
            .map_err(|fallo| ErrorTls::ConexionRechazada {
                motivo: format!("no se pudo cerrar: {fallo}"),
            })
    }
}

// ---------------------------------------------------------------------------------------------
// Proveedores de token de las pruebas.
// ---------------------------------------------------------------------------------------------

/// Un proveedor de pruebas: contesta lo que se le diga y cuenta cuántas veces se le pidió.
struct ProveedorDePruebas {
    llamadas: AtomicUsize,
    respuesta: Respuesta,
}

/// Lo que contesta el proveedor de pruebas.
enum Respuesta {
    Token {
        valor: &'static str,
        alcances: Vec<&'static str>,
        caduca_en: Option<u64>,
    },
    Fallo(ErrorToken),
}

impl ProveedorDePruebas {
    fn con_token(valor: &'static str, alcances: Vec<&'static str>) -> Self {
        Self {
            llamadas: AtomicUsize::new(0),
            respuesta: Respuesta::Token {
                valor,
                alcances,
                caduca_en: None,
            },
        }
    }

    fn que_falla(fallo: ErrorToken) -> Self {
        Self {
            llamadas: AtomicUsize::new(0),
            respuesta: Respuesta::Fallo(fallo),
        }
    }

    fn llamadas(&self) -> usize {
        self.llamadas.load(Ordering::SeqCst)
    }
}

impl ProveedorToken for ProveedorDePruebas {
    fn token(&self, _cuenta: &Cuenta) -> Result<TokenConcedido, ErrorToken> {
        self.llamadas.fetch_add(1, Ordering::SeqCst);
        match &self.respuesta {
            Respuesta::Token {
                valor,
                alcances,
                caduca_en,
            } => Ok(TokenConcedido::nuevo(
                TokenAcceso::nuevo(*valor),
                *caduca_en,
                alcances.clone(),
            )),
            Respuesta::Fallo(fallo) => Err(fallo.clone()),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Piezas comunes de las pruebas del canal de IMAP.
// ---------------------------------------------------------------------------------------------

fn cuenta() -> Cuenta {
    Cuenta::nueva(CUENTA).expect("la cuenta de las pruebas es una dirección")
}

fn destino_imap() -> Destino {
    Destino::imap(SERVIDOR).expect("el destino de las pruebas es un nombre")
}

/// La respuesta SASL de XOAUTH2 que tiene que salir por el canal.
fn respuesta_xoauth2(token: &str) -> String {
    base64_codificar(format!("user={CUENTA}\x01auth=Bearer {token}\x01\x01").as_bytes())
}

/// Un guion con el login ya contestado, que es lo que hace falta para probar una orden.
fn tras_el_login(resto: &str) -> String {
    format!("a1 OK AUTHENTICATE completado\r\n{resto}")
}

/// Abre un canal de IMAP sobre un guion, con un proveedor de token que concede la lectura.
fn abrir_con_guion(
    guion: &str,
    trozo: usize,
) -> (Result<CanalImapTls, ErrorCanalImap>, Arc<Apuntes>, Bandeja) {
    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    let (sesion, apuntes, escrito) = canal_de_guion(SERVIDOR, guion, trozo);
    let canal = CanalImapTls::abrir(
        sesion,
        destino_imap(),
        PoliticaTls::por_defecto(),
        proveedor,
        cuenta(),
    );
    (canal, apuntes, escrito)
}

// ---------------------------------------------------------------------------------------------
// El canal de IMAP: XOAUTH2, etiquetas, literales y lo que se rechaza.
// ---------------------------------------------------------------------------------------------

#[test]
fn el_login_es_xoauth2_una_vez_y_el_token_no_sale_por_ninguna_parte() {
    let guion = tras_el_login("* OK listo\r\na2 OK NOOP completado\r\n");
    let proveedor = Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    // El mismo proveedor, visto como el trait: así la prueba puede contar sus llamadas.
    let concesor: Arc<dyn ProveedorToken> = proveedor.clone();
    let (sesion, apuntes, escrito) = canal_de_guion(SERVIDOR, &guion, 9);
    let canal = CanalImapTls::abrir(
        sesion,
        destino_imap(),
        PoliticaTls::por_defecto(),
        concesor,
        cuenta(),
    )
    .expect("el canal se abre");

    // 1. Por el canal sale un `AUTHENTICATE XOAUTH2` con la respuesta SASL en base64, una vez.
    let escrito = escrito_de(&escrito);
    let esperada = respuesta_xoauth2(MARCA);
    assert!(
        escrito.starts_with(&format!("a1 AUTHENTICATE XOAUTH2 {esperada}\r\n")),
        "{escrito}"
    );
    assert_eq!(
        escrito.matches("AUTHENTICATE").count(),
        1,
        "una credencial no se manda dos veces: {escrito}"
    );
    assert_eq!(proveedor.llamadas(), 1, "se pide un solo token");
    assert_eq!(Apuntes::cuantos(&apuntes.saludos), 1);
    // El canal no inventa órdenes: ni CAPABILITY ni SELECT. El SELECT lo compone el adaptador.
    assert!(!escrito.contains("CAPABILITY"), "{escrito}");
    assert!(!escrito.contains("SELECT"), "{escrito}");
    // El token en claro no viaja: lo que viaja es su base64, que es la credencial codificada.
    assert!(!escrito.contains(MARCA), "{escrito}");

    // 2. Ni el `Debug` del canal ni la respuesta de una orden enseñan el token.
    let texto = format!("{canal:?}");
    assert!(!texto.contains(MARCA), "{texto}");
    assert!(!texto.contains(&esperada), "{texto}");
    let respuesta = canal.mandar("NOOP").expect("la orden se contesta");
    assert!(
        respuesta.ends_with("a2 OK NOOP completado\r\n"),
        "{respuesta}"
    );
    assert!(!respuesta.contains(MARCA), "{respuesta}");
    assert!(!respuesta.contains(&esperada), "{respuesta}");
}

#[test]
fn el_token_no_aparece_en_el_debug_del_canal_ni_en_el_de_lo_que_lo_contiene() {
    /// Un envoltorio que imprime el canal: si el `Debug` del canal calla, el de arriba también.
    #[derive(Debug)]
    struct ConCanal {
        canal: CanalImapTls,
    }

    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    // La sesión es el doble sintético, que sí apunta lo que se le escribe: después del
    // `AUTHENTICATE`, la credencial XOAUTH2 en base64 está dentro del objeto que el canal guarda.
    let sesion = TlsSintetico::con_guion(SERVIDOR, vec![tras_el_login("a2 OK NOOP\r\n")]);
    let envuelto = ConCanal {
        canal: CanalImapTls::abrir(
            Box::new(sesion),
            destino_imap(),
            PoliticaTls::por_defecto(),
            proveedor,
            cuenta(),
        )
        .expect("el canal se abre"),
    };

    let credencial = respuesta_xoauth2(MARCA);
    for texto in [format!("{:?}", envuelto.canal), format!("{envuelto:?}")] {
        assert!(!texto.contains(MARCA), "el token en claro: {texto}");
        assert!(!texto.contains(&credencial), "la credencial SASL: {texto}");
    }
    // Y el canal sigue sirviendo: el `Debug` no se ha arreglado rompiendo el canal.
    assert_eq!(
        envuelto.canal.mandar("NOOP").as_deref(),
        Ok("a2 OK NOOP\r\n")
    );
}

#[test]
fn el_canal_pone_una_etiqueta_por_orden_y_las_numera() {
    let guion = tras_el_login("a2 OK uno\r\na3 OK dos\r\n");
    let (canal, _, escrito) = abrir_con_guion(&guion, 512);
    let canal = canal.expect("el canal se abre");
    assert_eq!(canal.mandar("NOOP").as_deref(), Ok("a2 OK uno\r\n"));
    assert_eq!(canal.mandar("NOOP").as_deref(), Ok("a3 OK dos\r\n"));
    let escrito = escrito_de(&escrito);
    assert!(escrito.contains("\r\na2 NOOP\r\n"), "{escrito}");
    assert!(escrito.contains("\r\na3 NOOP\r\n"), "{escrito}");
}

#[test]
fn un_literal_grande_que_llega_troceado_se_junta_por_sus_bytes() {
    // Cuarenta kilobytes de cuerpo con saltos de línea dentro (LF, no CRLF: el final de la respuesta
    // es lo único que puede cerrar la lectura). Con trozos de siete bytes, el troceado cae en mitad
    // de las líneas y de los literales, que es donde un lector inocente se rompe.
    let cuerpo: String = (0..40_000)
        .map(|indice| if indice % 97 == 0 { '\n' } else { 'x' })
        .collect();
    let guion = tras_el_login(&format!(
        "* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{cuerpo})\r\na2 OK FETCH completado\r\n",
        cuerpo.len()
    ));
    let (canal, apuntes, _) = abrir_con_guion(&guion, 7);
    let canal = canal.expect("el canal se abre");
    let respuesta = canal
        .mandar("UID FETCH 1 (BODY.PEEK[])")
        .expect("la respuesta llega entera");
    assert!(
        respuesta.ends_with("a2 OK FETCH completado\r\n"),
        "la lectura se corta donde termina la etiqueta"
    );
    let literales = campus_mail::imap::literales(&respuesta);
    assert_eq!(literales.len(), 1, "un solo literal");
    assert_eq!(literales[0].len(), cuerpo.len());
    assert_eq!(literales[0], cuerpo.as_bytes(), "los bytes, sin tocar");
    assert!(
        Apuntes::cuantos(&apuntes.lecturas) > 1,
        "el guion tiene que haber llegado en varios trozos"
    );
}

#[test]
fn dos_literales_en_una_linea_y_un_texto_que_parece_un_literal_dentro() {
    // El primer literal lleva dentro el texto «{4}» seguido de un salto: está **dentro** de sus
    // bytes, no es un literal nuevo. El segundo llega después, en la misma línea.
    let primero = "{4}\r\nAB";
    let segundo = "Subject: hola";
    let guion = tras_el_login(&format!(
        "* 1 FETCH (BODY[TEXT] {{{}}}\r\n{primero} BODY[HEADER] {{{}}}\r\n{segundo})\r\n\
         a2 OK FETCH completado\r\n",
        primero.len(),
        segundo.len()
    ));
    let (canal, _, _) = abrir_con_guion(&guion, 5);
    let canal = canal.expect("el canal se abre");
    let respuesta = canal
        .mandar("UID FETCH 1 (BODY.PEEK[TEXT] BODY.PEEK[HEADER])")
        .expect("la respuesta llega entera");
    assert!(
        respuesta.ends_with("a2 OK FETCH completado\r\n"),
        "{respuesta}"
    );
    let literales = campus_mail::imap::literales(&respuesta);
    assert_eq!(literales.len(), 2, "{literales:?}");
    assert_eq!(literales[0], primero.as_bytes());
    assert_eq!(literales[1], segundo.as_bytes());
}

#[test]
fn una_continuacion_y_una_etiqueta_ajena_no_cierran_la_lectura() {
    // Ni la `+` del servidor ni una línea etiquetada que no es la nuestra terminan la respuesta, y
    // `a20` no es la etiqueta `a2` aunque empiece por ella.
    let guion = tras_el_login(
        "* 1 FETCH (UID 1)\r\n+ manda mas\r\na20 OK de otra orden\r\na9 OK de otra mas\r\n\
         a2 OK la buena\r\n",
    );
    let (canal, _, _) = abrir_con_guion(&guion, 11);
    let canal = canal.expect("el canal se abre");
    let respuesta = canal.mandar("UID FETCH 1").expect("la respuesta llega");
    assert!(respuesta.ends_with("a2 OK la buena\r\n"), "{respuesta}");
    assert!(respuesta.contains("+ manda mas"), "{respuesta}");
    assert!(respuesta.contains("a20 OK"), "{respuesta}");
    assert!(respuesta.contains("a9 OK"), "{respuesta}");
}

#[test]
fn un_literal_por_encima_del_tope_es_un_error_y_no_una_lectura_a_ciegas() {
    // El servidor declara más de lo que el canal acepta: se dice antes de juntar un solo byte.
    let guion = tras_el_login(&format!("* 1 FETCH (BODY[] {{{}}}\r\n", TOPE_LITERAL + 1));
    let (canal, _, _) = abrir_con_guion(&guion, 512);
    let canal = canal.expect("el canal se abre");
    let error = canal
        .mandar("UID FETCH 1 (BODY.PEEK[])")
        .expect_err("un literal de más del tope no se lee");
    assert!(matches!(error, ImapError::Protocolo(_)), "{error:?}");
    assert!(error.to_string().contains("tope"), "{error}");

    // Y un tamaño que no cabe en un entero tampoco desborda: se dice.
    let guion = tras_el_login("* 1 FETCH (BODY[] {18446744073709551616}\r\n");
    let (canal, _, _) = abrir_con_guion(&guion, 512);
    let canal = canal.expect("el canal se abre");
    let error = canal
        .mandar("UID FETCH 1 (BODY.PEEK[])")
        .expect_err("un literal imposible no se lee");
    assert!(matches!(error, ImapError::Protocolo(_)), "{error:?}");
    assert!(error.to_string().contains("caben"), "{error}");
}

#[test]
fn una_respuesta_que_no_se_entiende_rompe_el_canal_y_la_siguiente_orden_no_lo_usa() {
    // La orden 1 contesta con un literal8 (`{5+}`), que este canal no sabe medir y no adivina. Al
    // fallar a mitad, lo leído se tira y el resto de la respuesta se queda en el flujo: si el canal
    // no se marca como roto, la orden 2 empieza a leer por donde quedó la 1, junta dos respuestas y
    // el `NO` del servidor viaja dentro de un `Ok`.
    let guion = tras_el_login(
        "* 1 FETCH (BODY[] {5+}\r\na2 NO no sigas\r\na2 OK la de la segunda orden\r\n",
    );
    let (canal, apuntes, escrito) = abrir_con_guion(&guion, 7);
    let canal = canal.expect("el canal se abre");
    let primera = canal
        .mandar("UID FETCH 1 (BODY.PEEK[])")
        .expect_err("un literal8 no se lee");
    assert!(matches!(primera, ImapError::Protocolo(_)), "{primera:?}");
    // Y la sesión se cierra en el mismo instante: no queda abierta una conexión que ya no se usa.
    assert_eq!(
        Apuntes::cuantos(&apuntes.cierres),
        1,
        "la sesión se cierra al romperse el canal"
    );

    let escrituras = Apuntes::cuantos(&apuntes.escrituras);
    let lecturas = Apuntes::cuantos(&apuntes.lecturas);
    let escrito_antes = escrito_de(&escrito);
    let segunda = canal
        .mandar("NOOP")
        .expect_err("un canal roto no manda nada");
    assert!(matches!(segunda, ImapError::Canal(_)), "{segunda:?}");
    assert!(segunda.to_string().contains("roto"), "{segunda}");
    // Ni un byte de la respuesta a medias llega a la orden 2, y por el canal no sale nada más.
    assert!(
        !segunda.to_string().contains("no sigas"),
        "el error repite lo que llegó: {segunda}"
    );
    assert_eq!(
        Apuntes::cuantos(&apuntes.escrituras),
        escrituras,
        "no se escribe nada más"
    );
    assert_eq!(
        Apuntes::cuantos(&apuntes.lecturas),
        lecturas,
        "ni se lee nada más: los bytes de la orden 1 no se gastan aquí"
    );
    assert_eq!(
        escrito_de(&escrito),
        escrito_antes,
        "ni un byte nuevo por el canal"
    );
}

#[test]
fn una_orden_con_salto_de_linea_no_se_manda() {
    let guion = tras_el_login("a2 OK NOOP completado\r\n");
    let (canal, _, escrito) = abrir_con_guion(&guion, 512);
    let canal = canal.expect("el canal se abre");
    let antes = escrito_de(&escrito);
    for orden in ["NOOP\r\na3 DELETE INBOX", "NOOP\nA3 DELETE INBOX", "   "] {
        let error = canal.mandar(orden).expect_err("una orden así no se manda");
        assert!(matches!(error, ImapError::Protocolo(_)), "{error:?}");
    }
    assert_eq!(
        escrito_de(&escrito),
        antes,
        "nada de eso ha llegado al canal"
    );
}

#[test]
fn la_autenticacion_fallida_se_dice_y_no_se_reintenta() {
    let proveedor = Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    // El mismo proveedor, visto como el trait: así la prueba puede contar sus llamadas.
    let concesor: Arc<dyn ProveedorToken> = proveedor.clone();
    let (sesion, apuntes, escrito) = canal_de_guion(
        SERVIDOR,
        "a1 NO [AUTHENTICATIONFAILED] credencial rechazada\r\n",
        13,
    );
    let error = CanalImapTls::abrir(
        sesion,
        destino_imap(),
        PoliticaTls::por_defecto(),
        concesor,
        cuenta(),
    )
    .expect_err("un rechazo no es un canal");
    assert!(
        matches!(error, ErrorCanalImap::Autenticacion { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("NO"), "{error}");
    // Del rechazo no se copia el texto del servidor: puede devolver lo que le llegó, y lo que le
    // llegó es la credencial.
    let texto = error.to_string();
    assert!(!texto.contains(MARCA), "{texto}");
    assert!(!texto.contains(&respuesta_xoauth2(MARCA)), "{texto}");
    // Y no se reintenta: una sola credencial, un solo token, y el canal cerrado.
    assert_eq!(
        escrito_de(&escrito).matches("AUTHENTICATE").count(),
        1,
        "no se reintenta la autenticación"
    );
    assert_eq!(proveedor.llamadas(), 1, "ni se pide un segundo token");
    assert_eq!(
        Apuntes::cuantos(&apuntes.cierres),
        1,
        "la sesión se cierra al fallar"
    );
}

#[test]
fn si_el_servidor_pide_la_credencial_en_dos_pasos_no_se_manda_otra_vez() {
    // El servidor contesta con una continuación `+`: eso es «mándame la respuesta SASL ahora», y
    // aquí ya se mandó. Repetirla es lo que no se hace.
    let (sesion, apuntes, escrito) =
        canal_de_guion(SERVIDOR, "+ esperando credencial\r\na1 OK\r\n", 9);
    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    let error = CanalImapTls::abrir(
        sesion,
        destino_imap(),
        PoliticaTls::por_defecto(),
        proveedor,
        cuenta(),
    )
    .expect_err("un segundo paso no se sigue");
    assert!(
        matches!(error, ErrorCanalImap::Autenticacion { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("segundo paso"), "{error}");
    let escrito = escrito_de(&escrito);
    assert_eq!(escrito.matches("AUTHENTICATE").count(), 1, "{escrito}");
    assert_eq!(
        escrito.matches(&respuesta_xoauth2(MARCA)).count(),
        1,
        "{escrito}"
    );
    assert_eq!(Apuntes::cuantos(&apuntes.cierres), 1);
}

#[test]
fn sin_token_no_se_abre_la_sesion_y_se_propaga_el_error_del_proveedor() {
    // Los tres casos que el contrato nombra, más el alcance que falta y el bloqueo: ninguno abre el
    // canal.
    let casos: Vec<(Arc<dyn ProveedorToken>, &str)> = vec![
        (
            Arc::new(ProveedorDePruebas::que_falla(ErrorToken::SinSesion)),
            "no hay una sesión",
        ),
        (
            Arc::new(ProveedorDePruebas::que_falla(ErrorToken::Caducado)),
            "caducado",
        ),
        (
            Arc::new(ProveedorDePruebas::que_falla(
                ErrorToken::SinConsentimiento {
                    detalle: "el tenant no lo dio".to_owned(),
                },
            )),
            "consentido",
        ),
        (
            Arc::new(ProveedorDePruebas::con_token(MARCA, Vec::new())),
            "alcance",
        ),
        (
            Arc::new(ProveedorBloqueado::nuevo(
                "la sesión de #45 no está en el árbol",
            )),
            "bloqueado",
        ),
        (
            Arc::new(ProveedorFijo::nuevo(MARCA, vec![IMAP_LECTURA]).caduca_en(0)),
            "caducado",
        ),
    ];
    for (proveedor, esperado) in casos {
        let (sesion, apuntes, escrito) = canal_de_guion(SERVIDOR, "* OK listo\r\n", 8);
        let error = CanalImapTls::abrir(
            sesion,
            destino_imap(),
            PoliticaTls::por_defecto(),
            proveedor,
            cuenta(),
        )
        .expect_err("sin token no hay canal");
        assert!(matches!(error, ErrorCanalImap::Token(_)), "{error:?}");
        assert!(
            error.to_string().contains(esperado),
            "«{esperado}»: {error}"
        );
        assert_eq!(
            Apuntes::cuantos(&apuntes.saludos),
            0,
            "sin token no se saluda siquiera"
        );
        assert!(
            escrito_de(&escrito).is_empty(),
            "y no se escribe nada por el canal"
        );
    }
}

#[test]
fn un_token_solo_de_graph_no_abre_el_canal_de_imap() {
    // `Mail.Read` no es `IMAP.AccessAsUser.All`: son otras cadenas y otro protocolo. Con la puerta
    // mirando «cubre la lectura» de cualquiera de las dos vías, este token pasaba y el canal mandaba
    // el XOAUTH2 al servidor de IMAP, que lo rechazaba: un intento de autenticación fallido —rastro
    // de auditoría— y una sesión abierta para nada.
    let (sesion, apuntes, escrito) = canal_de_guion(SERVIDOR, "* OK listo\r\n", 8);
    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![GRAPH_LECTURA]));
    let error = CanalImapTls::abrir(
        sesion,
        destino_imap(),
        PoliticaTls::por_defecto(),
        proveedor,
        cuenta(),
    )
    .expect_err("un token de Graph no abre el canal de IMAP");
    // El error es de alcance, y dice cuál falta; no es un error del canal TLS ni una autenticación
    // rechazada por el servidor.
    match &error {
        ErrorCanalImap::Token(ErrorToken::SinAlcance { alcance }) => {
            assert_eq!(*alcance, IMAP_LECTURA);
        }
        otro => panic!("tendría que ser un alcance que falta, no {otro:?}"),
    }
    assert!(error.to_string().contains(IMAP_LECTURA), "{error}");
    // Y no se ha tocado el canal: ni saludo, ni un byte escrito.
    assert_eq!(
        Apuntes::cuantos(&apuntes.saludos),
        0,
        "sin alcance no se saluda siquiera"
    );
    assert!(
        escrito_de(&escrito).is_empty(),
        "y no se manda el XOAUTH2 al servidor"
    );
}

/// Una sesión de pruebas que saluda bien y falla al escribir o al leer.
///
/// Sirve para lo único que un guion correcto no puede probar: que un fallo a mitad de la apertura no
/// deje la sesión abierta. Cuenta los cierres como los demás dobles.
struct CanalQueFalla {
    apuntes: Arc<Apuntes>,
    /// Si falla al leer en vez de al escribir: son los dos caminos que salían con `?`.
    falla_leyendo: bool,
}

impl SesionTls for CanalQueFalla {
    fn saludar(
        &mut self,
        _destino: &Destino,
        _politica: &PoliticaTls,
    ) -> Result<Negociacion, ErrorTls> {
        self.apuntes.saludos.fetch_add(1, Ordering::SeqCst);
        Ok(Negociacion {
            version: Version::Tls12,
            alpn: None,
        })
    }

    fn escribir(&mut self, bytes: &[u8]) -> Result<(), ErrorTls> {
        self.apuntes.escrituras.fetch_add(1, Ordering::SeqCst);
        if self.falla_leyendo {
            return Ok(());
        }
        Err(ErrorTls::ConexionRechazada {
            motivo: format!("el canal no traga {} bytes", bytes.len()),
        })
    }

    fn leer(&mut self, _max: usize) -> Result<Vec<u8>, ErrorTls> {
        self.apuntes.lecturas.fetch_add(1, Ordering::SeqCst);
        Err(ErrorTls::ConexionRechazada {
            motivo: "la lectura se ha cortado".to_owned(),
        })
    }

    fn cerrar(&mut self) -> Result<(), ErrorTls> {
        self.apuntes.cierres.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn si_falla_el_envio_o_la_lectura_la_sesion_queda_cerrada() {
    // Los dos caminos salían con `?` dejando viva la sesión TLS que se acababa de saludar. Un recurso
    // abierto y un rastro de conexión que nadie pidió.
    for falla_leyendo in [false, true] {
        let apuntes = Arc::new(Apuntes::default());
        let sesion: Box<dyn SesionTls> = Box::new(CanalQueFalla {
            apuntes: Arc::clone(&apuntes),
            falla_leyendo,
        });
        let proveedor: Arc<dyn ProveedorToken> =
            Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
        let error = CanalImapTls::abrir(
            sesion,
            destino_imap(),
            PoliticaTls::por_defecto(),
            proveedor,
            cuenta(),
        )
        .expect_err("sin escribir o sin leer no hay canal");
        assert!(matches!(error, ErrorCanalImap::Tls(_)), "{error:?}");
        assert_eq!(
            Apuntes::cuantos(&apuntes.saludos),
            1,
            "se llegó a saludar: la sesión estaba abierta"
        );
        assert_eq!(
            Apuntes::cuantos(&apuntes.cierres),
            1,
            "y se cierra, falle al escribir ({falla_leyendo}) o al leer"
        );
    }
}

#[test]
fn un_destino_que_no_es_el_993_no_abre_canal() {
    let (sesion, apuntes, _) = canal_de_guion(SERVIDOR, "* OK listo\r\n", 8);
    let graph = Destino::graph(HOST_GRAPH).expect("el destino de Graph es un nombre");
    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    let error = CanalImapTls::abrir(
        sesion,
        graph,
        PoliticaTls::por_defecto(),
        proveedor,
        cuenta(),
    )
    .expect_err("el 443 no es IMAP");
    assert_eq!(error, ErrorCanalImap::PuertoNoEsImap { puerto: 443 });
    assert_eq!(Apuntes::cuantos(&apuntes.saludos), 0);
}

#[test]
fn el_canal_puede_llevar_el_adjunto_mas_grande_del_contrato() {
    // El tope del literal tiene que dar para el adjunto más grande que el contrato admite, que viaja
    // en base64 (cuatro tercios) dentro del mensaje. Si no diera, un mensaje válido no se podría
    // leer y el tope estaría mal puesto.
    let en_base64 = campus_mail::contrato::LIMITES.adjunto_bytes / 3 * 4;
    assert!(
        TOPE_LITERAL > en_base64 + 64 * 1024,
        "el tope del literal ({TOPE_LITERAL}) tiene que pasar de los {en_base64} bytes del adjunto \
         más grande en base64"
    );
    // Y el tope de la respuesta entera es mayor que el del literal: una respuesta puede traer varios.
    const {
        assert!(campus_transporte::imap_tls::TOPE_RESPUESTA > TOPE_LITERAL);
    }
}

// ---------------------------------------------------------------------------------------------
// El motor de IMAP por el canal, con un servidor de bucle local.
// ---------------------------------------------------------------------------------------------

/// Un servidor IMAP de bucle local: habla el protocolo por un socket de verdad.
///
/// Es un servidor de pruebas: escucha en `127.0.0.1` con un puerto efímero, no tiene TLS y se cree
/// la autenticación que le llegue. Las respuestas están escritas a mano.
struct ServidorImap {
    direccion: String,
    ordenes: Arc<Mutex<Vec<String>>>,
}

impl ServidorImap {
    fn levantar<F>(manejador: F) -> Self
    where
        F: Fn(&str, &str) -> String + Send + 'static,
    {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("se puede escuchar en bucle local");
        let direccion = escucha
            .local_addr()
            .expect("la escucha tiene dirección")
            .to_string();
        let ordenes = Arc::new(Mutex::new(Vec::new()));
        let registro = Arc::clone(&ordenes);
        std::thread::spawn(move || {
            for flujo in escucha.incoming().flatten() {
                let Ok(clon) = flujo.try_clone() else {
                    continue;
                };
                let mut lector = BufReader::new(clon);
                let mut escritor = flujo;
                if escritor.write_all(b"* OK sintetico listo\r\n").is_err() {
                    continue;
                }
                let mut linea = String::new();
                while lector.read_line(&mut linea).unwrap_or(0) > 0 {
                    let orden = linea.trim_end().to_owned();
                    linea.clear();
                    if let Ok(mut registro) = registro.lock() {
                        registro.push(orden.clone());
                    }
                    let (etiqueta, cuerpo) = orden
                        .split_once(' ')
                        .map_or((orden.as_str(), ""), |(antes, despues)| (antes, despues));
                    let respuesta = manejador(etiqueta, cuerpo);
                    if escritor.write_all(respuesta.as_bytes()).is_err() {
                        break;
                    }
                    let _ = escritor.flush();
                }
            }
        });
        Self { direccion, ordenes }
    }

    fn ordenes(&self) -> Vec<String> {
        self.ordenes
            .lock()
            .map(|ordenes| ordenes.clone())
            .unwrap_or_default()
    }
}

/// El mensaje de las pruebas: multipart con un PDF y una firma, el mismo MIME que ya se prueba en
/// `campus-mail`, para que lo que se lea aquí sea lo de allí y no otro invento.
fn mensaje_con_adjunto() -> String {
    concat!(
        "From: Coordinación <coordinacion@usc.test>\r\n",
        "To: alumno@usc.test\r\n",
        "Subject: =?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?=\r\n",
        "Date: Tue, 3 Feb 2026 09:15:00 +0100\r\n",
        "Message-ID: <4f2a9c1e77@usc.test>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"corte\"\r\n",
        "\r\n",
        "--corte\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "Adjunto el acta.\r\n",
        "Firma con enlace: https://usc.test/x?wstoken=secreto123\r\n",
        "--corte\r\n",
        "Content-Type: application/pdf; name=\"acta-2026-02-03.pdf\"\r\n",
        "Content-Disposition: attachment; filename=\"acta-2026-02-03.pdf\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "JVBERi0xLjQgZXNpbnRldGljbw==\r\n",
        "--corte\r\n",
        "Content-Type: image/png; name=\"firma.png\"\r\n",
        "Content-Disposition: inline; filename=\"firma.png\"\r\n",
        "Content-ID: <firma@usc.test>\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "iVBORw0KGgo=\r\n",
        "--corte--\r\n"
    )
    .to_owned()
}

const CABECERAS_ACTA: &str = concat!(
    "From: Coordinación <coordinacion@usc.test>\r\n",
    "To: alumno@usc.test\r\n",
    "Subject: =?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?=\r\n",
    "Date: Tue, 3 Feb 2026 09:15:00 +0100\r\n",
    "Message-ID: <4f2a9c1e77@usc.test>\r\n"
);

const CABECERAS_RECORDATORIO: &str = concat!(
    "From: avisos@usc.test\r\n",
    "To: alumno@usc.test\r\n",
    "Subject: Recordatorio: acta pendiente\r\n",
    "Date: Mon, 2 Feb 2026 18:40:00 +0100\r\n",
    "Message-ID: <1c8d0f73aa@usc.test>\r\n",
    "References: <4f2a9c1e77@usc.test>\r\n"
);

/// Un servidor IMAP con el guion del motor: `LIST`, `SELECT`, `UID SEARCH`, `UID FETCH` con
/// `BODY.PEEK` y el mensaje entero en un literal.
fn servidor_imap() -> ServidorImap {
    let acta = mensaje_con_adjunto();
    ServidorImap::levantar(move |etiqueta, orden| {
        if orden.starts_with("AUTHENTICATE XOAUTH2 ") {
            return format!("{etiqueta} OK AUTHENTICATE completado\r\n");
        }
        if orden.starts_with("LIST") {
            return concat!(
                "* LIST (\\HasNoChildren \\Inbox) \"/\" \"INBOX\"\r\n",
                "* LIST (\\HasNoChildren \\Sent) \"/\" \"Enviados\"\r\n",
                "* LIST (\\HasNoChildren) \"/\" \"Notas/2026\"\r\n"
            )
            .to_owned()
                + &format!("{etiqueta} OK LIST completado\r\n");
        }
        if orden.starts_with("SELECT") {
            return format!("* 2 EXISTS\r\n{etiqueta} OK [READ-WRITE] SELECT completado\r\n");
        }
        if orden.starts_with("UID SEARCH") {
            return format!("* SEARCH 1 2\r\n{etiqueta} OK SEARCH completado\r\n");
        }
        if orden.contains("BODY.PEEK[]") {
            return format!(
                "* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n{acta})\r\n\
                 {etiqueta} OK FETCH completado\r\n",
                acta.len()
            );
        }
        if orden.starts_with("UID FETCH 1,2 ") {
            return format!(
                "* 1 FETCH (UID 1 FLAGS () BODY[HEADER.FIELDS (FROM TO SUBJECT DATE MESSAGE-ID \
                 REFERENCES)] {{{}}}\r\n{CABECERAS_ACTA})\r\n\
                 * 2 FETCH (UID 2 FLAGS (\\Seen) BODY[HEADER.FIELDS (FROM TO SUBJECT DATE \
                 MESSAGE-ID REFERENCES)] {{{}}}\r\n{CABECERAS_RECORDATORIO})\r\n\
                 {etiqueta} OK FETCH completado\r\n",
                CABECERAS_ACTA.len(),
                CABECERAS_RECORDATORIO.len()
            );
        }
        if let Some(resto) = orden.strip_prefix("UID FETCH ") {
            let (uid, cabeceras, leido) = if resto.starts_with('1') {
                ("1", CABECERAS_ACTA, "")
            } else {
                ("2", CABECERAS_RECORDATORIO, "\\Seen")
            };
            return format!(
                "* 1 FETCH (UID {uid} FLAGS ({leido}) BODY[HEADER.FIELDS (FROM TO SUBJECT DATE \
                 MESSAGE-ID REFERENCES)] {{{}}}\r\n{cabeceras})\r\n\
                 {etiqueta} OK FETCH completado\r\n",
                cabeceras.len()
            );
        }
        format!("{etiqueta} BAD no entiendo «{orden}»\r\n")
    })
}

/// Un adaptador de IMAP cuyo canal va por un socket de bucle local de verdad.
fn imap_sobre_bucle(servidor: &ServidorImap) -> Imap<CanalImapTls> {
    let sesion = CanalDeBucle::nueva(SERVIDOR, &servidor.direccion)
        .expect("se puede conectar a un servidor de bucle local");
    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    let canal = CanalImapTls::abrir(
        Box::new(sesion),
        destino_imap(),
        PoliticaTls::por_defecto(),
        proveedor,
        cuenta(),
    )
    .expect("el canal se abre contra el bucle local");
    Imap::nuevo(canal, CUENTA)
}

#[test]
fn el_motor_pagina_por_uid_busca_lee_saneado_y_baja_el_adjunto() {
    let servidor = servidor_imap();
    let imap = imap_sobre_bucle(&servidor);

    // Carpetas, con su alias de uso especial.
    let carpetas = imap.carpetas(CUENTA).expect("las carpetas");
    let lista = carpetas["carpetas"].as_array().expect("una lista");
    assert_eq!(lista.len(), 3);
    assert_eq!(lista[0]["alias"], json!("entrada"));
    assert_eq!(lista[2]["nombre"], json!("Notas/2026"));

    // Paginación por UID: `limite` de uno y el cursor es el último UID visto, no un número de
    // mensaje.
    let primera = imap
        .buscar(&json!({"cuenta": CUENTA, "carpeta": "entrada", "texto": "acta", "limite": 1}))
        .expect("la primera página");
    assert_eq!(primera["mensajes"].as_array().expect("lista").len(), 1);
    assert_eq!(primera["siguiente_pagina"], json!("i:1"));
    assert_eq!(
        primera["mensajes"][0]["asunto"],
        json!("Acta de la reunión"),
        "la palabra codificada se decodifica"
    );
    let segunda = imap
        .buscar(&json!({
            "cuenta": CUENTA,
            "carpeta": "entrada",
            "texto": "acta",
            "limite": 1,
            "pagina": "i:1",
        }))
        .expect("la segunda página");
    assert_eq!(segunda["mensajes"][0]["id"], json!("i:2:SU5CT1g"));
    assert_eq!(segunda["siguiente_pagina"], serde_json::Value::Null);

    // Lectura saneada, con el token de la URL redactado.
    let lectura = imap
        .leer(&json!({"id": "i:1:SU5CT1g"}))
        .expect("la lectura");
    assert_eq!(
        campus_mail::contrato::validar_respuesta(campus_mail::contrato::Operacion::Leer, &lectura),
        Ok(()),
        "la lectura cumple el contrato"
    );
    assert_eq!(lectura["content_is_untrusted"], json!(true));
    let texto = lectura["texto"].as_str().expect("texto");
    assert!(texto.contains("Adjunto el acta."), "{texto}");
    assert!(!texto.contains("secreto123"), "la URL se redacta: {texto}");
    let adjuntos = lectura["adjuntos"].as_array().expect("adjuntos");
    assert_eq!(adjuntos.len(), 2, "el PDF y la firma");
    assert_eq!(adjuntos[1]["incrustado"], json!(true));

    // El adjunto, con sus bytes y dentro del tope del contrato.
    let adjunto = imap
        .adjunto(&json!({"id": "i:1:SU5CT1g", "indice": adjuntos[0]["indice"].clone()}))
        .expect("el adjunto");
    assert_eq!(adjunto["nombre"], json!("acta-2026-02-03.pdf"));
    assert_eq!(adjunto["bytes"], json!(19));
    assert_eq!(adjunto["contenido"], json!("JVBERi0xLjQgZXNpbnRldGljbw=="));
    assert!(
        adjunto["bytes"].as_u64().unwrap_or_default()
            < campus_mail::contrato::LIMITES.adjunto_bytes as u64,
        "el tope del contrato se respeta"
    );

    // Y lo que viajó, que es lo que de verdad se quiere comprobar de un canal: la etiqueta la puso
    // el canal, y ninguna orden pidió un cuerpo sin `PEEK` (marcaría el mensaje como leído).
    let ordenes = servidor.ordenes();
    assert!(
        ordenes
            .iter()
            .any(|orden| orden.starts_with("a1 AUTHENTICATE XOAUTH2 ")),
        "{ordenes:?}"
    );
    assert!(
        ordenes
            .iter()
            .any(|orden| orden.contains("UID FETCH 1 (UID FLAGS BODY.PEEK[HEADER.FIELDS")),
        "{ordenes:?}"
    );
    for orden in &ordenes {
        if orden.contains("BODY") {
            assert!(
                orden.contains("BODY.PEEK"),
                "una orden sin PEEK marcaría el mensaje como leído: {orden}"
            );
        }
    }
}
// ---------------------------------------------------------------------------------------------
// El canal de Graph: la fábrica, el HTTP y los estados.
// ---------------------------------------------------------------------------------------------

/// Una fábrica de sesiones de prueba: devuelve un guion por petición y apunta lo que se escribe.
#[derive(Clone)]
struct FabricaDeGuion(Arc<Compartido>);

struct Compartido {
    aperturas: AtomicUsize,
    guiones: Vec<String>,
    trozo: usize,
    apuntes: Arc<Apuntes>,
    escrito: Arc<Mutex<Vec<u8>>>,
}

impl FabricaDeGuion {
    fn nueva(guiones: &[String]) -> Self {
        Self(Arc::new(Compartido {
            aperturas: AtomicUsize::new(0),
            guiones: guiones.to_vec(),
            trozo: 13,
            apuntes: Arc::new(Apuntes::default()),
            escrito: Arc::new(Mutex::new(Vec::new())),
        }))
    }

    fn aperturas(&self) -> usize {
        self.0.aperturas.load(Ordering::SeqCst)
    }

    fn escrito(&self) -> String {
        escrito_de(&self.0.escrito)
    }

    fn cierres(&self) -> usize {
        Apuntes::cuantos(&self.0.apuntes.cierres)
    }
}

impl FabricaSesiones for FabricaDeGuion {
    fn abrir(&self, destino: &Destino) -> Result<Box<dyn SesionTls>, ErrorTls> {
        // El destino lo fija la conexión, no la fábrica: si no es Graph por el 443, esto lo dice.
        assert_eq!(destino.host(), HOST_GRAPH);
        assert_eq!(destino.puerto(), 443);
        let indice = self.0.aperturas.fetch_add(1, Ordering::SeqCst);
        let guion = self.0.guiones.get(indice).ok_or(ErrorTls::NoImplementado(
            "el guion de la prueba no tiene más respuestas",
        ))?;
        Ok(sesion_de_guion(
            HOST_GRAPH,
            guion,
            self.0.trozo,
            Arc::clone(&self.0.apuntes),
            Arc::clone(&self.0.escrito),
        ))
    }
}

/// Una respuesta HTTP con su `Content-Length`, como la manda un servidor.
fn respuesta_http(estado: u16, cabeceras: &[(&str, &str)], cuerpo: &str) -> String {
    let mut salida = format!("HTTP/1.1 {estado} X\r\n");
    for (nombre, valor) in cabeceras {
        let _ = write!(salida, "{nombre}: {valor}\r\n");
    }
    let _ = write!(
        salida,
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        cuerpo.len()
    );
    salida.push_str(cuerpo);
    salida
}

/// Un 200 con un JSON.
fn json_200(cuerpo: &serde_json::Value) -> String {
    respuesta_http(
        200,
        &[("Content-Type", "application/json")],
        &cuerpo.to_string(),
    )
}

/// Un adaptador de Graph sobre la conexión de este crate, apuntando a la base real.
fn grafo_sobre(fabrica: &FabricaDeGuion) -> Grafo<ConexionGraph<FabricaDeGuion>> {
    let conexion = ConexionGraph::nueva(fabrica.clone()).expect("la conexión se construye");
    Grafo::nuevo(
        conexion,
        format!("https://{HOST_GRAPH}/v1.0"),
        TokenAcceso::nuevo(MARCA),
        CUENTA,
    )
}

fn mensaje_graph(id: &str, asunto: &str) -> serde_json::Value {
    json!({
        "id": id,
        "subject": asunto,
        "from": {"emailAddress": {"name": "Coordinación", "address": "coordinacion@usc.test"}},
        "toRecipients": [{"emailAddress": {"address": CUENTA}}],
        "receivedDateTime": "2026-02-03T08:15:00Z",
        "bodyPreview": "Adjunto el acta.",
        "isRead": false,
        "conversationId": "conv-acta",
        "attachments": [
            {"id": "a1", "name": "acta-2026-02-03.pdf", "contentType": "application/pdf", "size": 19, "isInline": false}
        ]
    })
}

#[test]
fn las_carpetas_y_la_paginacion_van_por_el_cable() {
    let skiptoken = format!("https://{HOST_GRAPH}/v1.0/me/messages?$skiptoken=pagina-2");
    let fabrica = FabricaDeGuion::nueva(&[
        json_200(&json!({"value": [
            {"displayName": "Bandeja de entrada", "wellKnownName": "inbox", "unreadItemCount": 3},
            {"displayName": "Elementos enviados", "wellKnownName": "sentitems", "unreadItemCount": 0}
        ]})),
        json_200(&json!({
            "value": [mensaje_graph("AAMk1", "Acta de la reunión")],
            "@odata.nextLink": skiptoken,
        })),
        json_200(&json!({"value": [mensaje_graph("AAMk2", "Recordatorio: acta pendiente")]})),
    ]);
    let grafo = grafo_sobre(&fabrica);

    let carpetas = grafo.carpetas(CUENTA).expect("las carpetas");
    let lista = carpetas["carpetas"].as_array().expect("lista");
    assert_eq!(lista.len(), 2);
    assert_eq!(lista[0]["alias"], json!("entrada"));
    assert_eq!(lista[0]["mensajes_sin_leer"], json!(3));

    let primera = grafo
        .buscar(&json!({"cuenta": CUENTA, "carpeta": "entrada", "texto": "acta", "limite": 1}))
        .expect("la primera página");
    assert_eq!(primera["mensajes"].as_array().expect("lista").len(), 1);
    assert_eq!(
        primera["siguiente_pagina"],
        json!(format!("g:{skiptoken}")),
        "el enlace de la página siguiente se devuelve tal cual"
    );
    let segunda = grafo
        .buscar(&json!({
            "cuenta": CUENTA,
            "carpeta": "entrada",
            "texto": "acta",
            "limite": 1,
            "pagina": format!("g:{skiptoken}"),
        }))
        .expect("la segunda página");
    assert_eq!(segunda["mensajes"][0]["id"], json!("AAMk2"));
    assert_eq!(segunda["siguiente_pagina"], serde_json::Value::Null);

    // El cable: línea de pedido, `Host` y la `Authorization` del pedido; sin cuerpo no hay
    // `Content-Length`.
    let escrito = fabrica.escrito();
    assert!(
        escrito.contains("GET /v1.0/me/mailFolders?$top=40 HTTP/1.1\r\n"),
        "{escrito}"
    );
    assert!(
        escrito.contains(&format!("Authorization: Bearer {MARCA}\r\n")),
        "{escrito}"
    );
    assert!(
        escrito.contains(&format!("Host: {HOST_GRAPH}\r\n")),
        "{escrito}"
    );
    assert!(escrito.contains("Connection: close\r\n"), "{escrito}");
    let primera_peticion = escrito.split("\r\n\r\n").next().unwrap_or_default();
    assert!(
        !primera_peticion.contains("Content-Length"),
        "un GET sin cuerpo no declara longitud: {primera_peticion}"
    );
    // Una sesión por petición, y las tres cerradas.
    assert_eq!(fabrica.aperturas(), 3);
    assert_eq!(fabrica.cierres(), 3);
}

#[test]
fn la_busqueda_lleva_su_filtro_codificado_en_la_ruta() {
    let fabrica = FabricaDeGuion::nueva(&[json_200(&json!({"value": []}))]);
    let grafo = grafo_sobre(&fabrica);
    let respuesta = grafo
        .buscar(&json!({"cuenta": CUENTA, "carpeta": "entrada", "texto": "acta", "leido": 0}))
        .expect("la búsqueda");
    assert_eq!(respuesta["mensajes"], json!([]));
    let escrito = fabrica.escrito();
    assert!(
        escrito.contains("/v1.0/me/mailFolders/inbox/messages?"),
        "{escrito}"
    );
    assert!(
        escrito.contains("$filter=isRead%20eq%20false"),
        "un `$filter` con espacios y comillas no puede ir crudo: {escrito}"
    );
    // La línea de pedido tiene tres palabras: método, ruta y versión. Si la ruta llevara un espacio
    // crudo, habría más.
    let linea = escrito.split("\r\n").next().unwrap_or_default();
    assert_eq!(
        linea.split(' ').count(),
        3,
        "la línea de pedido no lleva espacios de más: {linea}"
    );
}

#[test]
fn leer_sanea_el_cuerpo_y_el_adjunto_llega_por_su_ruta() {
    let fabrica = FabricaDeGuion::nueva(&[
        json_200(&json!({
            "id": "AAMk1",
            "subject": "Acta de la reunión",
            "from": {"emailAddress": {"name": "Coordinación", "address": "coordinacion@usc.test"}},
            "toRecipients": [{"emailAddress": {"address": CUENTA}}],
            "receivedDateTime": "2026-02-03T08:15:00Z",
            "isRead": false,
            "body": {
                "contentType": "html",
                "content": "<p>Adjunto el acta.</p><script>alert('x')</script><img src=\"https://rastreador.test/p.gif\">"
            },
            "attachments": []
        })),
        json_200(&json!({"value": [
            {"id": "a1", "name": "acta-2026-02-03.pdf", "contentType": "application/pdf", "size": 19, "contentBytes": "JVBERi0xLjQgZXNpbnRldGljbw=="}
        ]})),
    ]);
    let grafo = grafo_sobre(&fabrica);

    let lectura = grafo.leer(&json!({"id": "AAMk1"})).expect("la lectura");
    assert_eq!(lectura["content_is_untrusted"], json!(true));
    let texto = lectura["texto"].as_str().expect("texto");
    assert!(texto.contains("Adjunto el acta."), "{texto}");
    assert!(!texto.contains("alert"), "{texto}");
    let html = lectura["html"].as_str().expect("html saneado");
    assert!(!html.contains("script"), "{html}");
    assert!(!html.contains("rastreador"), "{html}");

    let adjunto = grafo
        .adjunto(&json!({"id": "AAMk1", "indice": 0}))
        .expect("el adjunto");
    assert_eq!(adjunto["nombre"], json!("acta-2026-02-03.pdf"));
    assert_eq!(adjunto["bytes"], json!(19));
    assert_eq!(adjunto["contenido"], json!("JVBERi0xLjQgZXNpbnRldGljbw=="));
    assert!(
        fabrica
            .escrito()
            .contains("GET /v1.0/me/messages/AAMk1/attachments?"),
        "{}",
        fabrica.escrito()
    );
}

#[test]
fn un_401_es_sin_permiso_y_un_429_espera_lo_que_dice_retry_after() {
    let fabrica = FabricaDeGuion::nueva(&[
        respuesta_http(401, &[], "{}"),
        respuesta_http(429, &[("Retry-After", "30")], "{}"),
        respuesta_http(503, &[("Retry-After", "600")], "{}"),
    ]);
    let grafo = grafo_sobre(&fabrica);
    assert!(matches!(
        grafo.carpetas(CUENTA),
        Err(MotorError::SinPermiso { .. })
    ));
    assert_eq!(
        grafo.carpetas(CUENTA),
        Err(MotorError::Throttled { segundos: 30 }),
        "`Retry-After` llega tal cual y el adaptador lo traduce"
    );
    assert!(
        matches!(grafo.carpetas(CUENTA), Err(MotorError::Limite { .. })),
        "por encima del máximo del contrato se deja de reintentar"
    );
}

#[test]
fn una_redireccion_es_un_error_y_no_se_sigue() {
    let fabrica = FabricaDeGuion::nueva(&[respuesta_http(
        302,
        &[("Location", "https://otro.test/robar")],
        "",
    )]);
    let grafo = grafo_sobre(&fabrica);
    match grafo.carpetas(CUENTA) {
        Err(MotorError::Limite { motivo }) => {
            assert!(motivo.contains("302"), "{motivo}");
            assert!(motivo.contains("redirección"), "{motivo}");
        }
        otro => panic!("un 3xx no es un éxito ni se sigue: {otro:?}"),
    }
    assert_eq!(
        fabrica.aperturas(),
        1,
        "no se abre una segunda sesión para seguirla: la Authorization no sale de aquí"
    );
}

#[test]
fn una_respuesta_troceada_o_cortada_se_dice_y_no_se_adivina() {
    // `chunked` es un cuerpo que este canal no sabe dónde acaba.
    let fabrica = FabricaDeGuion::nueva(&[concat!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
        "5\r\nhola!\r\n0\r\n\r\n"
    )
    .to_owned()]);
    let grafo = grafo_sobre(&fabrica);
    match grafo.carpetas(CUENTA) {
        Err(MotorError::Limite { motivo }) => {
            assert!(motivo.contains("troceada"), "{motivo}");
        }
        otro => panic!("un cuerpo troceado no se adivina: {otro:?}"),
    }

    // Sin `Content-Length` el cuerpo es lo que llegue hasta el cierre: se lee con el tope, sin
    // adivinar la longitud por el camino.
    let fabrica = FabricaDeGuion::nueva(&[
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"value\":[]}".to_owned(),
    ]);
    let grafo = grafo_sobre(&fabrica);
    let carpetas = grafo
        .carpetas(CUENTA)
        .expect("sin longitud se lee hasta el cierre");
    assert_eq!(carpetas["carpetas"], json!([]));

    // Un `Content-Length` que declara más de lo que llega tampoco se cree.
    let fabrica = FabricaDeGuion::nueva(&[
        "HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n{\"value\":[]}".to_owned(),
    ]);
    let grafo = grafo_sobre(&fabrica);
    match grafo.carpetas(CUENTA) {
        Err(MotorError::Limite { motivo }) => {
            assert!(motivo.contains("cortado"), "{motivo}");
        }
        otro => panic!("un cuerpo corto es un error: {otro:?}"),
    }
}

#[test]
fn un_cuerpo_de_respuesta_mayor_que_el_tope_es_un_error() {
    // El `Content-Length` de broma se rechaza antes de reservar memoria por él.
    let fabrica = FabricaDeGuion::nueva(&[format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        campus_transporte::graph_tls::TOPE_RESPUESTA + 1
    )]);
    let grafo = grafo_sobre(&fabrica);
    match grafo.carpetas(CUENTA) {
        Err(MotorError::Limite { motivo }) => {
            assert!(motivo.contains("tope"), "{motivo}");
        }
        otro => panic!("un cuerpo por encima del tope es un error: {otro:?}"),
    }
}

#[test]
fn una_url_que_no_es_graph_por_el_443_se_rechaza_sin_abrir_nada() {
    let casos = [
        "http://graph.microsoft.com/v1.0/me/mailFolders",
        "https://graph.microsoft.com.evil.test/v1.0/me/mailFolders",
        "https://graph.microsoft.com:8443/v1.0/me/mailFolders",
        "https://usuario:clave@graph.microsoft.com/v1.0/me/mailFolders",
        "https://127.0.0.1/v1.0/me/mailFolders",
        "https://graph.microsoft.com/v1.0/me/mailFolders con espacio",
    ];
    for base in casos {
        let fabrica = FabricaDeGuion::nueva(&[json_200(&json!({"value": []}))]);
        let conexion = ConexionGraph::nueva(fabrica.clone()).expect("la conexión se construye");
        let error = conexion
            .enviar(&PedidoHttp::get(format!("{base}?$top=1")))
            .expect_err("esa URL no vale");
        let texto = error.to_string();
        assert!(
            texto.contains("https")
                || texto.contains(HOST_GRAPH)
                || texto.contains("443")
                || texto.contains("credenciales")
                || texto.contains("ruta"),
            "«{base}»: {texto}"
        );
        assert_eq!(
            fabrica.aperturas(),
            0,
            "«{base}» no puede abrir ni una sesión"
        );
        assert!(fabrica.escrito().is_empty(), "ni escribir nada");
    }
}

// ---------------------------------------------------------------------------------------------
// Graph por un socket de bucle local: el HTTP compuesto contra TCP de verdad.
// ---------------------------------------------------------------------------------------------

/// Un servidor HTTP mínimo de bucle local: apunta la línea de pedido y contesta lo que se le diga.
struct ServidorHttp {
    direccion: String,
    peticiones: Arc<Mutex<Vec<String>>>,
}

impl ServidorHttp {
    fn levantar(respuesta: String) -> Self {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("se puede escuchar en bucle local");
        let direccion = escucha
            .local_addr()
            .expect("la escucha tiene dirección")
            .to_string();
        let peticiones = Arc::new(Mutex::new(Vec::new()));
        let registro = Arc::clone(&peticiones);
        std::thread::spawn(move || {
            for flujo in escucha.incoming().flatten() {
                let Ok(clon) = flujo.try_clone() else {
                    continue;
                };
                let mut lector = BufReader::new(clon);
                let mut escritor = flujo;
                let mut longitud = 0usize;
                let mut actual = String::new();
                while lector.read_line(&mut actual).unwrap_or(0) > 0 {
                    let limpia = actual.trim_end().to_owned();
                    actual.clear();
                    if limpia.is_empty() {
                        break;
                    }
                    if let Some((nombre, valor)) = limpia.split_once(':')
                        && nombre.trim().eq_ignore_ascii_case("content-length")
                    {
                        longitud = valor.trim().parse().unwrap_or(0);
                    }
                    if let Ok(mut registro) = registro.lock() {
                        registro.push(limpia);
                    }
                }
                if longitud > 0 {
                    let mut cuerpo = vec![0u8; longitud];
                    let _ = lector.read_exact(&mut cuerpo);
                }
                if escritor.write_all(respuesta.as_bytes()).is_err() {
                    break;
                }
                let _ = escritor.flush();
            }
        });
        Self {
            direccion,
            peticiones,
        }
    }

    fn peticiones(&self) -> Vec<String> {
        self.peticiones
            .lock()
            .map(|peticiones| peticiones.clone())
            .unwrap_or_default()
    }
}

/// Una fábrica que devuelve canales de bucle local: es la que hace que la prueba de Graph pase por
/// un socket de verdad. No cifra nada y solo habla con `127.0.0.1`.
struct FabricaDeBucle {
    direccion: String,
}

impl FabricaSesiones for FabricaDeBucle {
    fn abrir(&self, destino: &Destino) -> Result<Box<dyn SesionTls>, ErrorTls> {
        assert_eq!(destino.host(), HOST_GRAPH);
        Ok(Box::new(CanalDeBucle::nueva(HOST_GRAPH, &self.direccion)?))
    }
}

#[test]
fn el_http_de_graph_se_compone_y_se_lee_sobre_un_socket() {
    let servidor = ServidorHttp::levantar(json_200(&json!({"value": [
        {"displayName": "Bandeja de entrada", "wellKnownName": "inbox", "unreadItemCount": 1}
    ]})));
    let conexion = ConexionGraph::nueva(FabricaDeBucle {
        direccion: servidor.direccion.clone(),
    })
    .expect("la conexión se construye");
    let grafo = Grafo::nuevo(
        conexion,
        format!("https://{HOST_GRAPH}/v1.0"),
        TokenAcceso::nuevo(MARCA),
        CUENTA,
    );
    let carpetas = grafo.carpetas(CUENTA).expect("las carpetas por el socket");
    assert_eq!(carpetas["carpetas"][0]["alias"], json!("entrada"));
    let peticiones = servidor.peticiones();
    assert!(
        peticiones
            .iter()
            .any(|linea| linea.starts_with("GET /v1.0/me/mailFolders?$top=40 HTTP/1.1")),
        "{peticiones:?}"
    );
    assert!(
        peticiones
            .iter()
            .any(|linea| linea.eq_ignore_ascii_case(&format!("Authorization: Bearer {MARCA}"))),
        "el token viaja en su cabecera y solo ahí: {peticiones:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// El envío: el JSON de Graph y el ejecutor.
// ---------------------------------------------------------------------------------------------

fn plan_de_prueba() -> PlanEnvio {
    plan_de_prueba_con("")
}

/// Un plan de prueba con una marca más en el cuerpo, para que dos envíos del mismo caso no compartan
/// huella: el registro de despachos es del proceso y rechaza el segundo.
fn plan_de_prueba_con(marca: &str) -> PlanEnvio {
    let agenda = AgendaPropia::nueva([
        DireccionPropia::nueva(CUENTA, true, "alta manual").expect("dirección válida")
    ]);
    planificar(
        &agenda,
        ModoEnvio::Prueba,
        MensajeDePrueba::nuevo(
            CUENTA,
            CUENTA,
            "[TEST] prueba de envío",
            // El cuerpo lleva un número porque el registro de despachos es del proceso: dos pruebas
            // con el mismo contenido despacharían el mismo plan y la segunda se rechazaría con
            // `Repetido`, que es justo lo que el registro tiene que hacer. Numerarlo las independiza.
            format!(
                "esto es un cuerpo de prueba {:?}{marca}",
                std::thread::current().id()
            ),
        ),
    )
    .expect("el mensaje de prueba es válido")
}

#[test]
fn el_pedido_de_envio_no_lleva_copias_ni_inventa_nada() {
    let plan = plan_de_prueba();
    let pedido = pedido_de_envio(&plan, &TokenAcceso::nuevo(MARCA)).expect("el pedido se compone");
    assert_eq!(pedido.metodo.como_texto(), "POST");
    assert_eq!(pedido.url, format!("https://{HOST_GRAPH}/v1.0/me/sendMail"));
    assert_eq!(
        pedido.cabecera("authorization"),
        Some(format!("Bearer {MARCA}").as_str())
    );
    let cuerpo = pedido.cuerpo.clone().expect("lleva cuerpo");
    let json: serde_json::Value = serde_json::from_str(&cuerpo).expect("es JSON");
    assert_eq!(json["message"]["subject"], json!("[TEST] prueba de envío"));
    assert_eq!(json["message"]["body"]["contentType"], json!("text"));
    assert_eq!(
        json["message"]["body"]["content"],
        json!(plan.mensaje().cuerpo()),
        "el cuerpo que viaja es el del plan, no otro"
    );
    let destinatarios = json["message"]["toRecipients"]
        .as_array()
        .expect("una lista");
    assert_eq!(destinatarios.len(), 1, "un destinatario y solo uno");
    assert_eq!(destinatarios[0]["emailAddress"]["address"], json!(CUENTA));
    // Ni CC ni BCC: el plan no los tiene, así que el JSON no los puede llevar.
    for prohibido in ["\"cc\"", "\"bcc\"", "\"Cc\"", "\"Bcc\""] {
        assert!(!cuerpo.contains(prohibido), "el cuerpo lleva {prohibido}");
    }
    // Y el modo del plan es el de prueba, que es el único que se puede planificar.
    assert_eq!(plan.como_json()["modo"], json!("prueba"));
    assert_eq!(
        planificar(
            &AgendaPropia::nueva([]),
            ModoEnvio::Produccion,
            MensajeDePrueba::nuevo(CUENTA, CUENTA, "[TEST] x", "y"),
        ),
        Err(ErrorEnvio::ProduccionNoAutorizada),
        "producción no se planifica, así que el ejecutor nunca recibe un plan de producción"
    );
}

#[test]
fn el_ejecutor_solo_dice_enviado_con_un_202() {
    // El camino completo: plan, aprobación atada a la huella y despacho contra el ejecutor.
    let fabrica = FabricaDeGuion::nueva(&[respuesta_http(202, &[], "")]);
    let conexion = ConexionGraph::nueva(fabrica.clone()).expect("la conexión se construye");
    let ejecutor = EjecutorEnvioGraph::nuevo(conexion, TokenAcceso::nuevo(MARCA), CUENTA);
    let plan = plan_de_prueba();
    let aprobacion = AprobacionDeEnvio::emitir(&plan, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("la aprobación es de esta acción");
    let resultado = despachar(plan, aprobacion, &ejecutor).expect("el despacho se completa");
    assert_eq!(resultado.estado(), &EstadoEnvio::Enviado);
    assert_eq!(resultado.como_json()["real"], json!(true));

    // El cable: un POST a la ruta de envío, con su `Content-Length` y la autorización.
    let escrito = fabrica.escrito();
    assert!(
        escrito.starts_with("POST /v1.0/me/sendMail HTTP/1.1\r\n"),
        "{escrito}"
    );
    assert!(
        escrito.contains(&format!("Authorization: Bearer {MARCA}\r\n")),
        "{escrito}"
    );
    let longitud = escrito
        .split("\r\n")
        .find_map(|linea| linea.strip_prefix("Content-Length: "))
        .and_then(|valor| valor.trim().parse::<usize>().ok())
        .expect("el pedido lleva su Content-Length");
    let cuerpo = escrito
        .split_once("\r\n\r\n")
        .map(|(_, cuerpo)| cuerpo)
        .unwrap_or_default();
    assert_eq!(longitud, cuerpo.len(), "el número y el cuerpo cuadran");

    // Cualquier otro estado es un error con su código: un 200 no es un envío aceptado.
    for estado in [200_u16, 201, 400, 500] {
        let fabrica = FabricaDeGuion::nueva(&[respuesta_http(estado, &[], "")]);
        let conexion = ConexionGraph::nueva(fabrica).expect("la conexión se construye");
        let ejecutor = EjecutorEnvioGraph::nuevo(conexion, TokenAcceso::nuevo(MARCA), CUENTA);
        // Un plan por estado: el registro de despachos es del proceso y el mismo plan no se manda dos
        // veces, ni siquiera para comprobar dos respuestas distintas.
        let plan = plan_de_prueba_con(&format!(" estado {estado}"));
        let aprobacion = AprobacionDeEnvio::emitir(&plan, AprobacionHumana::emitir(ACCION_ENVIAR))
            .expect("la aprobación es de esta acción");
        // Se despacha y no se llama al ejecutor: `enviar` pide el testigo que solo construye
        // `despachar`, así que este es el único camino que compila.
        match despachar(plan, aprobacion, &ejecutor) {
            Err(ErrorEnvio::Bloqueado { motivo }) => {
                assert!(
                    motivo.contains(&estado.to_string()),
                    "el motivo dice el código: {motivo}"
                );
            }
            otro => panic!("un {estado} no es un envío: {otro:?}"),
        }
    }
}

#[test]
fn un_fallo_del_canal_no_se_reintenta_y_se_dice() {
    // La fábrica no tiene guion: la primera petición falla al abrir el canal.
    let fabrica = FabricaDeGuion::nueva(&[]);
    let conexion = ConexionGraph::nueva(fabrica.clone()).expect("la conexión se construye");
    let ejecutor = EjecutorEnvioGraph::nuevo(conexion, TokenAcceso::nuevo(MARCA), CUENTA);
    let plan = plan_de_prueba();
    let aprobacion = AprobacionDeEnvio::emitir(&plan, AprobacionHumana::emitir(ACCION_ENVIAR))
        .expect("la aprobación es de esta acción");
    // También aquí se pasa por `despachar`: `enviar` no se puede llamar desde fuera del crate.
    match despachar(plan, aprobacion, &ejecutor) {
        Err(ErrorEnvio::Bloqueado { motivo }) => {
            assert!(motivo.contains("no está implementado"), "{motivo}");
        }
        otro => panic!("sin canal no hay envío: {otro:?}"),
    }
    assert_eq!(fabrica.aperturas(), 1, "un intento, y no se repite");
}

// ---------------------------------------------------------------------------------------------
// Lo que no hay, dicho en una prueba.
// ---------------------------------------------------------------------------------------------

#[test]
fn ninguno_de_los_dos_adaptadores_puede_hablar_con_un_servidor_de_verdad() {
    // 1. IMAP: la única sesión que este crate sabe construir sin inyectar es la bloqueada, y la
    //    bloqueada no abre nada. No hay ruta a `outlook.office365.com`.
    let sesion: Box<dyn SesionTls> = Box::new(TlsBloqueado::nuevo(
        "no hay biblioteca TLS auditada en este árbol",
    ));
    let proveedor: Arc<dyn ProveedorToken> =
        Arc::new(ProveedorDePruebas::con_token(MARCA, vec![IMAP_LECTURA]));
    let error = CanalImapTls::abrir(
        sesion,
        destino_imap(),
        PoliticaTls::por_defecto(),
        proveedor,
        cuenta(),
    )
    .expect_err("sin canal TLS no hay canal de IMAP");
    assert_eq!(
        error,
        ErrorCanalImap::Tls(ErrorTls::NoImplementado(
            "no hay biblioteca TLS auditada en este árbol"
        ))
    );

    // 2. Graph: la fábrica bloqueada lo dice en cada petición. El adaptador se construye —el
    //    contrato es el mismo— y no lee nada.
    let conexion = ConexionGraph::nueva(FabricaBloqueada::nuevo(
        "no hay biblioteca TLS auditada en este árbol",
    ))
    .expect("la conexión se construye: lo que falta es el canal, no la costura");
    let grafo = Grafo::nuevo(
        conexion,
        format!("https://{HOST_GRAPH}/v1.0"),
        TokenAcceso::nuevo(MARCA),
        CUENTA,
    );
    match grafo.carpetas(CUENTA) {
        Err(MotorError::Limite { motivo }) => {
            assert!(
                motivo.contains("no hay biblioteca TLS auditada"),
                "{motivo}"
            );
        }
        otro => panic!("sin fábrica real no se lee nada: {otro:?}"),
    }

    // 3. El estado del módulo no dice «conectado» en ninguna de sus formas.
    let estado = campus_mail::capacidad::estado();
    assert_eq!(estado["transporte"]["tls"], json!(false));
    assert_eq!(estado["proveedor"]["conectado"], json!(false));
    assert_eq!(estado["lectura_disponible"], json!(false));
    assert_eq!(estado["envio"]["modo_prueba"], json!(true));

    // 4. Y el `Debug` del adaptador no enseña un token: no lo tiene.
    let texto = format!("{grafo:?}");
    assert!(!texto.contains(MARCA), "{texto}");
}
