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

/// El token del Campus sintético, el único que el piloto acepta.
const TOKEN_SINTETICO: &str = "fixture-token-piloto-0001";

struct Cliente {
    hijo: Child,
    entrada: Option<ChildStdin>,
    salida: BufReader<ChildStdout>,
    lineas: Vec<String>,
}

impl Cliente {
    fn arrancar() -> Self {
        Self::con_token(Some(TOKEN_SINTETICO))
    }

    /// Arranca el servidor con el estado de sesión que se pida: `None` es «sin sesión».
    fn con_token(token: Option<&str>) -> Self {
        let mut comando = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
        comando.env("CAMPUS_USC_RS_AHORA", AHORA);
        match token {
            Some(token) => {
                comando.env("USC_MOODLE_TOKEN", token);
            }
            None => {
                comando.env_remove("USC_MOODLE_TOKEN");
            }
        }
        let mut hijo = comando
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

fn bloques(resultado: &Value) -> Vec<&str> {
    resultado["result"]["content"]
        .as_array()
        .expect("la respuesta trae bloques")
        .iter()
        .map(|bloque| bloque["text"].as_str().expect("cada bloque es texto"))
        .collect()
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
    let esperados: Vec<&str> = caso["bloques"]
        .as_array()
        .expect("bloques del dorado")
        .iter()
        .map(|bloque| bloque.as_str().expect("cada bloque es texto"))
        .collect();
    assert_eq!(
        bloques(&llamada),
        esperados,
        "la respuesta por stdio tiene que ser la del oráculo, bloque a bloque"
    );
    assert_eq!(
        llamada["result"]["structuredContent"], caso["estructurado"],
        "el objeto no lleva structuredContent y el dorado tampoco"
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
    let salida = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"))
        .arg("manifest")
        .env("CAMPUS_USC_RS_AHORA", AHORA)
        .output()
        .expect("no se pudo ejecutar manifest");
    assert!(salida.status.success());
    let manifiesto: Value = serde_json::from_slice(&salida.stdout).expect("el manifiesto es JSON");
    assert_eq!(
        manifiesto["tools"].as_array().map(Vec::len),
        Some(4),
        "no se anuncian las 100 herramientas del oráculo"
    );
    assert_eq!(manifiesto["server"]["source"], "synthetic");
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

#[test]
fn una_lista_sale_en_un_bloque_por_elemento_y_con_su_estructurado() {
    // Lo que rompe clientes no es el dato, es la forma: el oráculo manda un bloque por
    // elemento y `structuredContent` `{"result": [...]}`. Quien lea `content[0].text`
    // esperando la lista entera se queda con el primer curso.
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    let dorado = dorado();
    let caso = dorado["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .find(|caso| caso["nombre"] == "cursos_en_curso")
        .expect("el caso de listado");
    let llamada = cliente.peticion(
        2,
        "tools/call",
        &json!({"name": caso["herramienta"], "arguments": caso["argumentos"]}),
    );
    assert_eq!(llamada["result"]["isError"], false);
    let esperados: Vec<&str> = caso["bloques"]
        .as_array()
        .expect("bloques del dorado")
        .iter()
        .map(|bloque| bloque.as_str().expect("cada bloque es texto"))
        .collect();
    assert_eq!(bloques(&llamada), esperados);
    assert!(esperados.len() > 1, "el caso tiene más de un curso");
    assert_eq!(
        llamada["result"]["structuredContent"], caso["estructurado"],
        "la lista viaja también como structuredContent"
    );
    assert_eq!(
        llamada["result"]["structuredContent"]["result"][0],
        serde_json::from_str::<Value>(esperados[0]).expect("el primer bloque es JSON")
    );
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn sin_sesion_el_servidor_falla_cerrado_como_el_oraculo() {
    // Sin credencial no se sirven fixtures: se dice que falta la sesión. Es el caso de una
    // instalación recién hecha, y es el que el piloto no sabía contestar.
    let mut cliente = Cliente::con_token(None);
    cliente.inicializar();
    for (indice, herramienta) in ["list_courses", "list_pending_work", "get_my_grades"]
        .into_iter()
        .enumerate()
    {
        let respuesta = cliente.peticion(
            2 + i64::try_from(indice).expect("índice"),
            "tools/call",
            &json!({"name": herramienta, "arguments": {}}),
        );
        assert_eq!(
            respuesta["result"]["isError"], true,
            "{herramienta} no puede contestar sin sesión"
        );
        assert_eq!(
            texto(&respuesta),
            format!(
                "Error executing tool {herramienta}: No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`."
            )
        );
        assert!(
            respuesta["result"].get("structuredContent").is_none(),
            "un error no lleva structuredContent"
        );
    }
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn una_credencial_que_el_campus_rechaza_tambien_falla_cerrada() {
    // «No hay sesión» y «la sesión ya no vale» son dos condiciones distintas: una herramienta
    // conectada de verdad tiene que poder distinguirlas para decidir si pide volver a entrar.
    let mut cliente = Cliente::con_token(Some("fixture-token-que-no-existe"));
    cliente.inicializar();
    let respuesta = cliente.peticion(
        2,
        "tools/call",
        &json!({"name": "list_courses", "arguments": {}}),
    );
    assert_eq!(respuesta["result"]["isError"], true);
    assert_eq!(
        texto(&respuesta),
        "Error executing tool list_courses: La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de nuevo `mcp-usc login` o configura un token válido."
    );
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}
