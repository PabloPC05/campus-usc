//! Paridad de las fuentes públicas contra los dorados del oráculo Python.
//!
//! Los dorados los escribe `rust/tools/python-oracle/make_public_goldens.py` ejecutando el
//! código Python de este repositorio (revisión del oráculo: la de `main` en el momento del
//! piloto, #34). Si algo aquí falla, el port se ha desviado: se arregla el Rust, no el dorado.
//!
//! Estas pruebas **no** demuestran compatibilidad con la web real de la USC: los HTML son
//! sintéticos, escritos a mano, y solo comprueban que las dos implementaciones leen el mismo
//! marcado igual.

use std::path::PathBuf;

use campus_public::cache::{Estado, Metadatos, resumen_de_cache};
use campus_public::ics;
use campus_public::url;
use campus_public::web;
use serde_json::Value;

fn dorado() -> Value {
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/public_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

fn casos<'a>(documento: &'a Value, seccion: &str) -> &'a Vec<Value> {
    documento[seccion]
        .as_array()
        .unwrap_or_else(|| panic!("{seccion} tiene que ser una lista"))
}

#[test]
fn los_momentos_se_leen_como_en_el_oraculo() {
    let documento = dorado();
    let mut comprobados = 0;
    for caso in casos(&documento, "momentos") {
        let entrada = &caso["entrada"];
        let esperado = caso["esperado"].as_str().map(str::to_owned);
        let obtenido = ics::momento(Some(entrada)).map(|instante| instante.isoformat());
        assert_eq!(obtenido, esperado, "momento({entrada})");
        comprobados += 1;
    }
    assert!(comprobados > 10, "el dorado de momentos está incompleto");
}

#[test]
fn el_nombre_quita_el_sufijo_de_estado_igual_que_el_oraculo() {
    let documento = dorado();
    for caso in casos(&documento, "nombres") {
        let entrada = &caso["entrada"];
        let esperado = caso["esperado"].as_str().expect("esperado es texto");
        assert_eq!(ics::nombre_actividad(Some(entrada)), esperado);
    }
}

#[test]
fn el_uid_reproduce_el_digest_del_oraculo() {
    let documento = dorado();
    for caso in casos(&documento, "uids") {
        let tipo = caso["tipo"].as_str().expect("tipo es texto");
        let partes: Vec<String> = caso["partes"]
            .as_array()
            .expect("partes es lista")
            .iter()
            .map(|parte| parte.as_str().unwrap_or_default().to_owned())
            .collect();
        let referencias: Vec<&str> = partes.iter().map(String::as_str).collect();
        let esperado = caso["esperado"].as_str().expect("esperado es texto");
        assert_eq!(ics::uid(tipo, &referencias), esperado);
    }
}

#[test]
fn el_escapado_de_texto_es_el_del_oraculo() {
    let documento = dorado();
    for caso in casos(&documento, "escapados") {
        let entrada = caso["entrada"].as_str().expect("entrada es texto");
        let esperado = caso["esperado"].as_str().expect("esperado es texto");
        assert_eq!(
            ics::escapar_texto(entrada),
            esperado,
            "escapar({entrada:?})"
        );
    }
}

#[test]
fn el_plegado_de_lineas_es_el_del_oraculo() {
    let documento = dorado();
    for caso in casos(&documento, "plegados") {
        let entrada = caso["entrada"].as_str().expect("entrada es texto");
        let esperado: Vec<String> = caso["esperado"]
            .as_array()
            .expect("esperado es lista")
            .iter()
            .map(|trozo| trozo.as_str().unwrap_or_default().to_owned())
            .collect();
        let obtenido = ics::plegar_linea(entrada).expect("sin saltos de línea");
        assert_eq!(obtenido, esperado, "plegar({entrada:?})");
    }
}

