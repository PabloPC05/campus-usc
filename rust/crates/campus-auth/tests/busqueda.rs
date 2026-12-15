//! Pruebas de la búsqueda: el motor puro por un lado y la lectura contra el dorado del oráculo.
//!
//! El motor no toca fixtures ni transporte: se le pasan entradas escritas aquí y se comprueba la
//! aritmética de la puntuación, el orden, la paginación y los recortes, que es lo que el dorado
//! compara número a número y de lo que no hay que fiarse.
//!
//! La lectura se prueba con el **mismo** Campus de mentira que
//! `rust/tools/python-oracle/make_p1_busqueda_goldens.py`: los payloads salen de
//! `rust/fixtures/moodle/*_busqueda*.json` y el texto que se compara es exactamente el que pondría
//! el despacho en `content[0].text`, con el prefijo de error incluido. La herramienta todavía no
//! está registrada en el despacho (eso lo hace el integrador), así que aquí se llama a la función
//! y se compone ese texto a mano con la misma regla.
//!
//! No se habla con la USC: ni red, ni cookies, ni cuentas.

use std::path::PathBuf;
use std::sync::LazyLock;

use campus_auth::busqueda::{
    CURSOS_POR_DEFECTO, RESULTADOS_POR_DEFECTO, buscar_contenido,
    motor::{
        Acierto, Clase, Entrada, buscar, coincide_con_tipo, documento_legible, entradas_de,
        es_url_del_campus, etiqueta_de_tipo, fragmento, normalizar_tipo, palabras_de_consulta,
        plegar, titulo_de_curso, una_linea, url_de_actividad, url_del_curso, url_del_enlace,
    },
};
use campus_auth::servicio::ServicioError;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use serde_json::{Value, json};

/// El nombre de la herramienta del oráculo: el dorado lo usa en el prefijo de los errores.
const HERRAMIENTA: &str = "search_campus_content";

static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/p1_busqueda_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn fixture(nombre: &str) -> Value {
    let ruta = raiz().join("moodle").join(nombre);
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el fixture de Moodle es JSON")
}

/// El Campus de mentira: contesta lo que dicen los fixtures y falla donde el dorado lo dice.
struct Guion;

impl Guion {
    fn contenidos(curso: i64) -> Result<Value, TransporteError> {
        match curso {
            9 => Ok(fixture("core_course_get_contents_busqueda.json")),
            10 => Ok(fixture("core_course_get_contents_busqueda_105.json")),
            55 => Ok(fixture("core_course_get_contents_busqueda_501.json")),
            // Un error del Campus: se apunta en `problemas` y la búsqueda sigue.
            77 => Err(TransporteError::Http { estado: 500 }),
            // Una forma que no se puede leer: sin resultado parcial, el error sube.
            78 => Ok(json!({"sections": "isto non é unha lista"})),
            otro => Err(TransporteError::Protocolo(format!(
                "El Campus de mentira no tiene contenidos de la asignatura {otro}."
            ))),
        }
    }

    fn cursos() -> Value {
        fixture("core_course_get_enrolled_courses_by_timeline_classification_busqueda.json")
    }
}

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let user_id = DORADO["usuario"].as_i64().unwrap_or_default();
        Ok(Identidad { user_id })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        if funcion == "core_course_get_enrolled_courses_by_timeline_classification" {
            return Ok(Self::cursos());
        }
        if funcion == "core_course_get_contents" {
            let curso = argumentos
                .get("courseid")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            return Self::contenidos(curso);
        }
        Err(TransporteError::FuncionNoDisponible {
            funcion: funcion.to_owned(),
        })
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

/// Una entrada del corpus, escrita a mano: el motor no necesita fixtures.
fn entrada(nombre: &str, seccion: &str) -> Entrada {
    Entrada {
        curso: json!({"id": 9, "full_name": "Redes [G4012224]", "url": "https://cv.usc.es/course/view.php?id=9"}),
        clase: Clase::Actividad,
        nombre: nombre.to_owned(),
        seccion: seccion.to_owned(),
        tipo_de_modulo: "assign".to_owned(),
        etiqueta_de_tipo: "tarea".to_owned(),
        module_id: Some(7),
        url: "https://cv.usc.es/mod/assign/view.php?id=7".to_owned(),
        descripcion: String::new(),
        contexto: String::new(),
        fichero: String::new(),
        texto: String::new(),
        texto_recortado: false,
    }
}

