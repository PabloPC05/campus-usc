//! Paridad del catálogo de grados y de los planes de estudio contra el oráculo Python.
//!
//! Los dorados los escribe `rust/tools/python-oracle/make_public_catalogo_goldens.py`
//! ejecutando el código Python de este repositorio sobre los dos fixtures sintéticos de
//! `rust/fixtures/public/`. Si algo aquí falla, el port se ha desviado del oráculo: no se
//! arregla el dorado, se arregla el Rust.
//!
//! **Los fixtures son sintéticos**: no salen de la web de la USC y no demuestran nada sobre
//! ella. Solo fijan la forma del marcado y las decisiones del parser.
//!
//! Divergencias conocidas, todas fuera de los fixtures a propósito:
//!
//! - `crate::html` no distingue los `TemplateString` de un `<template>` de Vue, así que el
//!   respaldo `node.string` de `_tag_text` no cambia nada aquí;
//! - `url::resolver` no normaliza `./` ni `../`, y `_safe_path` los rechaza: una ficha escrita
//!   así falla en Rust y el oráculo la aceptaría tras normalizarla;
//! - `extract_study_plan_insert` recibe `&str`: la decodificación de bytes es del llamante;
//! - un `value` de Drupal que sea lista u objeto se lee como texto vacío, mientras que
//!   `str([...])` del oráculo encontraría el año dentro de la lista;
//! - `_plan_course_number` necesita `find_parent`/`find_next_sibling`: se resuelven con un
//!   índice propio dentro de `planes.rs` —no se toca `html.rs`, que es de otra línea— y las
//!   muestras del dorado comprueban que dan el mismo curso y el mismo semestre que el oráculo.

use std::path::PathBuf;

use campus_public::catalogo::{
    self, CatalogoGrados, ErrorFuente, PerfilExamenTitulacion, parsear_catalogo, ruta_segura,
};
use campus_public::planes::{
    AsignaturaPlan, PlanEstudios, TipoRuta, extraer_insercion_plan, numero_de_curso,
    parsear_pagina_titulacion, parsear_plan_estudios, url_estudios_validada,
};
use serde_json::Value;

fn dorado(nombre: &str) -> Value {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden")
        .join(nombre);
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

fn fixture(nombre: &str) -> String {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/public")
        .join(nombre);
    std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()))
}

/// La expectativa del dorado, en la misma forma que devuelve el port.
fn esperado(caso: &Value) -> Result<Value, String> {
    match caso.get("error") {
        Some(error) => Err(error
            .as_str()
            .expect("error del dorado tiene que ser texto")
            .to_owned()),
        None => Ok(caso["esperado"].clone()),
    }
}

fn nombre(caso: &Value) -> String {
    caso["nombre"].as_str().unwrap_or("<sen nome>").to_owned()
}

// Se usa como puntero a función en `map_err`, así que recibe el error por valor a propósito.
#[allow(
    clippy::needless_pass_by_value,
    reason = "es un puntero a función para map_err; por referencia habría que envolverlo en un cierre"
)]
fn como_error(error: ErrorFuente) -> String {
    error.mensaje().to_owned()
}

fn lista(caso: &Value, clave: &str) -> Vec<Value> {
    caso[clave]
        .as_array()
        .unwrap_or_else(|| panic!("{clave} tiene que ser una lista"))
        .clone()
}

fn textos(caso: &Value, clave: &str) -> Vec<String> {
    caso[clave]
        .as_array()
        .unwrap_or_else(|| panic!("{clave} tiene que ser una lista"))
        .iter()
        .map(|valor| {
            valor
                .as_str()
                .expect("las entradas del dorado son texto")
                .to_owned()
        })
        .collect()
}

// --- catálogo de grados ---------------------------------------------------------------------

