//! El inventario real de las 100 herramientas del oráculo, clasificadas contra este árbol.
//!
//! No es una lista escrita a mano: se calcula con lo que el código tiene cargado —el manifiesto
//! del oráculo, las constantes de [`campus_protocol::herramientas`], el registro del piloto y el
//! catálogo empaquetado de `campus-writes`— y se compara con el fichero versionado. Si alguien
//! implementa una herramienta y no regenera el inventario, esta prueba falla y dice cuál.
//!
//! Regenerar, después de un cambio de superficie:
//!
//! ```text
//! INVENTARIO_ACTUALIZAR=1 cargo test -p campus-protocol --test inventario
//! ```
//!
//! La clasificación tiene tres preguntas distintas, que es justo lo que pedía el ledger:
//!
//! - **implementada**: hay código en este árbol que sabe contestarla.
//! - **registrada**: está en una tabla de despacho, así que una llamada por su nombre encuentra
//!   implementación (el registro del piloto o el de `campus-writes`).
//! - **anunciada**: sale en el `tools/list` del binario. Es la única que un cliente MCP ve.

use std::collections::BTreeMap;
use std::path::PathBuf;

use campus_protocol::herramientas::{
    HERRAMIENTAS_ANUNCIADAS, HERRAMIENTAS_IMPLEMENTADAS, manifiesto,
};
use campus_protocol::registro::Registro;
use serde_json::{Map, Value, json};

