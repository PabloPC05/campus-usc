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

/// La lista de cursos autorizados. Ninguna de estas pruebas prueba el corte vertical, así que se
/// quita: si alguien la tiene puesta en su sesión, el catálogo por defecto no cambiaría pero sí lo
/// que contesta cada lectura, y una prueba no puede depender de la configuración de una persona.
const ALCANCE: &str = "CAMPUS_USC_RS_ALCANCE";

/// La variable que dice qué credencial sintética hay: ausente, válida o rechazada.
const TOKEN: &str = "USC_MOODLE_TOKEN";

/// El token del Campus sintético, el único que el piloto acepta.
const TOKEN_SINTETICO: &str = "fixture-token-piloto-0001";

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
        orden
            .env("CAMPUS_USC_RS_AHORA", AHORA)
            .env_remove(CORREO)
            .env_remove(ALCANCE)
            .env_remove(TOKEN);
        // El entorno se fija en los dos sentidos: una prueba no puede depender de si quien la
        // lanza tiene la variable puesta en su propia sesión.
        match fixtures {
            Some(valor) => orden.env(FIXTURES, valor),
            None => orden.env_remove(FIXTURES),
        };
        Self::lanzar(orden)
    }

    /// El binario en modo fixtures con el estado de sesión que se pida.
    ///
    /// `None` es «sin sesión» y un token que el Campus sintético no conoce es «credencial
    /// rechazada»: son las dos condiciones que el contrato distingue, y las dos fallan cerradas.
    /// El módulo de correo se deja apagado, para no depender de la sesión de quien lanza.
    fn con_token(token: Option<&str>) -> Self {
        let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
        orden
            .env("CAMPUS_USC_RS_AHORA", AHORA)
            .env(FIXTURES, "1")
            .env_remove(CORREO)
            .env_remove(ALCANCE);
        match token {
            Some(valor) => orden.env(TOKEN, valor),
            None => orden.env_remove(TOKEN),
        };
        Self::lanzar(orden)
    }

    /// Arranca el proceso ya configurado y se queda con sus tubos.
    fn lanzar(mut orden: Command) -> Self {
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

/// Los bloques de `content` que el oráculo manda para un caso del dorado.
///
/// El dorado del producto guarda el **valor** serializado (`texto`), no el cable: quien reparte la
/// lista en un bloque por elemento es FastMCP, y esa captura vive en `cable_listas.json`. Cuando un
/// dorado sí trae `bloques` (capturado del cable) se usan tal cual; si sólo trae `texto`, se deriva
/// la misma forma —un bloque por elemento si es una lista, uno solo si es un objeto— para no
/// inventar datos: el contenido es exactamente el del oráculo.
fn bloques_esperados(caso: &Value) -> Vec<String> {
    if let Some(bloques) = caso["bloques"].as_array() {
        return bloques
            .iter()
            .map(|bloque| bloque.as_str().expect("cada bloque es texto").to_owned())
            .collect();
    }
    let texto = caso["texto"]
        .as_str()
        .expect("el dorado trae el valor del caso");
    let valor: Value = serde_json::from_str(texto).expect("el dorado trae JSON válido");
    match valor {
        Value::Array(elementos) => elementos
            .iter()
            .map(|elemento| {
                serde_json::to_string_pretty(elemento).expect("un elemento siempre serializa")
            })
            .collect(),
        otro => vec![serde_json::to_string_pretty(&otro).expect("el valor siempre serializa")],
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
    let esperados = bloques_esperados(caso);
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
        .env_remove(CORREO)
        .env_remove(ALCANCE);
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

// ---------------------------------------------------------------------------------------------
// Recursos y prompts: la otra mitad de la superficie MCP, por el cable.
//
// Son texto local, así que tienen que contestar igual con el Campus sintético y sin él. Eso se
// comprueba en las dos ramas a propósito: si algún día un cuerpo empezara a depender de una sesión,
// una de las dos se pondría roja.
// ---------------------------------------------------------------------------------------------

/// El saludo anuncia recursos y prompts, y con la misma forma que el oráculo.
#[test]
fn el_saludo_anuncia_recursos_y_prompts() {
    let mut cliente = Cliente::arrancar();
    let saludo = cliente.inicializar();
    let capacidades = &saludo["result"]["capabilities"];
    assert_eq!(
        capacidades["resources"]["subscribe"], false,
        "el piloto no notifica cambios de recursos: no los hay"
    );
    assert_eq!(capacidades["resources"]["listChanged"], false);
    assert_eq!(capacidades["prompts"]["listChanged"], false);
    assert_eq!(capacidades["tools"]["listChanged"], false);
    assert!(
        capacidades["resources"].is_object() && capacidades["prompts"].is_object(),
        "las dos capacidades tienen que anunciarse: {capacidades}"
    );
    let instrucciones = saludo["result"]["instructions"]
        .as_str()
        .expect("hay instrucciones");
    assert!(
        instrucciones.contains("cuatro herramientas"),
        "las instrucciones siguen diciendo cuántas herramientas hay: {instrucciones}"
    );
}

/// `resources/list` y `resources/read` por stdio, con el texto exacto del oráculo.
#[test]
fn los_recursos_se_listan_y_se_leen_por_stdio() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();

    let listado = cliente.peticion(2, "resources/list", &json!({}));
    let recursos = listado["result"]["resources"]
        .as_array()
        .expect("resources/list devuelve una lista");
    let uris: Vec<&str> = recursos
        .iter()
        .filter_map(|recurso| recurso["uri"].as_str())
        .collect();
    assert_eq!(
        uris,
        vec!["usc://safety", "usc://workflows"],
        "se anuncian los dos recursos servidos, en el orden del oráculo"
    );
    assert_eq!(recursos[0]["name"], "mcp_usc_safety");
    assert_eq!(recursos[0]["title"], "Contrato de seguridad");
    assert_eq!(recursos[0]["mimeType"], "text/markdown");
    assert_eq!(recursos[1]["mimeType"], "application/json");

    let leido = cliente.peticion(3, "resources/read", &json!({"uri": "usc://safety"}));
    let contenido = &leido["result"]["contents"][0];
    assert_eq!(contenido["uri"], "usc://safety");
    assert_eq!(contenido["mimeType"], "text/markdown");
    let cuerpo = contenido["text"].as_str().expect("el cuerpo es texto");
    assert!(
        cuerpo.starts_with("# Contrato de seguridad de mcp-usc\n"),
        "el cuerpo del oráculo empieza así: {cuerpo:.60}"
    );
    assert!(
        cuerpo.contains("Este recurso es local, estático y no contacta con Moodle ni con la USC."),
        "el cuerpo del oráculo termina con su promesa de no tocar la red"
    );

    // El catálogo de flujos se sirve tal cual: es JSON válido y habla de los cuatro prompts.
    let flujos = cliente.peticion(4, "resources/read", &json!({"uri": "usc://workflows"}));
    let texto = flujos["result"]["contents"][0]["text"]
        .as_str()
        .expect("el catálogo es texto");
    let catalogo: Value = serde_json::from_str(texto).expect("el catálogo es JSON");
    assert_eq!(
        catalogo["prompts"].as_array().map(Vec::len),
        Some(4),
        "el catálogo describe los cuatro prompts"
    );
    assert_eq!(catalogo["network_contacted"], false);
}

/// Los dos recursos que el piloto no sirve se explican; un `uri` inventado, no se inventa.
#[test]
fn los_recursos_excluidos_se_explican_en_vez_de_fingirse() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    for uri in ["usc://about", "usc://compatibility"] {
        let respuesta = cliente.peticion(2, "resources/read", &json!({"uri": uri}));
        let mensaje = respuesta["error"]["message"]
            .as_str()
            .unwrap_or_else(|| panic!("{uri} tiene que contestar un error: {respuesta}"));
        assert_eq!(respuesta["error"]["code"], -32602);
        assert!(
            mensaje.contains(uri),
            "el error tiene que decir qué recurso no se sirve: {mensaje}"
        );
        assert!(
            mensaje.contains("docs/RECURSOS-PROMPTS.md"),
            "el error tiene que remitir a la razón escrita: {mensaje}"
        );
        assert!(
            mensaje.contains("100 herramientas"),
            "y a que el cuerpo enumera herramientas que aquí no están: {mensaje}"
        );
    }
    let inventado = cliente.peticion(9, "resources/read", &json!({"uri": "usc://inventado"}));
    assert_eq!(inventado["error"]["code"], -32602);
    assert_eq!(
        inventado["error"]["message"],
        "Unknown resource: usc://inventado"
    );
}

/// `prompts/list` y `prompts/get` por stdio, con los valores por defecto del oráculo.
#[test]
fn los_prompts_se_listan_y_se_renderean_por_stdio() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();

    let listado = cliente.peticion(2, "prompts/list", &json!({}));
    let prompts = listado["result"]["prompts"]
        .as_array()
        .expect("prompts/list devuelve una lista");
    let nombres: Vec<&str> = prompts
        .iter()
        .filter_map(|prompt| prompt["name"].as_str())
        .collect();
    assert_eq!(
        nombres,
        vec![
            "daily_briefing",
            "exam_planning",
            "assignment_review",
            "prepare_assignment_submission"
        ]
    );
    assert_eq!(prompts[0]["title"], "Resumen académico");
    assert_eq!(
        prompts[0]["arguments"][0]["name"], "days",
        "el primer argumento del oráculo"
    );
    assert_eq!(prompts[0]["arguments"][0]["required"], false);
    assert_eq!(
        prompts[1]["arguments"][0]["required"], true,
        "academic_year es obligatorio en el oráculo"
    );

    // Sin argumentos: los valores por defecto, que son los del oráculo.
    let diario = cliente.peticion(3, "prompts/get", &json!({"name": "daily_briefing"}));
    assert_eq!(
        diario["result"]["description"],
        "Prioriza pendientes, calendario, avisos y notificaciones mediante lecturas puras."
    );
    let mensajes = diario["result"]["messages"]
        .as_array()
        .expect("el resultado trae mensajes");
    assert_eq!(mensajes.len(), 1, "el oráculo devuelve un solo mensaje");
    assert_eq!(mensajes[0]["role"], "user");
    let cuerpo = mensajes[0]["content"]["text"].as_str().expect("texto");
    assert!(cuerpo.starts_with("Prepara mi resumen académico de los próximos 7 días"));
    assert!(cuerpo.contains("include_archived=false"));
    assert!(cuerpo.contains("list_pending_work(days=7, include_overdue=true)"));
    assert!(
        diario["result"].get("resultType").is_none(),
        "un cliente 2025-06-18 no recibe resultType"
    );

    // Con argumentos obligatorios.
    let examenes = cliente.peticion(
        4,
        "prompts/get",
        &json!({"name": "exam_planning", "arguments": {"academic_year": "2025/2026"}}),
    );
    let cuerpo = examenes["result"]["messages"][0]["content"]["text"]
        .as_str()
        .expect("texto");
    assert!(cuerpo.starts_with("Construye mi plan de exámenes del curso académico 2025/2026."));
    assert!(cuerpo.contains(r#"get_my_official_exam_schedule(academic_year="2025/2026")"#));

    // El identificador de una entrega va como número, y el cambio por defecto entrecomillado.
    let entrega = cliente.peticion(
        5,
        "prompts/get",
        &json!({"name": "prepare_assignment_submission", "arguments": {"assignment_id": 42}}),
    );
    let cuerpo = entrega["result"]["messages"][0]["content"]["text"]
        .as_str()
        .expect("texto");
    assert!(cuerpo.contains("la tarea 42."));
    assert!(cuerpo.contains(r#"(dato literal): "revisar la entrega""#));
}

/// Los argumentos que el oráculo rechaza se rechazan aquí, con su mismo mensaje.
#[test]
fn los_argumentos_invalidos_de_un_prompt_se_rechazan() {
    let mut cliente = Cliente::arrancar();
    cliente.inicializar();
    let casos = [
        (
            json!({"name": "daily_briefing", "arguments": {"days": 0}}),
            "days debe estar entre 1 y 90",
        ),
        (
            json!({"name": "exam_planning", "arguments": {}}),
            "Missing required arguments: {'academic_year'}",
        ),
        (
            json!({"name": "exam_planning", "arguments": {"academic_year": "2025/2027"}}),
            "academic_year debe tener formato consecutivo YYYY/YYYY",
        ),
        (
            json!({"name": "assignment_review", "arguments": {"days": 91}}),
            "days debe estar entre 1 y 90",
        ),
    ];
    for (indice, (parametros, esperado)) in casos.into_iter().enumerate() {
        let id = 10 + i64::try_from(indice).expect("índice pequeño");
        let respuesta = cliente.peticion(id, "prompts/get", &parametros);
        assert_eq!(respuesta["error"]["code"], -32602, "{parametros}");
        assert_eq!(respuesta["error"]["message"], esperado, "{parametros}");
    }
    let desconocido = cliente.peticion(20, "prompts/get", &json!({"name": "no_existe"}));
    assert_eq!(
        desconocido["error"]["message"], "Unknown prompt: no_existe",
        "el mensaje del oráculo cuando el nombre no existe"
    );
}

/// Los recursos y los prompts contestan igual con el Campus sintético encendido.
///
/// Son texto local: si alguna vez dejaran de serlo, esta prueba y la de arriba dirían cosas
/// distintas y una de las dos se pondría roja.
#[test]
fn recursos_y_prompts_no_dependen_del_modo_fixtures() {
    let mut cerrado = Cliente::arrancar();
    cerrado.inicializar();
    let mut sintetico = Cliente::arrancar_con_fixtures();
    sintetico.inicializar();

    let listado_cerrado = cerrado.peticion(2, "resources/list", &json!({}));
    let listado_sintetico = sintetico.peticion(2, "resources/list", &json!({}));
    assert_eq!(listado_cerrado["result"], listado_sintetico["result"]);

    for (indice, uri) in ["usc://safety", "usc://workflows"].into_iter().enumerate() {
        let id = 10 + i64::try_from(indice).expect("índice pequeño");
        let uno = cerrado.peticion(id, "resources/read", &json!({"uri": uri}));
        let otro = sintetico.peticion(id, "resources/read", &json!({"uri": uri}));
        assert_eq!(uno["result"], otro["result"], "{uri} cambia con el modo");
    }

    let prompts_cerrado = cerrado.peticion(3, "prompts/list", &json!({}));
    let prompts_sintetico = sintetico.peticion(3, "prompts/list", &json!({}));
    assert_eq!(prompts_cerrado["result"], prompts_sintetico["result"]);

    let uno = cerrado.peticion(4, "prompts/get", &json!({"name": "assignment_review"}));
    let otro = sintetico.peticion(4, "prompts/get", &json!({"name": "assignment_review"}));
    assert_eq!(uno["result"], otro["result"]);
}

/// `manifest` publica también los recursos y los prompts, y solo los servidos.
#[test]
fn el_manifiesto_publica_recursos_y_prompts_servidos() {
    let manifiesto = manifiesto_con(None);
    assert_eq!(manifiesto["counts"]["tools"], 4);
    assert_eq!(
        manifiesto["counts"]["resources"], 2,
        "los dos recursos servidos, no los cuatro del oráculo"
    );
    assert_eq!(manifiesto["counts"]["prompts"], 4);
    let uris: Vec<&str> = manifiesto["resources"]
        .as_array()
        .expect("resources es una lista")
        .iter()
        .filter_map(|recurso| recurso["uri"].as_str())
        .collect();
    assert_eq!(uris, vec!["usc://safety", "usc://workflows"]);
    let nombres: Vec<&str> = manifiesto["prompts"]
        .as_array()
        .expect("prompts es una lista")
        .iter()
        .filter_map(|prompt| prompt["name"].as_str())
        .collect();
    assert_eq!(
        nombres,
        vec![
            "daily_briefing",
            "exam_planning",
            "assignment_review",
            "prepare_assignment_submission"
        ]
    );
    // El manifiesto no lleva el inventario del oráculo: ni los dos recursos excluidos ni sus 100
    // herramientas tienen que aparecer por aquí.
    let serializado = manifiesto.to_string();
    assert!(!serializado.contains("usc://about"));
    assert!(!serializado.contains("usc://compatibility"));
    assert!(!serializado.contains("send_message"));
}

#[test]
fn la_pantalla_de_acceso_sale_del_binario_y_no_de_una_prueba() {
    // La pantalla de acceso y configuración es la única interfaz de esta fase: tiene que poder
    // pedirse al binario, no solo desde una prueba de `campus-ui`.
    let salida = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"))
        .args(["call", "correo_motor_estado", "--humano", "--acceso"])
        .env("CAMPUS_USC_RS_AHORA", AHORA)
        .env(CORREO, "1")
        .env_remove(ALCANCE)
        .output()
        .expect("no se pudo ejecutar la orden");
    assert!(salida.status.success());
    let texto = String::from_utf8_lossy(&salida.stdout);
    assert!(texto.contains("Estado del módulo"), "{texto}");
    assert!(texto.contains("Acceso y configuración"), "{texto}");
    // Y lo que no hay se dice que no hay: ni una vía elegida, ni una dirección, ni un token.
    assert!(texto.contains("no configurado"), "{texto}");
    assert!(
        !texto.contains('@'),
        "la pantalla no puede enseñar direcciones: {texto}"
    );
}

#[test]
fn una_lista_sale_en_un_bloque_por_elemento_y_con_su_estructurado() {
    // Lo que rompe clientes no es el dato, es la forma: el oráculo manda un bloque por
    // elemento y `structuredContent` `{"result": [...]}`. Quien lea `content[0].text`
    // esperando la lista entera se queda con el primer curso.
    let mut cliente = Cliente::con_token(Some(TOKEN_SINTETICO));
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
    let esperados = bloques_esperados(caso);
    assert_eq!(bloques(&llamada), esperados);
    assert!(esperados.len() > 1, "el caso tiene más de un curso");
    // `list_courses` declara `outputSchema`, así que la lista viaja también estructurada y con el
    // valor sin repartir: los mismos cursos que los bloques, en una sola pieza.
    let estructurado = &llamada["result"]["structuredContent"];
    assert_eq!(
        estructurado["result"]
            .as_array()
            .expect("el estructurado es una lista")
            .len(),
        esperados.len(),
        "el estructurado y los bloques cuentan los mismos cursos"
    );
    assert_eq!(
        llamada["result"]["structuredContent"]["result"][0],
        serde_json::from_str::<Value>(&esperados[0]).expect("el primer bloque es JSON")
    );
    cliente.cerrar_entrada();
    assert!(cliente.esperar_salida(Duration::from_secs(10)).success());
}

#[test]
fn sin_sesion_el_servidor_falla_cerrado_como_el_oraculo() {
    // Sin el interruptor de fixtures el binario no tiene datos ni credencial: se dice que falta la
    // sesión. Es el caso de una instalación recién hecha, y es el que el piloto no sabía contestar.
    let mut cliente = Cliente::arrancar();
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
