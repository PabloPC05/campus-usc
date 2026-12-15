//! El servidor de verdad, por stdio, como lo arranca un cliente.
//!
//! Estas pruebas hablan con el binario compilado: no tocan el manejador por dentro. Eso es a
//! propósito —lo que hay que demostrar es que el protocolo funciona sobre una tubería, que
//! stdout sale limpio y que el proceso termina cuando se cierra la entrada—, y nada de eso se
//! ve llamando a una función.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// El reloj congelado que usan los dorados del oráculo.
const AHORA: &str = "1765000000";

/// El interruptor del módulo de correo, que estas pruebas tienen que dejar **apagado**.
///
/// Sin esto, un desarrollador con `CAMPUS_USC_RS_CORREO=1` en su entorno vería cinco herramientas
/// donde estas pruebas esperan cuatro, y el árbol se pondría rojo por la configuración de una
/// persona. Una prueba que afirma el catálogo por defecto tiene que fijar el entorno por defecto.
const CORREO: &str = "CAMPUS_USC_RS_CORREO";

/// El interruptor del Campus sintético. Sin él, el binario **no tiene datos** y falla cerrado.
const FIXTURES: &str = "CAMPUS_USC_RS_FIXTURES";

/// La credencial que el entorno del oráculo puede traer. Estas pruebas exigen que **no** la haya:
/// una sesión en el entorno no es la del almacén de este equipo y no se usa.
const SESION: &str = "USC_MOODLE_SESSION";

/// Dónde se guarda la credencial y dónde la generación de la sesión. Las dos se mandan a una
/// carpeta temporal propia: una prueba no puede leer ni escribir las credenciales de quien la lanza.
const ARCHIVO: &str = "USC_CREDENTIALS_FILE";
const ESTADO: &str = "USC_SESSION_STATE_FILE";

/// La política del llavero. El producto es estricto —el llavero del sistema o nada—, y estas
/// pruebas piden el archivo privado **por su nombre**: un `cargo test` no puede leer ni escribir el
/// Keychain, el Administrador de credenciales o el Secret Service de quien lo lanza. Con la política
/// de serie, además, las pruebas no estarían aisladas entre sí: el llavero del sistema es uno solo
/// para todo el equipo, así que el token de una prueba aparecería en la siguiente. El defecto del
/// producto se comprueba en `campus-auth`
/// (`por_defecto_la_politica_es_el_llavero_o_nada`), no aquí.
const LLAVERO: &str = "USC_CREDENTIALS_KEYRING";

/// El valor que apaga el llavero del sistema (`VALOR_SIN_LLAVERO`): el archivo privado y nada más.
/// No es el defecto del producto, es el opt-in que hace que estas pruebas sean locales.
const LLAVERO_ARCHIVO: &str = "ninguno";

/// Una carpeta temporal única para esta prueba.
fn carpeta(etiqueta: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};

    static CONTADOR: AtomicU32 = AtomicU32::new(0);
    let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
    let casa = std::env::temp_dir().join(format!(
        "campus-cli-stdio-{etiqueta}-{}-{unico}",
        std::process::id()
    ));
    std::fs::create_dir_all(&casa).expect("carpeta temporal");
    casa
}

/// Deja la orden sin nada del entorno de quien lanza la prueba: sin credencial en variable, con el
/// llavero del sistema sustituido por el archivo privado de la prueba, y con el almacén y la
/// generación en una carpeta que es de la prueba.
fn aislar(orden: &mut Command, casa: &Path) {
    orden
        .env_remove(SESION)
        .env(LLAVERO, LLAVERO_ARCHIVO)
        .env(ARCHIVO, casa.join("credenciales.json"))
        .env(ESTADO, casa.join("session-state.json"));
}

/// Una orden del binario, ya aislada.
fn orden_aislada(casa: &Path) -> Command {
    let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
    orden.env("CAMPUS_USC_RS_AHORA", AHORA).env_remove(CORREO);
    aislar(&mut orden, casa);
    orden
}

struct Cliente {
    hijo: Child,
    entrada: Option<ChildStdin>,
    salida: BufReader<ChildStdout>,
    lineas: Vec<String>,
}

impl Cliente {
    /// El binario tal y como lo arranca un cliente en producción: **sin** Campus sintético.
    fn arrancar() -> Self {
        Self::arrancar_con(None)
    }

