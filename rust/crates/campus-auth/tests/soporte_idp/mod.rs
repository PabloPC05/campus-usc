//! Un Campus de mentira en bucle local y las tres piezas de la costura del acceso oficial.
//!
//! Este arnés levanta un «Moodle» de juguete en `127.0.0.1:0` —puerto efímero, sin TLS, sin
//! certificados, sin nombre de host— y sirve tres rutas:
//!
//! * `GET /login` — un formulario ficticio (`Login`, sin datos reales). Si la petición trae una
//!   cookie que este mismo sitio emitió y vale, contesta `302` a `/home`.
//! * `POST /login` — con `usuario=alumno` y `clave=clave-de-juguete` (ambos inventados) contesta
//!   `200`, `Set-Cookie: MoodleSession=ficticia-<nonce>` y un HTML que declara un `userid` ficticio
//!   (`4242`, o el que pida la prueba) y un `sesskey` ficticio, que es lo que un extractor del
//!   perfil leería. Con cualquier otra contraseña contesta `200` con «contraseña incorrecta» y
//!   **sin** cookie.
//! * `GET /home` — sin cookie válida, `302` a `/login`; con ella, `200` y el `userid = 4242`.
//!
//! Encima del sitio, las tres piezas que el crate inyecta: un «navegador» que abre la página
//! oficial en un perfil dedicado y rellena el formulario, una «recogida» que lee la cookie y el
//! `sesskey` de ese perfil —el archivo que escribió el navegador de mentira, nunca el navegador de
//! una persona—, y un «validador» que pregunta al sitio por `/home` antes de fiarse de la sesión.
//!
//! # Lo que este arnés no prueba, dicho entero
//!
//! No prueba nada del Campus real. No hay TLS, ni `HttpOnly`, ni `SameSite`, ni cabeceras de
//! seguridad, ni el `sesskey` de verdad de Moodle, ni su cifrado de la cookie, ni su cadena de
//! redirecciones: un `200` aquí no dice una palabra de lo que la USC contestaría. Tampoco prueba
//! navegadores de verdad, ni perfiles de personas, ni el llavero del sistema operativo.
//!
//! Lo que sí prueba es la costura: que el flujo abre **una** vez, espera sin dormir de verdad,
//! recoge solo del perfil dedicado de su propio intento, valida contra el sitio y falla cerrado
//! cuando el sitio no está, cuando la persona se equivoca de contraseña o cuando la sesión que
//! aparece no vale.
//!
//! Nada de lo que hay aquí es un dato real: el usuario es `alumno`, la contraseña
//! `clave-de-juguete`, la cuenta `4242`, el `sesskey` una cadena fija y las cookies empiezan por
//! `ficticia-`. Todo vive en una carpeta temporal que crea la prueba.

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use campus_auth::flujo::{AbrirOficial, Apertura, RecogerSesion, ValidarSesion};
use campus_auth::sesion::{Cuenta, Disponibilidad, ErrorAcceso, Metodo, Peticion, SesionObtenida};

// --- los datos inventados del sitio ---------------------------------------------------------

/// El usuario ficticio del formulario. No es nadie: no existe en la USC.
pub(crate) const USUARIO: &str = "alumno";

/// La contraseña de juguete que el sitio de mentira acepta.
pub(crate) const CLAVE: &str = "clave-de-juguete";

/// La contraseña que la persona escribe mal en la prueba de las credenciales.
pub(crate) const CLAVE_MALA: &str = "clave-que-no-es-la-buena";

/// El `userid` que el sitio de mentira declara por defecto. Tampoco existe.
pub(crate) const USERID: i64 = 4242;

/// La etiqueta visible de la cuenta de mentira.
pub(crate) const ETIQUETA: &str = "Alumno de mentira";

/// El `sesskey` ficticio que el sitio declara junto a la cookie.
pub(crate) const SESSKEY: &str = "sesskey-de-juguete";

/// El nombre de la cookie de sesión que emite el sitio.
pub(crate) const NOMBRE_COOKIE: &str = "MoodleSession";

/// El prefijo de toda cookie emitida aquí: así se ve de un vistazo que es inventada.
pub(crate) const PREFIJO_COOKIE: &str = "ficticia-";

/// El archivo, dentro del perfil dedicado, donde el «navegador» deja la cookie y el `sesskey`.
pub(crate) const ARCHIVO_PERFIL: &str = "sesion-dedicada.txt";

/// El instante ficticio que usan las piezas: el mismo que el resto de las pruebas del crate.
pub(crate) const INSTANTE: f64 = 1_765_000_000.0;

/// Lo que contesta el sitio cuando la contraseña no es la de juguete.
pub(crate) const TEXTO_CLAVE_MAL: &str = "contraseña incorrecta";

