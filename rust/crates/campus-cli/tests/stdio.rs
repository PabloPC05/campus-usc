//! El servidor de verdad, por stdio, como lo arranca un cliente.
//!
//! Estas pruebas hablan con el binario compilado: no tocan el manejador por dentro. Eso es a
//! propósito —lo que hay que demostrar es que el protocolo funciona sobre una tubería, que
//! stdout sale limpio y que el proceso termina cuando se cierra la entrada—, y nada de eso se
//! ve llamando a una función.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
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
        let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
        orden.env("CAMPUS_USC_RS_AHORA", AHORA).env_remove(CORREO);
        // El entorno se fija en los dos sentidos: una prueba no puede depender de si quien la
        // lanza tiene la variable puesta en su propia sesión.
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
    let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
    orden
        .arg("manifest")
        .env("CAMPUS_USC_RS_AHORA", AHORA)
        .env_remove(CORREO);
    match fixtures {
        Some(valor) => orden.env(FIXTURES, valor),
        None => orden.env_remove(FIXTURES),
    };
    let salida = orden.output().expect("no se pudo ejecutar manifest");
    assert!(salida.status.success());
    serde_json::from_slice(&salida.stdout).expect("el manifiesto es JSON")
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
    // Un bloque por elemento, como el oráculo: `content[0].text` es el primer curso, no el array
    // entero. Lo mide `fixtures/golden/cable_listas.json`.
    let bloques = respuesta["result"]["content"]
        .as_array()
        .expect("content es una lista de bloques");
    let cursos: Vec<Value> = bloques
        .iter()
        .map(|bloque| {
            assert_eq!(bloque["type"], "text", "los bloques son de texto");
            serde_json::from_str(bloque["text"].as_str().expect("cada bloque trae texto"))
                .expect("cada bloque es el JSON de un curso")
        })
        .collect();
    assert!(
        cursos.len() > 1,
        "el Campus sintético tiene más de un curso, así que hay más de un bloque"
    );
    assert_eq!(cursos[0]["short_name"], "G2021V01");
    // Y `structuredContent` lleva la lista entera, que es lo que valida contra `outputSchema`.
    let estructurado = respuesta["result"]["structuredContent"]["result"]
        .as_array()
        .expect("structuredContent.result es la lista de cursos");
    assert_eq!(
        estructurado, &cursos,
        "structuredContent lleva el mismo resultado que los bloques"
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
