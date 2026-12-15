//! El corte vertical, de la orden a la respuesta, contra un Moodle de `127.0.0.1`.
//!
//! Qué demuestra esta prueba, y por qué mira el servidor ficticio en vez de la salida:
//!
//! - **el camino entero**: orden → registro → guarda de alcance → sesión → HTTP → respuesta
//!   normalizada. No hay ningún atajo y no se monta a mano: se arranca el binario;
//! - **cero peticiones** cuando la llamada no cabe en el alcance (curso no declarado, lectura sin
//!   curso, escape de la función nombrada, lista con el curso en marcha, modo real cerrado). Es una
//!   aserción sobre lo que recibió el servidor, no sobre lo que dijo el mensaje;
//! - **la forma de la petición** que sale cuando sí cabe: el `sesskey` de la sesión, la función de
//!   Moodle, el `courseid` del curso declarado y ninguna credencial en claro de más;
//! - **la redirección** al login no se sigue: se lee como sesión caducada y no produce una segunda
//!   petición fuera de alcance.
//!
//! Nada de esto toca la USC: el servidor es local, la sesión es inventada (`sesion-sintetica-de-prueba`)
//! y el llavero es de memoria. El modo que se usa (`CAMPUS_USC_RS_VERTICAL=pruebas`) solo acepta
//! `http://127.0.0.1`, así que ni con un guion mal escrito podría hablar con otro sitio.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// El curso declarado en la lista: 2025/2026, inventado.
const CURSO: i64 = 91001;
/// El curso que está en marcha: fuera de la lista y de otro curso académico. Ni se nombra en la
/// lista buena; en la mala sí, para comprobar que la lista entera se rechaza.
const CURSO_EN_MARCHA: i64 = 92001;

const VARIABLE_ALCANCE: &str = "CAMPUS_USC_RS_ALCANCE";
const VARIABLE_VERTICAL: &str = "CAMPUS_USC_RS_VERTICAL";
const VARIABLE_BASE: &str = "CAMPUS_USC_RS_BASE";
const VARIABLE_FIXTURES: &str = "CAMPUS_USC_RS_FIXTURES";
const VARIABLE_AHORA: &str = "CAMPUS_USC_RS_AHORA";
const VARIABLE_CORREO: &str = "CAMPUS_USC_RS_CORREO";
const VARIABLE_TOKEN: &str = "USC_MOODLE_TOKEN";
const VARIABLE_SESION: &str = "USC_MOODLE_SESSION";

/// El reloj congelado de los dorados.
const AHORA: &str = "1765000000";

static CONTADOR: AtomicU32 = AtomicU32::new(0);

/// Una carpeta temporal propia de cada prueba, borrada al terminar.
struct Carpeta {
    ruta: PathBuf,
}

impl Carpeta {
    fn nueva(etiqueta: &str) -> Self {
        let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let ruta = std::env::temp_dir().join(format!(
            "campus-vertical-{etiqueta}-{}-{unico}",
            std::process::id()
        ));
        std::fs::create_dir_all(&ruta).expect("carpeta temporal");
        Self { ruta }
    }

    fn escribir(&self, nombre: &str, texto: &str) -> PathBuf {
        let ruta = self.ruta.join(nombre);
        std::fs::write(&ruta, texto).expect("fichero de la prueba");
        ruta
    }
}

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.ruta);
    }
}

/// La lista buena: un curso, 2025/2026.
fn lista_buena() -> String {
    json!({
        "curso_maximo_autorizado": "2025/2026",
        "cursos": [
            {"course_id": CURSO, "curso_academico": "2025/2026", "etiqueta": "asignatura de prueba"}
        ],
    })
    .to_string()
}

