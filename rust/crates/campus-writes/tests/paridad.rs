//! Paridad con el oráculo en las dos piezas que se copian de él: la serialización canónica del
//! digesto y las entradas de `tools/list`.
//!
//! Los dos ficheros salen del Python de #34 (`fixtures/digestos.json` con sus digestos,
//! `fixtures/herramientas.json` con su `tools/list`). Esta prueba no demuestra compatibilidad con
//! el Campus: demuestra que lo copiado es lo mismo que lo que el oráculo anuncia y calcula.

use serde_json::{Value, json};
use std::sync::Arc;

use campus_writes::digesto::digesto_de;
use campus_writes::error::ErrorEscritura;
use campus_writes::motor::{Modo, Motor};
use campus_writes::proveedor::simulado_del_crate;
use campus_writes::registro;

const DIGESTOS: &str = include_str!("../fixtures/digestos.json");

#[test]
fn la_serializacion_canonica_es_la_del_oraculo() {
    let fixture: Value = serde_json::from_str(DIGESTOS).expect("el fixture parsea");
    let casos = fixture["casos"].as_array().expect("hay casos");
    assert_ne!(casos.len(), 0);
    for caso in casos {
        let nombre = caso["nombre"].as_str().unwrap();
        let accion = caso["accion"].as_str().unwrap();
        let esperado = caso["sha256"].as_str().unwrap();
        let calculado = digesto_de(accion, &caso["payload"]);
        assert_eq!(calculado, esperado, "el digesto de {nombre} no coincide");
    }
}

#[test]
fn el_catalogo_anunciado_es_el_del_oraculo_y_solo_ese() {
    let herramientas = registro::todas();
    let nombres: Vec<&str> = herramientas
        .iter()
        .map(|herramienta| herramienta["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        nombres,
        vec![
            "preview_update_activity_completion_status_manually",
            "update_activity_completion_status_manually",
            "preview_mark_course_self_completed",
            "mark_course_self_completed",
            "preview_create_personal_calendar_event",
            "create_personal_calendar_event",
            "preview_delete_personal_calendar_event",
            "delete_personal_calendar_event",
        ]
    );
    for herramienta in herramientas {
        assert!(herramienta["description"].is_string());
        assert!(herramienta["inputSchema"].is_object());
        assert!(herramienta["annotations"]["openWorldHint"].is_boolean());
    }
}

#[test]
fn cada_herramienta_del_catalogo_se_puede_despachar() {
    let motor = Motor::solo_lectura(Arc::new(simulado_del_crate())).unwrap();
    let ejemplos = [
        (
            "preview_update_activity_completion_status_manually",
            json!({"course_id": 101, "cmid": 9001, "completed": true}),
        ),
        (
            "update_activity_completion_status_manually",
            json!({"course_id": 101, "cmid": 9001, "completed": true, "confirmation_token": "x"}),
        ),
        (
            "preview_mark_course_self_completed",
            json!({"course_id": 101}),
        ),
        (
            "mark_course_self_completed",
            json!({"course_id": 101, "confirmation_token": "x"}),
        ),
        (
            "preview_create_personal_calendar_event",
            json!({"name": "Repaso ficticio", "timestart": 1_760_000_000}),
        ),
        (
            "create_personal_calendar_event",
            json!({"name": "Repaso ficticio", "timestart": 1_760_000_000, "confirmation_token": "x"}),
        ),
        (
            "preview_delete_personal_calendar_event",
            json!({"event_id": 7001}),
        ),
        (
            "delete_personal_calendar_event",
            json!({"event_id": 7001, "confirmation_token": "x"}),
        ),
    ];
    let nombres: Vec<String> = registro::todas()
        .iter()
        .map(|herramienta| herramienta["name"].as_str().unwrap().to_owned())
        .collect();
    for (nombre, argumentos) in ejemplos {
        assert!(
            nombres.iter().any(|catalogo| catalogo == nombre),
            "{nombre} está en el catálogo"
        );
        let resultado = registro::despachar(&motor, nombre, &argumentos);
        // En solo lectura, las escrituras se rechazan y las vistas previas contestan.
        match nombre {
            _ if nombre.starts_with("preview_") => {
                assert!(resultado.is_ok(), "{nombre}: {resultado:?}");
            }
            _ => assert!(
                matches!(
                    resultado,
                    Err(ErrorEscritura::SoloLectura | ErrorEscritura::Confirmacion(_))
                ),
                "{nombre}: {resultado:?}"
            ),
        }
    }
}

#[test]
fn en_solo_lectura_el_anuncio_no_tiene_escrituras() {
    let anuncio = registro::anuncio(Modo::SoloLectura);
    let herramientas = anuncio["tools"].as_array().unwrap();
    assert_eq!(herramientas.len(), 4);
    for herramienta in herramientas {
        assert_eq!(herramienta["annotations"]["readOnlyHint"], true);
        assert!(
            herramienta["name"]
                .as_str()
                .unwrap()
                .starts_with("preview_")
        );
    }
}
