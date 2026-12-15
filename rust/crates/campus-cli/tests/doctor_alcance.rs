//! `doctor --alcance`: la autorización de validación se comprueba desde el binario.
//!
//! La orden no lee nada del Campus ni abre ninguna sesión: su único trabajo es cargar el fichero
//! que autoriza una validación y decir qué abre. Si el fichero se pasa del curso académico
//! autorizado, sale con 78 (`EX_CONFIG`) y dice por qué. Es la única forma de mirar el alcance sin
//! arrancar el servidor ni tocar una cuenta.

use std::path::PathBuf;
use std::process::Command;

fn fixture(nombre: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/alcance")
        .join(nombre)
}

fn ejecutar(argumentos: &[&str]) -> (i32, String, String) {
    let salida = Command::new(env!("CARGO_BIN_EXE_campus-mcp-rs"))
        .args(argumentos)
        // La lista se pasa siempre por `--alcance`; que no venga también del entorno.
        .env_remove("CAMPUS_USC_RS_ALCANCE")
        .output()
        .expect("no se pudo ejecutar el binario");
    (
        salida.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&salida.stdout).into_owned(),
        String::from_utf8_lossy(&salida.stderr).into_owned(),
    )
}

#[test]
fn una_autorizacion_del_curso_pasado_se_resume_sin_leer_nada() {
    let ruta = fixture("validacion.json");
    let (codigo, salida, errores) =
        ejecutar(&["doctor", "--alcance", ruta.to_str().expect("ruta utf-8")]);
    assert_eq!(codigo, 0, "{errores}");
    assert!(salida.contains("curso académico máximo autorizado: 2025/2026"));
    assert!(salida.contains("cursos declarados: 2"));
    assert!(salida.contains("curso 91001"));
    assert!(salida.contains("rechazadas"));
    assert!(errores.is_empty(), "{errores}");
}

#[test]
fn una_autorizacion_con_el_curso_en_marcha_sale_con_configuracion_invalida() {
    let ruta = fixture("prohibido.json");
    let (codigo, salida, errores) =
        ejecutar(&["doctor", "--alcance", ruta.to_str().expect("ruta utf-8")]);
    assert_eq!(codigo, 78, "se esperaba EX_CONFIG: {salida}");
    assert!(salida.is_empty(), "no se resume lo que no vale: {salida}");
    assert!(
        errores.contains("2026/2027") && errores.contains("máximo autorizado es 2025/2026"),
        "{errores}"
    );
}

#[test]
fn un_fichero_que_no_existe_no_se_inventa() {
    let (codigo, salida, errores) = ejecutar(&["doctor", "--alcance", "/no/existe/alcance.json"]);
    assert_eq!(codigo, 66, "{salida}");
    assert!(errores.contains("no se pudo leer"), "{errores}");
}
