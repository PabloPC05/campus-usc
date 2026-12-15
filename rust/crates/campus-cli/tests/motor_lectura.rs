//! El contrato del motor visto desde fuera: el modo del token y la lectura vertical por stdio.
//!
//! Cada prueba lanza el binario de verdad, con `--pruebas`: llavero en memoria, estado en un
//! directorio temporal y ningún transporte real. Ni el llavero de quien lanza `cargo test` ni la red
//! entran en juego, y el token que se pega es sintético en todas ellas.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// El token sintético de la tanda: no es de nadie y el Campus no lo conoce.
const TOKEN: &str = "token-sintetico-de-contrato-0001";

/// El binario que habla el protocolo.
fn binario() -> &'static str {
    env!("CARGO_BIN_EXE_campus-motor")
}

/// Una carpeta temporal única para esta prueba.
fn carpeta(etiqueta: &str) -> PathBuf {
    let ruta = std::env::temp_dir().join(format!(
        "campus-motor-contrato-{etiqueta}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&ruta).expect("se puede crear la carpeta temporal");
    ruta
}

/// Escribe una autorización de alcance en una carpeta temporal y devuelve su ruta.
fn autorizacion(etiqueta: &str, contenido: &str) -> PathBuf {
    let ruta = carpeta(etiqueta).join("alcance.json");
    std::fs::write(&ruta, contenido).expect("se puede escribir la autorización");
    ruta
}

/// Lanza el binario con estos argumentos y esta entrada, y devuelve código, salida y errores.
fn ejecutar(argumentos: &[&str], entrada: &str) -> (i32, String, String) {
    let mut hijo = Command::new(binario())
        .args(argumentos)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("el binario arranca");
    hijo.stdin
        .as_mut()
        .expect("hay entrada estándar")
        .write_all(entrada.as_bytes())
        .expect("se puede escribir la entrada");
    let salida = hijo.wait_with_output().expect("el binario termina");
    (
        salida.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&salida.stdout).into_owned(),
        String::from_utf8_lossy(&salida.stderr).into_owned(),
    )
}

/// La última línea de la salida, leída como JSON.
fn ultima_linea(salida: &str) -> Value {
    let linea = salida
        .lines()
        .last()
        .unwrap_or_else(|| panic!("el binario no contestó nada: {salida:?}"));
    serde_json::from_str(linea).unwrap_or_else(|error| panic!("no es JSON: {error}: {linea}"))
}

/// El fichero de una autorización válida para la asignatura de la tanda.
fn alcance_valido(etiqueta: &str) -> PathBuf {
    autorizacion(
        etiqueta,
        r#"{
  "curso_maximo_autorizado": "2025/2026",
  "cursos": [
    {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "asignatura autorizada"}
  ]
}"#,
    )
}

/// El binario en modo de guardar token, con la persona puesta.
fn guardar_token(entrada: &str) -> (i32, String, String) {
    ejecutar(
        &["--pruebas", "--guardar-token", "--por", "persona de prueba"],
        entrada,
    )
}

#[test]
fn el_token_de_la_entrada_se_guarda_y_no_se_imprime() {
    let (codigo, salida, errores) = guardar_token(&format!("{TOKEN}\n"));

    assert_eq!(codigo, 0, "stderr: {errores}");
    let documento = ultima_linea(&salida);
    assert_eq!(documento["type"], Value::from("acceso"));
    assert_eq!(documento["guardado"], Value::from(true));
    assert_eq!(documento["metodo"], Value::from("pasted_rest_token"));
    assert!(
        !salida.contains(TOKEN),
        "la salida no puede llevar el token: {salida}"
    );
    assert!(!errores.contains(TOKEN), "los errores tampoco: {errores}");
}

#[test]
fn un_token_que_no_lo_parece_sale_con_uno_y_no_se_guarda() {
    let (codigo, salida, _errores) = guardar_token("dos palabras\n");

    assert_eq!(codigo, 1, "un token inválido es un fallo de uso: {salida}");
    let documento = ultima_linea(&salida);
    assert_eq!(documento["type"], Value::from("error"));
    assert_eq!(documento["code"], Value::from("token_invalido"));
    assert_eq!(documento["action"], Value::from("pega_solo_el_token"));
}

