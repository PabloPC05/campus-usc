//! Paridad de las cuatro herramientas contra los dorados del oráculo Python.
//!
//! `rust/tools/python-oracle/make_golden.py` guarda, para cada caso, lo que el servidor Python
//! pone en el cable: los bloques de `content` y el `structuredContent` cuando lo hay. Aquí se
//! ejecuta el despacho de Rust con el mismo transporte sintético y el mismo reloj, y se compara
//! bloque a bloque. Contenido y empaquetado son dos preguntas distintas y se comprueban por
//! separado: un bloque por elemento en las listas, `{"result": [...]}` estructurado.

use std::path::PathBuf;

use campus_auth::sintetico::Sintetico;
use campus_protocol::despacho::{Pedido, invocar};
use campus_protocol::herramientas;
use serde_json::Value;

fn dorado() -> Value {
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/pilot_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

#[test]
fn las_cuatro_herramientas_reproducen_lo_que_el_oraculo_manda() {
    let documento = dorado();
    let ahora = documento["ahora"].as_i64().expect("el dorado trae «ahora»");
    let casos = documento["casos"]
        .as_array()
        .expect("casos tiene que ser una lista");
    assert!(casos.len() >= 30, "el dorado tiene muy pocos casos");
    let transporte = Sintetico::nuevo();
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        if caso["es_error"].as_bool().unwrap_or(false) {
            // Los errores se comparan en la prueba de al lado: su contrato es el texto.
            continue;
        }
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"]
            .as_str()
            .expect("cada caso tiene herramienta");
        let argumentos = &caso["argumentos"];
        let esperados: Vec<&str> = caso["bloques"]
            .as_array()
            .expect("cada caso trae sus bloques")
            .iter()
            .map(|bloque| bloque.as_str().expect("cada bloque es texto"))
            .collect();
        let esperado_estructurado = &caso["estructurado"];
        let pedido = Pedido {
            nombre: herramienta,
            argumentos,
        };
        let respuesta = invocar(&pedido, &transporte, ahora)
            .unwrap_or_else(|error| panic!("{nombre} falló y el dorado no es un error: {error}"));
        let (obtenidos, estructurado) = (respuesta.bloques, respuesta.estructurado);
        let igual_bloques = obtenidos.len() == esperados.len()
            && obtenidos.iter().zip(&esperados).all(|(a, b)| a == b);
        let igual_estructurado = estructurado.as_ref() == Some(esperado_estructurado)
            || (estructurado.is_none() && esperado_estructurado.is_null());
        if !igual_bloques || !igual_estructurado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {argumentos}\ndorado:\n{esperados:?}\nrust:\n{obtenidos:?}\nestructurado dorado: {esperado_estructurado}\nestructurado rust: {estructurado:?}"
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} casos no coinciden:\n\n{}",
        fallos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn el_error_es_el_mismo_que_el_del_oraculo_cuando_la_herramienta_falla() {
    let documento = dorado();
    let ahora = documento["ahora"].as_i64().expect("el dorado trae «ahora»");
    let transporte = Sintetico::nuevo();
    let casos = documento["casos"]
        .as_array()
        .expect("casos tiene que ser una lista");
    let con_error: Vec<&Value> = casos
        .iter()
        .filter(|caso| caso["es_error"].as_bool().unwrap_or(false))
        .collect();
    assert!(!con_error.is_empty(), "el dorado no tiene casos de error");
    for caso in con_error {
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let pedido = Pedido {
            nombre: herramienta,
            argumentos: &caso["argumentos"],
        };
        let error = invocar(&pedido, &transporte, ahora).expect_err("tendría que fallar");
        assert_eq!(
            error.texto_wire(),
            caso["texto"].as_str().expect("texto"),
            "el mensaje de error no coincide en {}",
            caso["nombre"].as_str().unwrap_or_default()
        );
    }
}

#[test]
fn una_herramienta_desconocida_no_se_inventa() {
    let transporte = Sintetico::nuevo();
    let pedido = Pedido {
        nombre: "preview_exam_planning",
        argumentos: &Value::Null,
    };
    let error = invocar(&pedido, &transporte, 0).expect_err("tendría que fallar");
    assert_eq!(error.texto_wire(), "Unknown tool: preview_exam_planning");
}

#[test]
fn solo_se_anuncian_las_herramientas_implementadas() {
    let anunciadas: Vec<&str> = herramientas()
        .iter()
        .filter_map(|entrada| entrada["name"].as_str())
        .collect();
    assert_eq!(
        anunciadas,
        vec![
            "get_my_grades",
            "list_courses",
            "list_pending_work",
            "simulate_grade"
        ]
    );
}

#[test]
fn los_esquemas_anunciados_son_los_del_oraculo() {
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/tools_manifest.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    let manifiesto: Value = serde_json::from_str(&texto).expect("manifiesto");
    let entradas = manifiesto.as_array().expect("el manifiesto es una lista");
    for anunciada in herramientas() {
        let nombre = anunciada["name"].as_str().expect("nombre");
        let original = entradas
            .iter()
            .find(|entrada| entrada["name"].as_str() == Some(nombre))
            .unwrap_or_else(|| panic!("{nombre} no está en el manifiesto del oráculo"));
        assert_eq!(
            anunciada["description"], original["description"],
            "la descripción de {nombre} cambió"
        );
        assert_eq!(
            anunciada["annotations"], original["annotations"],
            "las anotaciones de {nombre} cambian"
        );
    }
}