#[test]
fn el_texto_se_compara_sin_tildes_ni_mayusculas() {
    assert_eq!(plegar("Práctica"), "practica");
    assert_eq!(plegar("PRÁCTICA"), "practica");
    assert_eq!(plegar("Ñandú"), "nandu");
    assert_eq!(
        palabras_de_consulta("Práctica de SOCKETS"),
        vec!["practica", "de", "sockets"]
    );
    // Lo que no es letra ni número separa, y no deja palabras vacías.
    assert_eq!(palabras_de_consulta("  ¿sockets?!  "), vec!["sockets"]);
    assert_eq!(palabras_de_consulta("¿¡!!"), Vec::<String>::new());
}

#[test]
fn el_nombre_del_curso_pierde_el_sufijo_de_moodle() {
    assert_eq!(
        titulo_de_curso(Some("Redes [G4012224] [2026/2027]")),
        "Redes"
    );
    assert_eq!(titulo_de_curso(Some("Curso [2025/2026]")), "Curso");
    assert_eq!(titulo_de_curso(Some("A[g4012224]")), "A");
    assert_eq!(titulo_de_curso(Some("B [G4012224x]")), "B");
    // El corchete se va y lo que venía detrás se queda pegado, igual que en el oráculo.
    assert_eq!(titulo_de_curso(Some("C [2025/2026]x")), "Cx");
    // Lo que no encaja con el sufijo de Moodle se queda tal cual.
    assert_eq!(
        titulo_de_curso(Some("Cálculo [G4012224-A]")),
        "Cálculo [G4012224-A]"
    );
    assert_eq!(
        titulo_de_curso(Some("Curso [no es sufijo]")),
        "Curso [no es sufijo]"
    );
    assert_eq!(titulo_de_curso(None), "");
}

#[test]
fn los_enlaces_son_solo_del_campus_y_se_construyen_con_el_id() {
    assert!(es_url_del_campus(
        "https://cv.usc.es/mod/assign/view.php?id=7"
    ));
    assert!(!es_url_del_campus(
        "https://example.com/mod/assign/view.php?id=7"
    ));
    assert!(!es_url_del_campus("https://cv.usc.es.evil.example/x"));
    let curso = json!({"id": 9, "url": "https://otro.example/curso"});
    assert_eq!(
        url_del_curso(&curso),
        "https://cv.usc.es/course/view.php?id=9"
    );
    assert_eq!(
        url_del_curso(&json!({"id": 9, "url": "https://cv.usc.es/course/view.php?id=9"})),
        "https://cv.usc.es/course/view.php?id=9"
    );
    assert_eq!(
        url_del_enlace(&curso, Some(&json!("https://example.com/x"))),
        "https://cv.usc.es/course/view.php?id=9"
    );
    let item = json!({"module_id": 33, "module_type": "quiz"});
    assert_eq!(
        url_de_actividad(&curso, &item),
        "https://cv.usc.es/mod/quiz/view.php?id=33"
    );
    // Un tipo que no sirve para componer una ruta deja el enlace del curso.
    let raro = json!({"module_id": 33, "module_type": "Quiz!"});
    assert_eq!(
        url_de_actividad(&curso, &raro),
        "https://cv.usc.es/course/view.php?id=9"
    );
}

#[test]
fn cada_tipo_de_modulo_se_llama_como_en_el_oraculo() {
    assert_eq!(etiqueta_de_tipo("resource", None), "ficheiro");
    assert_eq!(etiqueta_de_tipo("forum", None), "foro");
    assert_eq!(etiqueta_de_tipo("", None), "elemento");
    assert_eq!(etiqueta_de_tipo("inventado", None), "inventado");
    // La etiqueta que trae Moodle manda sobre la tabla.
    assert_eq!(
        etiqueta_de_tipo("resource", Some(&json!("<b>Material</b> del tema"))),
        "Material del tema"
    );
}

#[test]
fn el_tipo_pedido_admite_palabras_llanas_y_nombres_de_moodle() {
    assert_eq!(
        normalizar_tipo(Some("Material")),
        Ok(Some("material".to_owned()))
    );
    assert_eq!(
        normalizar_tipo(Some("secciones")),
        Ok(Some("seccion".to_owned()))
    );
    assert_eq!(
        normalizar_tipo(Some("resource")),
        Ok(Some("resource".to_owned()))
    );
    assert_eq!(normalizar_tipo(Some("   ")), Ok(None));
    assert_eq!(normalizar_tipo(None), Ok(None));
    assert_eq!(
        normalizar_tipo(Some("inventado")),
        Err("No conozco el tipo «inventado». Prueba material, actividad, foro, tarea, cuestionario, \
             seccion o el nombre de una actividad de Moodle (resource, folder…)."
            .to_owned())
    );
}

