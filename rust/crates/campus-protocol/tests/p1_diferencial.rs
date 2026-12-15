//! Paridad diferencial de las lecturas P1 contra los dorados del oráculo Python.
//!
//! `rust/tools/python-oracle/make_p1_goldens.py` ejecuta el servicio del Python con un Campus de
//! mentira y guarda, para cada caso, el texto exacto que el servidor pone en `content[0].text`.
//! Aquí se ejecuta el registro de Rust con el **mismo** Campus de mentira —los payloads salen de
//! `rust/fixtures/moodle/`, que es lo que el script escribe y lo que sirve el servidor de bucle
//! local— y se compara el texto byte a byte.
//!
//! Qué cubre, y qué no:
//!
//! - cubre la forma de la respuesta, el orden de las claves, los recortes, el saneado, el filtro de
//!   notificaciones y los mensajes de error de validación;
//! - cubre también las tres herramientas que fallan cerradas, porque «no falla» es contrato;
//! - **no** prueba compatibilidad con la USC: los payloads son sintéticos y escritos a mano. Que
//!   Rust y el oráculo coincidan con estos bytes no dice nada de lo que Moodle devuelve de verdad.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_protocol::despacho::{Pedido, invocar};
use serde_json::Value;

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/p1_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

static RESPUESTAS: LazyLock<BTreeMap<String, Value>> = LazyLock::new(|| {
    let mut mapa = BTreeMap::new();
    let Ok(entradas) = std::fs::read_dir(raiz().join("moodle")) else {
        panic!("falta fixtures/moodle/");
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        let Some(nombre) = ruta.file_stem().and_then(|nombre| nombre.to_str()) else {
            continue;
        };
        let texto = std::fs::read_to_string(&ruta).expect("fixture de Moodle legible");
        mapa.insert(
            nombre.to_owned(),
            serde_json::from_str(&texto).expect("el fixture de Moodle es JSON"),
        );
    }
    mapa
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// El Campus de mentira: contesta lo que dice `fixtures/moodle/` y nada más.
struct Guion;

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let user_id = DORADO["usuario"].as_i64().unwrap_or_default();
        Ok(Identidad { user_id })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        RESPUESTAS
            .get(funcion)
            .cloned()
            .ok_or_else(|| TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            })
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

#[test]
fn las_lecturas_p1_reproducen_el_texto_del_oraculo() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(casos.len() >= 30, "el dorado tiene muy pocos casos");
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"].as_str().expect("herramienta");
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("texto");
        let pedido = Pedido {
            nombre: herramienta,
            argumentos,
        };
        let obtenido = match invocar(&pedido, &Guion, 0) {
            Ok(respuesta) => respuesta.texto,
            Err(error) => error.texto_wire(),
        };
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {argumentos}\ndorado:\n{esperado}\nrust:\n{obtenido}"
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} de {} casos no coinciden:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn el_registro_anuncia_lo_implementado_en_el_orden_del_oraculo() {
    let registro = campus_protocol::Registro::del_piloto();
    let nombres = registro.nombres();
    assert_eq!(
        nombres.len(),
        campus_protocol::HERRAMIENTAS_IMPLEMENTADAS.len()
    );
    // El orden es el del manifiesto, no el alfabético ni el de declaración.
    let manifiesto = campus_protocol::herramientas::manifiesto();
    let mut anterior = 0usize;
    for nombre in &nombres {
        let posicion = manifiesto
            .iter()
            .position(|entrada| entrada["name"].as_str() == Some(*nombre))
            .unwrap_or_else(|| panic!("{nombre} no está en el manifiesto del oráculo"));
        assert!(
            posicion >= anterior,
            "{nombre} está antes de la herramienta anterior y el oráculo las ordena así"
        );
        anterior = posicion;
    }
}

#[test]
fn lo_que_se_anuncia_es_lo_que_el_binario_sabe_contestar() {
    // El binario del piloto lleva un Campus sintético que solo conoce seis funciones: anuncia
    // cuatro herramientas. Las demás están implementadas, pero anunciarlas ahí sería prometer lo
    // que ese transporte no puede servir.
    let anunciadas: Vec<&str> = campus_protocol::herramientas()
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
    let implementadas: Vec<&str> = campus_protocol::herramientas_implementadas()
        .iter()
        .filter_map(|entrada| entrada["name"].as_str())
        .collect();
    assert_eq!(implementadas.len(), 21);
    for anunciada in anunciadas {
        assert!(implementadas.contains(&anunciada));
    }
}