#[test]
fn sin_persona_no_se_guarda_ninguna_credencial() {
    let (codigo, salida, _errores) = ejecutar(
        &["--pruebas", "--guardar-token", "--por", ""],
        &format!("{TOKEN}\n"),
    );

    assert_eq!(codigo, 1);
    let documento = ultima_linea(&salida);
    assert_eq!(documento["code"], Value::from("needs_person"));
}

#[test]
fn el_doctor_dice_que_no_usa_la_sesion_del_entorno() {
    // `--pruebas` no cambia nada de lo que hace `--doctor` (no construye gestor), pero así la
    // prueba no arranca el binario en el modo que lee el llavero del sistema.
    let (codigo, salida, errores) = ejecutar(&["--doctor", "--pruebas"], "");

    assert_eq!(codigo, 0, "stderr: {errores}");
    assert!(
        salida.contains("sesion_entorno="),
        "el doctor dice si hay sesión de entorno: {salida}"
    );
    assert!(
        salida.contains("protocolo=") && salida.contains("flujo="),
        "y lo de siempre: {salida}"
    );
}

#[test]
fn sin_autorizacion_de_alcance_el_motor_no_lee_nada() {
    let (codigo, salida, errores) = ejecutar(
        &["--pruebas", "--por", "persona de prueba"],
        "{\"command\":\"state\"}\n{\"command\":\"read_course\",\"course_id\":91001}\n",
    );

    assert_eq!(codigo, 0, "stderr: {errores}");
    let lineas: Vec<Value> = salida
        .lines()
        .map(|linea| serde_json::from_str(linea).expect("JSON por línea"))
        .collect();
    assert_eq!(lineas[0]["state"]["lectura"]["declarados"], Value::from(0));
    assert_eq!(lineas[0]["state"]["lectura"]["listo"], Value::from(false));
    assert!(
        lineas[0]["state"]["lectura"]["sesion"].is_boolean(),
        "el bloque lleva `sesion` también sin autorización: {}",
        lineas[0]["state"]["lectura"]
    );
    assert_eq!(lineas[1]["type"], Value::from("error"));
    assert_eq!(lineas[1]["code"], Value::from("sin_alcance"));
}

#[test]
fn con_alcance_el_preflight_no_tiene_sesion_y_la_lectura_falla_cerrada() {
    let ruta = alcance_valido("valido");
    let (codigo, salida, errores) = ejecutar(
        &[
            "--pruebas",
            "--por",
            "persona de prueba",
            "--alcance",
            ruta.to_str().expect("ruta utf-8"),
        ],
        "{\"command\":\"state\"}\n\
         {\"command\":\"read_preflight\",\"course_id\":91001}\n\
         {\"command\":\"read_course\",\"course_id\":91001}\n\
         {\"command\":\"read_course\",\"course_id\":92001}\n",
    );

    assert_eq!(codigo, 0, "stderr: {errores}");
    let lineas: Vec<Value> = salida
        .lines()
        .map(|linea| serde_json::from_str(linea).expect("JSON por línea"))
        .collect();
    assert_eq!(lineas.len(), 4, "una respuesta por orden y ni una más");

    let lectura = &lineas[0]["state"]["lectura"];
    assert_eq!(lectura["declarados"], Value::from(1));
    assert_eq!(lectura["curso_maximo"], Value::from("2025/2026"));
    assert_eq!(lectura["sesion"], Value::from(false));
    assert_eq!(lectura["listo"], Value::from(false));

    assert_eq!(lineas[1]["phase"], Value::from("preflight"));
    assert_eq!(lineas[1]["preflight"]["course_id"], Value::from(91_001));
    assert_eq!(
        lineas[1]["preflight"]["curso_academico"],
        Value::from("2025/2026")
    );
    assert_eq!(lineas[1]["preflight"]["listo"], Value::from(false));

    assert_eq!(lineas[2]["code"], Value::from("sin_sesion"));
    assert_eq!(lineas[3]["code"], Value::from("fuera_de_alcance"));
}

