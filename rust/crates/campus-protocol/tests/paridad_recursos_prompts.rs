//! El contrato de recursos y prompts contra los dorados del oráculo Python.
//!
//! `rust/tools/python-oracle/make_recursos_prompts_goldens.py` copia del servidor Python cuatro
//! cosas: lo que devuelve `resources/list`, lo que devuelve `resources/read` de cada recurso, lo
//! que devuelve `prompts/list` y lo que devuelve `prompts/get` de una batería de casos. Aquí se
//! compara el contrato de Rust con eso, campo a campo y byte a byte.
//!
//! Nada de esto arranca el servidor: el contrato es dato, y probarlo así demuestra que el texto no
//! depende del transporte ni del SDK. El camino por el cable lo prueban las pruebas de
//! `crates/campus-cli/tests/stdio.rs`.

use std::path::PathBuf;

use campus_protocol::{prompts, recursos};
use serde_json::{Map, Value};

fn dorado(carpeta: &str, fichero: &str) -> Value {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/protocol")
        .join(carpeta)
        .join(fichero);
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

fn cadena<'a>(valor: &'a Value, clave: &str) -> &'a str {
    valor
        .get(clave)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("falta el campo {clave} en {valor}"))
}

/// Los cinco campos que el oráculo anuncia de un recurso, comparados uno a uno.
#[test]
fn la_lista_de_recursos_es_la_del_oraculo() {
    let oraculo = dorado("recursos", "lista.json");
    let oraculo = oraculo
        .as_array()
        .expect("la lista del oráculo es una lista");
    assert_eq!(oraculo.len(), 4, "el oráculo declara cuatro recursos");

    let anunciados = recursos::anunciados();
    assert_eq!(
        anunciados.len(),
        recursos::SERVIDOS.len(),
        "se anuncia justo lo que se sirve"
    );

    // El orden es el del oráculo: se filtra su lista por lo servido y las dos tienen que coincidir
    // sin reordenar nada.
    let esperados: Vec<&Value> = oraculo
        .iter()
        .filter(|entrada| recursos::SERVIDOS.contains(&cadena(entrada, "uri")))
        .collect();
    assert_eq!(anunciados.len(), esperados.len());
    for (anunciado, esperado) in anunciados.iter().zip(esperados) {
        for campo in ["uri", "name", "title", "description", "mimeType"] {
            assert_eq!(
                anunciado.get(campo).and_then(Value::as_str),
                esperado.get(campo).and_then(Value::as_str),
                "el campo {campo} de {} no coincide con el oráculo",
                cadena(esperado, "uri")
            );
        }
        assert_eq!(
            anunciado, esperado,
            "la entrada entera tiene que ser la misma"
        );
    }
}

/// Los dos recursos que el piloto no sirve están en el oráculo, no se sirven, y tienen motivo.
#[test]
fn los_recursos_excluidos_estan_declarados_y_no_se_sirven() {
    let oraculo = dorado("recursos", "lista.json");
    let todos: Vec<&str> = oraculo
        .as_array()
        .expect("lista")
        .iter()
        .map(|entrada| cadena(entrada, "uri"))
        .collect();
    for (uri, motivo) in recursos::MOTIVO_EXCLUSION {
        assert!(todos.contains(&uri), "{uri} no está en el oráculo");
        assert!(recursos::cuerpo(uri).is_none(), "{uri} no se sirve");
        assert!(
            !recursos::anunciados()
                .iter()
                .any(|entrada| cadena(entrada, "uri") == uri),
            "{uri} no se anuncia"
        );
        assert!(!motivo.is_empty(), "{uri} tiene que explicar por qué");
        assert!(
            motivo.contains("docs/RECURSOS-PROMPTS.md"),
            "{uri} remite a la razón"
        );
    }
}

/// El cuerpo de cada recurso servido, carácter a carácter, y con su `mimeType`.
#[test]
fn los_cuerpos_son_los_del_oraculo() {
    let esperados = dorado("recursos", "cuerpos.json");
    for uri in recursos::SERVIDOS {
        let esperado = esperados
            .get(uri)
            .unwrap_or_else(|| panic!("el dorado no tiene el cuerpo de {uri}"));
        let cuerpo = recursos::cuerpo(uri).unwrap_or_else(|| panic!("{uri} no tiene cuerpo"));
        assert_eq!(
            cuerpo.texto,
            cadena(esperado, "texto"),
            "el cuerpo de {uri} no es el del oráculo"
        );
        assert_eq!(
            cuerpo.mime_type,
            cadena(esperado, "mimeType"),
            "el mimeType de {uri} no es el del oráculo"
        );
        // Y el mimeType del cuerpo es el que anuncia la lista, no otro.
        let entrada = recursos::entrada(uri).unwrap_or_else(|| panic!("{uri} sin entrada"));
        assert_eq!(cadena(entrada, "mimeType"), cuerpo.mime_type);
    }
}

