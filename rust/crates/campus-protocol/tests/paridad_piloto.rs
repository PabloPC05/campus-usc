//! Paridad de las cuatro herramientas contra los dorados del oráculo Python.
//!
//! `rust/tools/python-oracle/make_golden.py` guarda, para cada caso, el valor del oráculo
//! serializado en JSON (`texto`), y aquí se ejecuta el despacho de Rust con el mismo transporte
//! sintético y el mismo reloj para compararlo byte a byte.
//!
//! `texto` no es el cable de una herramienta que devuelve una lista: FastMCP reparte la lista en
//! un bloque por elemento. Eso lo mide `rust/tools/python-oracle/capturar_cable.py` arrancando el
//! servidor Python por stdio y guardándolo en `fixtures/golden/cable_listas.json`, y lo comprueba
//! la prueba `el_cable_lleva_un_bloque_por_elemento_como_el_oraculo` de este mismo fichero.

use std::path::PathBuf;

use campus_auth::sintetico::Sintetico;
use campus_protocol::despacho::{Pedido, invocar};
use campus_protocol::herramientas;
use serde_json::Value;

fn dorado() -> Value {
    leer_golden("pilot_cases.json")
}

fn leer_golden(nombre: &str) -> Value {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden")
        .join(nombre);
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

/// Los bloques de `content` que mandaría FastMCP para un valor: uno por elemento en las listas y
/// uno solo en los objetos, que es la regla que replica `bloques_de` del despacho.
fn bloques_del_valor(valor: &serde_json::Value) -> Vec<String> {
    match valor {
        serde_json::Value::Array(elementos) => elementos
            .iter()
            .map(|elemento| {
                serde_json::to_string_pretty(elemento).expect("un elemento siempre serializa")
            })
            .collect(),
        otro => vec![serde_json::to_string_pretty(otro).expect("el valor siempre serializa")],
    }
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
        // Dos esquemas de dorado conviven y los dos vienen del oráculo: `cable_listas.json` guarda
        // el cable tal cual (un bloque por elemento, capturado por stdio) y `pilot_cases.json`
        // guarda el valor serializado. Si el caso no trae `bloques`, se compara el valor entero
        // (`texto`) y los bloques se derivan con la misma regla que aplica FastMCP: uno por elemento
        // en las listas, uno solo en los objetos. El contenido comparado es el mismo en los dos
        // caminos; lo que cambia es dónde se guardó.
        let del_valor: Option<serde_json::Value> = caso["texto"]
            .as_str()
            .and_then(|texto| serde_json::from_str(texto).ok());
        let esperados: Vec<String> = if let Some(bloques) = caso["bloques"].as_array() {
            bloques
                .iter()
                .map(|bloque| bloque.as_str().expect("cada bloque es texto").to_owned())
                .collect()
        } else {
            let valor = del_valor
                .as_ref()
                .unwrap_or_else(|| panic!("{nombre} no trae ni «bloques» ni «texto»"));
            bloques_del_valor(valor)
        };
        let esperado_estructurado = caso.get("estructurado").cloned().unwrap_or_else(|| {
            del_valor.as_ref().filter(|valor| valor.is_array()).map_or(
                serde_json::Value::Null,
                |valor| serde_json::json!({ "result": valor }),
            )
        });
        let pedido = Pedido {
            nombre: herramienta,
            argumentos,
        };
        let respuesta = invocar(&pedido, &transporte, ahora)
            .unwrap_or_else(|error| panic!("{nombre} falló y el dorado no es un error: {error}"));
        let (obtenidos, estructurado) = (respuesta.bloques, respuesta.estructurado);
        let igual_bloques = obtenidos.len() == esperados.len()
            && obtenidos.iter().zip(&esperados).all(|(a, b)| a == b);
        let igual_estructurado = estructurado.as_ref() == Some(&esperado_estructurado)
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
fn el_cable_lleva_un_bloque_por_elemento_como_el_oraculo() {
    let documento = leer_golden("cable_listas.json");
    let ahora = documento["ahora"]
        .as_i64()
        .expect("la captura trae el reloj con el que se hizo");
    let transporte = Sintetico::nuevo();
    let casos = documento["casos"]
        .as_array()
        .expect("los casos de la captura son una lista");
    assert!(casos.len() >= 5, "la captura tiene muy pocos casos");
    let mut con_varios_bloques = 0;
    let mut con_lista_vacia = 0;
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"]
            .as_str()
            .expect("cada caso tiene herramienta");
        let esperado = caso["resultado"]["content"]
            .as_array()
            .unwrap_or_else(|| panic!("{nombre} no trae los bloques del cable"));
        let textos: Vec<&str> = esperado
            .iter()
            .map(|bloque| {
                assert_eq!(
                    bloque["type"], "text",
                    "{nombre} solo manda bloques de texto"
                );
                bloque["text"].as_str().expect("cada bloque trae texto")
            })
            .collect();
        assert_eq!(
            caso["resultado"]["isError"], false,
            "{nombre} es un caso sin error"
        );
        let pedido = Pedido {
            nombre: herramienta,
            argumentos: &caso["argumentos"],
        };
        let respuesta = invocar(&pedido, &transporte, ahora)
            .unwrap_or_else(|error| panic!("{nombre}: {}", error.texto_wire()));
        assert_eq!(
            respuesta.bloques, textos,
            "los bloques de content no son los del oráculo en {nombre}"
        );
        assert_eq!(
            respuesta.estructurado,
            caso["resultado"].get("structuredContent").cloned(),
            "structuredContent no es el del oráculo en {nombre}"
        );
        if textos.len() > 1 {
            con_varios_bloques += 1;
        }
        if textos.is_empty() {
            con_lista_vacia += 1;
        }
    }
    // Si esto se quedara en cero, la prueba no estaría midiendo el reparto en bloques.
    assert!(
        con_varios_bloques >= 2,
        "la captura tiene que traer casos de varios bloques"
    );
    assert_eq!(
        con_lista_vacia, 1,
        "la captura trae el caso de lista vacía, que no manda ningún bloque"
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

#[test]
fn una_lista_vacia_de_course_ids_no_filtra_nada() {
    // El oráculo hace `wanted = set(course_ids or [])` y solo filtra `if wanted:`: pasar la lista
    // vacía es exactamente lo mismo que no pasarla. Aquí se contestaba `[]`, que el oráculo no
    // devuelve nunca con esos argumentos.
    let documento = dorado();
    let ahora = documento["ahora"].as_i64().expect("el dorado trae «ahora»");
    let transporte = Sintetico::nuevo();
    let con_lista_vacia = invocar(
        &Pedido {
            nombre: "list_pending_work",
            argumentos: &serde_json::json!({"course_ids": []}),
        },
        &transporte,
        ahora,
    )
    .expect("la herramienta contesta");
    let sin_la_clave = invocar(
        &Pedido {
            nombre: "list_pending_work",
            argumentos: &serde_json::json!({}),
        },
        &transporte,
        ahora,
    )
    .expect("la herramienta contesta");
    assert_eq!(
        con_lista_vacia.texto, sin_la_clave.texto,
        "`course_ids: []` no puede filtrar: tiene que dar lo mismo que no pasarlo"
    );
    assert_ne!(
        con_lista_vacia.valor,
        serde_json::json!([]),
        "ni contestar vacío"
    );
}

#[test]
fn una_lista_con_un_curso_si_filtra_a_ese_curso() {
    // El control: si la lista trae un id, filtra de verdad. Sin esto, «no filtra» podría pasar
    // por haber roto el filtro entero.
    let documento = dorado();
    let ahora = documento["ahora"].as_i64().expect("el dorado trae «ahora»");
    let transporte = Sintetico::nuevo();
    let todos = invocar(
        &Pedido {
            nombre: "list_pending_work",
            argumentos: &serde_json::json!({}),
        },
        &transporte,
        ahora,
    )
    .expect("la herramienta contesta");
    let de_uno = invocar(
        &Pedido {
            nombre: "list_pending_work",
            argumentos: &serde_json::json!({"course_ids": [101]}),
        },
        &transporte,
        ahora,
    )
    .expect("la herramienta contesta");
    let todos = todos.valor.as_array().expect("una lista").len();
    let de_uno = de_uno.valor.as_array().expect("una lista").len();
    assert!(de_uno < todos, "filtrar por un curso tiene que dejar menos");
}