/// El motivo con el que el validador de mentira rechaza una cuenta que no es la suya.
pub(crate) const TEXTO_CUENTA_AJENA: &str = "la sesión no es de la cuenta que se esperaba";

/// El motivo con el que el validador de mentira rechaza una sesión que el sitio no acepta.
pub(crate) const TEXTO_SIN_SESION: &str = "el sitio no acepta la sesión";

/// Cuánto se espera a que un socket conteste. Ninguna prueba debe quedarse colgada en una lectura.
const ESPERA_IO: Duration = Duration::from_secs(2);

/// Lo que duerme el bucle de escucha cuando no hay nadie llamando: sin esto, esperar la parada
/// sería quedarse bloqueado en `accept`, que es justo lo que el `Drop` tiene que poder deshacer.
const PAUSA_DE_ESCUCHA: Duration = Duration::from_millis(2);

// --- carpetas temporales de la prueba -------------------------------------------------------

/// Contador para que dos pruebas no compartan carpeta.
static CONTADOR: AtomicUsize = AtomicUsize::new(0);

/// Una carpeta temporal única para una prueba, fuera de cualquier ruta de configuración real.
pub(crate) fn carpeta(etiqueta: &str) -> PathBuf {
    let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
    let nanosegundo = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |transcurrido| transcurrido.subsec_nanos());
    let ruta = std::env::temp_dir().join(format!(
        "campus-auth-idp-{etiqueta}-{}-{unico}-{nanosegundo}",
        std::process::id()
    ));
    std::fs::create_dir_all(&ruta).expect("la prueba necesita su carpeta temporal");
    ruta
}

/// El entorno no puede dar una credencial: si la diera, la prueba mediría otra cosa.
pub(crate) fn sin_credencial_de_entorno() {
    assert!(
        std::env::var("USC_MOODLE_SESSION").is_err(),
        "esta prueba necesita USC_MOODLE_SESSION sin definir"
    );
}

// --- el proveedor de identidad de mentira --------------------------------------------------

/// Cómo se comporta el sitio de mentira.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModoIdp {
    /// Un Moodle que funciona: la cookie que emite abre `/home`.
    Normal,
    /// Un sitio que emite cookie y luego no la acepta: `/home` siempre redirige a `/login`. Es la
    /// forma de reproducir una sesión que no vale sin inventarse un sitio distinto.
    SesionQueNoVale,
}

/// Lo que el sitio recuerda entre peticiones: qué cookies emitió.
#[derive(Debug)]
struct EstadoIdp {
    /// Las cookies emitidas, tal y como viajan en la cabecera `Cookie`.
    emitidas: BTreeSet<String>,
    /// Cuántas cookies se han emitido: el `nonce` de [`PREFIJO_COOKIE`] sale de aquí.
    emitidas_totales: usize,
}

impl EstadoIdp {
    fn nuevo() -> Self {
        Self {
            emitidas: BTreeSet::new(),
            emitidas_totales: 0,
        }
    }
}

/// El Campus de mentira, escuchando en un puerto efímero del bucle local.
///
/// El hilo es propio y el `Drop` lo termina: sin esto, una prueba dejaría un hilo escuchando y el
/// siguiente `cargo test` hablaría con el servidor de la ejecución anterior.
pub(crate) struct IdpSintetico {
    direccion: SocketAddr,
    userid: i64,
    parada: Arc<AtomicBool>,
    hilo: Option<JoinHandle<()>>,
    peticiones: Arc<AtomicUsize>,
}

impl std::fmt::Debug for IdpSintetico {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("IdpSintetico")
            .field("direccion", &self.direccion)
            .field("userid", &self.userid)
            .field("peticiones", &self.peticiones())
            .finish_non_exhaustive()
    }
}

impl IdpSintetico {
    /// Un sitio de mentira que funciona, en un puerto que elige el sistema.
    pub(crate) fn nuevo() -> Self {
        Self::con_modo(ModoIdp::Normal)
    }

    /// El mismo sitio, con el comportamiento que pida la prueba.
    pub(crate) fn con_modo(modo: ModoIdp) -> Self {
        Self::con(USERID, modo)
    }

    /// El mismo sitio, declarando otra cuenta: para probar la separación de cuenta sin inventarse
    /// un segundo sitio.
    pub(crate) fn con_userid(userid: i64) -> Self {
        Self::con(userid, ModoIdp::Normal)
    }