#[test]
fn el_catalogo_del_fixture_reproduce_al_oraculo() {
    let documento = dorado("publicos_catalogo.json");
    let caso = &documento["catalogo"];
    let url = caso["url_fuente"].as_str().expect("la fuente es texto");
    let html = fixture("catalogo.html");

    let catalogo: CatalogoGrados =
        parsear_catalogo(&html, url).expect("el fixture del catálogo tiene que leerse");
    assert_eq!(catalogo.public_dict(), caso["esperado"], "catálogo en JSON");
    assert_eq!(
        catalogo::listar_titulaciones(&html, url).expect("el fixture tiene que leerse"),
        caso["esperado"],
        "catálogo por la puerta de JSON"
    );

    // La forma de cada tarjeta, campo a campo, como `public_dict()` del oráculo.
    let titulaciones = caso["esperado"]["degrees"]
        .as_array()
        .expect("el dorado trae las titulaciones");
    assert_eq!(catalogo.titulaciones.len(), titulaciones.len());
    for (entrada, esperada) in catalogo.titulaciones.iter().zip(titulaciones) {
        assert_eq!(&entrada.public_dict(), esperada);
    }
    // Cuatro áreas y una titulación sin campus: lo que el fixture promete ejercitar.
    let areas: std::collections::BTreeSet<&str> = catalogo
        .titulaciones
        .iter()
        .map(|entrada| entrada.area.as_str())
        .collect();
    assert_eq!(areas.len(), 4, "el fixture tiene cuatro áreas");
    assert!(
        catalogo
            .titulaciones
            .iter()
            .any(|entrada| entrada.campus.is_none()),
        "el fixture tiene una titulación sin campus"
    );
    println!(
        "catalogo: {} titulaciones en {} áreas y {} casos de esquema",
        catalogo.titulaciones.len(),
        areas.len(),
        lista(&documento, "esquemas").len()
    );
}

#[test]
fn los_esquemas_del_catalogo_fallan_como_el_oraculo() {
    let documento = dorado("publicos_catalogo.json");
    let casos = lista(&documento, "esquemas");
    assert!(!casos.is_empty(), "el dorado de esquemas está vacío");
    for caso in &casos {
        let url = caso["url_fuente"]
            .as_str()
            .or_else(|| documento["catalogo"]["url_fuente"].as_str())
            .expect("la fuente es texto");
        let html = caso["html"].as_str().expect("el html es texto");
        let obtenido = catalogo::listar_titulaciones(html, url).map_err(como_error);
        assert_eq!(
            obtenido,
            esperado(caso),
            "esquema de catálogo «{}»: un esquema cambiado tiene que dar error, no lista vacía",
            nombre(caso)
        );
    }
    println!("catálogo: {} esquemas comprobados", casos.len());
}

#[test]
fn el_vocabulario_de_codigos_y_cursos_reproduce_al_oraculo() {
    let documento = dorado("publicos_catalogo.json");
    let mut comprobados = 0_usize;

    for caso in lista(&documento, "codigos") {
        let entrada = caso["entrada"].as_str().expect("el código es texto");
        let obtenido = catalogo::normalizar_codigo_asignatura(entrada)
            .map(Value::String)
            .map_err(como_error);
        assert_eq!(obtenido, esperado(&caso), "normalizar código {entrada:?}");
        comprobados += 1;
    }
    for caso in lista(&documento, "codigos_extraidos") {
        let entradas = textos(&caso, "entradas");
        let referencias: Vec<&str> = entradas.iter().map(String::as_str).collect();
        let obtenido = catalogo::extraer_codigo_asignatura(&referencias);
        assert_eq!(
            serde_json::to_value(obtenido).expect("un código es JSON"),
            caso["esperado"],
            "extraer código de {entradas:?}"
        );
        comprobados += 1;
    }
    for caso in lista(&documento, "titulos") {
        let entrada = caso["entrada"].as_str().expect("el título es texto");
        assert_eq!(
            Value::String(catalogo::normalizar_titulo_asignatura(entrada)),
            caso["esperado"],
            "normalizar título {entrada:?}"
        );
        comprobados += 1;
    }
    for caso in lista(&documento, "cursos") {
        let entrada = caso["entrada"].as_str().expect("el curso es texto");
        let obtenido = catalogo::normalizar_curso_academico(entrada)
            .map(Value::String)
            .map_err(como_error);
        assert_eq!(obtenido, esperado(&caso), "normalizar curso {entrada:?}");
        comprobados += 1;
    }
    for caso in lista(&documento, "cursos_extraidos") {
        let entradas = textos(&caso, "entradas");
        let referencias: Vec<&str> = entradas.iter().map(String::as_str).collect();
        let obtenido = catalogo::extraer_curso_academico(&referencias);
        assert_eq!(
            serde_json::to_value(obtenido).expect("un curso es JSON"),
            caso["esperado"],
            "extraer curso de {entradas:?}"
        );
        comprobados += 1;
    }
    println!("vocabulario: {comprobados} casos comprobados");
}