/// La lista con el curso en marcha: la declaración entera tiene que rechazarse al cargarla.
fn lista_con_el_curso_en_marcha() -> String {
    json!({
        "curso_maximo_autorizado": "2025/2026",
        "cursos": [
            {"course_id": CURSO_EN_MARCHA, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
        ],
    })
    .to_string()
}

/// Una respuesta del guion del servidor.
#[derive(Clone)]
struct Respuesta {
    estado: u16,
    cabeceras: Vec<(String, String)>,
    cuerpo: String,
}

impl Respuesta {
    fn json(cuerpo: impl Into<String>) -> Self {
        Self {
            estado: 200,
            cabeceras: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            cuerpo: cuerpo.into(),
        }
    }

    fn redireccion(destino: &str) -> Self {
        Self {
            estado: 302,
            cabeceras: vec![("Location".to_owned(), destino.to_owned())],
            cuerpo: String::new(),
        }
    }
}

/// Un Moodle ficticio en `127.0.0.1`: contesta un guion y apunta lo que recibe.
struct MoodleLocal {
    puerto: u16,
    peticiones: Arc<Mutex<Vec<String>>>,
    parar: Arc<AtomicBool>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl MoodleLocal {
    fn arrancar(guion: Vec<Respuesta>) -> Self {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("escuchar en 127.0.0.1");
        let puerto = escucha.local_addr().expect("dirección local").port();
        let peticiones = Arc::new(Mutex::new(Vec::new()));
        let parar = Arc::new(AtomicBool::new(false));
        let cola = Arc::new(Mutex::new(guion));
        let registro = Arc::clone(&peticiones);
        let bandera = Arc::clone(&parar);
        let hilo = std::thread::Builder::new()
            .name("moodle-ficticio-vertical".to_owned())
            .spawn(move || {
                for conexion in escucha.incoming() {
                    if bandera.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut flujo) = conexion else {
                        continue;
                    };
                    let Some(pedido) = leer_peticion(&mut flujo) else {
                        continue;
                    };
                    if let Ok(mut lista) = registro.lock() {
                        lista.push(pedido);
                    }
                    let respuesta = cola
                        .lock()
                        .ok()
                        .and_then(|mut restantes| {
                            if restantes.is_empty() {
                                None
                            } else {
                                Some(restantes.remove(0))
                            }
                        })
                        .unwrap_or_else(|| Respuesta::json("[]"));
                    let _ = escribir_respuesta(&mut flujo, &respuesta);
                }
            })
            .expect("hilo del servidor ficticio");
        Self {
            puerto,
            peticiones,
            parar,
            hilo: Some(hilo),
        }
    }

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.puerto)
    }

    fn peticiones(&self) -> Vec<String> {
        self.peticiones
            .lock()
            .map(|lista| lista.clone())
            .unwrap_or_default()
    }
}

impl Drop for MoodleLocal {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.puerto));
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

fn leer_peticion(flujo: &mut TcpStream) -> Option<String> {
    let mut crudo = Vec::new();
    let mut trozo = [0u8; 4096];
    let fin_cabeceras = loop {
        let leidos = flujo.read(&mut trozo).ok()?;
        if leidos == 0 {
            return None;
        }
        crudo.extend_from_slice(&trozo[..leidos]);
        if let Some(posicion) = crudo.windows(4).position(|ventana| ventana == b"\r\n\r\n") {
            break posicion;
        }
        if crudo.len() > 1_000_000 {
            return None;
        }
    };
    let cabeceras = String::from_utf8_lossy(&crudo[..fin_cabeceras]).to_lowercase();
    let longitud: usize = cabeceras
        .lines()
        .find_map(|linea| linea.strip_prefix("content-length:"))
        .and_then(|valor| valor.trim().parse().ok())
        .unwrap_or(0);
    let inicio = fin_cabeceras + 4;
    let mut cuerpo = crudo[inicio..].to_vec();
    while cuerpo.len() < longitud {
        let leidos = flujo.read(&mut trozo).ok()?;
        if leidos == 0 {
            break;
        }
        cuerpo.extend_from_slice(&trozo[..leidos]);
    }
    let mut completo = String::from_utf8_lossy(&crudo[..fin_cabeceras]).to_string();
    completo.push_str("\n\n");
    completo.push_str(&String::from_utf8_lossy(&cuerpo));
    // Se apunta en minúsculas: la prueba compara así y no depende de cómo capitalice cada cabecera
    // el cliente HTTP.
    Some(completo.to_lowercase())
}

