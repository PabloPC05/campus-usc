//! Paridad del histórico contra los dorados del oráculo Python.
//!
//! `rust/tools/python-oracle/make_historial_goldens.py` ejecuta las piezas puras de
//! `campus_usc_core.campus_changes` —la instantánea, el diff, los adaptadores y el `--desde`— con
//! las respuestas de un Campus de mentira y guarda el resultado exacto en
//! `rust/fixtures/golden/historial_cases.json`. Aquí se ejecuta el port y se compara **el texto**,
//! no solo el valor: el orden de las claves forma parte del contrato, porque el contenido que se
//! guarda en el archivo de una cuenta se compara byte a byte.
//!
//! Qué cubre, y qué no:
//!
//! - cubre los recortes de título, las fechas imposibles, la firma de los ficheros, los ids que no
//!   son números, las fuentes que fallan o vienen cortadas y el orden del diff;
//! - cubre los `--desde` relativos, los absolutos y los que no se entienden, con el texto exacto
//!   del oráculo;
//! - **no** prueba compatibilidad con la USC: los payloads son sintéticos y escritos a mano.

use std::path::PathBuf;

use campus_core::cambios::{
    Respuesta, comprobar_desde, construir, diferencia, elegir_desde, fecha_de_instantanea, ordenar,
    pagina_de_avisos, pagina_de_notas, recordar, resumen, utilizable,
};
use serde_json::{Map, Value};

fn dorado() -> Value {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/historial_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    let crudo: Value = serde_json::from_str(&texto).expect("el dorado no es JSON válido");
    resolver(&crudo, &crudo)
}

/// Sustituye las citas del dorado (`"anterior"`, `"actual"`, ...) por la instantánea entera.
///
/// El dorado guarda una vez cada instantánea que se repite y los casos la citan por su nombre: así
/// se lee igual y ocupa la cuarta parte. Solo se sustituye donde puede haber una instantánea, para
/// que un nombre de caso que se llame como una de ellas no se confunda con una cita.
fn resolver(documento: &Value, valor: &Value) -> Value {
    resolver_en(documento, valor, false)
}

fn resolver_en(documento: &Value, valor: &Value, permitido: bool) -> Value {
    match valor {
        Value::String(nombre) if permitido => documento
            .get("instantaneas")
            .and_then(|nombradas| nombradas.get(nombre.as_str()))
            .cloned()
            .unwrap_or_else(|| valor.clone()),
        Value::Array(elementos) => Value::Array(
            elementos
                .iter()
                .map(|elemento| resolver_en(documento, elemento, permitido))
                .collect(),
        ),
        Value::Object(mapa) => Value::Object(
            mapa.iter()
                .map(|(clave, suyo)| {
                    (
                        clave.clone(),
                        resolver_en(
                            documento,
                            suyo,
                            permitido || RUTAS.contains(&clave.as_str()),
                        ),
                    )
                })
                .collect(),
        ),
        otro => otro.clone(),
    }
}

/// Las claves donde el dorado puede citar una instantánea.
const RUTAS: [&str; 11] = [
    "actual",
    "cargado",
    "documentos",
    "entrada",
    "esperado",
    "guardadas",
    "guardado",
    "instantanea",
    "instantaneas",
    "previo",
    "referencia",
];

fn lista<'a>(documento: &'a Value, clave: &str) -> &'a Vec<Value> {
    documento[clave]
        .as_array()
        .unwrap_or_else(|| panic!("el dorado no tiene la lista {clave}"))
}

fn texto(valor: &Value) -> String {
    serde_json::to_string(valor).expect("un valor JSON siempre se puede escribir")
}

fn mapa(valor: &Value) -> Map<String, Value> {
    valor.as_object().cloned().unwrap_or_default()
}

#[test]
fn las_instantaneas_reproducen_al_oraculo() {
    let documento = dorado();
    let casos = lista(&documento, "construccion");
    assert!(casos.len() >= 4, "el dorado tiene muy pocos casos");
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let respuestas: Vec<(String, Respuesta)> = caso["respuestas"]
            .as_object()
            .expect("respuestas es un objeto")
            .iter()
            .map(|(clave, respuesta)| {
                (
                    clave.clone(),
                    Respuesta {
                        datos: respuesta["datos"].clone(),
                        correcta: respuesta["correcta"].as_bool().unwrap_or(false),
                        truncada: respuesta["truncada"].as_bool().unwrap_or(false),
                    },
                )
            })
            .collect();
        let ahora = caso["ahora"].as_f64().unwrap_or_default();
        let obtenida = construir(&respuestas, &mapa(&caso["cursos"]), ahora);
        assert_eq!(
            texto(&obtenida),
            texto(&caso["instantanea"]),
            "construir en el caso {nombre}"
        );
    }
}

