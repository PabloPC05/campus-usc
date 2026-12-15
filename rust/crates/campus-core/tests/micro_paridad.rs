//! Paridad de las piezas sueltas contra los dorados del oráculo Python.
//!
//! Los dorados los escribe `rust/tools/python-oracle/make_micro_goldens.py` ejecutando el
//! código Python de este repositorio. Si algo aquí falla, el port se ha desviado del oráculo:
//! no se arregla el dorado, se arregla el Rust (o se documenta la diferencia en el ledger).

use std::path::PathBuf;

use campus_core::decimal::{SimulacionError, clave, numero_de_texto};
use campus_core::html::html_to_text;
use campus_core::madrid::{HASTA, isoformat};
use campus_core::sanitise::sanitise_result;
use serde_json::Value;

fn dorado() -> Value {
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/micro_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

#[test]
fn html_to_text_reproduce_al_oraculo() {
    let documento = dorado();
    let casos = documento["html"]
        .as_array()
        .expect("html tiene que ser una lista");
    assert!(!casos.is_empty(), "el dorado de html está vacío");
    for caso in casos {
        let entrada = caso["entrada"].as_str();
        let limite = caso["limite"]
            .as_u64()
            .map_or(8_000, |valor| usize::try_from(valor).unwrap_or(8_000));
        let esperado = caso["esperado"]
            .as_str()
            .expect("esperado tiene que ser texto");
        assert_eq!(
            html_to_text(entrada, limite),
            esperado,
            "html_to_text({entrada:?}, {limite})"
        );
    }
}

#[test]
fn las_horas_de_madrid_reproducen_al_oraculo_dentro_de_la_ventana() {
    let documento = dorado();
    let casos = documento["marcas"]
        .as_array()
        .expect("marcas tiene que ser una lista");
    // Fuera de la ventana el oráculo usa la regla histórica y este port declara que no la sabe.
    let fuera_de_ventana = [0_i64, 1, -86_400];
    for caso in casos {
        let Some(entrada) = caso["entrada"].as_i64() else {
            // Las entradas que no son números no llegan aquí en el oráculo.
            continue;
        };
        let esperado = caso["esperado"].as_str();
        let obtenido = isoformat(entrada);
        if fuera_de_ventana.contains(&entrada) || entrada >= HASTA {
            assert_eq!(
                obtenido, None,
                "fuera de la ventana declarada, {entrada} tiene que dar None"
            );
            continue;
        }
        assert_eq!(obtenido.as_deref(), esperado, "isoformat({entrada})");
    }
}

#[test]
fn las_claves_de_nombre_reproducen_al_oraculo() {
    let documento = dorado();
    let casos = documento["claves"]
        .as_array()
        .expect("claves tiene que ser una lista");
    for caso in casos {
        let entrada = caso["entrada"]
            .as_str()
            .expect("entrada tiene que ser texto");
        let esperado = caso["esperado"]
            .as_str()
            .expect("esperado tiene que ser texto");
        assert_eq!(clave(entrada), esperado, "clave({entrada:?})");
    }
}

#[test]
fn los_numeros_escritos_a_mano_reproducen_al_oraculo() {
    let documento = dorado();
    let casos = documento["numeros"]
        .as_array()
        .expect("numeros tiene que ser una lista");
    for caso in casos {
        let entrada = caso["entrada"]
            .as_str()
            .expect("entrada tiene que ser texto");
        if let Some(esperado) = caso.get("error").and_then(Value::as_str) {
            let error = numero_de_texto(entrada, "x").expect_err("tendría que fallar");
            assert_eq!(error.mensaje(), esperado, "numero({entrada:?})");
        } else {
            let esperado = caso["esperado"]
                .as_str()
                .expect("esperado tiene que ser texto");
            let obtenido = numero_de_texto(entrada, "x")
                .unwrap_or_else(|error| panic!("numero({entrada:?}) falló: {}", error.mensaje()));
            // El oráculo imprime a veces la forma exponencial de `Decimal` («1E+2»); lo que
            // tiene que coincidir es el valor, no cómo lo escribe `str()`.
            let esperado_decimal = numero_de_texto(esperado, "x")
                .expect("el esperado del dorado tiene que ser un número");
            assert_eq!(obtenido, esperado_decimal, "numero({entrada:?})");
        }
    }
}

#[test]
fn el_saneado_de_una_respuesta_reproduce_al_oraculo() {
    let documento = dorado();
    let casos = documento["saneados"]
        .as_array()
        .expect("saneados tiene que ser una lista");
    for caso in casos {
        let esperado = &caso["esperado"];
        let obtenido = sanitise_result(&caso["entrada"]).expect("el saneado no debería fallar");
        assert_eq!(
            serde_json::to_string_pretty(&obtenido).expect("serializar"),
            serde_json::to_string_pretty(esperado).expect("serializar"),
            "sanitise_result({})",
            caso["entrada"]
        );
    }
}

#[test]
fn un_numero_que_no_es_finito_se_rechaza_con_el_mensaje_del_oraculo() {
    let error: SimulacionError = numero_de_texto("inf", "scale").expect_err("tendría que fallar");
    assert_eq!(error.mensaje(), "«inf» no es un número finito (scale).");
}
