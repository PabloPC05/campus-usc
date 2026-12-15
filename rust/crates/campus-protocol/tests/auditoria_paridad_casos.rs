//! Paridad de las cuatro herramientas contra los dorados **de la auditoría**.
//!
//! `rust/fixtures/golden/auditoria_cases.json` lo generó el oráculo Python del repositorio con
//! `rust/tools/python-oracle/make_audit_cases.py`, con el mismo transporte sintético y el mismo
//! reloj congelado que el juego del producto, pero con casos que el juego del producto **no**
//! tiene: archivados con tipos que no son booleanos, `days` en los dos extremos de la ventana y
//! uno fuera, límite 0, un curso que no existe, notas negativas, nombres vacíos, escalas pequeñas
//! y acentos. Es la comprobación de que los dorados del producto no son la única verdad.
//!
//! Se compara el texto **byte a byte**, igual que la prueba del producto, porque el contrato es el
//! texto: un cliente que lea `content[0].text` ve eso y nada más.

use std::path::PathBuf;

use campus_auth::sintetico::Sintetico;
use campus_protocol::despacho::{Pedido, invocar};
use serde_json::Value;

fn golden() -> Value {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/auditoria_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("los dorados de la auditoría son JSON")
}

/// Divergencias medidas en esta auditoría entre Rust y el oráculo, con el texto que **hoy**
/// devuelve Rust.
///
/// Van aquí y no en el dorado a propósito: `auditoria_cases.json` es lo que contesta el oráculo y
/// nada más, así que se puede regenerar sin perder la anotación. Si un día la divergencia se
/// arregla, esta prueba falla pidiendo que se quite la entrada; si empeora, falla igual.
/// Divergencias de paridad que siguen abiertas, con el texto exacto que devuelve Rust.
///
/// Estaba aquí `auditoria_10_list_pending_work` con `[]`: la auditoría encontró que con
/// `course_ids: []` el oráculo no filtra (`set(course_ids or [])` es vacío y `if wanted:` no se
/// cumple) y Rust convertía la lista vacía en un filtro vacío. **Cerrado en la base integrada**: la
/// lista vacía ya no filtra, así que el caso vuelve a coincidir con el oráculo y el pin se quita. Si
/// vuelve a divergir, el fallo lo dice con el caso y los dos textos delante.
const DIVERGENCIAS_CONOCIDAS: [(&str, &str); 0] = [];

fn divergencia_de(nombre: &str) -> Option<&'static str> {
    DIVERGENCIAS_CONOCIDAS
        .iter()
        .find(|(caso, _)| *caso == nombre)
        .map(|(_, texto)| *texto)
}

#[test]
fn las_cuatro_herramientas_reproducen_los_dorados_de_la_auditoria() {
    let documento = golden();
    let ahora = documento["ahora"]
        .as_i64()
        .expect("los dorados traen «ahora»");
    let casos = documento["casos"]
        .as_array()
        .expect("casos tiene que ser una lista");
    assert!(
        casos.len() >= 20,
        "los dorados de la auditoría traen muy pocos casos: {}",
        casos.len()
    );
    let transporte = Sintetico::nuevo();
    let mut fallos: Vec<String> = Vec::new();
    let mut con_resultado = 0_usize;
    let mut con_error = 0_usize;
    let mut divergencias_vistas = 0_usize;
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"]
            .as_str()
            .expect("cada caso tiene herramienta");
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("cada caso trae el texto");
        let es_error = caso["es_error"]
            .as_bool()
            .expect("cada caso dice si es error");
        let pedido = Pedido {
            nombre: herramienta,
            argumentos,
        };
        let (obtenido, obtenido_es_error) = match invocar(&pedido, &transporte, ahora) {
            Ok(respuesta) => (respuesta.texto, false),
            Err(error) => (error.texto_wire(), true),
        };
        if obtenido_es_error {
            con_error += 1;
        } else {
            con_resultado += 1;
        }
        assert_eq!(
            obtenido_es_error, es_error,
            "{nombre}: el dorado dice error={es_error} y Rust dijo error={obtenido_es_error}"
        );
        match divergencia_de(nombre) {
            Some(pinado) => {
                divergencias_vistas += 1;
                assert_eq!(
                    obtenido, pinado,
                    "{nombre}: el texto de la divergencia conocida cambió"
                );
                assert_ne!(
                    obtenido, esperado,
                    "{nombre}: la divergencia está arreglada; quita la entrada de \
                     DIVERGENCIAS_CONOCIDAS"
                );
            }
            None => {
                if obtenido != esperado {
                    fallos.push(format!(
                        "--- {nombre} ({herramienta})\nargumentos: {argumentos}\ndorado:\n{esperado}\nrust:\n{obtenido}"
                    ));
                }
            }
        }
    }
    assert_eq!(
        divergencias_vistas,
        DIVERGENCIAS_CONOCIDAS.len(),
        "hay divergencias anotadas que ya no aparecen en el juego de casos"
    );
    assert!(
        con_resultado >= 10 && con_error >= 5,
        "el juego de la auditoría se quedó corto: {con_resultado} con resultado y {con_error} con error"
    );
    assert!(
        fallos.is_empty(),
        "{} de {} casos de la auditoría no coinciden con el oráculo:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn los_dorados_de_la_auditoria_y_los_del_producto_usan_el_mismo_reloj() {
    // Si los dos juegos no compartieran instante, comparar cualquiera de los dos mediría el paso
    // del calendario en vez del código.
    let auditoria = golden();
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/pilot_cases.json");
    let producto: Value = serde_json::from_str(
        &std::fs::read_to_string(&ruta).expect("se lee el dorado del producto"),
    )
    .expect("el dorado del producto es JSON");
    assert_eq!(
        auditoria["ahora"].as_i64(),
        producto["ahora"].as_i64(),
        "los dos juegos de dorados usan relojes distintos"
    );
    assert_eq!(auditoria["oraculo"], producto["oraculo"]);
}

#[test]
fn cada_caso_de_la_auditoria_nombra_una_de_las_cuatro_herramientas() {
    let documento = golden();
    let casos = documento["casos"].as_array().expect("casos");
    for caso in casos {
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        assert!(
            campus_protocol::HERRAMIENTAS_ANUNCIADAS.contains(&herramienta),
            "{herramienta} no es una de las cuatro anunciadas"
        );
        assert!(
            campus_protocol::herramienta(herramienta).is_some(),
            "{herramienta} no está implementada"
        );
        // Y el texto del dorado es JSON válido cuando no es un error: si no, comparar byte a byte
        // no estaría midiendo nada serializable.
        if !caso["es_error"].as_bool().expect("es_error") {
            let texto = caso["texto"].as_str().expect("texto");
            serde_json::from_str::<Value>(texto).unwrap_or_else(|error| {
                panic!("{}: el dorado no es JSON: {error}", caso["nombre"])
            });
        }
    }
}