#[test]
fn el_diff_reproduce_al_oraculo() {
    let documento = dorado();
    let casos = lista(&documento, "diferencias");
    assert!(casos.len() >= 4, "el dorado tiene pocos diffs");
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let referencia = &caso["referencia"];
        let referencia = if referencia.is_null() {
            None
        } else {
            Some(referencia)
        };
        let encontrados = diferencia(referencia, &caso["actual"]);
        assert_eq!(
            texto(&Value::Array(encontrados.clone())),
            texto(&caso["cambios"]),
            "diferencia en el caso {nombre}"
        );
        assert_eq!(
            texto(&resumen(&encontrados)),
            texto(&caso["resumen"]),
            "resumen en el caso {nombre}"
        );
        // El diff que devuelve la función ya viene ordenado: volver a ordenarlo no lo mueve.
        assert_eq!(
            texto(&Value::Array(ordenar(encontrados))),
            texto(&caso["cambios"])
        );
    }
}

#[test]
fn los_adaptadores_reproducen_al_oraculo() {
    let documento = dorado();
    let casos = lista(&documento, "adaptadores");
    assert!(casos.len() >= 4, "el dorado tiene pocos adaptadores");
    for caso in casos {
        let funcion = caso["funcion"].as_str().expect("cada caso tiene función");
        let obtenido = match funcion {
            "grades_page" => pagina_de_notas(
                &caso["entrada"]["overview"],
                &mapa(&caso["entrada"]["nombres"]),
            ),
            "announcements_page" => pagina_de_avisos(
                caso["entrada"]["items"]
                    .as_array()
                    .map_or(&[][..], Vec::as_slice),
            ),
            otra => panic!("adaptador desconocido en el dorado: {otra}"),
        };
        assert_eq!(
            texto(&obtenido),
            texto(&caso["esperado"]),
            "el adaptador {funcion}"
        );
    }
}

#[test]
fn el_desde_reproduce_al_oraculo() {
    let documento = dorado();
    let casos = lista(&documento, "desde");
    assert!(casos.len() >= 15, "el dorado tiene pocos casos de --desde");
    for caso in casos {
        let entrada = caso["texto"].as_str();
        let ahora = caso["ahora"].as_f64().unwrap_or_default();
        let comprobado = comprobar_desde(entrada, ahora);
        let esperado = caso["comprueba"].as_str().expect("cada caso dice qué pasa");
        if esperado == "ok" {
            comprobado.unwrap_or_else(|error| {
                panic!("comprobar_desde({entrada:?}) no debía fallar: {error}")
            });
        } else {
            let error = comprobado.expect_err("el dorado dice que este --desde no se entiende");
            assert_eq!(error.mensaje(), esperado, "comprobar_desde({entrada:?})");
        }
        let guardadas = caso["guardadas"]
            .as_array()
            .expect("guardadas es una lista")
            .clone();
        match elegir_desde(entrada, &guardadas, ahora) {
            Ok((elegida, nota)) => {
                let del_dorado = &caso["elegida"];
                match elegida {
                    Some(instantanea) => assert_eq!(
                        texto(&instantanea["tomado_en"]),
                        texto(del_dorado),
                        "elegir_desde({entrada:?})"
                    ),
                    None => assert!(del_dorado.is_null(), "elegir_desde({entrada:?})"),
                }
                assert_eq!(
                    nota,
                    caso["nota"].as_str().unwrap_or_default(),
                    "la nota de elegir_desde({entrada:?})"
                );
            }
            Err(error) => assert_eq!(
                Some(error.mensaje()),
                caso["error"].as_str(),
                "elegir_desde({entrada:?})"
            ),
        }
    }
}

#[test]
fn las_horas_de_las_instantaneas_son_las_del_oraculo() {
    let documento = dorado();
    let casos = lista(&documento, "instantes");
    assert!(!casos.is_empty(), "el dorado no tiene instantes");
    for caso in casos {
        let esperado = caso["esperado"].as_str().expect("esperado es texto");
        let instantanea = serde_json::json!({ "tomado_en": caso["entrada"] });
        assert_eq!(
            fecha_de_instantanea(&instantanea),
            esperado,
            "fecha_de_instantanea({})",
            caso["entrada"]
        );
    }
}

#[test]
fn las_instantaneas_utilizables_y_recordadas_reproducen_al_oraculo() {
    let documento = dorado();
    for caso in lista(&documento, "utilizables") {
        assert_eq!(
            utilizable(&caso["entrada"]),
            caso["esperado"].as_bool().unwrap_or(false),
            "utilizable({})",
            caso["entrada"]
        );
    }
    for caso in lista(&documento, "recordadas") {
        let guardadas = caso["guardadas"]
            .as_array()
            .expect("guardadas es una lista")
            .clone();
        let retener = caso["retener"]
            .as_u64()
            .and_then(|valor| usize::try_from(valor).ok())
            .expect("retener es un entero");
        let obtenidas = recordar(&guardadas, &caso["instantanea"], retener);
        assert_eq!(
            texto(&Value::Array(obtenidas)),
            texto(&caso["esperado"]),
            "recordar con retener = {retener}"
        );
    }
}