    fn con(userid: i64, modo: ModoIdp) -> Self {
        let escucha = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("el IdP de mentira necesita un puerto efímero en el bucle local");
        // No bloqueante: es lo que permite mirar la bandera de parada entre petición y petición,
        // sin quedarse dormido dentro de `accept` cuando la prueba ya ha terminado.
        escucha
            .set_nonblocking(true)
            .expect("el IdP de mentira necesita escuchar sin bloquear");
        let direccion = escucha
            .local_addr()
            .expect("el IdP de mentira necesita saber en qué dirección escucha");
        let parada = Arc::new(AtomicBool::new(false));
        let peticiones = Arc::new(AtomicUsize::new(0));
        let estado = Arc::new(Mutex::new(EstadoIdp::nuevo()));
        let hilo = {
            let parada = Arc::clone(&parada);
            let peticiones = Arc::clone(&peticiones);
            std::thread::spawn(move || {
                let sitio = Sitio { modo, userid };
                bucle_de_escucha(&escucha, sitio, &parada, &peticiones, &estado);
            })
        };
        Self {
            direccion,
            userid,
            parada,
            hilo: Some(hilo),
            peticiones,
        }
    }

    /// Dónde escucha: siempre una dirección del bucle local y nunca el puerto cero.
    pub(crate) fn direccion(&self) -> SocketAddr {
        self.direccion
    }

    /// La cuenta que este sitio declara en su página de sesión.
    pub(crate) fn userid(&self) -> i64 {
        self.userid
    }

    /// Cuántas peticiones ha atendido: sirve para afirmar que se habló con el sitio, o que no.
    pub(crate) fn peticiones(&self) -> usize {
        self.peticiones.load(Ordering::SeqCst)
    }

    /// Si de verdad está en el bucle local y con un puerto efímero ya resuelto.
    pub(crate) fn esta_en_bucle_local(&self) -> bool {
        self.direccion.ip().is_loopback() && self.direccion.port() != 0
    }
}

