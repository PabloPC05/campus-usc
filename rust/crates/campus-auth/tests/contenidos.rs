//! Paridad diferencial de las lecturas de contenidos contra los dorados del oráculo Python.
//!
//! `rust/tools/python-oracle/make_p1_contenidos_goldens.py` ejecuta el servicio del Python con un
//! Campus de mentira y guarda, para cada caso, el texto exacto que el servidor pondría en
//! `content[0].text`. Aquí se llaman directamente las funciones de `campus-auth` con el **mismo**
//! Campus de mentira —los payloads salen de `rust/fixtures/moodle/`— y se compara el texto byte a
//! byte, con la misma forma que usa el despacho: `serde_json::to_string_pretty` para lo que sale
//! bien y `Error executing tool …` para lo que falla.
//!
//! Qué cubre, y qué no:
//!
//! - cubre la forma de la respuesta, el orden de las claves, la paginación, el filtro de URLs, las
//!   referencias firmadas y los mensajes de validación;
//! - cubre la entrega con sus permisos, su feedback y su saneado;
//! - **no** cubre PDF ni Office: el dorado no los trae porque el oráculo los lee con `pypdf` y con
//!   `zipfile`, y esta fase no tiene ni extractor ni descompresor. Esa rama se prueba aquí aparte,
//!   contra el motivo explícito que devuelve Rust, sin compararla con el oráculo.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use campus_auth::contenidos::{contenidos, estado_de_entrega, recursos};
use campus_auth::ficheros::{
    Descarga, Limites, Referencia, Referencias, extraer_texto, leer_recurso,
};
use campus_auth::servicio::ServicioError;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use serde_json::{Value, json};

/// Las respuestas del Campus de mentira, por nombre de función de Moodle.
static RESPUESTAS: LazyLock<BTreeMap<String, Value>> = LazyLock::new(|| {
    let mut mapa = BTreeMap::new();
    for funcion in [
        "core_course_get_contents",
        "mod_assign_get_submission_status",
    ] {
        let ruta = raiz().join("moodle").join(format!("{funcion}.json"));
        let texto = std::fs::read_to_string(&ruta)
            .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
        mapa.insert(
            funcion.to_owned(),
            serde_json::from_str(&texto).expect("el fixture de Moodle es JSON válido"),
        );
    }
    mapa
});

/// El dorado del oráculo, tal cual lo escribió el generador.
static DORADO: LazyLock<Value> = LazyLock::new(|| {
    let ruta = raiz().join("golden/p1_contenidos_cases.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
});

fn raiz() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Los dos ficheros sintéticos que el Campus de mentira entrega, por URL.
///
/// Son los mismos bytes que escribió el generador: ni un PDF ni un ZIP, porque esta fase no sabe
/// leerlos y el dorado no los finge.
const FICHEROS: [(&str, &str, &str); 2] = [
    (
        "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/content/0/guia.txt",
        "Guía de la materia\n\nTema 1:  introducción.   Resumen con   espacios.\n",
        "text/plain",
    ),
    (
        "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/content/0/apuntes.html",
        "<html><body><h1>Tema 1</h1><p>Con <b>negrita</b> y &amp;amp; ampersand.</p>\
         <script>no sale</script></body></html>",
        "text/html",
    ),
];

/// El Campus de mentira: contesta lo que dice `fixtures/moodle/` y apunta lo que se le pidió.
struct Guion {
    pedidas: std::sync::Mutex<Vec<(String, Value)>>,
    metodo: MetodoAcceso,
}

impl Guion {
    fn nuevo() -> Self {
        Self {
            pedidas: std::sync::Mutex::new(Vec::new()),
            metodo: MetodoAcceso::WebserviceRest,
        }
    }

    fn de_sesion() -> Self {
        Self {
            metodo: MetodoAcceso::SesionHttp,
            ..Self::nuevo()
        }
    }

    fn pedidas(&self) -> Vec<(String, Value)> {
        self.pedidas.lock().expect("sin envenenar").clone()
    }
}

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let user_id = DORADO["usuario"].as_i64().unwrap_or_default();
        Ok(Identidad { user_id })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        self.pedidas
            .lock()
            .expect("sin envenenar")
            .push((funcion.to_owned(), argumentos.clone()));
        RESPUESTAS
            .get(funcion)
            .cloned()
            .ok_or_else(|| TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            })
    }

    fn metodo(&self) -> MetodoAcceso {
        self.metodo
    }
}

