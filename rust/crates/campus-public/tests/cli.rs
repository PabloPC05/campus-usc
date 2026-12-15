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
        .find(|caso| caso["nombre"] == "todas_las_entregas")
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
    assert_eq!(
        documento["enlaces"],
        serde_json::json!(["/gl/calendario.pdf"])
    );
    let fragmentos = documento["fragmentos"].as_array().expect("lista");
    assert_eq!(fragmentos.len(), 1);
    assert!(
        fragmentos[0]
            .as_str()
            .unwrap_or_default()
            .contains("15/12/2026")
    );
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

// --- los cuatro parsers, sobre los fixtures sintéticos -------------------------------

fn fixture(nombre: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/public")
        .join(nombre)
        .display()
        .to_string()
}

const URL_PLAN: &str = "https://www.usc.gal/gl/course/20872/study-plan-by-course/2026";
const URL_TITULACION: &str =
    "https://www.usc.gal/gl/estudos/graos/titulacions/enxenaria-de-fixtures";
const URL_INDICE: &str =
    "https://www.usc.gal/gl/centro/escola-sintetica-de-enxenaria/horarios/cursos";
const URL_SEMANA: &str =
    "https://www.usc.gal/gl/course/widget/2025/course-detail-controller-call-filter/33/614-1/2";
const URL_FICHA: &str = "https://www.usc.gal/gl/estudos/graos/enxenaria-arquitectura/\
dobre-grao-enxenaria-informatica-matematicas-0/20252026/alxebra-linear-20874-19957-11-109205";

#[test]
fn el_catalogo_se_lee_de_un_fichero_guardado() {
    let salida = despachar(&[String::from("catalogo"), fixture("catalogo.html")]);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    let documento: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    let titulaciones = documento["degrees"]
        .as_array()
        .or_else(|| documento["titulations"].as_array())
        .unwrap_or_else(|| panic!("sin lista de titulaciones: {}", salida.texto));
    assert!(!titulaciones.is_empty(), "el catálogo no trae titulaciones");
    // La instantánea del oráculo lleva `source_url` y `degrees`; el aviso de contenido no
    // confiable lo pone la capa de herramientas, no el dataclass.
    assert_eq!(
        documento["source_url"],
        Value::from("https://www.usc.gal/gl/estudos/graos")
    );
    assert!(titulaciones[0].get("name").is_some());
}

#[test]
fn el_plan_de_estudios_se_lee_con_su_url() {
    let salida = despachar(&[
        String::from("planes"),
        fixture("plan_estudios.html"),
        String::from("--url"),
        String::from(URL_PLAN),
    ]);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    let asignaturas: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    let lista = asignaturas.as_array().expect("una lista de asignaturas");
    assert!(!lista.is_empty(), "el plan no trae asignaturas");
    assert!(lista[0].get("code").is_some() || lista[0].get("name").is_some());

    // Una URL que no es de estudios se rechaza con el mensaje del oráculo.
    let mala = despachar(&[
        String::from("planes"),
        fixture("plan_estudios.html"),
        String::from("--url"),
        String::from("https://www.usc.gal/gl/centro/outra"),
    ]);
    assert_eq!(mala.codigo, FALLO);
}

#[test]
fn los_horarios_se_leen_de_la_pagina_y_del_indice() {
    let pagina = despachar(&[
        String::from("horarios"),
        fixture("horario_grado.html"),
        String::from("--url"),
        String::from(URL_TITULACION),
    ]);
    assert_eq!(pagina.codigo, 0, "{}", pagina.texto);
    let documento: Value = serde_json::from_str(&pagina.texto).expect("JSON válido");
    assert!(documento["degree"].is_string());
    assert!(
        !documento["centers"].as_array().expect("centros").is_empty(),
        "la página de titulación no trae centros"
    );

    let indice = despachar(&[
        String::from("horarios"),
        fixture("horario_indice.html"),
        String::from("--url"),
        String::from(URL_INDICE),
        String::from("--indice"),
    ]);
    assert_eq!(indice.codigo, 0, "{}", indice.texto);
    let paginas: Value = serde_json::from_str(&indice.texto).expect("JSON válido");
    assert!(
        !paginas.as_array().expect("lista").is_empty(),
        "el índice no trae páginas"
    );
}