#[test]
fn la_puntuacion_es_la_del_oraculo_y_el_orden_es_estable() {
    let entradas = vec![
        entrada("Práctica", "Tema 1"),
        entrada("Práctica de sockets", "Tema 1"),
        entrada("Entrega", "Práctica de sockets"),
        entrada("Otra cosa", "Tema 1"),
    ];
    let (aciertos, total) = buscar(&entradas, "practica", None, 10, 0);
    assert_eq!(total, 3, "solo tres entradas contienen la palabra");
    let puntuaciones: Vec<i64> = aciertos.iter().map(|acierto| acierto.puntuacion).collect();
    // Nombre exacto 120; el que empieza por la consulta 70; el que la lleva en la sección 18.
    assert_eq!(puntuaciones, vec![120, 70, 18]);
    assert_eq!(aciertos[0].coincidencias, vec!["nombre"]);
    assert_eq!(aciertos[2].coincidencias, vec!["seccion"]);

    // Paginar no cambia el orden ni el total.
    let (segunda, total) = buscar(&entradas, "practica", None, 1, 1);
    assert_eq!(total, 3);
    assert_eq!(segunda.len(), 1);
    assert_eq!(segunda[0].puntuacion, 70);
    let (vacia, total) = buscar(&entradas, "practica", None, 10, 99);
    assert_eq!(total, 3);
    assert_eq!(vacia.len(), 0);
}

#[test]
fn todas_las_palabras_tienen_que_estar_en_la_misma_entrada() {
    let entradas = vec![
        entrada("Práctica de sockets", "Tema 1"),
        entrada("Práctica", "Tema 2"),
        entrada("Sockets", "Tema 3"),
    ];
    let (aciertos, total) = buscar(&entradas, "practica sockets", None, 10, 0);
    assert_eq!(total, 1);
    assert_eq!(aciertos[0].indice, 0);
}

#[test]
fn el_filtro_por_tipo_es_el_del_oraculo() {
    let mut material = entrada("Tema 1", "Xeral");
    material.clase = Clase::Material;
    material.tipo_de_modulo = "resource".to_owned();
    let mut seccion = entrada("Xeral", "Xeral");
    seccion.clase = Clase::Seccion;
    seccion.tipo_de_modulo = "seccion".to_owned();
    let actividad = entrada("Entrega", "Xeral");

    assert!(coincide_con_tipo(&material, None));
    assert!(coincide_con_tipo(&material, Some("material")));
    assert!(coincide_con_tipo(&actividad, Some("tarea")));
    assert!(coincide_con_tipo(&seccion, Some("seccion")));
    assert!(coincide_con_tipo(&material, Some("resource")));
    assert!(!coincide_con_tipo(&material, Some("tarea")));
    assert!(!coincide_con_tipo(&actividad, Some("seccion")));
}

#[test]
fn el_fragmento_recorta_alrededor_de_la_primera_palabra() {
    let mut larga = entrada("Aviso", "Tema 1");
    larga.descripcion = format!("{} sockets {}", "palabra ".repeat(40), "final ".repeat(40));
    let (aciertos, _) = buscar(&[larga.clone()], "sockets", None, 1, 0);
    let trozo = fragmento(&larga, &palabras_de_consulta("sockets"));
    assert!(
        trozo.contains("sockets"),
        "el fragmento enseña la coincidencia"
    );
    assert!(trozo.starts_with('…') && trozo.ends_with('…'));
    assert!(trozo.chars().count() <= 160);
    assert_eq!(aciertos.len(), 1);

    // Sin coincidencia en ningún campo, se enseña la descripción, y si no hay, el nombre.
    let mut sin_descripcion = entrada("Solo nombre", "Tema 1");
    sin_descripcion.descripcion = String::new();
    assert_eq!(
        fragmento(&sin_descripcion, &palabras_de_consulta("sockets")),
        "Solo nombre"
    );
}