    /// El binario en modo fixtures: el único que sirve los datos del Campus inventado.
    fn arrancar_con_fixtures() -> Self {
        Self::arrancar_con(Some("1"))
    }

    fn arrancar_con(fixtures: Option<&str>) -> Self {
        let casa = carpeta("servidor");
        let mut orden = orden_aislada(&casa);
        // El entorno se fija en los dos sentidos: una prueba no puede depender de si quien la
        // lanza tiene la variable puesta en su propia sesión, ni de si tiene una credencial
        // guardada en su equipo.
        match fixtures {
            Some(valor) => orden.env(FIXTURES, valor),
            None => orden.env_remove(FIXTURES),
        };
        let mut hijo = orden
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("no se pudo arrancar el servidor");
        let entrada = hijo.stdin.take().expect("stdin");
        let salida = BufReader::new(hijo.stdout.take().expect("stdout"));
        Self {
            hijo,
            entrada: Some(entrada),
            salida,
            lineas: Vec::new(),
        }
    }

    fn enviar(&mut self, mensaje: &Value) {
        let entrada = self.entrada.as_mut().expect("la entrada sigue abierta");
        writeln!(entrada, "{mensaje}").expect("no se pudo escribir");
        entrada.flush().expect("no se pudo vaciar");
    }

    fn leer(&mut self) -> Value {
        let mut linea = String::new();
        let leidos = self.salida.read_line(&mut linea).expect("lectura");
        assert!(leidos > 0, "el servidor cerró stdout antes de contestar");
        let limpia = linea.trim_end().to_owned();
        let valor: Value = serde_json::from_str(&limpia)
            .unwrap_or_else(|error| panic!("stdout no es JSON ({error}): {limpia}"));
        self.lineas.push(limpia);
        valor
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
                "clientInfo": {"name": "prueba-stdio", "version": "0"},
            }),
        );
        self.enviar(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        respuesta
    }

    fn cerrar_entrada(&mut self) {
        self.entrada = None;
    }

    fn esperar_salida(&mut self, limite: Duration) -> std::process::ExitStatus {
        let arranque = Instant::now();
        loop {
            if let Some(estado) = self.hijo.try_wait().expect("try_wait") {
                return estado;
            }
            assert!(
                arranque.elapsed() < limite,
                "el servidor no terminó en {limite:?} tras cerrar la entrada"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Cliente {
    fn drop(&mut self) {
        self.entrada = None;
        let _ = self.hijo.kill();
        let _ = self.hijo.wait();
    }
}

fn texto(resultado: &Value) -> &str {
    resultado["result"]["content"][0]["text"]
        .as_str()
        .expect("la respuesta trae un bloque de texto")
}

fn dorado() -> Value {
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/pilot_cases.json");
    let contenido = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&contenido).expect("el dorado es JSON")
}

#[test]
fn handshake_listado_llamada_y_cierre_ordenado() {
    let mut cliente = Cliente::arrancar();
    let saludo = cliente.inicializar();
    assert_eq!(saludo["jsonrpc"], "2.0");
    assert_eq!(
        saludo["result"]["serverInfo"]["name"],
        "USC Campus (Rust, piloto)"
    );
    assert_eq!(saludo["result"]["protocolVersion"], "2025-06-18");
    assert!(
        saludo["result"]["capabilities"]["tools"].is_object(),
        "el servidor tiene que anunciar la capacidad de herramientas"
    );
    let instrucciones = saludo["result"]["instructions"]
        .as_str()
        .expect("hay instrucciones");
    assert!(
        instrucciones.contains("cuatro herramientas"),
        "las instrucciones tienen que decir cuántas hay: {instrucciones}"
    );

    let listado = cliente.peticion(2, "tools/list", &json!({}));
    let herramientas = listado["result"]["tools"]
        .as_array()
        .expect("tools/list devuelve una lista");
    let nombres: Vec<&str> = herramientas
        .iter()
        .filter_map(|herramienta| herramienta["name"].as_str())
        .collect();
    assert_eq!(
        nombres,
        vec![
            "get_my_grades",
            "list_courses",
            "list_pending_work",
            "simulate_grade"
        ]
    );
    for herramienta in herramientas {
        assert!(
            herramienta["inputSchema"]["type"] == "object",
            "cada herramienta trae su esquema de entrada"
        );
        assert_eq!(
            herramienta["annotations"]["readOnlyHint"], true,
            "todas las herramientas del piloto son de solo lectura"
        );
    }

    let dorado = dorado();
    let caso = dorado["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .find(|caso| caso["nombre"] == "pendiente_una_parte")
        .expect("el caso de referencia");
    let llamada = cliente.peticion(
        3,
        "tools/call",
        &json!({"name": caso["herramienta"], "arguments": caso["argumentos"]}),
    );
    assert_eq!(llamada["result"]["isError"], false);
    assert_eq!(
        texto(&llamada),
        caso["texto"].as_str().expect("texto del dorado"),
        "la respuesta por stdio tiene que ser la del oráculo"
    );

    cliente.cerrar_entrada();
    let estado = cliente.esperar_salida(Duration::from_secs(10));
    assert!(
        estado.success(),
        "el servidor tiene que salir con 0 al cerrar la entrada"
    );
}

#[test]
fn stdout_solo_lleva_mensajes_json_del_protocolo() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    cliente.peticion(2, "tools/list", &json!({}));
    cliente.peticion(
        3,
        "tools/call",
        &json!({"name": "list_pending_work", "arguments": {"limit": 1}}),
    );
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
    assert_eq!(
        cliente.lineas.len(),
        3,
        "ni un aviso ni un banner en stdout"
    );
    for linea in &cliente.lineas {
        let valor: Value = serde_json::from_str(linea).expect("cada línea es JSON");
        assert_eq!(valor["jsonrpc"], "2.0", "cada línea es JSON-RPC: {linea}");
    }
}

#[test]
fn una_herramienta_que_no_existe_se_contesta_como_el_oraculo() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    let respuesta = cliente.peticion(
        2,
        "tools/call",
        &json!({"name": "preview_exam_planning", "arguments": {}}),
    );
    assert_eq!(respuesta["result"]["isError"], true);
    assert_eq!(texto(&respuesta), "Unknown tool: preview_exam_planning");
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn un_argumento_invalido_devuelve_el_mensaje_del_oraculo_sin_tumbar_el_servidor() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    let respuesta = cliente.peticion(
        2,
        "tools/call",
        &json!({"name": "simulate_grade", "arguments": {"parts": []}}),
    );
    assert_eq!(respuesta["result"]["isError"], true);
    assert_eq!(
        texto(&respuesta),
        "Error executing tool simulate_grade: parts necesita al menos una parte con su peso, por ejemplo peso 100"
    );
    let listado = cliente.peticion(3, "tools/list", &json!({}));
    assert_eq!(listado["result"]["tools"].as_array().map(Vec::len), Some(4));
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn sin_peticiones_no_escribe_nada_y_sale_al_cerrar_la_entrada() {
    let mut cliente = Cliente::arrancar();
    cliente.cerrar_entrada();
    let estado = cliente.esperar_salida(Duration::from_secs(10));
    assert!(estado.success(), "sin entrada, el servidor sale con 0");
    assert!(
        cliente.lineas.is_empty(),
        "un servidor en reposo no escribe en stdout ni arranca nada"
    );
}

#[test]
fn la_orden_manifest_imprime_solo_las_cuatro_herramientas() {
    let manifiesto = manifiesto_con(None);
    assert_eq!(
        manifiesto["tools"].as_array().map(Vec::len),
        Some(4),
        "no se anuncian las 100 herramientas del oráculo"
    );
    assert_eq!(
        manifiesto["server"]["source"], "closed",
        "sin fixtures no hay datos sintéticos que anunciar"
    );
    let con_fixtures = manifiesto_con(Some("1"));
    assert_eq!(
        con_fixtures["tools"].as_array().map(Vec::len),
        Some(4),
        "el modo fixtures anuncia las mismas cuatro"
    );
    assert_eq!(con_fixtures["server"]["source"], "synthetic");
}

fn manifiesto_con(fixtures: Option<&str>) -> Value {
    let casa = carpeta("manifest");
    manifiesto_en(&casa, fixtures)
}

/// El manifiesto de un almacén concreto, por si la prueba guardó antes una credencial.
fn manifiesto_en(casa: &std::path::Path, fixtures: Option<&str>) -> Value {
    let mut orden = orden_aislada(casa);
    orden.arg("manifest");
    match fixtures {
        Some(valor) => orden.env(FIXTURES, valor),
        None => orden.env_remove(FIXTURES),
    };
    let salida = orden.output().expect("no se pudo ejecutar manifest");
    assert!(salida.status.success());
    serde_json::from_slice(&salida.stdout).expect("el manifiesto es JSON")
}

/// La salida de `doctor` para un almacén concreto, en líneas.
fn doctor_en(casa: &std::path::Path, fixtures: Option<&str>) -> Vec<String> {
    let mut orden = orden_aislada(casa);
    orden.arg("doctor");
    match fixtures {
        Some(valor) => orden.env(FIXTURES, valor),
        None => orden.env_remove(FIXTURES),
    };
    let salida = orden.output().expect("no se pudo ejecutar doctor");
    assert!(salida.status.success(), "doctor sale con 0");
    String::from_utf8(salida.stdout)
        .expect("la salida es texto")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Ejecuta `acceso` con lo que se le pase por la entrada estándar.
fn entrar_con(casa: &std::path::Path, entrada: &str) -> std::process::Output {
    use std::io::Write as _;

    let mut orden = orden_aislada(casa);
    orden
        .arg("acceso")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut hijo = orden.spawn().expect("no se pudo ejecutar acceso");
    {
        let mut tuberia = hijo.stdin.take().expect("stdin");
        tuberia
            .write_all(entrada.as_bytes())
            .expect("no se pudo escribir el token");
    }
    hijo.wait_with_output().expect("acceso termina")
}

/// Ejecuta `salir` sobre un almacén concreto.
fn salir_en(casa: &std::path::Path) -> std::process::Output {
    let mut orden = orden_aislada(casa);
    orden.arg("salir");
    orden.output().expect("no se pudo ejecutar salir")
}

#[test]
fn sin_el_interruptor_de_fixtures_toda_llamada_falla_cerrada() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    // Las cuatro se anuncian —el oráculo también las anuncia sin sesión—, pero las tres que leen
    // del Campus no contestan datos: no hay credencial y el programa no inventa un Campus para
    // disimularlo. `simulate_grade` no está aquí porque no lee nada: calcula sobre sus argumentos.
    for (indice, herramienta) in ["list_courses", "list_pending_work", "get_my_grades"]
        .into_iter()
        .enumerate()
    {
        let respuesta = cliente.peticion(
            10 + i64::try_from(indice).expect("índice pequeño"),
            "tools/call",
            &json!({"name": herramienta, "arguments": {}}),
        );
        assert_eq!(
            respuesta["result"]["isError"], true,
            "{herramienta} no puede contestar datos sin sesión"
        );
        let texto = texto(&respuesta);
        assert!(
            texto.contains("No hay una sesión del Campus Virtual"),
            "{herramienta} tiene que fallar con el mensaje del oráculo: {texto}"
        );
        assert!(
            !texto.contains("G2021V01") && !texto.contains("event_id"),
            "{herramienta} no puede dejar escapar datos de las fixtures: {texto}"
        );
    }
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn con_el_interruptor_de_fixtures_las_lecturas_contestan_el_campus_inventado() {
    let mut cliente = Cliente::arrancar_con_fixtures();
    cliente.inicializar();
    let respuesta = cliente.peticion(
        20,
        "tools/call",
        &json!({"name": "list_courses", "arguments": {}}),
    );
    assert_eq!(respuesta["result"]["isError"], false);
    let valor: Value =
        serde_json::from_str(texto(&respuesta)).expect("la respuesta es el JSON del oráculo");
    // `content[0].text` es el valor **sin** envolver, como en los dorados.
    let cursos = valor
        .as_array()
        .expect("el texto de content[0].text es la lista de cursos");
    assert!(!cursos.is_empty(), "el Campus sintético tiene cursos");
    // Y el texto de `content[0].text` sigue siendo el del oráculo, sin envolver.
    let propiedades = respuesta["result"]["structuredContent"]["result"]
        .as_array()
        .map(Vec::len);
    assert_eq!(
        propiedades,
        Some(cursos.len()),
        "structuredContent lleva el mismo resultado que el texto"
    );
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn negotiate_la_version_con_los_clientes_que_hay() {
    // Las tres revisiones con las que hablan los clientes actuales se aceptan tal cual; una más
    // nueva se contesta con la más alta que el SDK sabe hablar, que es lo que pide el protocolo.
    for version in ["2024-11-05", "2025-03-26", "2025-06-18"] {
        let mut cliente = Cliente::arrancar();
        let saludo = cliente.peticion(
            1,
            "initialize",
            &json!({
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": {"name": "prueba-version", "version": "0"},
            }),
        );
        assert_eq!(
            saludo["result"]["protocolVersion"], version,
            "el servidor tiene que aceptar {version} tal cual"
        );
        cliente.cerrar_entrada();
        assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
    }

    let mut cliente = Cliente::arrancar();
    let saludo = cliente.peticion(
        1,
        "initialize",
        &json!({
            "protocolVersion": "2099-01-01",
            "capabilities": {},
            "clientInfo": {"name": "prueba-version", "version": "0"},
        }),
    );
    let negociada = saludo["result"]["protocolVersion"]
        .as_str()
        .expect("hay versión negociada");
    assert_ne!(
        negociada, "2099-01-01",
        "no se puede aceptar una revisión que no existe"
    );
    let listado = cliente.peticion(2, "tools/list", &json!({}));
    assert_eq!(listado["result"]["tools"].as_array().map(Vec::len), Some(4));
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

// --- el tercer modo: el acceso local -----------------------------------------------------------

/// El token del alumno de mentira. No es de nadie y no existe en la USC.
const TOKEN: &str = "token-sintetico-0123456789";

#[test]
fn sin_credencial_doctor_dice_cerrado_y_no_hay_red() {
    let casa = carpeta("doctor-cerrado");
    let lineas = doctor_en(&casa, None);
    assert_eq!(
        lineas[0],
        "transporte: cerrado (sin sesión, toda llamada falla cerrada)"
    );
    assert!(
        lineas.iter().any(|linea| linea == "red: ninguna"),
        "{lineas:?}"
    );
    assert!(
        lineas
            .iter()
            .any(|linea| linea.contains("no hay ninguna credencial en el almacén")),
        "doctor tiene que decir por qué está cerrado: {lineas:?}"
    );
}

#[test]
fn con_el_interruptor_de_fixtures_doctor_lo_dice_y_no_hay_red() {
    let casa = carpeta("doctor-fixtures");
    let lineas = doctor_en(&casa, Some("1"));
    assert_eq!(
        lineas[0],
        "transporte: sintético (fixtures, sin red, sin credenciales)"
    );
    assert!(lineas.iter().any(|linea| linea == "red: ninguna"));
}

#[test]
fn la_orden_acceso_guarda_el_token_y_el_binario_pasa_a_modo_acceso() {
    let casa = carpeta("acceso");
    // Antes de entrar, cerrado; el manifiesto lo dice.
    assert_eq!(manifiesto_en(&casa, None)["server"]["source"], "closed");

    let salida = entrar_con(&casa, &format!("{TOKEN}\n"));
    assert!(
        salida.status.success(),
        "acceso termina bien: {}",
        String::from_utf8_lossy(&salida.stderr)
    );
    let resumen = String::from_utf8(salida.stdout).expect("texto");
    assert!(resumen.contains("pasted_rest_token"), "{resumen}");
    assert!(
        !resumen.contains(TOKEN),
        "el resumen no puede llevar el token: {resumen}"
    );
    assert!(
        !String::from_utf8_lossy(&salida.stderr).contains(TOKEN),
        "ni el error"
    );

    // La credencial está en el archivo privado de la carpeta de la prueba (no hay llavero aquí).
    let guardado = std::fs::read_to_string(casa.join("credenciales.json")).expect("hay almacén");
    assert!(guardado.contains(TOKEN), "el token quedó guardado");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let permisos = std::fs::metadata(casa.join("credenciales.json"))
            .expect("el archivo existe")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            permisos, 0o600,
            "la credencial es de su dueño y de nadie más"
        );
    }

    // Y ahora el binario está en modo acceso: `doctor` y `manifest` lo dicen, sin el token.
    let lineas = doctor_en(&casa, None);
    assert_eq!(
        lineas[0],
        "transporte: acceso local (token REST del almacén)"
    );
    assert!(
        lineas
            .iter()
            .any(|linea| linea.starts_with("red: solo https://cv.usc.es")),
        "{lineas:?}"
    );
    assert!(
        lineas
            .iter()
            .any(|linea| linea.contains("credencial: private_file")),
        "{lineas:?}"
    );
    for linea in &lineas {
        assert!(
            !linea.contains(TOKEN),
            "doctor no imprime el token: {linea}"
        );
    }
    let manifiesto = manifiesto_en(&casa, None);
    assert_eq!(manifiesto["server"]["source"], "access");
    assert_eq!(
        manifiesto["tools"].as_array().map(Vec::len),
        Some(4),
        "el modo acceso no añade ni quita herramientas"
    );
    let publicado = manifiesto.to_string();
    assert!(
        !publicado.contains(TOKEN),
        "el manifiesto no lleva el token"
    );

    // Cerrar sesión lo deja cerrado otra vez.
    let salida = salir_en(&casa);
    assert!(salida.status.success());
    assert!(!String::from_utf8_lossy(&salida.stdout).contains(TOKEN));
    let lineas = doctor_en(&casa, None);
    assert_eq!(
        lineas[0],
        "transporte: cerrado (sin sesión, toda llamada falla cerrada)"
    );
    assert!(
        !std::fs::read_to_string(casa.join("credenciales.json"))
            .unwrap_or_default()
            .contains(TOKEN),
        "cerrar sesión borra la credencial"
    );
}

#[test]
fn en_modo_fixtures_una_credencial_guardada_no_hace_hablar_con_el_campus() {
    let casa = carpeta("fixtures-manda");
    assert!(entrar_con(&casa, &format!("{TOKEN}\n")).status.success());
    // Con el interruptor puesto, el modo es fixtures aunque haya credencial: quien mide la paridad
    // no puede acabar hablando con el Campus por tener una sesión guardada.
    let lineas = doctor_en(&casa, Some("1"));
    assert_eq!(
        lineas[0],
        "transporte: sintético (fixtures, sin red, sin credenciales)"
    );
    assert!(
        lineas
            .iter()
            .any(|linea| linea.contains("la credencial del almacén no se usa")),
        "{lineas:?}"
    );
    assert!(
        lineas.iter().any(|linea| linea == "red: ninguna"),
        "en modo fixtures no hay red aunque haya token: {lineas:?}"
    );
    assert_eq!(
        manifiesto_en(&casa, Some("1"))["server"]["source"],
        "synthetic"
    );
    for linea in &lineas {
        assert!(!linea.contains(TOKEN));
    }
}

#[test]
fn un_token_vacio_no_se_guarda_y_el_binario_sigue_cerrado() {
    let casa = carpeta("token-vacio");
    let salida = entrar_con(&casa, "   \n");
    assert_eq!(
        salida.status.code(),
        Some(65),
        "un token vacío no es una entrada válida"
    );
    let error = String::from_utf8_lossy(&salida.stderr);
    assert!(error.contains("El token está vacío"), "{error}");
    assert!(
        salida.stdout.is_empty(),
        "no se anuncia una sesión que no hay"
    );
    assert!(!casa.join("credenciales.json").exists());
    assert_eq!(manifiesto_en(&casa, None)["server"]["source"], "closed");
}

#[test]
fn una_credencial_del_entorno_no_enciende_el_acceso_ni_se_anuncia() {
    let casa = carpeta("entorno");
    let mut orden = orden_aislada(&casa);
    orden
        .arg("doctor")
        .env(SESION, "MoodleSession=de-otro-sitio");
    let salida = orden.output().expect("doctor termina");
    assert!(salida.status.success());
    let texto = String::from_utf8(salida.stdout).expect("texto");
    assert!(
        texto.starts_with("transporte: cerrado"),
        "una variable de entorno no enciende el acceso: {texto}"
    );
    assert!(
        texto.contains("USC_MOODLE_SESSION está puesta y no se usa"),
        "doctor tiene que decir que la vio y no la usa: {texto}"
    );
    assert!(!texto.contains("de-otro-sitio"), "ni repetir el valor");
    // Y el manifiesto tampoco la anuncia.
    let mut orden = orden_aislada(&casa);
    orden
        .arg("manifest")
        .env(SESION, "MoodleSession=de-otro-sitio");
    let salida = orden.output().expect("manifest termina");
    let manifiesto: Value = serde_json::from_slice(&salida.stdout).expect("JSON");
    assert_eq!(manifiesto["server"]["source"], "closed");
}