#[test]
fn los_perfiles_de_examen_son_los_del_oraculo() {
    let documento = dorado("publicos_catalogo.json");
    let dorados = lista(&documento, "perfiles_examen");
    assert_eq!(
        catalogo::list_official_exam_degrees(),
        Value::Array(dorados.clone()),
        "los perfiles institucionales son metadato, no una lectura"
    );

    let indexados = catalogo::perfiles_examen_indexados();
    assert_eq!(indexados.len(), dorados.len(), "un perfil por clave");
    for perfil in &dorados {
        let clave = perfil["key"].as_str().expect("la clave es texto");
        let encontrado: &PerfilExamenTitulacion = indexados
            .get(clave)
            .copied()
            .expect("la clave está indexada");
        assert_eq!(&encontrado.public_dict(), perfil);
        assert_eq!(
            catalogo::perfil_examen(clave).map(PerfilExamenTitulacion::public_dict),
            Some(perfil.clone())
        );
    }
    assert!(catalogo::perfil_examen("clave_inventada").is_none());
    println!("perfiles: {} comprobados", dorados.len());
}

#[test]
fn las_rutas_del_catalogo_se_filtran_como_en_el_oraculo() {
    let base = "https://www.usc.gal/gl/estudos/graos";
    assert_eq!(ruta_segura(base).as_deref(), Ok("/gl/estudos/graos"));
    // Con barra final y con el path escapado.
    assert_eq!(
        ruta_segura("https://usc.gal/gl/estudos/graos/").as_deref(),
        Ok("/gl/estudos/graos/")
    );
    assert_eq!(
        ruta_segura("https://www.usc.gal/gl/estudos/graos/ciencias/grao-en-matematicas").as_deref(),
        Ok("/gl/estudos/graos/ciencias/grao-en-matematicas")
    );
    // Host ajeno, consulta, fragmento, control, barra invertida, separador escapado y punto.
    for url in [
        "https://ejemplo.test/gl/estudos/graos",
        "https://www.usc.gal.ejemplo.test/gl/estudos/graos",
        "https://www.usc.gal/gl/estudos/graos?page=2",
        "https://www.usc.gal/gl/estudos/graos#contido",
        "https://www.usc.gal/gl/estudos/graos%05",
        "https://www.usc.gal/gl/estudos/graos/..%5c",
        "https://www.usc.gal/gl/estudos/graos/%2e%2e/x",
        "http://www.usc.gal/gl/estudos/graos",
    ] {
        assert!(ruta_segura(url).is_err(), "{url} tiene que rechazarse");
    }
    println!("rutas: 10 comprobadas");
}

// --- planes de estudio ----------------------------------------------------------------------

fn plan_del_fixture() -> PlanEstudios {
    let documento = dorado("publicos_planes.json");
    let caso = &documento["plan"];
    let url = caso["url_fuente"].as_str().expect("la fuente es texto");
    let curso = caso["curso_academico"].as_str().expect("el curso es texto");
    let html = fixture("plan_estudios.html");
    let asignaturas: Vec<AsignaturaPlan> = parsear_plan_estudios(&html, url, Some(curso))
        .expect("el fixture del plan tiene que leerse");
    PlanEstudios {
        curso_academico: Some(curso.to_owned()),
        url_endpoint: url.to_owned(),
        url_fuente: url.to_owned(),
        asignaturas,
    }
}

#[test]
fn el_plan_del_fixture_reproduce_al_oraculo() {
    let documento = dorado("publicos_planes.json");
    let plan = plan_del_fixture();
    assert_eq!(
        plan.public_dict(),
        documento["plan"]["esperado"],
        "plan en JSON"
    );

    // Tres cursos distintos, semestres explícitos y una materia sin semestre.
    let cursos: std::collections::BTreeSet<Option<u32>> = plan
        .asignaturas
        .iter()
        .map(|materia| materia.curso)
        .collect();
    assert_eq!(
        cursos,
        [Some(1), Some(2), Some(3)].into_iter().collect(),
        "el fixture ejercita tres cursos"
    );
    assert!(
        plan.asignaturas
            .iter()
            .any(|materia| materia.semestre.is_none()),
        "el fixture tiene una materia sin semestre declarado"
    );
    // El mismo código en dos itinerarios acumula su ficha alternativa.
    let compartida = plan
        .asignaturas
        .iter()
        .find(|materia| materia.codigo == "G4011101")
        .expect("el fixture repite G4011101 en dos itinerarios");
    assert_eq!(
        compartida.urls_ficha().len(),
        2,
        "una ficha principal y otra"
    );
    assert_eq!(compartida.url(), compartida.url_ficha);
    println!(
        "plan: {} materias, {} cursos y {} esquemas",
        plan.asignaturas.len(),
        cursos.len(),
        lista(&documento, "esquemas").len()
    );
}