impl Drop for IdpSintetico {
    fn drop(&mut self) {
        // Cerrar de verdad: se levanta la bandera y se espera al hilo, que está escuchando sin
        // bloquear y termina su vuelta. Al soltar el `TcpListener`, el puerto deja de contestar.
        self.parada.store(true, Ordering::SeqCst);
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

/// Lo que el sitio de mentira tiene que sostener en cada petición: cómo se comporta y qué cuenta
/// declara.
#[derive(Debug, Clone, Copy)]
struct Sitio {
    /// Si la cookie que emite vale o no.
    modo: ModoIdp,
    /// El `userid` que declara la página de sesión.
    userid: i64,
}

/// El bucle de escucha: atiende una petición detrás de otra hasta que la bandera diga basta.
fn bucle_de_escucha(
    escucha: &TcpListener,
    sitio: Sitio,
    parada: &AtomicBool,
    peticiones: &AtomicUsize,
    estado: &Mutex<EstadoIdp>,
) {
    while !parada.load(Ordering::SeqCst) {
        match escucha.accept() {
            Ok((flujo, _)) => {
                peticiones.fetch_add(1, Ordering::SeqCst);
                atender_una(flujo, sitio, estado);
            }
            // Sin nadie llamando (o con el sistema diciendo que ahora no): se espera un poco y se
            // vuelve a mirar la bandera.
            Err(_) => std::thread::sleep(PAUSA_DE_ESCUCHA),
        }
    }
}

/// Atiende una conexión. Un cliente que se va a medio escribir no puede tumbar el servidor: el
/// error se descarta y el bucle sigue.
fn atender_una(mut flujo: TcpStream, sitio: Sitio, estado: &Mutex<EstadoIdp>) {
    let _ = conversar(&mut flujo, sitio, estado);
}

/// Lee una petición, decide la respuesta y la escribe.
fn conversar(
    flujo: &mut TcpStream,
    sitio: Sitio,
    estado: &Mutex<EstadoIdp>,
) -> std::io::Result<()> {
    // El listener escucha sin bloquear para poder parar; en algunos sistemas el socket aceptado
    // hereda ese modo, y una lectura sin datos devolvería `WouldBlock` en vez de esperar. Se deja
    // explícitamente en bloqueo, con sus plazos, antes de leer una sola línea.
    flujo.set_nonblocking(false)?;
    flujo.set_read_timeout(Some(ESPERA_IO))?;
    flujo.set_write_timeout(Some(ESPERA_IO))?;
    let peticion = leer_peticion(flujo)?;
    flujo.write_all(responder(&peticion, sitio, estado).as_bytes())?;
    flujo.flush()
}

/// Una petición HTTP ya interpretada. Lo mínimo que este sitio necesita.
#[derive(Debug, Clone)]
struct PeticionHttp {
    /// `GET`, `POST`, …
    metodo: String,
    /// El camino, sin los parámetros.
    camino: String,
    /// La cookie de sesión, normalizada a `MoodleSession=<valor>`, si venía.
    cookie: Option<String>,
    /// El cuerpo, como texto: el formulario del `POST`.
    cuerpo: String,
}

/// Lee la petición entera (cabeceras y el cuerpo que anuncie `Content-Length`).
fn leer_peticion(flujo: &mut TcpStream) -> std::io::Result<PeticionHttp> {
    let mut datos: Vec<u8> = Vec::new();
    let mut trozo = [0_u8; 1024];
    let fin_cabeceras = loop {
        if let Some(posicion) = buscar(&datos, b"\r\n\r\n") {
            break posicion + 4;
        }
        let leidos = flujo.read(&mut trozo)?;
        if leidos == 0 {
            // El cliente se fue sin terminar: no hay nada que contestar.
            return Ok(PeticionHttp {
                metodo: String::new(),
                camino: String::new(),
                cookie: None,
                cuerpo: String::new(),
            });
        }
        datos.extend_from_slice(&trozo[..leidos]);
        if datos.len() > 64 * 1024 {
            return Err(std::io::Error::other(
                "petición de mentira demasiado grande",
            ));
        }
    };
    let cabeceras = String::from_utf8_lossy(&datos[..fin_cabeceras]).into_owned();
    let longitud = longitud_de_cuerpo(&cabeceras);
    let mut cuerpo = datos[fin_cabeceras..].to_vec();
    while cuerpo.len() < longitud {
        let leidos = flujo.read(&mut trozo)?;
        if leidos == 0 {
            break;
        }
        cuerpo.extend_from_slice(&trozo[..leidos]);
    }
    Ok(interpretar(&cabeceras, &cuerpo))
}

/// La primera aparición de una aguja en unos bytes.
fn buscar(donde: &[u8], aguja: &[u8]) -> Option<usize> {
    donde
        .windows(aguja.len())
        .position(|ventana| ventana == aguja)
}

/// El `Content-Length` de las cabeceras, o cero si no lo anuncian.
fn longitud_de_cuerpo(cabeceras: &str) -> usize {
    for linea in cabeceras.split("\r\n") {
        let Some((nombre, valor)) = linea.split_once(':') else {
            continue;
        };
        if nombre.eq_ignore_ascii_case("content-length") {
            return valor.trim().parse().unwrap_or(0);
        }
    }
    0
}

/// Convierte las cabeceras y el cuerpo en una [`PeticionHttp`].
fn interpretar(cabeceras: &str, cuerpo: &[u8]) -> PeticionHttp {
    let mut lineas = cabeceras.split("\r\n");
    let primera = lineas.next().unwrap_or_default();
    let mut partes = primera.split_whitespace();
    let metodo = partes.next().unwrap_or_default().to_owned();
    let camino = partes.next().unwrap_or("/").to_owned();
    let mut cookie = None;
    for linea in lineas {
        let Some((nombre, valor)) = linea.split_once(':') else {
            continue;
        };
        if !nombre.eq_ignore_ascii_case("cookie") {
            continue;
        }
        cookie = valor.split(';').find_map(|par| {
            let (clave, contenido) = par.split_once('=')?;
            let clave = clave.trim();
            clave
                .eq_ignore_ascii_case(NOMBRE_COOKIE)
                .then(|| format!("{clave}={}", contenido.trim()))
        });
    }
    PeticionHttp {
        metodo,
        camino,
        cookie,
        cuerpo: String::from_utf8_lossy(cuerpo).into_owned(),
    }
}

/// La respuesta del sitio de mentira, como texto HTTP/1.1.
fn responder(peticion: &PeticionHttp, sitio: Sitio, estado: &Mutex<EstadoIdp>) -> String {
    let camino = peticion.camino.split('?').next().unwrap_or_default();
    match (peticion.metodo.as_str(), camino) {
        ("GET", "/login") => {
            if sesion_valida(peticion, sitio, estado) {
                redireccion("/home")
            } else {
                respuesta_200(&formulario())
            }
        }
        ("POST", "/login") => {
            if credenciales_correctas(&peticion.cuerpo) {
                let cookie = emitir_cookie(estado);
                respuesta_con_cookie(&cookie, &pagina_de_sesion(sitio.userid))
            } else {
                respuesta_200(&pagina_de_error(TEXTO_CLAVE_MAL))
            }
        }
        ("GET", "/home") => {
            if sesion_valida(peticion, sitio, estado) {
                respuesta_200(&pagina_de_sesion(sitio.userid))
            } else {
                redireccion("/login")
            }
        }
        _ => respuesta_sin_cuerpo(404, "Not Found"),
    }
}

/// Si la petición trae una cookie que este sitio emitió y que además vale en el modo en curso.
fn sesion_valida(peticion: &PeticionHttp, sitio: Sitio, estado: &Mutex<EstadoIdp>) -> bool {
    if sitio.modo != ModoIdp::Normal {
        // El sitio emite la cookie y no la acepta: es la sesión que no vale.
        return false;
    }
    let Some(cookie) = peticion.cookie.as_deref() else {
        return false;
    };
    estado
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .emitidas
        .contains(cookie)
}

/// Emite una cookie nueva y la anota como emitida por este sitio.
fn emitir_cookie(estado: &Mutex<EstadoIdp>) -> String {
    let mut estado = estado.lock().unwrap_or_else(PoisonError::into_inner);
    estado.emitidas_totales += 1;
    let cookie = format!(
        "{NOMBRE_COOKIE}={PREFIJO_COOKIE}{}",
        estado.emitidas_totales
    );
    estado.emitidas.insert(cookie.clone());
    cookie
}

/// Si el formulario trae el usuario y la contraseña de juguete.
fn credenciales_correctas(cuerpo: &str) -> bool {
    campo(cuerpo, "usuario").as_deref() == Some(USUARIO)
        && campo(cuerpo, "clave").as_deref() == Some(CLAVE)
}

/// El valor de un campo de un formulario `application/x-www-form-urlencoded`.
///
/// Los valores de este arnés son ficticios y no llevan nada que haya que decodificar: no hay `%`
/// ni `+` en `alumno` ni en `clave-de-juguete`.
fn campo(cuerpo: &str, nombre: &str) -> Option<String> {
    cuerpo.split('&').find_map(|par| {
        let (clave, valor) = par.split_once('=')?;
        (clave.trim() == nombre).then(|| valor.trim().to_owned())
    })
}

/// El formulario ficticio de `/login`.
fn formulario() -> String {
    "<!doctype html><html lang=\"es\"><head><title>Login</title></head><body>\
     <h1>Entrar en el Campus (de mentira)</h1>\
     <form method=\"post\" action=\"/login\">\
     <label>Usuario <input name=\"usuario\" value=\"\"></label>\
     <label>Contraseña <input name=\"clave\" type=\"password\" value=\"\"></label>\
     <button type=\"submit\">Entrar</button>\
     </form>\
     <p>Formulario inventado: no hay ninguna cuenta real detrás.</p>\
     </body></html>"
        .to_owned()
}

/// La página que declara de quién es la sesión y su `sesskey`: lo que leería un extractor.
fn pagina_de_sesion(userid: i64) -> String {
    format!(
        "<!doctype html><html lang=\"es\"><head><title>Home</title></head><body>\
         <p>userid = {userid}</p><p>sesskey = {SESSKEY}</p>\
         <p>Página de mentira: la cuenta y la clave de sesión son inventadas.</p>\
         </body></html>"
    )
}

/// Una página con un motivo, para el fallo del formulario.
fn pagina_de_error(motivo: &str) -> String {
    format!("<!doctype html><html lang=\"es\"><body><p>{motivo}</p></body></html>")
}

/// Un `200` con la página de arriba.
fn respuesta_200(cuerpo: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    )
}

/// Un `200` que además emite la cookie de sesión.
fn respuesta_con_cookie(cookie: &str, cuerpo: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nSet-Cookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    )
}