#[test]
fn la_semana_de_horario_necesita_la_url_y_las_fechas() {
    let salida = despachar(&[
        String::from("semana"),
        fixture("horario_semana.html"),
        String::from("--url"),
        String::from(URL_SEMANA),
        String::from("--desde"),
        String::from("2026-02-09"),
        String::from("--hasta"),
        String::from("2026-02-13"),
        String::from("--etiqueta"),
        String::from("Do"),
        String::from("9"),
        String::from("ao"),
        String::from("13"),
        String::from("de"),
        String::from("febreiro"),
    ]);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    let documento: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    assert_eq!(documento["week"]["start_date"], Value::from("2026-02-09"));
    assert!(
        !documento["sessions"]
            .as_array()
            .expect("sesiones")
            .is_empty(),
        "la semana no trae sesiones"
    );

    // Sin --url o sin --desde no se inventa nada.
    let sin_url = despachar(&[String::from("semana"), fixture("horario_semana.html")]);
    assert_eq!(sin_url.codigo, USO);
    let sin_fechas = despachar(&[
        String::from("semana"),
        fixture("horario_semana.html"),
        String::from("--url"),
        String::from(URL_SEMANA),
    ]);
    assert_eq!(sin_fechas.codigo, USO);
}

#[test]
fn el_calendario_de_examenes_se_lee_sin_url() {
    let salida = despachar(&[
        String::from("examenes"),
        fixture("calendario_examenes.html"),
    ]);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    let materias: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    let lista = materias.as_array().expect("lista de materias");
    assert!(!lista.is_empty(), "el plan no trae asignaturas");
    assert!(lista[0].get("calls").is_some());
}

#[test]
fn la_ficha_de_una_materia_necesita_su_url() {
    let salida = despachar(&[
        String::from("ficha"),
        fixture("ficha_asignatura.html"),
        String::from("--url"),
        String::from(URL_FICHA),
    ]);
    assert_eq!(salida.codigo, 0, "{}", salida.texto);
    let ficha: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    assert_eq!(ficha["source_url"], Value::from(URL_FICHA));

    let sin_url = despachar(&[String::from("ficha"), fixture("ficha_asignatura.html")]);
    assert_eq!(sin_url.codigo, USO);

    let mala = despachar(&[
        String::from("ficha"),
        fixture("ficha_asignatura.html"),
        String::from("--url"),
        String::from("https://www.usc.gal/gl/centro/outra"),
    ]);
    assert_eq!(mala.codigo, FALLO);
}

#[test]
fn los_parsers_avisan_si_falta_el_fichero() {
    for orden in [
        "catalogo", "planes", "horarios", "semana", "examenes", "ficha",
    ] {
        let salida = despachar(&[String::from(orden)]);
        assert_eq!(salida.codigo, USO, "{orden} sin fichero");
        let inexistente = despachar(&[String::from(orden), String::from("/no/existe.html")]);
        assert_eq!(
            inexistente.codigo, FALLO,
            "{orden} con un fichero que no está"
        );
    }
}

#[test]
fn el_inventario_marca_los_cuatro_parsers_como_portados() {
    let salida = despachar(&argumentos("fuentes"));
    assert_eq!(salida.codigo, 0);
    let documento: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
    let fuentes = documento["fuentes"].as_array().expect("fuentes es lista");
    for clave in ["catalogo", "planes", "horarios", "examenes"] {
        let fuente = fuentes
            .iter()
            .find(|fuente| fuente["clave"] == clave)
            .unwrap_or_else(|| panic!("falta la fuente {clave}"));
        assert_eq!(fuente["estado"], Value::from("portado"), "{clave}");
    }
    // Y lo que sigue sin estar se dice con su motivo, no se calla.
    let red = fuentes
        .iter()
        .find(|fuente| fuente["clave"] == "red")
        .expect("la fuente de red está en el inventario");
    assert_eq!(red["estado"], Value::from("pendiente"));
    assert!(
        !red["pendiente"].as_array().expect("pendientes").is_empty(),
        "la red pendiente tiene que decir qué falta"
    );
}