#[test]
fn las_entradas_salen_de_los_modulos_y_las_secciones_no_se_repiten() {
    let curso = json!({"id": 9, "full_name": "Redes [G4012224]", "url": "https://cv.usc.es/course/view.php?id=9"});
    let items = vec![
        json!({
            "module_id": 11,
            "section_id": 5,
            "section_name": "Tema 1",
            "module_type": "resource",
            "name": "Apuntes <b>1</b>",
            "description": "<p>Con sockets</p>",
            "url": null,
            "files": [{"file_name": "apuntes.pdf"}, {"file_name": "Apuntes 1"}],
        }),
        json!({"section_name": "Tema 1", "module_type": "forum", "name": "Foro", "module_id": 12}),
    ];
    let entradas = entradas_de(&curso, &items);
    let nombres: Vec<&str> = entradas
        .iter()
        .map(|entrada| entrada.nombre.as_str())
        .collect();
    // Una sección, dos actividades y el fichero que no repite el nombre de su módulo.
    assert_eq!(nombres, vec!["Tema 1", "Apuntes 1", "apuntes.pdf", "Foro"]);
    assert_eq!(entradas[0].clase, Clase::Seccion);
    assert_eq!(entradas[0].module_id, Some(5));
    assert_eq!(entradas[1].etiqueta_de_tipo, "ficheiro");
    assert_eq!(entradas[1].descripcion, "Con sockets");
    assert_eq!(entradas[2].etiqueta_de_tipo, "material");
    assert_eq!(entradas[2].contexto, "Apuntes 1");
    assert_eq!(entradas[3].clase, Clase::Actividad);
}

#[test]
fn una_linea_quita_html_controles_y_saltos() {
    assert_eq!(
        una_linea(Some(&json!("<b>Hola</b>\n\tmundo")), 160),
        "Hola mundo"
    );
    assert_eq!(una_linea(Some(&json!("a\u{7f}b\u{1b}[31m")), 160), "ab[31m");
    assert_eq!(una_linea(None, 160), "");
    assert_eq!(una_linea(Some(&json!("x".repeat(20))), 5), "xxxxx");
}

#[test]
fn el_documento_legible_mira_el_sufijo_y_el_tipo() {
    assert!(documento_legible("apuntes.PDF", ""));
    assert!(documento_legible("sin_sufijo", "text/plain; charset=utf-8"));
    assert!(documento_legible("hoja", "application/pdf"));
    assert!(!documento_legible("foto.png", "image/png"));
    assert!(!documento_legible("oculto", ""));
    assert!(!documento_legible(".bashrc", ""));
}

#[test]
fn la_lectura_reproduce_el_texto_del_oraculo() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(casos.len() >= 20, "el dorado tiene muy pocos casos");
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let argumentos = &caso["argumentos"];
        let esperado = caso["texto"].as_str().expect("texto");
        let consulta = argumentos["query"].as_str().expect("query");
        let ids: Option<Vec<i64>> = argumentos
            .get("course_ids")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_i64).collect());
        let tipo = argumentos.get("kind").and_then(Value::as_str);
        let limite = argumentos
            .get("limit")
            .and_then(Value::as_i64)
            .unwrap_or(RESULTADOS_POR_DEFECTO);
        let offset = argumentos
            .get("offset")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let max_cursos = argumentos
            .get("max_courses")
            .and_then(Value::as_i64)
            .unwrap_or(CURSOS_POR_DEFECTO);
        let obtenido = match buscar_contenido(
            &Guion,
            consulta,
            ids.as_deref(),
            tipo,
            limite,
            offset,
            max_cursos,
        ) {
            Ok(valor) => serde_json::to_string_pretty(&valor).expect("el valor es serializable"),
            Err(error) => formato_de_error(&error),
        };
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre}\nargumentos: {argumentos}\ndorado:\n{esperado}\nrust:\n{obtenido}"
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

/// Lo que el despacho pone en `content[0].text` cuando la herramienta falla.
fn formato_de_error(error: &ServicioError) -> String {
    format!("Error executing tool {HERRAMIENTA}: {}", error.mensaje())
}

#[test]
fn la_pagina_larga_se_declara_truncada_y_sigue_desde_el_offset() {
    let argumentos = json!({"query": "material", "course_ids": [55]});
    let valor = buscar_contenido(&Guion, "material", Some(&[55]), None, 20, 0, 10)
        .expect("el Campus de mentira contesta");
    assert_eq!(valor["truncado"], json!(true));
    assert_eq!(valor["asignaturas"], json!(1));
    assert_eq!(valor["limites"]["modulos_por_asignatura"], json!(500));
    let total = valor["total"].as_i64().expect("total");
    assert_eq!(
        total, 500,
        "cinco páginas de cien módulos y lo demás se declara"
    );
    let siguiente = valor["siguiente_offset"]
        .as_i64()
        .expect("siguiente offset");
    assert_eq!(siguiente, 20);
    assert_eq!(argumentos["course_ids"][0], json!(55));
}

/// Un transporte sin sesión: ni identidad ni funciones, como un `campus` recién instalado.
struct SinSesion;