/// Un `302` sin cuerpo.
fn redireccion(destino: &str) -> String {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {destino}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// Cualquier otro código, sin cuerpo.
fn respuesta_sin_cuerpo(codigo: u16, motivo: &str) -> String {
    format!("HTTP/1.1 {codigo} {motivo}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

// --- el cliente de mentira: hablar HTTP con el sitio ---------------------------------------

/// Manda una petición ya escrita y devuelve la respuesta entera, tal cual llegó.
pub(crate) fn pedir(direccion: SocketAddr, peticion: &str) -> std::io::Result<String> {
    let mut flujo = TcpStream::connect_timeout(&direccion, ESPERA_IO)?;
    flujo.set_read_timeout(Some(ESPERA_IO))?;
    flujo.set_write_timeout(Some(ESPERA_IO))?;
    flujo.write_all(peticion.as_bytes())?;
    flujo.flush()?;
    let mut respuesta = Vec::new();
    flujo.read_to_end(&mut respuesta)?;
    Ok(String::from_utf8_lossy(&respuesta).into_owned())
}

/// Un `GET` con la cookie que se le diga (o sin ninguna).
pub(crate) fn obtener(
    direccion: SocketAddr,
    camino: &str,
    cookie: Option<&str>,
) -> std::io::Result<String> {
    let mut peticion = format!("GET {camino} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(cookie) = cookie {
        // Escritura con formato sobre la cadena: las cabeceras se componen, no se concatenan.
        let _ = write!(peticion, "Cookie: {cookie}\r\n");
    }
    peticion.push_str("\r\n");
    pedir(direccion, &peticion)
}

/// Un `POST` de formulario con los campos que se le den.
pub(crate) fn enviar_formulario(
    direccion: SocketAddr,
    camino: &str,
    campos: &[(&str, &str)],
) -> std::io::Result<String> {
    let cuerpo: String = campos
        .iter()
        .map(|(nombre, valor)| format!("{nombre}={valor}"))
        .collect::<Vec<_>>()
        .join("&");
    let peticion = format!(
        "POST {camino} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    );
    pedir(direccion, &peticion)
}

/// El código de estado de una respuesta.
pub(crate) fn estado_de(respuesta: &str) -> u16 {
    respuesta
        .lines()
        .next()
        .and_then(|linea| linea.split_whitespace().nth(1))
        .and_then(|codigo| codigo.parse().ok())
        .unwrap_or(0)
}

/// Una cabecera de la respuesta, sin las de más.
pub(crate) fn cabecera(respuesta: &str, nombre: &str) -> Option<String> {
    let cabeceras = respuesta.split("\r\n\r\n").next().unwrap_or_default();
    cabeceras.split("\r\n").find_map(|linea| {
        let (clave, valor) = linea.split_once(':')?;
        clave
            .eq_ignore_ascii_case(nombre)
            .then(|| valor.trim().to_owned())
    })
}

/// El cuerpo de la respuesta, sin cabeceras.
pub(crate) fn cuerpo_de(respuesta: &str) -> &str {
    respuesta
        .split_once("\r\n\r\n")
        .map_or("", |(_, cuerpo)| cuerpo)
}

/// Una cookie emitida para un perfil dedicado, si el «navegador» llegó a escribirla.
pub(crate) fn cookie_del_perfil(perfil: &Path) -> Option<String> {
    campo_del_perfil(&perfil.join(ARCHIVO_PERFIL), "cookie")
}

/// El `sesskey` que el «navegador» dejó en el perfil dedicado, si lo hay.
pub(crate) fn sesskey_del_perfil(perfil: &Path) -> Option<String> {
    campo_del_perfil(&perfil.join(ARCHIVO_PERFIL), "sesskey")
}

/// Un campo del archivo del perfil dedicado (`clave=valor`, una por línea).
fn campo_del_perfil(ruta: &Path, nombre: &str) -> Option<String> {
    let texto = std::fs::read_to_string(ruta).ok()?;
    texto.lines().find_map(|linea| {
        let (clave, valor) = linea.split_once('=')?;
        (clave.trim() == nombre).then(|| valor.trim().to_owned())
    })
}

/// El valor que la página declara como `nombre = valor`.
fn valor_declarado(cuerpo: &str, nombre: &str) -> Option<String> {
    let resto = cuerpo.split_once(nombre)?.1;
    let resto = resto.trim_start().strip_prefix('=')?.trim_start();
    let valor: String = resto
        .chars()
        .take_while(|caracter| !caracter.is_whitespace() && *caracter != '<')
        .collect();
    (!valor.is_empty()).then_some(valor)
}

// --- el navegador de mentira ---------------------------------------------------------------

/// Abre la página oficial en un perfil dedicado y rellena el formulario: la parte que en el
/// programa de verdad hace una persona delante de una ventana.
///
/// Este tipo es el dueño del perfil dedicado del intento. Escribe ahí la cookie y el `sesskey` que
/// el sitio le dio, y de ahí los lee la recogida. Nunca mira el perfil del navegador de una
/// persona: no conoce ninguna otra ruta.
pub(crate) struct NavegadorDeMentira {
    direccion: SocketAddr,
    perfil: PathBuf,
    usuario: String,
    clave: String,
    disponible: bool,
    motivo: String,
    aperturas: AtomicUsize,
    ultima: Mutex<Option<Apertura>>,
}

impl std::fmt::Debug for NavegadorDeMentira {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("NavegadorDeMentira")
            .field("direccion", &self.direccion)
            .field("perfil", &self.perfil)
            .field("aperturas", &self.aperturas())
            .finish_non_exhaustive()
    }
}

impl NavegadorDeMentira {
    /// Un navegador que puede abrir el sitio y que sabe entrar con las credenciales de juguete.
    pub(crate) fn nuevo(direccion: SocketAddr, perfil: impl Into<PathBuf>) -> Self {
        Self {
            direccion,
            perfil: perfil.into(),
            usuario: USUARIO.to_owned(),
            clave: CLAVE.to_owned(),
            disponible: true,
            motivo: String::new(),
            aperturas: AtomicUsize::new(0),
            ultima: Mutex::new(None),
        }
    }

    /// Un equipo donde no hay navegador que abrir. Ni siquiera se intenta.
    pub(crate) fn sin_ventana(
        direccion: SocketAddr,
        perfil: impl Into<PathBuf>,
        motivo: &str,
    ) -> Self {
        Self {
            disponible: false,
            motivo: motivo.to_owned(),
            ..Self::nuevo(direccion, perfil)
        }
    }

    /// El mismo navegador, con otra contraseña: la persona se equivoca al escribir.
    pub(crate) fn con_clave(mut self, clave: &str) -> Self {
        clave.clone_into(&mut self.clave);
        self
    }

    /// Cuántas veces se abrió algo.
    pub(crate) fn aperturas(&self) -> usize {
        self.aperturas.load(Ordering::SeqCst)
    }

    /// La última [`Apertura`] que se hizo, si se hizo alguna.
    pub(crate) fn ultima_apertura(&self) -> Option<Apertura> {
        self.ultima
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// La persona rellena el formulario: pide `/login` y manda el `POST` con sus dos campos.
    ///
    /// Si el sitio no está (puerto cerrado) o no emite cookie, aquí no se escribe nada en el
    /// perfil: es exactamente lo que tiene que ver la recogida cuando no hay sesión.
    fn entrar(&self) {
        let _ = obtener(self.direccion, "/login", None);
        let Ok(respuesta) = enviar_formulario(
            self.direccion,
            "/login",
            &[("usuario", &self.usuario), ("clave", &self.clave)],
        ) else {
            return;
        };
        let Some(cookie) = cabecera(&respuesta, "set-cookie") else {
            return;
        };
        let Some(sesskey) = valor_declarado(cuerpo_de(&respuesta), "sesskey") else {
            return;
        };
        let contenido = format!("cookie={cookie}\nsesskey={sesskey}\n");
        let _ = std::fs::write(self.perfil.join(ARCHIVO_PERFIL), contenido);
    }
}

impl AbrirOficial for NavegadorDeMentira {
    fn disponibilidad(&self) -> Disponibilidad {
        if self.disponible {
            Disponibilidad::si()
        } else {
            Disponibilidad::no_con(
                &self.motivo,
                "el navegador de mentira no se abre en esta prueba",
            )
        }
    }

    fn abrir(&self, _peticion: &Peticion) -> Result<Apertura, ErrorAcceso> {
        if !self.disponible {
            return Err(ErrorAcceso::NoDisponible(self.motivo.clone()));
        }
        let numero = self.aperturas.fetch_add(1, Ordering::SeqCst) + 1;
        let apertura = Apertura {
            intento: format!("intento-de-mentira-{numero}"),
            perfil: self.perfil.clone(),
            url: format!("http://{}/login", self.direccion),
            abierta_en: INSTANTE,
        };
        *self.ultima.lock().unwrap_or_else(PoisonError::into_inner) = Some(apertura.clone());
        self.entrar();
        Ok(apertura)
    }
}

// --- la recogida de mentira ----------------------------------------------------------------

/// Recoge la sesión del perfil dedicado del intento: lee la cookie y el `sesskey` que el
/// «navegador» dejó escritos ahí y los convierte en una [`SesionObtenida`].
///
/// La ruta sale siempre de la [`Apertura`] que le pasa el flujo, nunca de una ruta por defecto: no
/// hay ninguna manera de que este tipo lea el navegador de una persona.
pub(crate) struct RecogidaDeMentira {
    userid: AtomicI64,
    expira_en: Mutex<Option<f64>>,
    recogidas: AtomicUsize,
}

impl std::fmt::Debug for RecogidaDeMentira {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("RecogidaDeMentira")
            .field("userid", &self.userid())
            .field("recogidas", &self.recogidas())
            .finish_non_exhaustive()
    }
}

impl RecogidaDeMentira {
    /// Una recogida que devuelve la cuenta de juguete y ninguna caducidad.
    pub(crate) fn nuevo() -> Self {
        Self {
            userid: AtomicI64::new(USERID),
            expira_en: Mutex::new(None),
            recogidas: AtomicUsize::new(0),
        }
    }

    /// El `userid` que la sesión recogida dirá tener.
    pub(crate) fn fijar_userid(&self, userid: i64) {
        self.userid.store(userid, Ordering::SeqCst);
    }

    /// El vencimiento que la sesión recogida dirá tener (`None` = el sitio no lo dijo).
    pub(crate) fn fijar_expira_en(&self, instante: Option<f64>) {
        *self
            .expira_en
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = instante;
    }

    /// Cuántas veces se miró el perfil dedicado.
    pub(crate) fn recogidas(&self) -> usize {
        self.recogidas.load(Ordering::SeqCst)
    }

    fn userid(&self) -> i64 {
        self.userid.load(Ordering::SeqCst)
    }
}

impl RecogerSesion for RecogidaDeMentira {
    fn recoger(
        &self,
        apertura: &Apertura,
        _ahora: f64,
    ) -> Result<Option<SesionObtenida>, ErrorAcceso> {
        self.recogidas.fetch_add(1, Ordering::SeqCst);
        let ruta = apertura.perfil.join(ARCHIVO_PERFIL);
        if std::fs::read_to_string(&ruta).is_err() {
            // Todavía no hay nada en el perfil de este intento: la persona sigue entrando.
            return Ok(None);
        }
        let Some(cookie) = campo_del_perfil(&ruta, "cookie") else {
            return Ok(None);
        };
        let sesskey = campo_del_perfil(&ruta, "sesskey");
        let cuenta = Cuenta::nueva(self.userid(), ETIQUETA).ok_or_else(|| {
            ErrorAcceso::Rechazado("la cuenta de mentira no tiene un userid válido".to_owned())
        })?;
        let expira_en = *self
            .expira_en
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let sesion = SesionObtenida::nueva(cookie, cuenta, Metodo::VentanaOficial, expira_en)
            .ok_or_else(|| ErrorAcceso::Rechazado("el perfil tenía una cookie vacía".to_owned()))?;
        Ok(Some(match sesskey {
            Some(sesskey) => sesion.con_contexto(sesskey),
            None => sesion,
        }))
    }
}

// --- el validador de mentira ---------------------------------------------------------------

/// Comprueba contra el sitio que la sesión vale y de quién es, antes de que se guarde.
///
/// Acepta la sesión solo si es de la cuenta que este validador espera (`4242` por defecto) y si
/// `/home`, preguntado con la cookie, contesta `200` declarando esa misma cuenta. La cookie se
/// toma del perfil dedicado y no de la sesión porque [`SesionObtenida`] no expone su secreto: este
/// arnés no puede leerlo y no se lo inventa.
pub(crate) struct ValidadorDeMentira {
    direccion: SocketAddr,
    perfil: PathBuf,
    cuenta: i64,
    validaciones: AtomicUsize,
}

impl std::fmt::Debug for ValidadorDeMentira {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("ValidadorDeMentira")
            .field("direccion", &self.direccion)
            .field("perfil", &self.perfil)
            .field("cuenta", &self.cuenta)
            .field("validaciones", &self.validaciones())
            .finish_non_exhaustive()
    }
}

impl ValidadorDeMentira {
    /// Un validador que pregunta al sitio de esta dirección, con el perfil de este intento y la
    /// cuenta que el sitio declara.
    pub(crate) fn nuevo(direccion: SocketAddr, perfil: impl Into<PathBuf>, cuenta: i64) -> Self {
        Self {
            direccion,
            perfil: perfil.into(),
            cuenta,
            validaciones: AtomicUsize::new(0),
        }
    }

    /// Cuántas sesiones se mandaron a comprobar.
    pub(crate) fn validaciones(&self) -> usize {
        self.validaciones.load(Ordering::SeqCst)
    }
}

impl ValidarSesion for ValidadorDeMentira {
    fn validar(&self, sesion: &SesionObtenida) -> Result<(), ErrorAcceso> {
        self.validaciones.fetch_add(1, Ordering::SeqCst);
        if sesion.cuenta().map(|cuenta| cuenta.user_id) != Some(self.cuenta) {
            return Err(ErrorAcceso::Rechazado(TEXTO_CUENTA_AJENA.to_owned()));
        }
        let Some(cookie) = cookie_del_perfil(&self.perfil) else {
            return Err(ErrorAcceso::Rechazado(
                "no hay cookie en el perfil dedicado del intento".to_owned(),
            ));
        };
        let respuesta = obtener(self.direccion, "/home", Some(&cookie)).map_err(|_| {
            ErrorAcceso::Rechazado("el sitio de mentira no contestó a la validación".to_owned())
        })?;
        let codigo = estado_de(&respuesta);
        if codigo != 200 {
            return Err(ErrorAcceso::Rechazado(format!(
                "{TEXTO_SIN_SESION}: /home contesta {codigo}"
            )));
        }
        if !cuerpo_de(&respuesta).contains(&format!("userid = {}", self.cuenta)) {
            return Err(ErrorAcceso::Rechazado(
                "el sitio no dice de qué cuenta es la sesión".to_owned(),
            ));
        }
        Ok(())
    }
}