#[test]
fn una_autorizacion_con_el_curso_en_marcha_no_arranca() {
    let ruta = autorizacion(
        "en-marcha",
        r#"{
  "curso_maximo_autorizado": "2025/2026",
  "cursos": [
    {"course_id": 92001, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
  ]
}"#,
    );
    let (codigo, salida, errores) = ejecutar(
        &["--pruebas", "--alcance", ruta.to_str().expect("ruta utf-8")],
        "{\"command\":\"state\"}\n",
    );

    assert_eq!(codigo, 78, "se esperaba EX_CONFIG: {salida} {errores}");
    assert!(salida.is_empty(), "no se contesta nada: {salida}");
    assert!(
        errores.contains("2026/2027") && errores.contains("2025/2026"),
        "el error dice qué año sobra: {errores}"
    );
}

#[test]
fn una_autorizacion_que_se_sube_el_tope_sale_con_78() {
    // El fichero se declara 2026/2027 y cumple su propia regla; el programa no lo admite.
    let ruta = autorizacion(
        "tope-subido",
        r#"{
  "curso_maximo_autorizado": "2026/2027",
  "cursos": [
    {"course_id": 92001, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
  ]
}"#,
    );
    let (codigo, salida, errores) = ejecutar(
        &["--pruebas", "--alcance", ruta.to_str().expect("ruta utf-8")],
        "{\"command\":\"state\"}\n",
    );

    assert_eq!(codigo, 78, "se esperaba EX_CONFIG: {salida} {errores}");
    assert!(salida.is_empty(), "no se contesta nada: {salida}");
    assert!(
        errores.contains("2026/2027") && errores.contains("2025/2026"),
        "el error dice el tope del fichero y el que se admite: {errores}"
    );
}

#[test]
fn una_autorizacion_que_no_se_puede_leer_sale_con_66() {
    let (codigo, salida, errores) = ejecutar(
        &["--pruebas", "--alcance", "/no/existe/alcance.json"],
        "{\"command\":\"state\"}\n",
    );

    assert_eq!(codigo, 66, "se esperaba EX_NOINPUT: {salida} {errores}");
    assert!(errores.contains("no se pudo leer"), "{errores}");
}

#[test]
fn un_argumento_desconocido_sale_con_dos_y_remite_a_la_ayuda() {
    let (codigo, _salida, errores) = ejecutar(&["--inventado"], "");

    assert_eq!(codigo, 2);
    assert!(errores.contains("--help"), "{errores}");
}

/// La ayuda dice el modo del token y los códigos de salida, que es lo que un guion necesita.
#[test]
fn la_ayuda_documenta_el_modo_del_token_y_los_codigos() {
    let (codigo, salida, errores) = ejecutar(&["--help"], "");

    assert_eq!(codigo, 0, "stderr: {errores}");
    for esperado in [
        "--guardar-token",
        "--alcance",
        "read_preflight",
        "read_course",
        "Códigos de salida",
    ] {
        assert!(salida.contains(esperado), "falta «{esperado}»: {salida}");
    }
}

#[test]
fn la_carpeta_de_pruebas_de_este_proceso_no_sobrevive() {
    // Se mira la carpeta de **este** hijo, por su pid: contar directorios del sistema sería una
    // carrera con las demás pruebas, que crean y borran los suyos a la vez.
    let mut hijo = Command::new(binario())
        .arg("--pruebas")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("el binario arranca");
    let pid = hijo.id();
    hijo.stdin
        .as_mut()
        .expect("hay entrada estándar")
        .write_all(b"{\"command\":\"state\"}\n")
        .expect("se puede escribir la entrada");
    let salida = hijo.wait_with_output().expect("el binario termina");
    assert!(salida.status.success());

    let carpeta = std::env::temp_dir().join(format!("campus-motor-pruebas-{pid}"));
    assert!(
        !carpeta.exists(),
        "el modo de pruebas no deja estado detrás: {}",
        carpeta.display()
    );
}

/// La ruta del alcance se usa en las pruebas que la necesitan; esto evita un aviso por el `Path`.
#[allow(dead_code)]
fn existe(ruta: &Path) -> bool {
    ruta.exists()
}