fn escribir_respuesta(flujo: &mut TcpStream, respuesta: &Respuesta) -> std::io::Result<()> {
    let mut cabeza = format!("HTTP/1.1 {} Ficticio\r\n", respuesta.estado);
    for (nombre, valor) in &respuesta.cabeceras {
        cabeza.push_str(nombre);
        cabeza.push_str(": ");
        cabeza.push_str(valor);
        cabeza.push_str("\r\n");
    }
    cabeza.push_str("Content-Length: ");
    cabeza.push_str(&respuesta.cuerpo.len().to_string());
    cabeza.push_str("\r\n");
    cabeza.push_str("Connection: close\r\n\r\n");
    flujo.write_all(cabeza.as_bytes())?;
    flujo.write_all(respuesta.cuerpo.as_bytes())?;
    flujo.flush()
}

/// El contenido de `core_course_get_contents` que sirve el Campus sintético del proyecto.
fn contenido_del_curso() -> String {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/moodle/core_course_get_contents.json");
    std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()))
}

/// El sobre del AJAX de Moodle: un resultado, sin error, con el contenido dentro.
fn sobre_ajax(contenido: &str) -> String {
    format!("[{{\"error\": false, \"data\": {contenido}}}]")
}

/// El binario, con el entorno fijado en los dos sentidos.
fn orden(vertical: Option<&str>, alcance: Option<&Path>, base: Option<&str>) -> Command {
    let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
    orden.env(VARIABLE_AHORA, AHORA);
    for variable in [
        VARIABLE_FIXTURES,
        VARIABLE_VERTICAL,
        VARIABLE_ALCANCE,
        VARIABLE_BASE,
        VARIABLE_CORREO,
        VARIABLE_TOKEN,
        VARIABLE_SESION,
    ] {
        orden.env_remove(variable);
    }
    if let Some(valor) = vertical {
        orden.env(VARIABLE_VERTICAL, valor);
    }
    if let Some(ruta) = alcance {
        orden.env(VARIABLE_ALCANCE, ruta);
    }
    if let Some(base) = base {
        orden.env(VARIABLE_BASE, base);
    }
    orden
}

/// Una orden `call` de una sola vez.
fn llamar(
    vertical: Option<&str>,
    alcance: Option<&Path>,
    base: Option<&str>,
    herramienta: &str,
    argumentos: &Value,
) -> Output {
    orden(vertical, alcance, base)
        .arg("call")
        .arg(herramienta)
        .arg(argumentos.to_string())
        .output()
        .expect("la orden se ejecuta")
}

fn stderr(salida: &Output) -> String {
    String::from_utf8_lossy(&salida.stderr).to_string()
}

fn stdout(salida: &Output) -> String {
    String::from_utf8_lossy(&salida.stdout).to_string()
}

#[test]
fn la_lectura_del_curso_declarado_vuelve_por_el_camino_completo() {
    let contenido = contenido_del_curso();
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json(sobre_ajax(&contenido))]);
    let carpeta = Carpeta::nueva("camino");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let salida = llamar(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
        "list_course_contents",
        &json!({"course_id": CURSO}),
    );

    assert!(
        salida.status.success(),
        "la lectura del curso declarado tiene que contestar: {}",
        stderr(&salida)
    );
    let texto = stdout(&salida);
    // Lo que devuelve el Campus de mentira, ya normalizado por la lectura.
    assert!(texto.contains("Guía docente"), "{texto}");
    assert!(texto.contains("\"module_type\""), "{texto}");
    assert!(texto.contains("\"content_is_untrusted\": true"), "{texto}");

    // Una sola petición, y con la forma que espera Moodle para una sesión de navegador.
    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 1, "{peticiones:?}");
    let peticion = &peticiones[0];
    assert!(
        peticion.starts_with("post /lib/ajax/service.php"),
        "{peticion}"
    );
    assert!(
        peticion.contains("sesskey=sesskey-sintetica-de-prueba"),
        "{peticion}"
    );
    assert!(peticion.contains("core_course_get_contents"), "{peticion}");
    assert!(
        peticion.contains(&format!("\"courseid\":{CURSO}")),
        "{peticion}"
    );
    // Y la credencial no se ha ido de paseo a ningún sitio que no sea la cabecera Cookie: el
    // `sesskey` va en la consulta (lo exige Moodle) y la cookie en su cabecera, nada más.
    assert!(!peticion.contains("wstoken"), "{peticion}");
    assert!(
        peticion.contains("cookie: sesion-sintetica-de-prueba"),
        "{peticion}"
    );
    assert!(
        peticion.contains("x-requested-with: xmlhttprequest"),
        "{peticion}"
    );
}