/// La lista de prompts: nombre, título, descripción y argumentos, en el orden del oráculo.
#[test]
fn la_lista_de_prompts_es_la_del_oraculo() {
    let oraculo = dorado("prompts", "lista.json");
    let oraculo = oraculo
        .as_array()
        .expect("la lista del oráculo es una lista");
    assert_eq!(oraculo.len(), 4, "el oráculo declara cuatro prompts");

    let anunciados = prompts::anunciados();
    assert_eq!(anunciados.len(), oraculo.len());
    for (anunciado, esperado) in anunciados.iter().zip(oraculo) {
        assert_eq!(
            anunciado, esperado,
            "la entrada entera tiene que ser la misma"
        );
        for campo in ["name", "title", "description"] {
            assert_eq!(
                anunciado.get(campo).and_then(Value::as_str),
                esperado.get(campo).and_then(Value::as_str),
                "el campo {campo} no coincide con el oráculo"
            );
        }
        // Los argumentos, con su nombre y su obligatoriedad, en el mismo orden.
        let argumentos = |entrada: &Value| -> Vec<(String, bool)> {
            entrada
                .get("arguments")
                .and_then(Value::as_array)
                .map(|lista| {
                    lista
                        .iter()
                        .map(|argumento| {
                            (
                                cadena(argumento, "name").to_owned(),
                                argumento
                                    .get("required")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        assert_eq!(argumentos(anunciado), argumentos(esperado));
    }
    assert_eq!(
        anunciados
            .iter()
            .map(|entrada| cadena(entrada, "name"))
            .collect::<Vec<_>>(),
        prompts::NOMBRES.to_vec(),
        "el orden de los prompts es el del oráculo"
    );
}

/// Cada caso de `prompts/get`: o el texto exacto, o el error exacto.
#[test]
fn cada_caso_de_prompt_da_el_texto_o_el_error_del_oraculo() {
    let casos = dorado("prompts", "casos.json");
    let casos = casos.as_array().expect("los casos son una lista");
    assert!(
        casos.len() >= 25,
        "hay muy pocos casos para fijar el contrato"
    );

    let mut comprobados = 0;
    for caso in casos {
        let nombre = cadena(caso, "prompt");
        let descripcion = cadena(caso, "caso");
        let argumentos: Map<String, Value> = caso
            .get("argumentos")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let resultado = prompts::texto(nombre, &argumentos);
        if let Some(esperado) = caso.get("texto").and_then(Value::as_str) {
            let obtenido =
                resultado.unwrap_or_else(|error| panic!("{nombre} / {descripcion}: {error}"));
            assert_eq!(obtenido, esperado, "{nombre} / {descripcion}");
            comprobados += 1;
        } else {
            let esperado = cadena(caso, "error");
            let error = resultado
                .err()
                .unwrap_or_else(|| panic!("{nombre} / {descripcion}: tendría que fallar"));
            assert_eq!(error.mensaje(), esperado, "{nombre} / {descripcion}");
            comprobados += 1;
        }
    }
    assert_eq!(comprobados, casos.len(), "se comprueban todos los casos");
}

/// Cada prompt del oráculo tiene su caso «sin argumentos»: los valores por defecto son contrato.
#[test]
fn todo_prompt_tiene_caso_sin_argumentos_y_su_descripcion() {
    let casos = dorado("prompts", "casos.json");
    let casos = casos.as_array().expect("los casos son una lista");
    for nombre in prompts::NOMBRES {
        assert!(
            casos.iter().any(|caso| cadena(caso, "prompt") == nombre
                && caso
                    .get("argumentos")
                    .and_then(Value::as_object)
                    .is_some_and(Map::is_empty)),
            "{nombre} no tiene caso sin argumentos"
        );
        assert!(
            prompts::descripcion(nombre).is_some_and(|texto| !texto.is_empty()),
            "{nombre} no tiene descripción"
        );
        let entrada = prompts::entrada(nombre).unwrap_or_else(|| panic!("{nombre} sin entrada"));
        // El `required` del oráculo es el que decide si falta un argumento obligatorio.
        let obligatorios: Vec<&str> = entrada
            .get("arguments")
            .and_then(Value::as_array)
            .expect("todo prompt del oráculo declara sus argumentos")
            .iter()
            .filter(|argumento| {
                argumento
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            })
            .map(|argumento| cadena(argumento, "name"))
            .collect();
        // El oráculo tiene como mucho uno por prompt; el mensaje de FastMCP que se reproduce lo
        // da por supuesto, y esta prueba lo deja escrito.
        assert!(
            obligatorios.len() <= 1,
            "{nombre} tiene más de un obligatorio"
        );
    }
}
