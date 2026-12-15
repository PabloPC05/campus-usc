//! El ledger no puede mentir: cuenta lo que hay en el código, no lo que alguien escribió a mano.
//!
//! El documento lo genera `rust/tools/python-oracle/make_parity_ledger.py`, pero hasta ahora nada
//! comprobaba que sus números siguieran siendo verdad cuando el registro crecía. Pasó una vez: el
//! ledger publicaba «13 lecturas P1 restantes» cuando quedaban 17, porque restaba las 21
//! implementadas a las 34 P1 y las cuatro del piloto no son P1. Estas pruebas leen el documento
//! publicado y el manifiesto del oráculo, y fallan con el nombre delante.
//!
//! Lo que **no** comprueban: que cada lectura esté bien portada. Eso lo hace la prueba diferencial
//! de `p1_diferencial.rs` contra los dorados del oráculo.

use std::collections::BTreeMap;
use std::path::PathBuf;

use campus_protocol::HERRAMIENTAS_IMPLEMENTADAS;
use serde_json::Value;

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../")
}

fn leer(ruta: &str) -> String {
    let completa = raiz().join(ruta);
    std::fs::read_to_string(&completa)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", completa.display()))
}

/// El manifiesto del oráculo: la lista de las 100 herramientas y su orden.
fn manifiesto() -> Vec<String> {
    let texto = leer("fixtures/golden/tools_manifest.json");
    let valor: Value = serde_json::from_str(&texto).expect("el manifiesto es JSON");
    valor
        .as_array()
        .expect("el manifiesto es una lista")
        .iter()
        .map(|entrada| {
            entrada["name"]
                .as_str()
                .expect("cada entrada del manifiesto tiene nombre")
                .to_string()
        })
        .collect()
}

/// Una fila del ledger: prioridad, nombre y si está marcada como implementada.
struct Fila {
    prioridad: String,
    implementada: bool,
}

fn filas_del_ledger() -> BTreeMap<String, Fila> {
    let documento = leer("docs/PARITY-LEDGER.md");
    let mut prioridad = String::new();
    let mut filas = BTreeMap::new();
    for linea in documento.lines() {
        if let Some(resto) = linea.strip_prefix("## ") {
            prioridad.clear();
            prioridad.push_str(resto.split_whitespace().next().unwrap_or_default());
            continue;
        }
        let Some(resto) = linea.strip_prefix("| `") else {
            continue;
        };
        let Some((nombre, columnas)) = resto.split_once('`') else {
            continue;
        };
        // La tabla del ledger tiene cuatro columnas: nombre, tipo, crate destino y descripción.
        let implementada = columnas.contains("(implementada)");
        let anterior = filas.insert(
            nombre.to_owned(),
            Fila {
                prioridad: prioridad.clone(),
                implementada,
            },
        );
        assert!(
            anterior.is_none(),
            "{nombre} aparece dos veces en el ledger"
        );
    }
    filas
}

#[test]
fn el_ledger_lista_las_cien_herramientas_del_oraculo_una_vez_cada_una() {
    let manifiesto = manifiesto();
    let filas = filas_del_ledger();
    assert_eq!(manifiesto.len(), 100, "el oráculo ya no anuncia 100");
    for nombre in &manifiesto {
        assert!(
            filas.contains_key(nombre),
            "{nombre} está en el manifiesto pero no en el ledger"
        );
    }
    let sueltas: Vec<&String> = filas
        .keys()
        .filter(|nombre| !manifiesto.contains(nombre))
        .collect();
    assert!(
        sueltas.is_empty(),
        "el ledger menciona herramientas que el oráculo no tiene: {sueltas:?}"
    );
}

#[test]
fn lo_implementado_en_el_codigo_es_lo_que_el_ledger_marca_como_implementado() {
    let filas = filas_del_ledger();
    let marcadas: Vec<&str> = filas
        .iter()
        .filter(|(_, fila)| fila.prioridad == "P0" || fila.implementada)
        .map(|(nombre, _)| nombre.as_str())
        .collect();
    assert_eq!(
        marcadas.len(),
        HERRAMIENTAS_IMPLEMENTADAS.len(),
        "el ledger marca {} implementadas y el registro despacha {}",
        marcadas.len(),
        HERRAMIENTAS_IMPLEMENTADAS.len()
    );
    for nombre in HERRAMIENTAS_IMPLEMENTADAS {
        assert!(
            marcadas.contains(&nombre),
            "{nombre} se despacha pero el ledger no la marca como implementada"
        );
    }
}

#[test]
fn las_lecturas_p1_que_faltan_se_cuentan_sobre_las_p1_no_sobre_el_total() {
    let filas = filas_del_ledger();
    let p1: Vec<&str> = filas
        .iter()
        .filter(|(_, fila)| fila.prioridad == "P1")
        .map(|(nombre, _)| nombre.as_str())
        .collect();
    let pendientes = p1
        .iter()
        .filter(|nombre| !filas[**nombre].implementada)
        .count();
    let implementadas = p1.len() - pendientes;

    // El registro solo despacha P0 y P1: si mañana entra una P2, esta cuenta hay que ampliarla a
    // propósito y no por accidente.
    assert_eq!(
        implementadas + filas.values().filter(|f| f.prioridad == "P0").count(),
        HERRAMIENTAS_IMPLEMENTADAS.len(),
        "las implementadas del ledger no son las que despacha el registro"
    );

    let documento = leer("docs/PARITY-LEDGER.md");
    let anunciado: Vec<usize> = documento
        .lines()
        .filter_map(|linea| {
            if linea.starts_with("No queda ninguna lectura P1") {
                return Some(0);
            }
            if linea.starts_with("La única lectura P1 que queda") {
                return Some(1);
            }
            linea
                .strip_prefix("Las ")
                .and_then(|resto| resto.split_once(" lecturas P1 restantes"))
                .and_then(|(numero, _)| numero.parse().ok())
        })
        .collect();
    assert_eq!(
        anunciado,
        vec![pendientes],
        "el ledger anuncia {anunciado:?} lecturas P1 pendientes y quedan {pendientes}"
    );
}

#[test]
fn cada_prioridad_del_ledger_suma_el_manifiesto_entero() {
    let filas = filas_del_ledger();
    let mut por_prioridad: BTreeMap<&str, usize> = BTreeMap::new();
    for fila in filas.values() {
        *por_prioridad.entry(fila.prioridad.as_str()).or_default() += 1;
    }
    assert_eq!(
        por_prioridad.get("P0"),
        Some(&4),
        "P0 son las cuatro del piloto"
    );
    assert_eq!(
        por_prioridad.values().sum::<usize>(),
        manifiesto().len(),
        "las prioridades no cubren el manifiesto: {por_prioridad:?}"
    );
}
