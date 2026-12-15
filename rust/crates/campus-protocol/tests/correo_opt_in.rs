//! El registro opt-in del correo: apagado no cambia nada, encendido añade una sola cosa.
//!
//! Esta prueba vive en el crate de protocolo porque es donde se decide qué se anuncia. No toca el
//! entorno del proceso (en Rust 2024 eso no es cosa que un workspace con `forbid(unsafe_code)`
//! permita): las dos ramas se prueban con [`herramientas_con`], que recibe el interruptor.

use std::path::PathBuf;

use campus_protocol::herramientas_con;
use serde_json::Value;

fn nombres(entradas: &[Value]) -> Vec<String> {
    entradas
        .iter()
        .filter_map(|entrada| entrada["name"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn apagado_se_anuncian_exactamente_las_cuatro_de_siempre() {
    assert_eq!(
        nombres(&herramientas_con(false)),
        vec![
            "get_my_grades".to_owned(),
            "list_courses".to_owned(),
            "list_pending_work".to_owned(),
            "simulate_grade".to_owned(),
        ]
    );
}

#[test]
fn encendido_anade_una_sola_herramienta_de_estado() {
    let encendidas = herramientas_con(true);
    assert_eq!(encendidas.len(), 5);
    assert_eq!(
        nombres(&encendidas),
        vec![
            "get_my_grades".to_owned(),
            "list_courses".to_owned(),
            "list_pending_work".to_owned(),
            "simulate_grade".to_owned(),
            "correo_motor_estado".to_owned(),
        ]
    );
    let correo = &encendidas[4];
    assert_eq!(correo["annotations"]["readOnlyHint"], Value::Bool(true));
    assert_eq!(
        correo["annotations"]["openWorldHint"],
        Value::Bool(false),
        "el estado del motor no abre ninguna conexión: la anotación lo dice"
    );
    assert_eq!(
        correo["inputSchema"]["additionalProperties"],
        Value::Bool(false)
    );
    let descripcion = correo["description"]
        .as_str()
        .expect("la herramienta tiene descripción");
    assert!(
        descripcion.contains("apagada"),
        "la descripción tiene que decir que la lectura está apagada: {descripcion}"
    );
}

#[test]
fn la_herramienta_de_correo_no_esta_en_el_manifiesto_del_oraculo() {
    // No se reclama paridad con el oráculo: `correo_motor_estado` no es una de sus 100
    // herramientas, y si alguien la metiera ahí, esta prueba lo dice.
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/tools_manifest.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|fallo| panic!("no se pudo leer {}: {fallo}", ruta.display()));
    let manifiesto: Value = serde_json::from_str(&texto).expect("el manifiesto es JSON");
    let entradas = manifiesto.as_array().expect("el manifiesto es una lista");
    assert_eq!(
        entradas.len(),
        100,
        "el manifiesto del oráculo son 100 herramientas"
    );
    assert!(
        !entradas
            .iter()
            .any(|entrada| entrada["name"].as_str() == Some("correo_motor_estado")),
        "la herramienta del piloto no puede colarse en el manifiesto del oráculo"
    );
    assert!(
        !entradas
            .iter()
            .any(|entrada| entrada["name"].as_str() == Some("correo_usc_estado")),
        "el oráculo del piloto no publica las herramientas de correo de #39"
    );
}