fn secreto() -> (&'static str, i64) {
    let secreto = DORADO["referencias"]["secreto"]
        .as_str()
        .expect("el dorado trae el secreto de las referencias");
    let ahora = DORADO["referencias"]["ahora"]
        .as_i64()
        .expect("el dorado trae el reloj de las referencias");
    (secreto, ahora)
}

fn referencias() -> Referencias {
    Referencias::con_secreto(secreto().0)
}

fn entero(argumentos: &Value, clave: &str) -> Option<i64> {
    argumentos.get(clave).and_then(Value::as_i64)
}

fn limites(argumentos: &Value) -> Limites {
    let por_defecto = Limites::por_defecto();
    Limites {
        max_bytes: entero(argumentos, "max_bytes").unwrap_or(por_defecto.max_bytes),
        max_chars: entero(argumentos, "max_chars").unwrap_or(por_defecto.max_chars),
        max_pdf_pages: entero(argumentos, "max_pdf_pages").unwrap_or(por_defecto.max_pdf_pages),
    }
}

/// El mismo reparto que hace el despacho sobre el resultado de una herramienta.
fn texto_de(herramienta: &str, resultado: Result<Value, ServicioError>) -> String {
    match resultado {
        Ok(valor) => serde_json::to_string_pretty(&valor).expect("el resultado se serializa"),
        Err(error) => format!("Error executing tool {herramienta}: {}", error.mensaje()),
    }
}

/// La descarga de mentira: los bytes del fichero que la referencia señala, si está en la tabla.
fn descargar(token: &str, ahora: i64) -> (Vec<u8>, Option<&'static str>, String) {
    let Ok(referencia) = referencias().resolver(token, ahora) else {
        return (Vec::new(), None, String::new());
    };
    for (url, contenido, tipo) in FICHEROS {
        if url == referencia.url {
            return (contenido.as_bytes().to_vec(), Some(tipo), url.to_owned());
        }
    }
    (Vec::new(), None, referencia.url)
}

fn invocar(caso: &Value, transporte: &Guion) -> String {
    let herramienta = caso["herramienta"]
        .as_str()
        .expect("cada caso tiene herramienta");
    let argumentos = &caso["argumentos"];
    let (secreto, ahora) = secreto();
    let referencias = Referencias::con_secreto(secreto);
    let curso = |clave: &str, por_defecto: i64| entero(argumentos, clave).unwrap_or(por_defecto);
    let resultado = match herramienta {
        "list_course_contents" => contenidos(
            transporte,
            curso("course_id", 0),
            entero(argumentos, "section_id"),
            curso("offset", 0),
            curso("limit", 50),
            &referencias,
            ahora,
        ),
        "list_course_resources" => recursos(
            transporte,
            curso("course_id", 0),
            entero(argumentos, "section_id"),
            curso("offset", 0),
            curso("limit", 50),
            &referencias,
            ahora,
        ),
        "read_course_resource" => {
            let token = argumentos["resource_token"].as_str().unwrap_or_default();
            let (contenido, media_type, origen) = descargar(token, ahora);
            let descarga = Descarga {
                contenido: &contenido,
                media_type,
                source_url: &origen,
            };
            leer_recurso(&referencias, token, &descarga, limites(argumentos), ahora)
        }
        "get_submission_status" => estado_de_entrega(
            transporte,
            entero(argumentos, "assignment_id"),
            entero(argumentos, "course_module_id"),
        ),
        otra => panic!("el dorado trae una herramienta que estas pruebas no conocen: {otra}"),
    };
    texto_de(herramienta, resultado)
}