#[test]
fn un_curso_que_no_esta_declarado_no_produce_ni_una_peticion() {
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json("[]")]);
    let carpeta = Carpeta::nueva("no-declarado");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let salida = llamar(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
        "list_course_contents",
        &json!({"course_id": CURSO_EN_MARCHA}),
    );

    assert!(
        !salida.status.success(),
        "un curso fuera de la lista no se lee"
    );
    let error = stderr(&salida);
    assert!(error.contains("no está declarado"), "{error}");
    assert!(
        servidor.peticiones().is_empty(),
        "el curso no declarado no puede llegar a la red: {:?}",
        servidor.peticiones()
    );
}

#[test]
fn una_lectura_sin_curso_no_produce_ni_una_peticion() {
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json("[]")]);
    let carpeta = Carpeta::nueva("sin-curso");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let salida = llamar(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
        "list_course_contents",
        &json!({}),
    );

    assert!(
        !salida.status.success(),
        "una lectura sin curso no se atiende"
    );
    assert!(
        stderr(&salida).contains("necesita el identificador de un curso declarado"),
        "{}",
        stderr(&salida)
    );
    assert!(
        servidor.peticiones().is_empty(),
        "sin curso no se sale a la red: {:?}",
        servidor.peticiones()
    );
}

#[test]
fn el_escape_de_la_funcion_nombrada_no_produce_ni_una_peticion() {
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json("[]")]);
    let carpeta = Carpeta::nueva("escape");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let salida = llamar(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
        "call_student_read",
        &json!({
            "function": "core_course_get_contents",
            "arguments": {"courseid": CURSO},
        }),
    );

    assert!(!salida.status.success(), "un escape no se atiende");
    assert!(
        stderr(&salida).contains("ninguna lista de cursos acota"),
        "{}",
        stderr(&salida)
    );
    assert!(
        servidor.peticiones().is_empty(),
        "el escape no puede llegar a la red: {:?}",
        servidor.peticiones()
    );
}

#[test]
fn una_lista_con_el_curso_en_marcha_no_arranca_y_no_pide_nada() {
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json("[]")]);
    let carpeta = Carpeta::nueva("curso-en-marcha");
    let lista = carpeta.escribir("alcance.json", &lista_con_el_curso_en_marcha());

    let salida = llamar(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
        "list_course_contents",
        &json!({"course_id": CURSO}),
    );

    assert!(
        !salida.status.success(),
        "una lista con 2026/2027 no puede cargarse"
    );
    let error = stderr(&salida);
    assert!(
        error.contains("la lista de cursos autorizados no vale"),
        "{error}"
    );
    assert!(
        servidor.peticiones().is_empty(),
        "una lista que no vale no puede producir una petición: {:?}",
        servidor.peticiones()
    );
}

#[test]
fn el_modo_real_se_queda_cerrado_y_no_pide_nada() {
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json("[]")]);
    let carpeta = Carpeta::nueva("modo-real");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let salida = llamar(
        Some("1"),
        Some(&lista),
        Some(&servidor.base()),
        "list_course_contents",
        &json!({"course_id": CURSO}),
    );

    assert!(
        !salida.status.success(),
        "el modo real no tiene sesión: se cierra"
    );
    assert!(
        stderr(&salida).contains("proveedor de sesión oficial"),
        "{}",
        stderr(&salida)
    );
    assert!(
        servidor.peticiones().is_empty(),
        "cerrado es cerrado: {:?}",
        servidor.peticiones()
    );
}

#[test]
fn una_redireccion_al_login_no_se_sigue_y_se_lee_como_sesion_caducada() {
    let servidor = MoodleLocal::arrancar(vec![Respuesta::redireccion(
        "https://cv.usc.es/login/index.php",
    )]);
    let carpeta = Carpeta::nueva("redireccion");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let salida = llamar(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
        "list_course_contents",
        &json!({"course_id": CURSO}),
    );

    assert!(
        !salida.status.success(),
        "una redirección no es una lectura"
    );
    assert!(
        stderr(&salida).contains("ha caducado"),
        "{}",
        stderr(&salida)
    );
    assert_eq!(
        servidor.peticiones().len(),
        1,
        "no se sigue la redirección: una petición y no dos"
    );
}