/// El catálogo de escrituras, tal y como lo lleva el crate que lo sirve.
///
/// Se lee el fichero en vez de depender de `campus-writes` porque ese crate no depende de este y
/// no hace falta introducir una arista para leer un JSON que ya viaja compilado.
fn catalogo_de_escrituras() -> Vec<String> {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../campus-writes/fixtures/herramientas.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    let catalogo: Value = serde_json::from_str(&texto).expect("el catálogo es JSON válido");
    catalogo
        .get("herramientas")
        .and_then(Value::as_array)
        .expect("el catálogo trae una lista de herramientas")
        .iter()
        .filter_map(|entrada| entrada.get("name").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}

/// El manifiesto del oráculo: las 100, en su orden, con sus anotaciones.
fn manifiesto_del_oraculo() -> Vec<(String, bool)> {
    let entradas = manifiesto();
    entradas
        .iter()
        .map(|entrada| {
            let nombre = entrada
                .get("name")
                .and_then(Value::as_str)
                .expect("toda entrada del manifiesto tiene nombre")
                .to_owned();
            let lectura = entrada
                .get("annotations")
                .and_then(|anotaciones| anotaciones.get("readOnlyHint"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            (nombre, lectura)
        })
        .collect()
}

/// La clasificación completa, con los totales que el documento público repite.
fn inventario() -> Value {
    let oraculo = manifiesto_del_oraculo();
    let escrituras = catalogo_de_escrituras();
    let registradas_del_piloto = Registro::del_piloto().nombres();

    let implementadas: Vec<&str> = HERRAMIENTAS_IMPLEMENTADAS.to_vec();
    let anunciadas: Vec<&str> = HERRAMIENTAS_ANUNCIADAS.to_vec();

    let mut totales = BTreeMap::new();
    let mut por_estado: BTreeMap<&str, usize> = BTreeMap::new();
    let mut filas = Vec::with_capacity(oraculo.len());

    for (nombre, lectura) in &oraculo {
        let en_protocolo = implementadas.contains(&nombre.as_str());
        let en_escrituras = escrituras.iter().any(|otra| otra == nombre);
        let registrada = registradas_del_piloto.contains(&nombre.as_str()) || en_escrituras;
        let anunciada = anunciadas.contains(&nombre.as_str());
        let estado = match (en_protocolo || en_escrituras, registrada, anunciada) {
            (true, true, true) => "servida",
            (true, true, false) => "implementada_y_registrada",
            (true, false, _) => "implementada_sin_registro",
            (false, _, _) => "ausente",
        };
        *por_estado.entry(estado).or_insert(0) += 1;
        filas.push(json!({
            "name": nombre,
            "oraculo_lectura": lectura,
            "implementada": en_protocolo || en_escrituras,
            "registrada": registrada,
            "anunciada": anunciada,
            "crate": if en_protocolo {
                "campus-protocol"
            } else if en_escrituras {
                "campus-writes"
            } else {
                ""
            },
            "estado": estado,
        }));
    }

    totales.insert(
        "implementadas",
        filas
            .iter()
            .filter(|fila| fila["implementada"] == Value::Bool(true))
            .count(),
    );
    totales.insert(
        "registradas",
        filas
            .iter()
            .filter(|fila| fila["registrada"] == Value::Bool(true))
            .count(),
    );
    totales.insert("anunciadas", anunciadas.len());
    totales.insert(
        "ausentes",
        filas
            .iter()
            .filter(|fila| fila["estado"] == "ausente")
            .count(),
    );
    for (estado, cuantos) in &por_estado {
        totales.insert(estado, *cuantos);
    }

    let mut resumen = Map::new();
    for (clave, valor) in totales {
        resumen.insert(clave.to_owned(), json!(valor));
    }

    json!({
        "oraculo": {
            "total": oraculo.len(),
            "fuente": "tools/list de #34 (fixtures/golden/tools_manifest.json)",
            "lectura_sola": oraculo.iter().filter(|(_, lectura)| *lectura).count(),
        },
        "totales": resumen,
        "herramientas": filas,
    })
}

#[test]
fn el_inventario_versionado_coincide_con_el_arbol() {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/inventario/inventario_100.json");
    let calculado = inventario();

    if std::env::var("INVENTARIO_ACTUALIZAR").is_ok() {
        if let Some(carpeta) = ruta.parent() {
            std::fs::create_dir_all(carpeta).expect("carpeta del inventario");
        }
        let texto = serde_json::to_string_pretty(&calculado).expect("serializar el inventario");
        std::fs::write(&ruta, format!("{texto}\n")).expect("escribir el inventario");
        return;
    }

    let texto = std::fs::read_to_string(&ruta).unwrap_or_else(|error| {
        panic!(
            "no se pudo leer {}: {error}. Regenera con INVENTARIO_ACTUALIZAR=1",
            ruta.display()
        )
    });
    let versionado: Value = serde_json::from_str(&texto).expect("el inventario es JSON válido");

    assert_eq!(
        versionado["oraculo"], calculado["oraculo"],
        "el tamaño del oráculo cambió"
    );
    assert_eq!(
        versionado["totales"], calculado["totales"],
        "los totales del inventario no son los del árbol: regenera con INVENTARIO_ACTUALIZAR=1"
    );

    let por_nombre = |valor: &Value| -> BTreeMap<String, Value> {
        valor["herramientas"]
            .as_array()
            .expect("lista")
            .iter()
            .map(|fila| {
                (
                    fila["name"].as_str().expect("nombre").to_owned(),
                    fila.clone(),
                )
            })
            .collect()
    };
    let antes = por_nombre(&versionado);
    let ahora = por_nombre(&calculado);
    assert_eq!(
        antes.keys().collect::<Vec<_>>(),
        ahora.keys().collect::<Vec<_>>(),
        "el inventario versionado y el árbol no tienen las mismas herramientas"
    );
    for (nombre, fila) in &ahora {
        assert_eq!(
            antes.get(nombre),
            Some(fila),
            "la clasificación de {nombre} cambió: regenera con INVENTARIO_ACTUALIZAR=1"
        );
    }
}

#[test]
fn el_oraculo_sigue_teniendo_cien_herramientas() {
    assert_eq!(manifiesto().len(), 100, "el contrato de #34 son 100");
}

#[test]
fn ninguna_herramienta_anunciada_queda_sin_implementacion() {
    let implementadas: Vec<&str> = HERRAMIENTAS_IMPLEMENTADAS.to_vec();
    for anunciada in HERRAMIENTAS_ANUNCIADAS {
        assert!(
            implementadas.contains(&anunciada),
            "{anunciada} se anuncia y no está implementada"
        );
        assert!(
            Registro::del_piloto().contiene(anunciada),
            "{anunciada} se anuncia y el registro no la despacha"
        );
    }
}

#[test]
fn las_escrituras_cuentan_dieciseis_y_estan_fuera_del_servidor() {
    let escrituras = catalogo_de_escrituras();
    assert_eq!(escrituras.len(), 16, "los dos lotes de P2 son 16");
    let registradas = Registro::del_piloto().nombres();
    for nombre in &escrituras {
        assert!(
            !registradas.contains(&nombre.as_str()),
            "{nombre} está en el registro del servidor MCP: las escrituras no se conectan"
        );
    }
}