impl TransporteCampus for SinSesion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Err(TransporteError::SinSesion)
    }

    fn invocar(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        Err(TransporteError::SinSesion)
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

/// Un transporte que contesta la lista de cursos y pierde la sesión al pedir los contenidos.
struct CaeAlLeer;

impl TransporteCampus for CaeAlLeer {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad { user_id: 4242 })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        if funcion == "core_course_get_enrolled_courses_by_timeline_classification" {
            return Ok(json!({"courses": [{"id": 9, "fullname": "Redes"}]}));
        }
        Err(TransporteError::SinSesion)
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

#[test]
fn sin_sesion_no_hay_resultado_parcial() {
    let error = buscar_contenido(&SinSesion, "sockets", None, None, 20, 0, 10)
        .expect_err("sin sesión no se puede buscar");
    assert_eq!(
        formato_de_error(&error),
        "Error executing tool search_campus_content: No hay una sesión del Campus Virtual. \
         Ejecuta `mcp-usc login`."
    );

    // Y sin sesión, el fallo de una asignatura tampoco se apunta: sube, sin resultado parcial.
    let error = buscar_contenido(&CaeAlLeer, "sockets", None, None, 20, 0, 10)
        .expect_err("la sesión se cayó a mitad");
    assert!(matches!(
        error,
        ServicioError::Transporte(TransporteError::SinSesion)
    ));
}

#[test]
fn una_asignatura_que_falla_se_apunta_y_la_busqueda_sigue() {
    let valor = buscar_contenido(&Guion, "sockets", Some(&[9, 77]), None, 20, 0, 10)
        .expect("el resto de asignaturas contesta");
    assert_eq!(
        valor["problemas"],
        json!([{"curso_id": 77, "error": "El Campus Virtual devolvió un error HTTP 500."}])
    );
    assert_eq!(valor["parcial"], json!(true));
    assert_eq!(valor["asignaturas"], json!(2));
    assert!(valor["total"].as_i64().unwrap_or_default() > 0);
}

#[test]
fn un_curso_ajeno_se_declara_y_no_se_inventa_nada() {
    let valor = buscar_contenido(&Guion, "sockets", Some(&[999]), None, 20, 0, 10)
        .expect("una asignatura que no es mía no rompe la lectura");
    assert_eq!(valor["total"], json!(0));
    assert_eq!(valor["asignaturas"], json!(0));
    assert_eq!(
        valor["problemas"],
        json!([{"curso_id": 999, "error": "esa asignatura no está entre tus cursos"}])
    );
}

#[test]
fn los_argumentos_se_validan_con_los_textos_del_oraculo() {
    let casos: [(i64, i64, i64, &str); 3] = [
        (999, 0, 10, "limit debe estar entre 1 y 50"),
        (20, 0, 0, "max_courses debe estar entre 1 y 40"),
        (20, 1_001, 10, "offset debe estar entre 0 y 1000"),
    ];
    for (limite, offset, max_cursos, esperado) in casos {
        let error = buscar_contenido(&Guion, "sockets", None, None, limite, offset, max_cursos)
            .expect_err("el tope no vale");
        assert_eq!(error.mensaje(), esperado);
    }
    let error = buscar_contenido(&Guion, "   ", None, None, 20, 0, 10).expect_err("sin consulta");
    assert_eq!(error.mensaje(), "Escribe qué buscar: por ejemplo «sockets»");
    let error = buscar_contenido(&Guion, "¿¡!!", None, None, 20, 0, 10).expect_err("sin palabras");
    assert_eq!(
        error.mensaje(),
        "La búsqueda necesita al menos una letra o un número"
    );
    let error = buscar_contenido(&Guion, "sockets", None, Some("inventado"), 20, 0, 10)
        .expect_err("el tipo no existe");
    assert!(
        error
            .mensaje()
            .starts_with("No conozco el tipo «inventado».")
    );
}

#[test]
fn una_forma_que_no_se_puede_leer_sube_como_error() {
    let error = buscar_contenido(&Guion, "sockets", Some(&[78]), None, 20, 0, 10)
        .expect_err("sin lista de secciones no hay búsqueda");
    assert_eq!(
        formato_de_error(&error),
        "Error executing tool search_campus_content: Moodle no devolvió una lista válida en \
         sections."
    );
}

#[test]
fn los_aciertos_apuntan_a_su_entrada() {
    let entradas = vec![entrada("Sockets", "Tema 1")];
    let (aciertos, _): (Vec<Acierto>, usize) = buscar(&entradas, "sockets", None, 10, 0);
    assert_eq!(entradas[aciertos[0].indice].nombre, "Sockets");
}