#[test]
fn las_lecturas_de_contenidos_reproducen_el_texto_del_oraculo() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    assert!(
        casos.len() >= 26,
        "el dorado tiene menos casos de los que se generaron"
    );
    let transporte = Guion::nuevo();
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let esperado = caso["texto"].as_str().expect("cada caso tiene texto");
        let obtenido = invocar(caso, &transporte);
        if obtenido != esperado {
            fallos.push(format!(
                "--- {nombre}\ndorado:\n{esperado}\nrust:\n{obtenido}"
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

#[test]
fn el_dorado_cubre_las_cuatro_herramientas_y_sus_errores() {
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    let mut herramientas: Vec<&str> = casos
        .iter()
        .filter_map(|caso| caso["herramienta"].as_str())
        .collect();
    herramientas.sort_unstable();
    herramientas.dedup();
    assert_eq!(
        herramientas,
        vec![
            "get_submission_status",
            "list_course_contents",
            "list_course_resources",
            "read_course_resource",
        ]
    );
    let errores = casos
        .iter()
        .filter(|caso| caso["es_error"] == json!(true))
        .count();
    assert!(errores >= 16, "faltan casos de error en el dorado");
}

#[test]
fn la_pagina_pide_la_funcion_con_el_curso_y_la_seccion() {
    let transporte = Guion::nuevo();
    let (secreto, ahora) = secreto();
    contenidos(
        &transporte,
        12,
        Some(102),
        0,
        50,
        &Referencias::con_secreto(secreto),
        ahora,
    )
    .expect("el Campus de mentira contesta");
    let pedidas = transporte.pedidas();
    assert_eq!(pedidas.len(), 1, "una sola llamada a Moodle");
    assert_eq!(pedidas[0].0, "core_course_get_contents");
    assert_eq!(pedidas[0].1["courseid"], json!(12));
    assert_eq!(
        pedidas[0].1["options"],
        json!([{"name": "sectionid", "value": "102"}])
    );
}

#[test]
fn los_recursos_no_piden_nada_mas_al_campus() {
    let transporte = Guion::nuevo();
    let (secreto, ahora) = secreto();
    let valor = recursos(
        &transporte,
        12,
        None,
        0,
        50,
        &Referencias::con_secreto(secreto),
        ahora,
    )
    .expect("el Campus de mentira contesta");
    let pedidas = transporte.pedidas();
    assert_eq!(pedidas.len(), 1, "los recursos salen del mismo listado");
    assert_eq!(pedidas[0].1["options"], json!([]));
    assert_eq!(valor["downloaded"], json!(false));
    // Una URL con `token=` en la consulta no llega al JSON: se queda en `url_was_rejected`.
    let rechazado = valor["items"]
        .as_array()
        .expect("los recursos son una lista")
        .iter()
        .find(|item| item["file_name"] == json!("con-token.txt"));
    assert!(
        rechazado.is_none(),
        "ese fichero no es un recurso: no tiene URL segura"
    );
    assert!(
        valor["items"]
            .as_array()
            .expect("los recursos son una lista")
            .iter()
            .all(|item| item.get("url").is_none()),
        "ningún recurso lleva URL cruda"
    );
}

#[test]
fn el_estado_de_entrega_no_abre_la_pagina_en_modo_sesion() {
    let transporte = Guion::de_sesion();
    let error = estado_de_entrega(&transporte, Some(77), None)
        .expect_err("la sesión no lee la tarea sin confirmación");
    assert_eq!(
        error.mensaje(),
        "En modo sesión usa assignment_id=null y el course_module_id mostrado por Moodle."
    );
    let error = estado_de_entrega(&transporte, None, Some(5001))
        .expect_err("la página de la tarea puede registrar la vista");
    assert_eq!(
        error.mensaje(),
        "La pagina de la tarea puede registrar vista/completion. Usa primero \
         preview_inspect_submission_status y luego inspect_submission_status."
    );
    assert!(
        transporte.pedidas().is_empty(),
        "en modo sesión no se pide nada al Campus"
    );
}

#[test]
fn el_estado_de_entrega_pide_la_tarea_con_el_usuario_cero() {
    let transporte = Guion::nuevo();
    estado_de_entrega(&transporte, Some(77), None).expect("el Campus de mentira contesta");
    let pedidas = transporte.pedidas();
    assert_eq!(pedidas[0].0, "mod_assign_get_submission_status");
    assert_eq!(
        pedidas[0].1,
        json!({"assignid": 77, "userid": 0, "groupid": 0})
    );
}

#[test]
fn un_pdf_no_se_inventa() {
    let valor = extraer_texto(b"%PDF-1.7 ...", "application/pdf", "guia.pdf", 100_000, 100)
        .expect("un PDF no es un error, es un fichero que no se puede leer");
    assert_eq!(valor["readable"], json!(false));
    assert_eq!(valor["content_is_untrusted"], json!(true));
    assert!(
        valor["reason"]
            .as_str()
            .expect("hay motivo")
            .contains("extractor de PDF")
    );
    assert!(valor.get("text").is_none(), "no hay texto que devolver");
}

#[test]
fn un_documento_de_office_tampoco_se_inventa() {
    let valor = extraer_texto(
        b"PK\x03\x04 ...",
        "application/octet-stream",
        "informe.docx",
        1_000,
        10,
    )
    .expect("un ZIP no es un error, es un fichero que no se puede leer");
    assert_eq!(valor["readable"], json!(false));
    assert!(
        valor["reason"]
            .as_str()
            .expect("hay motivo")
            .contains("descompresor de ZIP")
    );
}

#[test]
fn una_referencia_emitida_aqui_se_resuelve_y_caduca() {
    let referencias = Referencias::con_secreto("un-secreto-de-pruebas-suficientemente-largo");
    let referencia = Referencia {
        url: "https://cv.usc.es/webservice/pluginfile.php/1/x/guia.txt".to_owned(),
        filename: "guia.txt".to_owned(),
        media_type: "text/plain".to_owned(),
        declared_size: 12,
    };
    let token = referencias.emitir(&referencia, 1_000);
    assert_eq!(
        token.matches('.').count(),
        1,
        "sobre y firma, un solo punto"
    );
    assert_eq!(
        referencias
            .resolver(&token, 1_000)
            .expect("la referencia vale"),
        referencia
    );
    assert_eq!(
        referencias
            .resolver(&token, 1_500)
            .expect("aún está dentro de la vigencia"),
        referencia
    );
    let caducada = referencias
        .resolver(&token, 1_601)
        .expect_err("diez minutos después ya no vale");
    assert_eq!(
        caducada.mensaje(),
        campus_auth::ficheros::REFERENCIA_INVALIDA
    );
}

#[test]
fn una_referencia_manipulada_no_vale() {
    let referencias = Referencias::con_secreto("un-secreto-de-pruebas-suficientemente-largo");
    let token = referencias.emitir(&Referencia::nueva("https://cv.usc.es/x"), 1_000);
    let manipulado = format!("{token}0");
    assert!(
        referencias.resolver(&manipulado, 1_000).is_err(),
        "una firma alargada no puede pasar"
    );
    let otra_clave = Referencias::con_secreto("otro-secreto-de-pruebas-igual-de-largo-que-el");
    assert!(
        otra_clave.resolver(&token, 1_000).is_err(),
        "sin el mismo secreto la referencia no vale"
    );
    let sin_punto = referencias.resolver("eyJ2IjoxfQ", 1_000);
    assert_eq!(
        sin_punto.expect_err("sin firma no vale").mensaje(),
        campus_auth::ficheros::REFERENCIA_INVALIDA
    );
}

#[test]
fn el_secreto_corto_cae_en_la_clave_del_proceso() {
    // Como `_key()` del oráculo: por debajo del mínimo no se comparte, cada proceso firma solo.
    let uno = Referencias::con_secreto("corto");
    let otro = Referencias::con_secreto("corto");
    let token = uno.emitir(&Referencia::nueva("https://cv.usc.es/x"), 0);
    assert!(
        otro.resolver(&token, 0).is_err(),
        "un secreto corto no puede valer como secreto compartido"
    );
    assert!(
        uno.resolver(&token, 0).is_ok(),
        "la misma instancia sí lo resuelve"
    );
}

#[test]
fn el_texto_plano_se_decodifica_y_se_recorta() {
    let valor = extraer_texto(
        "línea uno\nlínea  dos".as_bytes(),
        "text/plain",
        "a.txt",
        8,
        10,
    )
    .expect("el texto plano se lee");
    assert_eq!(valor["text"], json!("línea un"));
    assert_eq!(valor["truncated"], json!(true));
    assert_eq!(valor["readable"], json!(true));
    // cp1252: el 0xE9 es una e con tilde, no un byte suelto.
    let valor = extraer_texto(b"caf\xe9", "text/plain", "a.txt", 100, 10).expect("se lee");
    assert_eq!(valor["text"], json!("café"));
    // Un binario que no se reconoce se dice, no se intenta.
    let valor = extraer_texto(
        b"\x00\x01\x02",
        "application/octet-stream",
        "a.bin",
        100,
        10,
    )
    .expect("un binario no es un error");
    assert_eq!(valor["readable"], json!(false));
    assert_eq!(
        valor["reason"],
        json!("Formato binario no compatible con extracción de texto")
    );
}
