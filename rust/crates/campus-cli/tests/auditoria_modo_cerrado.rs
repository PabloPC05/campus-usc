//! Auditoría independiente del modo cerrado, contra el binario y por el cable.
//!
//! La pregunta no es «¿falla?» sino «¿por dónde podría salir un dato del Campus sintético?». Las
//! vías son cinco y aquí se miran las cinco: `tools/call` de todo lo implementado, `tools/list`,
//! `manifest`, `doctor`, las instrucciones del saludo y `stderr`. Y una sexta, que es la que de
//! verdad importa: que **ningún** valor de `CAMPUS_USC_RS_FIXTURES` encienda el Campus por
//! accidente, porque el modo cerrado no puede tener una caída al sintético.
//!
//! El control positivo está incluido: con `CAMPUS_USC_RS_FIXTURES=1` las mismas marcas aparecen.
//! Sin él, un escáner que no encuentra nada podría estar simplemente roto.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// El reloj congelado de los dorados, para que la prueba no dependa del calendario de la máquina.
const AHORA: &str = "1765000000";
const FIXTURES: &str = "CAMPUS_USC_RS_FIXTURES";
const CORREO: &str = "CAMPUS_USC_RS_CORREO";
const SESION: &str = "No hay una sesión del Campus Virtual";

/// Marcas que solo existen en las fixtures sintéticas: la cuenta inventada, su nombre de usuario y
/// los códigos de las asignaturas de mentira. Ninguna puede aparecer sin pedir el modo fixtures.
const MARCAS: [&str; 6] = [
    "4242",
    "alumno.sintetico",
    "G2021V01",
    "G2021V02",
    "G2021V03",
    "Enxeñaría do Software",
];

/// Las cuatro anunciadas, más las diecisiete implementadas y no anunciadas.
const ANUNCIADAS: [&str; 4] = [
    "get_my_grades",
    "list_courses",
    "list_pending_work",
    "simulate_grade",
];

const IMPLEMENTADAS: [&str; 21] = [
    "auth_status",
    "call_student_read",
    "get_my_profile",
    "get_my_preferences",
    "list_course_participants",
    "list_my_groups",
    "get_my_grades",
    "get_my_completion",
    "list_notifications",
    "list_my_badges",
    "get_private_files_info",
    "get_quiz_attempt_review",
    "get_quiz_best_grade",
    "list_courses",
    "list_pending_work",
    "list_conversations",
    "list_discussion_posts",
    "list_assignments",
    "list_quizzes",
    "list_quiz_attempts",
    "simulate_grade",
];

/// Las once que, con argumentos vacíos, llegan al transporte y fallan por sesión; las demás
/// exigen argumentos antes y fallan por argumento, y dos están bloqueadas por diseño.
const LLEGAN_AL_TRANSPORTE: [&str; 11] = [
    "auth_status",
    "get_my_profile",
    "get_my_preferences",
    "get_my_grades",
    "list_notifications",
    "list_my_badges",
    "get_private_files_info",
    "list_courses",
    "list_pending_work",
    "list_assignments",
    "list_quizzes",
];

struct Sesion {
    hijo: Option<Child>,
    entrada: Option<ChildStdin>,
    salida: BufReader<ChildStdout>,
    lineas: Vec<String>,
}

impl Sesion {
    /// Arranca el servidor como lo arranca un cliente, con el interruptor en el valor que se diga.
    fn abrir(fixtures: Option<&str>) -> Self {
        let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
        orden
            .env("CAMPUS_USC_RS_AHORA", AHORA)
            .env_remove(CORREO)
            .env_remove("CAMPUS_USC_RS_ALCANCE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match fixtures {
            Some(valor) => orden.env(FIXTURES, valor),
            None => orden.env_remove(FIXTURES),
        };
        let mut hijo = orden.spawn().expect("no se pudo arrancar el servidor");
        let entrada = hijo.stdin.take().expect("stdin");
        let salida = BufReader::new(hijo.stdout.take().expect("stdout"));
        Self {
            hijo: Some(hijo),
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

    fn pedir(&mut self, id: i64, metodo: &str, params: &Value) -> Value {
        self.enviar(&json!({"jsonrpc": "2.0", "id": id, "method": metodo, "params": params}));
        self.leer()
    }

    fn saludar(&mut self) -> Value {
        let respuesta = self.pedir(
            1,
            "initialize",
            &json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "auditoria-modo-cerrado", "version": "0"},
            }),
        );
        self.enviar(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        respuesta
    }