/// El cliente del protocolo, por stdio, como lo arranca un cliente de verdad.
struct Cliente {
    hijo: Child,
    entrada: Option<ChildStdin>,
    salida: BufReader<ChildStdout>,
}

impl Cliente {
    fn arrancar(orden: &mut Command) -> Self {
        let mut hijo = orden
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("el servidor arranca");
        let entrada = hijo.stdin.take().expect("stdin");
        let salida = BufReader::new(hijo.stdout.take().expect("stdout"));
        Self {
            hijo,
            entrada: Some(entrada),
            salida,
        }
    }

    fn enviar(&mut self, mensaje: &Value) {
        let entrada = self.entrada.as_mut().expect("la entrada sigue abierta");
        writeln!(entrada, "{mensaje}").expect("escribir");
        entrada.flush().expect("vaciar");
    }

    fn leer(&mut self) -> Value {
        let mut linea = String::new();
        let leidos = self.salida.read_line(&mut linea).expect("leer");
        assert!(leidos > 0, "el servidor cerró stdout antes de contestar");
        serde_json::from_str(linea.trim_end())
            .unwrap_or_else(|error| panic!("stdout no es JSON ({error}): {linea}"))
    }

    fn peticion(&mut self, id: i64, metodo: &str, params: &Value) -> Value {
        self.enviar(&json!({"jsonrpc": "2.0", "id": id, "method": metodo, "params": params}));
        self.leer()
    }

    fn inicializar(&mut self) -> Value {
        let respuesta = self.peticion(
            1,
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "prueba-vertical", "version": "0"},
            }),
        );
        self.enviar(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        respuesta
    }
}

impl Drop for Cliente {
    fn drop(&mut self) {
        self.entrada = None;
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
    }
}

#[test]
fn el_protocolo_mcp_usa_la_misma_guarda() {
    let contenido = contenido_del_curso();
    let servidor = MoodleLocal::arrancar(vec![Respuesta::json(sobre_ajax(&contenido))]);
    let carpeta = Carpeta::nueva("mcp");
    let lista = carpeta.escribir("alcance.json", &lista_buena());

    let mut cliente = Cliente::arrancar(&mut orden(
        Some("pruebas"),
        Some(&lista),
        Some(&servidor.base()),
    ));
    let saludo = cliente.inicializar();
    let instrucciones = saludo["result"]["instructions"]
        .as_str()
        .expect("hay instrucciones");
    // El contrato del saludo dice lo que hay: modo de pruebas, un destino local y la lista.
    assert!(instrucciones.contains("127.0.0.1"), "{instrucciones}");
    assert!(
        instrucciones.contains("lista de cursos autorizados"),
        "{instrucciones}"
    );

    // El curso declarado: la llamada pasa la guarda y vuelve con el contenido del Campus local.
    let buena = cliente.peticion(
        2,
        "tools/call",
        &json!({"name": "list_course_contents", "arguments": {"course_id": CURSO}}),
    );
    assert!(
        buena["result"]["isError"].as_bool() != Some(true),
        "la lectura declarada tiene que contestar: {buena}"
    );
    assert_eq!(servidor.peticiones().len(), 1);

    // El curso en marcha: error de herramienta, con el mensaje de la guarda, y sin petición nueva.
    let mala = cliente.peticion(
        3,
        "tools/call",
        &json!({"name": "list_course_contents", "arguments": {"course_id": CURSO_EN_MARCHA}}),
    );
    assert_eq!(mala["result"]["isError"], json!(true), "{mala}");
    let texto = mala["result"]["content"][0]["text"]
        .as_str()
        .expect("el error lleva texto");
    assert!(texto.contains("no está declarado"), "{texto}");
    assert_eq!(
        servidor.peticiones().len(),
        1,
        "el curso no declarado no puede llegar a la red: {:?}",
        servidor.peticiones()
    );
}