#[test]
fn la_conversion_a_utc_sigue_la_regla_europea() {
    let documento = dorado();
    for caso in casos(&documento, "utc") {
        let entrada = caso["entrada"].as_str().expect("entrada es texto");
        let esperado = caso["esperado"].as_str().expect("esperado es texto");
        let local = ics::momento_de_texto(entrada).expect("la entrada del dorado es una fecha");
        // El oráculo devuelve un `datetime` UTC sin zona: se compara en ISO, no en marca.
        assert_eq!(
            ics::Instante::de_utc(ics::a_utc(local)).isoformat(),
            esperado,
            "to_utc({entrada})"
        );
    }
}

#[test]
fn el_desfase_de_madrid_es_el_del_oraculo() {
    let documento = dorado();
    for caso in casos(&documento, "desfases") {
        let entrada = caso["entrada"].as_str().expect("entrada es texto");
        let esperado = caso["esperado"].as_i64().expect("esperado es número");
        let instante = ics::momento_de_texto(entrada).expect("fecha válida");
        // El oráculo cuenta horas (1 o 2); el crate guarda segundos.
        assert_eq!(
            ics::desfase_horario(instante.a_utc()) / 3_600,
            esperado,
            "offset_hours({entrada})"
        );
    }
}

#[test]
fn el_calendario_es_identico_al_que_escribe_el_oraculo() {
    let documento = dorado();
    let mut comprobados = 0;
    for caso in casos(&documento, "calendarios") {
        let nombre = caso["nombre"].as_str().expect("nombre es texto");
        let eventos = caso["eventos"].as_array().expect("eventos es lista");
        let primero = caso["primero"].as_i64().expect("primero es número");
        let ultimo = caso["ultimo"].as_i64().expect("ultimo es número");
        let limite = usize::try_from(caso["limite"].as_u64().expect("limite es número"))
            .expect("el límite cabe en usize");
        let ahora = caso["ahora"].as_i64().expect("ahora es número");
        let nombre_calendario = caso["nombre_calendario"].as_str().unwrap_or_default();
        let descripcion = caso["descripcion"].as_str().unwrap_or_default();
        let esperado = caso["texto"].as_str().expect("texto es texto");
        let encontrados = ics::eventos_de_entrega(Some(eventos), primero, ultimo, limite);
        let obtenido = ics::calendario(&encontrados, nombre_calendario, descripcion, ahora);
        assert_eq!(obtenido, esperado, "calendario del caso {nombre}");
        comprobados += 1;
    }
    assert!(comprobados >= 2, "faltan casos de calendario");
}

