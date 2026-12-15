//! La CLI de fuentes públicas, de punta a punta: argumentos, salida y códigos.
//!
//! Se prueba el despacho (sin imprimir) para poder mirar la salida y el código. El caso del
//! calendario reproduce el dorado del oráculo a través de la orden de verdad: mismo texto que
//! `export_calendar_ics` con `--ahora` congelado.

use std::path::PathBuf;

use campus_public::subcomandos::{FALLO, USO, despachar};
use serde_json::Value;

fn dorado() -> Value {
    let ruta =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/public_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

fn argumentos(texto: &str) -> Vec<String> {
    texto.split_whitespace().map(str::to_owned).collect()
}

fn temporal(nombre: &str, contenido: &str) -> PathBuf {
    let ruta = std::env::temp_dir().join(format!("campus-fuentes-{}-{nombre}", std::process::id()));
    std::fs::write(&ruta, contenido).expect("se puede escribir el temporal");
    ruta
}

fn fecha_de(dias: i64) -> String {
    let (anio, mes, dia) = campus_core::madrid::civil_de_dias(dias);
    format!("{anio:04}-{mes:02}-{dia:02}")
}

#[test]
fn el_calendario_de_la_cli_es_el_mismo_que_el_del_oraculo() {
    let documento = dorado();
    let caso = documento["calendarios"]
        .as_array()
        .expect("calendarios es lista")
        .iter()
        .find(|caso| caso["nombre"] == Value::from("todas_las_entregas"))
        .expect("está el caso completo")
        .clone();
    let eventos = caso["eventos"].to_string();
    let fichero = temporal("eventos.json", &eventos);
    let argumentos = vec![
        String::from("ics"),
        fichero.display().to_string(),
        String::from("--desde"),
        fecha_de(caso["primero"].as_i64().expect("primero")),
        String::from("--hasta"),
        fecha_de(caso["ultimo"].as_i64().expect("ultimo")),
        String::from("--ahora"),
        caso["ahora"].as_i64().expect("ahora").to_string(),
        String::from("--nombre"),
        String::from("Campus USC"),
        String::from("--descripcion"),
        String::from("Entregas del Campus sintético"),
    ];
    let salida = despachar(&argumentos);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    assert_eq!(salida.texto, caso["texto"].as_str().expect("texto"));
    let _ = std::fs::remove_file(fichero);
}

#[test]
fn el_calendario_admite_un_objeto_con_events_y_avisa_de_lo_que_no_es() {
    let fichero = temporal(
        "vacio.json",
        r#"{"events":[],"nota":"sin entregas en la ventana"}"#,
    );
    let salida = despachar(&[
        String::from("ics"),
        fichero.display().to_string(),
        String::from("--desde"),
        String::from("2026-01-01"),
        String::from("--hasta"),
        String::from("2026-02-01"),
        String::from("--ahora"),
        String::from("1765000000"),
    ]);
    assert_eq!(salida.codigo, 0);
    assert!(salida.texto.starts_with("BEGIN:VCALENDAR\r\n"));
    assert!(salida.texto.ends_with("END:VCALENDAR\r\n"));
    assert!(!salida.texto.contains("BEGIN:VEVENT"));

    let roto = temporal("roto.json", "{no es json}");
    let salida = despachar(&[String::from("ics"), roto.display().to_string()]);
    assert_eq!(salida.codigo, USO);

    let no_lista = temporal("objeto.json", r#"{"otra_cosa":1}"#);
    let salida = despachar(&[String::from("ics"), no_lista.display().to_string()]);
    assert_eq!(salida.codigo, USO);
    assert!(salida.texto.contains("«events»"));

    let sin_fichero = despachar(&argumentos("ics /no/existe/de/ninguna/manera.json"));
    assert_eq!(sin_fichero.codigo, FALLO);

    let _ = std::fs::remove_file(fichero);
    let _ = std::fs::remove_file(roto);
    let _ = std::fs::remove_file(no_lista);
}

#[test]
fn una_fecha_mal_escrita_se_rechaza_con_64() {
    let fichero = temporal("fechas.json", "[]");
    let salida = despachar(&[
        String::from("ics"),
        fichero.display().to_string(),
        String::from("--desde"),
        String::from("mañana"),
    ]);
    assert_eq!(salida.codigo, USO);
    assert!(salida.texto.contains("--desde"));
    let _ = std::fs::remove_file(fichero);
}

#[test]
fn la_busqueda_trabaja_sobre_una_pagina_guardada() {
    let pagina = temporal(
        "pagina.html",
        "<html><body><h1>Convocatorias</h1>\
         <p>Exame de Redes 15/12/2026</p>\
         <p>Exame de Matemáticas 16.12.26</p>\
         <p>Sen datas</p>\
         <a href=\"/gl/calendario.pdf\">Calendario en PDF</a></body></html>",
    );
    let salida = despachar(&[
        String::from("buscar"),
        pagina.display().to_string(),
        String::from("--consulta"),
        String::from("redes"),
        String::from("--max"),
        String::from("2"),
    ]);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    let documento: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    assert_eq!(documento["consulta"], Value::from("redes"));
    assert_eq!(documento["terminos"], serde_json::json!(["redes"]));
    assert_eq!(documento["enlaces"], serde_json::json!(["/gl/calendario.pdf"]));
    let fragmentos = documento["fragmentos"].as_array().expect("lista");
    assert_eq!(fragmentos.len(), 1);
    assert!(fragmentos[0].as_str().unwrap_or_default().contains("15/12/2026"));
    assert_eq!(documento["content_is_untrusted"], Value::from(true));

    let humano = despachar(&[
        String::from("buscar"),
        pagina.display().to_string(),
        String::from("--humano"),
    ]);
    assert_eq!(humano.codigo, 0);
    assert!(humano.texto.contains("fragmento(s)"));

    let sin_fichero = despachar(&argumentos("buscar"));
    assert_eq!(sin_fichero.codigo, USO);
    let _ = std::fs::remove_file(pagina);
}

#[test]
fn el_inventario_en_texto_dice_el_estado_de_cada_fuente() {
    let salida = despachar(&argumentos("fuentes --humano"));
    assert_eq!(salida.codigo, 0);
    assert!(salida.texto.contains("fuentes públicas de la USC"));
    assert!(salida.texto.contains("ics"));
    assert!(salida.texto.contains("portado"));
    assert!(salida.texto.contains("sintéticos"));
}

#[test]
fn simular_en_texto_da_el_informe_del_dominio() {
    let salida = despachar(&argumentos(
        r#"simular {"parts":[{"name":"Prácticas","weight":30,"grade":7.5,"minimum":4},{"name":"Examen","weight":70}],"target":8} --humano"#,
    ));
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    assert!(salida.texto.to_lowercase().contains("examen"));

    let sin_partes = despachar(&argumentos(r#"simular {"objetivo":5}"#));
    assert_eq!(sin_partes.codigo, USO);
}

#[test]
fn la_ayuda_y_la_version_no_tocan_nada() {
    let ayuda = despachar(&argumentos("--help"));
    assert_eq!(ayuda.codigo, 0);
    assert!(ayuda.texto.contains("campus-fuentes"));
    assert!(ayuda.texto.contains("no navega la web de la USC"));

    let version = despachar(&argumentos("--version"));
    assert_eq!(version.codigo, 0);
    assert!(version.texto.starts_with("campus-fuentes "));
}