    fn llamar(&mut self, id: i64, nombre: &str, argumentos: &Value) -> Value {
        self.pedir(
            id,
            "tools/call",
            &json!({"name": nombre, "arguments": argumentos}),
        )
    }

    /// Cierra la entrada, espera la salida ordenada y devuelve el código y lo que fue a `stderr`.
    fn terminar(mut self) -> (ExitStatus, String) {
        self.entrada = None;
        let mut hijo = self.hijo.take().expect("el hijo sigue ahí");
        let arranque = Instant::now();
        let estado = loop {
            if let Some(estado) = hijo.try_wait().expect("try_wait") {
                break estado;
            }
            assert!(
                arranque.elapsed() < Duration::from_secs(10),
                "el servidor no terminó al cerrar la entrada"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut errores = String::new();
        if let Some(mut stderr) = hijo.stderr.take() {
            stderr.read_to_string(&mut errores).expect("stderr");
        }
        (estado, errores)
    }

    /// Todo lo que el proceso ha escrito por stdout, junto.
    fn escrito(&self) -> String {
        self.lineas.join("\n")
    }
}

impl Drop for Sesion {
    fn drop(&mut self) {
        self.entrada = None;
        if let Some(mut hijo) = self.hijo.take() {
            let _ = hijo.kill();
            let _ = hijo.wait();
        }
    }
}

fn texto(resultado: &Value) -> &str {
    resultado["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("la respuesta no trae bloque de texto: {resultado}"))
}

fn marcas_en(texto: &str) -> Vec<&'static str> {
    MARCAS
        .iter()
        .copied()
        .filter(|marca| texto.contains(marca))
        .collect()
}

fn ejecutar_orden(argumentos: &[&str], fixtures: Option<&str>) -> (String, String, ExitStatus) {
    let mut orden = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"));
    orden
        .args(argumentos)
        .env("CAMPUS_USC_RS_AHORA", AHORA)
        .env_remove(CORREO)
        .env_remove("CAMPUS_USC_RS_ALCANCE");
    match fixtures {
        Some(valor) => orden.env(FIXTURES, valor),
        None => orden.env_remove(FIXTURES),
    };
    let salida = orden.output().expect("no se pudo ejecutar el binario");
    (
        String::from_utf8_lossy(&salida.stdout).into_owned(),
        String::from_utf8_lossy(&salida.stderr).into_owned(),
        salida.status,
    )
}

#[test]
fn sin_fixtures_ninguna_llamada_contesta_datos_ni_por_el_cable_ni_por_stderr() {
    let mut sesion = Sesion::abrir(None);
    let saludo = sesion.saludar();
    let instrucciones = saludo["result"]["instructions"]
        .as_str()
        .unwrap_or_else(|| panic!("el saludo no trae instrucciones: {saludo}"))
        .to_owned();
    assert!(
        instrucciones.contains("sin sesión"),
        "las instrucciones de producción no dicen que no hay sesión"
    );
    assert!(
        instrucciones.contains("fallan cerradas"),
        "las instrucciones de producción no avisan de que las lecturas fallan cerradas"
    );
    assert!(
        marcas_en(&instrucciones).is_empty(),
        "las instrucciones llevan datos del Campus: {:?}",
        marcas_en(&instrucciones)
    );

    // `tools/list`: las cuatro de siempre y nada más.
    let catalogo = sesion.pedir(2, "tools/list", &json!({}));
    let anunciadas: Vec<&str> = catalogo["result"]["tools"]
        .as_array()
        .expect("tools es una lista")
        .iter()
        .filter_map(|entrada| entrada["name"].as_str())
        .collect();
    assert_eq!(
        anunciadas, ANUNCIADAS,
        "el catálogo cerrado no es el declarado"
    );

    // `tools/call` de todo lo implementado, anunciado o no.
    //
    // No todas llegan al transporte con `{}`: varias exigen argumentos y fallan antes (`course_id
    // es obligatorio`), y dos están bloqueadas por diseño. Lo que se exige a **todas** es lo que
    // importa en el modo cerrado: error, ningún dato y ningún `structuredContent`. Y a las once
    // que sí llegan al transporte, además, el mensaje exacto del oráculo.
    let mut id = 10;
    for nombre in IMPLEMENTADAS {
        id += 1;
        let respuesta = sesion.llamar(id, nombre, &json!({}));
        assert!(
            respuesta.get("error").is_none(),
            "{nombre} devolvió un error de protocolo en vez de un resultado: {respuesta}"
        );
        if nombre == "simulate_grade" {
            // No usa el transporte: contesta su cuenta con los argumentos que le des. Con `{}`
            // falla por argumentos, no por sesión. Se mira aparte, en su propia prueba.
            assert_eq!(respuesta["result"]["isError"], true);
            continue;
        }
        assert_eq!(
            respuesta["result"]["isError"], true,
            "{nombre} contestó algo sin sesión: {respuesta}"
        );
        assert!(
            respuesta["result"].get("structuredContent").is_none(),
            "{nombre}: un error no puede llevar structuredContent"
        );
        let cuerpo = texto(&respuesta);
        if LLEGAN_AL_TRANSPORTE.contains(&nombre) {
            assert!(
                cuerpo.contains(SESION),
                "{nombre} llega al transporte y no falla con el mensaje del oráculo: {cuerpo}"
            );
        }
        let fugas = marcas_en(cuerpo);
        assert!(
            fugas.is_empty(),
            "{nombre} contestó datos del Campus: {fugas:?}"
        );
    }

    let (estado, errores) = sesion.terminar();
    assert!(estado.success(), "el servidor no salió con 0: {estado:?}");
    let fugas = marcas_en(&errores);
    assert!(fugas.is_empty(), "stderr lleva datos del Campus: {fugas:?}");
}

#[test]
fn ni_el_manifest_ni_doctor_ni_el_saludo_publican_datos_del_campus() {
    let (manifest, errores, estado) = ejecutar_orden(&["manifest"], None);
    assert!(estado.success());
    let documento: Value = serde_json::from_str(&manifest).expect("el manifiesto es JSON");
    assert_eq!(documento["server"]["source"], "closed");
    assert_eq!(documento["server"]["transport"], "stdio");
    assert_eq!(
        documento["tools"].as_array().map(Vec::len),
        Some(4),
        "el manifiesto cerrado no publica cuatro herramientas"
    );
    assert!(marcas_en(&manifest).is_empty(), "el manifiesto lleva datos");
    assert!(
        marcas_en(&errores).is_empty(),
        "stderr del manifiesto lleva datos"
    );

    let (doctor, errores, estado) = ejecutar_orden(&["doctor"], None);
    assert!(estado.success());
    assert!(
        doctor.contains("cerrado"),
        "doctor no dice que está cerrado: {doctor}"
    );
    assert!(
        doctor.contains(SESION),
        "doctor no dice que no hay sesión: {doctor}"
    );
    assert!(
        doctor.contains(&format!(
            "herramientas: {} de las 100",
            campus_protocol::HERRAMIENTAS_IMPLEMENTADAS.len()
        )),
        "doctor no cuenta lo implementado: {doctor}"
    );
    assert!(
        marcas_en(&doctor).is_empty(),
        "doctor lleva datos: {doctor}"
    );
    assert!(
        marcas_en(&errores).is_empty(),
        "stderr de doctor lleva datos"
    );
}

#[test]
fn con_fixtures_las_mismas_marcas_aparecen_que_es_lo_que_hace_valida_la_auditoria() {
    // Control positivo: si el escáner no ve el Campus sintético cuando está encendido, tampoco
    // demuestra nada cuando está apagado.
    let (manifest, _errores, estado) = ejecutar_orden(&["manifest"], Some("1"));
    assert!(estado.success());
    let documento: Value = serde_json::from_str(&manifest).expect("el manifiesto es JSON");
    assert_eq!(documento["server"]["source"], "synthetic");

    let (doctor, _errores, estado) = ejecutar_orden(&["doctor"], Some("1"));
    assert!(estado.success());
    assert!(
        doctor.contains("sintético"),
        "doctor no dice que es sintético"
    );
    assert!(
        doctor.contains("4242"),
        "doctor en modo fixtures no dice la identidad inventada: {doctor}"
    );

    let mut sesion = Sesion::abrir(Some("1"));
    sesion.saludar();
    let respuesta = sesion.llamar(10, "list_courses", &json!({}));
    assert_eq!(respuesta["result"]["isError"], false);
    assert!(
        !marcas_en(&sesion.escrito()).is_empty(),
        "en modo fixtures el cable no lleva ninguna marca: el escáner no sirve"
    );
    // Y el saludo en modo fixtures sí habla del Campus sintético.
    let (estado, _errores) = sesion.terminar();
    assert!(estado.success());
}

#[test]
fn ningun_valor_del_interruptor_enciende_el_campus_por_accidente() {
    for apagado in ["0", "no", "", "false", "fixtures", "2", "-1", " "] {
        let mut sesion = Sesion::abrir(Some(apagado));
        sesion.saludar();
        let respuesta = sesion.llamar(10, "list_courses", &json!({}));
        assert_eq!(
            respuesta["result"]["isError"], true,
            "«{apagado}» encendió el Campus sintético"
        );
        assert!(
            texto(&respuesta).contains(SESION),
            "«{apagado}» no falla con el mensaje del oráculo: {}",
            texto(&respuesta)
        );
        let (estado, errores) = sesion.terminar();
        assert!(estado.success());
        assert!(
            marcas_en(&errores).is_empty(),
            "«{apagado}» dejó datos en stderr"
        );
    }
    for encendido in ["1", "si", "SI", "sí", "Sí", "true", "yes", " YES "] {
        let mut sesion = Sesion::abrir(Some(encendido));
        sesion.saludar();
        let respuesta = sesion.llamar(10, "list_courses", &json!({}));
        assert_eq!(
            respuesta["result"]["isError"], false,
            "«{encendido}» no encendió el Campus sintético"
        );
        // El cable lleva un bloque por elemento, no la lista entera en `content[0].text`.
        let bloques = respuesta["result"]["content"]
            .as_array()
            .unwrap_or_else(|| panic!("«{encendido}» no trae bloques: {respuesta}"));
        assert!(
            bloques.len() > 1,
            "«{encendido}» no contestó los cursos de las fixtures: {respuesta}"
        );
        assert!(
            bloques.iter().all(|bloque| bloque["text"]
                .as_str()
                .is_some_and(|texto| serde_json::from_str::<Value>(texto).is_ok())),
            "«{encendido}» devolvió un bloque que no es un curso"
        );
        let (estado, _errores) = sesion.terminar();
        assert!(estado.success());
    }
}

#[test]
fn simulate_grade_contesta_en_el_modo_cerrado_y_eso_contradice_la_prosa_del_servidor() {
    // HALLAZGO DE AUDITORÍA: las instrucciones del servidor en producción dicen que las cuatro
    // fallan cerradas, y `docs/PILOT.md` dice «`SinSesion` en **todas** las llamadas». No es
    // cierto: `simulate_grade` no toca el transporte y contesta su cuenta. No es una fuga —no lee
    // el Campus y no inventa datos—, pero el enunciado es falso y un cliente puede leerlo al pie
    // de la letra. Esta prueba deja el comportamiento real clavado para que el texto se pueda
    // corregir sin que nadie cambie la conducta por accidente.
    let mut sesion = Sesion::abrir(None);
    sesion.saludar();
    let respuesta = sesion.llamar(
        10,
        "simulate_grade",
        &json!({"parts": [{"name": "Prácticas", "weight": 40, "grade": 8}, {"name": "Examen", "weight": 60}]}),
    );
    assert_eq!(
        respuesta["result"]["isError"], false,
        "simulate_grade cambió de comportamiento en el modo cerrado"
    );
    let valor: Value = serde_json::from_str(texto(&respuesta)).expect("la respuesta es JSON");
    assert_eq!(valor["tipo"], "simulacion_notas");
    assert_eq!(valor["escala"], 10.0);
    assert!(
        marcas_en(&sesion.escrito()).is_empty(),
        "simulate_grade no puede llevar datos del Campus"
    );
    assert!(
        respuesta["result"].get("structuredContent").is_none(),
        "simulate_grade no declara outputSchema y no puede estructurar"
    );
    let (estado, _errores) = sesion.terminar();
    assert!(estado.success());
}

#[test]
fn el_saludo_del_modo_cerrado_no_hereda_las_instrucciones_del_sintetico() {
    let mut cerrado = Sesion::abrir(None);
    let saludo = cerrado.saludar();
    let instrucciones = saludo["result"]["instructions"]
        .as_str()
        .expect("hay instrucciones")
        .to_owned();
    cerrado.terminar();

    let mut abierto = Sesion::abrir(Some("1"));
    let saludo = abierto.saludar();
    let sinteticas = saludo["result"]["instructions"]
        .as_str()
        .expect("hay instrucciones")
        .to_owned();
    abierto.terminar();

    assert_ne!(instrucciones, sinteticas, "los dos modos dicen lo mismo");
    assert!(sinteticas.contains("sintético"));
    assert!(!instrucciones.contains("sintético"));
    for marca in MARCAS {
        assert!(
            !instrucciones.contains(marca),
            "las instrucciones llevan {marca}"
        );
    }
}

#[test]
fn el_interruptor_pliega_acentos_y_mayusculas_de_verdad() {
    // HALLAZGO CERRADO. La auditoría encontró que `acceso::modo_fixtures_con` plegaba con
    // `to_ascii_lowercase`, que no toca los caracteres no ASCII, y comparaba con `"sí"` (i con
    // tilde): `SÍ` y `sÍ` —que es como se escribe en mayúsculas— **no** encendían el Campus
    // sintético, aunque el contrato del módulo dice «sin distinguir mayúsculas ni espacios».
    //
    // Se arregló en la base integrada plegando con `to_lowercase` sobre el texto ya recortado, y
    // esta prueba es la que lo vigila: las cuatro formas encienden, incluidas las dos que antes no.
    // Falla del lado seguro (cerrado) si vuelve a romperse, así que no es un escape de datos.
    for encendida in ["sí", "Sí", "si", "SI", "sÍ", "SÍ", " Yes "] {
        let mut sesion = Sesion::abrir(Some(encendida));
        sesion.saludar();
        let respuesta = sesion.llamar(10, "list_courses", &json!({}));
        assert_eq!(
            respuesta["result"]["isError"], false,
            "«{encendida}» debería encender el Campus sintético"
        );
        let (estado, _errores) = sesion.terminar();
        assert!(estado.success());
    }
    // Y lo que no es un «sí» sigue sin encender nada: la lista no filtra.
    for apagado in ["", "0", "no", "false", "quizá", "fixtures", "sii"] {
        let mut sesion = Sesion::abrir(Some(apagado));
        sesion.saludar();
        let respuesta = sesion.llamar(10, "list_courses", &json!({}));
        assert_eq!(
            respuesta["result"]["isError"], true,
            "«{apagado}» no puede encender el Campus sintético"
        );
        let (estado, _errores) = sesion.terminar();
        assert!(estado.success());
    }
}

#[test]
fn en_el_cable_structured_content_aparece_solo_donde_se_declara_el_esquema() {
    // Lo que el despacho devuelve y lo que sale por stdout no tienen por qué coincidir: el SDK
    // puede serializar `structuredContent: null` o dejar la clave. Esto mira el cable, que es lo
    // que ve el cliente, y comprueba las tres formas a la vez: con esquema, sin esquema y error.
    let mut sesion = Sesion::abrir(Some("1"));
    sesion.saludar();

    // `list_courses` declara `outputSchema {result: array}`: la clave está, es un objeto con una
    // sola clave y su valor es la lista del texto de `content[0].text`, sin envolver.
    let con_esquema = sesion.llamar(10, "list_courses", &json!({"include_archived": true}));
    assert_eq!(con_esquema["result"]["isError"], false);
    let estructurado = con_esquema["result"]["structuredContent"]
        .as_object()
        .unwrap_or_else(|| panic!("list_courses no contesta structuredContent: {con_esquema}"));
    assert_eq!(
        estructurado.keys().collect::<Vec<_>>(),
        vec!["result"],
        "structuredContent trae claves de más"
    );
    // Un bloque por elemento y el estructurado con la lista entera: el mismo dato, dos formas.
    let bloques: Vec<Value> = con_esquema["result"]["content"]
        .as_array()
        .expect("content es una lista de bloques")
        .iter()
        .map(|bloque| {
            serde_json::from_str(bloque["text"].as_str().expect("el bloque es texto"))
                .expect("cada bloque es un curso")
        })
        .collect();
    assert_eq!(
        estructurado["result"]
            .as_array()
            .expect("el estructurado es una lista"),
        &bloques,
        "structuredContent y los bloques de content no dicen lo mismo"
    );
    assert!(
        estructurado["result"].is_array(),
        "el esquema pide una lista"
    );

    // `simulate_grade` y `get_my_grades` no lo declaran: la clave **no existe**, ni siquiera nula.
    for (nombre, argumentos) in [
        (
            "simulate_grade",
            json!({"parts": [{"name": "A", "weight": 100, "grade": 7}]}),
        ),
        ("get_my_grades", json!({})),
    ] {
        let respuesta = sesion.llamar(11, nombre, &argumentos);
        assert_eq!(respuesta["result"]["isError"], false, "{nombre}");
        assert!(
            respuesta["result"].get("structuredContent").is_none(),
            "{nombre} no declara outputSchema y el cable lleva structuredContent: {respuesta}"
        );
    }

    // Y un error no lo lleva, ni en las que sí lo declaran.
    let error = sesion.llamar(12, "list_pending_work", &json!({"days": 0}));
    assert_eq!(error["result"]["isError"], true);
    assert!(
        error["result"].get("structuredContent").is_none(),
        "un error no puede llevar structuredContent: {error}"
    );

    let (estado, errores) = sesion.terminar();
    assert!(estado.success());
    assert_eq!(marcas_en(&errores), Vec::<&str>::new());
}

#[test]
fn por_el_camino_de_la_funcion_generica_tampoco_se_puede_escribir() {
    // `call_student_read` despacha por nombre de función webservice: la lista de capacidades de
    // lectura tiene que rechazar las de escritura antes de tocar el transporte, también en el modo
    // cerrado y también en el sintético.
    for modo in [None, Some("1")] {
        let mut sesion = Sesion::abrir(modo);
        sesion.saludar();
        for funcion in [
            "mod_assign_submit_for_grading",
            "core_course_delete_courses",
            "mod_forum_add_discussion",
            "message_send_instant_messages",
        ] {
            let respuesta = sesion.llamar(200, "call_student_read", &json!({"function": funcion}));
            assert_eq!(
                respuesta["result"]["isError"], true,
                "{funcion} con el interruptor en {modo:?}"
            );
            let cuerpo = texto(&respuesta);
            assert!(
                !cuerpo.contains("content_is_untrusted"),
                "{funcion} devolvió un resultado de lectura: {cuerpo}"
            );
            assert!(
                marcas_en(cuerpo).is_empty(),
                "{funcion} contestó datos del Campus"
            );
        }
        let (estado, _errores) = sesion.terminar();
        assert!(estado.success());
    }
}

#[test]
fn un_nombre_desconocido_por_el_cable_da_el_texto_del_oraculo() {
    let mut sesion = Sesion::abrir(None);
    sesion.saludar();
    for (indice, nombre) in ["list_campus_changes", "", "correo_motor_estado"]
        .into_iter()
        .enumerate()
    {
        let respuesta = sesion.llamar(
            300 + i64::try_from(indice).expect("índice pequeño"),
            nombre,
            &json!({}),
        );
        assert_eq!(respuesta["result"]["isError"], true, "{nombre}");
        assert_eq!(texto(&respuesta), format!("Unknown tool: {nombre}"));
    }
    let (estado, _errores) = sesion.terminar();
    assert!(estado.success());
}