#[test]
fn las_paginas_dan_las_mismas_lineas_y_enlaces() {
    let documento = dorado();
    for caso in casos(&documento, "paginas") {
        let nombre = caso["nombre"].as_str().expect("nombre es texto");
        let html = caso["html"].as_str().expect("html es texto");
        let pagina = web::lineas_y_enlaces(html.as_bytes());
        let lineas: Vec<String> = caso["lineas"]
            .as_array()
            .expect("lineas es lista")
            .iter()
            .map(|linea| linea.as_str().unwrap_or_default().to_owned())
            .collect();
        let enlaces: Vec<String> = caso["enlaces"]
            .as_array()
            .expect("enlaces es lista")
            .iter()
            .map(|enlace| enlace.as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(pagina.lineas, lineas, "lineas de {nombre}");
        assert_eq!(pagina.enlaces, enlaces, "enlaces de {nombre}");
    }
}

#[test]
fn la_busqueda_de_fechas_coincide_con_el_oraculo() {
    let documento = dorado();
    let mut comprobadas = 0;
    for caso in casos(&documento, "busquedas") {
        let consulta = caso["consulta"].as_str().expect("consulta es texto");
        let esperados: Vec<String> = caso["terminos"]
            .as_array()
            .expect("terminos es lista")
            .iter()
            .map(|termino| termino.as_str().unwrap_or_default().to_owned())
            .collect();
        let obtenidos = web::terminos_de_busqueda(consulta);
        assert_eq!(obtenidos, esperados, "terminos de {consulta:?}");

        let lineas: Vec<String> = caso["lineas"]
            .as_array()
            .expect("lineas es lista")
            .iter()
            .map(|linea| linea.as_str().unwrap_or_default().to_owned())
            .collect();
        let coincide: Vec<bool> = caso["coincide"]
            .as_array()
            .expect("coincide es lista")
            .iter()
            .map(|valor| valor.as_bool().unwrap_or(false))
            .collect();
        let fecha: Vec<bool> = caso["fecha"]
            .as_array()
            .expect("fecha es lista")
            .iter()
            .map(|valor| valor.as_bool().unwrap_or(false))
            .collect();
        for (indice, linea) in lineas.iter().enumerate() {
            assert_eq!(
                web::coincide(linea, &obtenidos, true),
                coincide[indice],
                "coincide({linea:?}, {consulta:?})"
            );
            assert_eq!(
                web::buscar_fecha(linea),
                fecha[indice],
                "buscar_fecha({linea:?})"
            );
        }

        let fragmentos: Vec<String> = caso["fragmentos"]
            .as_array()
            .expect("fragmentos es lista")
            .iter()
            .map(|trozo| trozo.as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(
            web::fragmentos(&lineas, &obtenidos, 3, true),
            fragmentos,
            "fragmentos de {consulta:?}"
        );
        comprobadas += 1;
    }
    assert!(comprobadas >= 3, "faltan casos de búsqueda");
}

#[test]
fn la_politica_de_destinos_acepta_y_rechaza_lo_mismo() {
    let documento = dorado();
    for caso in casos(&documento, "urls") {
        let direccion = caso["url"].as_str().expect("url es texto");
        let campus = caso["campus"].as_bool().expect("campus es booleano");
        let esperado = caso["permitida"].as_bool().expect("permitida es booleano");
        assert_eq!(
            url::validar(direccion, campus).is_ok(),
            esperado,
            "validar({direccion}, campus={campus})"
        );
    }
}

fn metadatos_de_json(valor: &Value) -> Metadatos {
    let estado = match valor["status"].as_str() {
        Some("revalidated") => Estado::Revalidada,
        Some("degraded") => Estado::Degradada,
        _ => Estado::Fresca,
    };
    Metadatos {
        estado,
        url_pedida: valor["requested_url"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        url_final: valor["final_url"].as_str().unwrap_or_default().to_owned(),
        exito_cache: valor["cache_hit"].as_bool().unwrap_or(false),
        obtenida_en: valor["fetched_at"].as_str().unwrap_or_default().to_owned(),
        validada_en: valor["validated_at"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        edad_segundos: valor["age_seconds"].as_f64().unwrap_or(0.0),
        ttl_segundos: valor["ttl_seconds"].as_f64().unwrap_or(0.0),
        tipo_medio: valor["media_type"].as_str().unwrap_or_default().to_owned(),
        etag: valor["etag"].as_str().map(str::to_owned),
        ultima_modificacion: valor["last_modified"].as_str().map(str::to_owned),
        motivo_degradado: valor["degraded_reason"].as_str().map(str::to_owned),
    }
}

#[test]
fn el_resumen_de_cache_es_el_del_oraculo() {
    let documento = dorado();
    let mut comprobados = 0;
    for caso in casos(&documento, "resumenes") {
        let nombre = caso["nombre"].as_str().expect("nombre es texto");
        let metadatos: Vec<Metadatos> = caso["metadatos"]
            .as_array()
            .expect("metadatos es lista")
            .iter()
            .map(metadatos_de_json)
            .collect();
        let esperado = &caso["esperado"];
        let obtenido = resumen_de_cache(&metadatos);
        assert_eq!(&obtenido, esperado, "resumen de {nombre}");
        comprobados += 1;
    }
    assert!(comprobados >= 4, "faltan resúmenes en el dorado");
}

#[test]
fn un_dorado_de_otra_revision_se_nota() {
    // El dorado guarda con qué oráculo se generó; si el fichero se regenera sin querer con
    // otra rama, esto no lo detecta, pero deja escrito de dónde sale lo que se compara.
    let documento = dorado();
    assert_eq!(
        documento["oraculo"].as_str(),
        Some("Python campus-usc"),
        "el dorado tiene que venir del oráculo Python"
    );
    assert_eq!(
        documento["generado_con"].as_str(),
        Some("rust/tools/python-oracle/make_public_goldens.py")
    );
}