#[test]
fn los_esquemas_del_plan_fallan_como_el_oraculo() {
    let documento = dorado("publicos_planes.json");
    let casos = lista(&documento, "esquemas");
    assert!(!casos.is_empty(), "el dorado de esquemas está vacío");
    for caso in &casos {
        let html = caso["html"].as_str().expect("el html es texto");
        let url = caso["url_fuente"].as_str().expect("la fuente es texto");
        let curso = caso["curso_academico"].as_str();
        let obtenido = parsear_plan_estudios(html, url, curso)
            .map(|asignaturas| {
                Value::Array(
                    asignaturas
                        .iter()
                        .map(AsignaturaPlan::public_dict)
                        .collect(),
                )
            })
            .map_err(como_error);
        assert_eq!(
            obtenido,
            esperado(caso),
            "esquema de plan «{}»: un esquema cambiado tiene que dar error, no lista vacía",
            nombre(caso)
        );
    }
    // La cabecera de curso también se prueba suelta, sin pasar por el HTML.
    let cabeceras = [
        ("1ro curso", Some(1)),
        ("2do curso", Some(2)),
        ("3º curso", Some(3)),
        ("Curso 3", Some(3)),
        ("  Curso   12 ", Some(12)),
        ("1st year", Some(1)),
        ("Curso 13", None),
        ("Grao 2", None),
        ("Primeiro curso", None),
        ("", None),
    ];
    for (texto, esperado) in cabeceras {
        assert_eq!(numero_de_curso(texto), esperado, "cabecera {texto:?}");
    }
    println!("plan: {} esquemas comprobados", casos.len());
}

#[test]
fn las_cabeceras_y_los_semestres_reproducen_al_oraculo() {
    let documento = dorado("publicos_planes.json");
    let casos = lista(&documento, "muestras");
    assert!(!casos.is_empty(), "el dorado de muestras está vacío");
    for caso in &casos {
        let html = caso["html"].as_str().expect("el html es texto");
        let url = caso["url_fuente"].as_str().expect("la fuente es texto");
        let curso = caso["curso_academico"].as_str();
        let obtenido = parsear_plan_estudios(html, url, curso)
            .map(|asignaturas| {
                Value::Array(
                    asignaturas
                        .iter()
                        .map(AsignaturaPlan::public_dict)
                        .collect(),
                )
            })
            .map_err(como_error);
        assert_eq!(obtenido, esperado(caso), "muestra «{}»", nombre(caso));
    }
    println!("cabeceras y semestres: {} muestras", casos.len());
}

#[test]
fn las_paginas_de_titulacion_reproducen_al_oraculo() {
    let documento = dorado("publicos_planes.json");
    let casos = lista(&documento, "paginas");
    assert!(!casos.is_empty(), "el dorado de páginas está vacío");
    for caso in &casos {
        let html = caso["html"].as_str().expect("el html es texto");
        let url = caso["url_fuente"].as_str().expect("la fuente es texto");
        let obtenido = parsear_pagina_titulacion(html, url)
            .map(|pagina| pagina.public_dict())
            .map_err(como_error);
        assert_eq!(obtenido, esperado(caso), "página «{}»", nombre(caso));
    }
    // El validador de rutas, que la página usa por dentro.
    let url_plan = "https://www.usc.gal/gl/course/20872/study-plan-by-course/2026";
    assert!(url_estudios_validada(url_plan, TipoRuta::Ajax).is_ok());
    assert!(url_estudios_validada(url_plan, TipoRuta::Pagina).is_err());
    assert!(
        url_estudios_validada(
            "https://www.usc.gal/gl/estudos/graos/ciencias/grao-en-matematicas",
            TipoRuta::Pagina
        )
        .is_ok()
    );
    println!("páginas: {} comprobadas", casos.len());
}

#[test]
fn las_respuestas_ajax_del_plan_reproducen_al_oraculo() {
    let documento = dorado("publicos_planes.json");
    let inserciones = lista(&documento, "inserciones");
    assert!(
        !inserciones.is_empty(),
        "el dorado de inserciones está vacío"
    );
    for caso in &inserciones {
        let payload = caso["payload"].as_str().expect("el payload es texto");
        let obtenido = extraer_insercion_plan(payload)
            .map(Value::String)
            .map_err(como_error);
        assert_eq!(obtenido, esperado(caso), "inserción «{}»", nombre(caso));
    }
    let mut cursos = 0_usize;
    for caso in lista(&documento, "cursos_declarados") {
        let payload = caso["payload"].as_str().expect("el payload es texto");
        let obtenido = campus_public::planes::curso_academico_del_plan(payload)
            .map(|curso| serde_json::to_value(curso).expect("un curso es JSON"))
            .map_err(como_error);
        assert_eq!(obtenido, esperado(&caso), "curso «{}»", nombre(&caso));
        cursos += 1;
    }
    println!(
        "respuestas AJAX: {} inserciones y {cursos} cursos",
        inserciones.len()
    );
}
