//! Paridad de las lecturas de contenidos a través del **registro**, no de la función suelta.
//!
//! La prueba de `campus-auth/tests/contenidos.rs` llama a `contenidos`, `recursos` y
//! `estado_de_entrega` directamente. Esto comprueba lo otro: que el envoltorio que las registra
//! traduce los argumentos JSON sin cambiar nada. Se recorren los mismos casos del dorado
//! (`fixtures/golden/p1_contenidos_cases.json`) y se compara el texto de cable byte a byte,
//! incluido el prefijo `Error executing tool …`.
//!
//! ## Las cuatro registradas
//!
//! `list_course_contents`, `list_course_resources`, `read_course_resource` y
//! `get_submission_status` están en el registro y se recorren los 26 casos del dorado. La última
//! llegó cuando el trait de transporte ganó `descargar`: el fichero lo trae el transporte y el
//! envoltorio solo valida los topes antes de pedirlo.
//!
//! ## El secreto de las referencias
//!
//! El registro construye `Referencias` una sola vez por proceso a partir de
//! `MCP_USC_STATE_SECRET`, y los `resource_token` del dorado salen de un secreto fijo: sin esa
//! variable los tokens no podrían coincidir. La biblioteca estándar no deja cambiar el entorno sin
//! `unsafe`, que este crate prohíbe, así que la prueba se relanza a sí misma en un proceso hijo con
//! la variable puesta. El hijo hace la comparación; el padre comprueba que el hijo terminó bien.
//!
//! Nada de esto sale a la red: el Campus es el de `fixtures/moodle/`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

use campus_auth::http::BytesDescargados;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_protocol::Registro;
use campus_protocol::despacho::Pedido;
use campus_protocol::registro::Contexto;
use serde_json::Value;

/// La variable con la que el registro deriva la clave de las referencias.
const VARIABLE_DEL_SECRETO: &str = "MCP_USC_STATE_SECRET";

/// La prueba que hace el trabajo de verdad: el hijo la busca por su nombre exacto.
const PRUEBA: &str = "el_registro_de_contenidos_reproduce_el_texto_del_oraculo";

/// Los dos ficheros que entrega el Campus de mentira, con los mismos bytes que el generador.
const URL_TEXTO: &str =
    "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/content/0/guia.txt";
const URL_HTML: &str =
    "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/content/0/apuntes.html";
const TEXTO: &str = "Guía de la materia\n\nTema 1:  introducción.   Resumen con   espacios.\n";
const HTML: &str = "<html><body><h1>Tema 1</h1><p>Con <b>negrita</b> y &amp;amp; ampersand.</p><script>no sale</script></body></html>";

/// Las respuestas del Campus de mentira que necesitan estas tres herramientas.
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

/// El secreto y el reloj con los que se generó el dorado.
fn secreto_y_ahora() -> (&'static str, i64) {
    let secreto = DORADO["referencias"]["secreto"]
        .as_str()
        .expect("el dorado trae el secreto de las referencias");
    let ahora = DORADO["referencias"]["ahora"]
        .as_i64()
        .expect("el dorado trae el reloj de las referencias");
    (secreto, ahora)
}

/// El Campus de mentira: contesta lo que dice `fixtures/moodle/` y nada más.
#[derive(Debug)]
struct Guion;

impl TransporteCampus for Guion {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let user_id = DORADO["usuario"].as_i64().unwrap_or_default();
        Ok(Identidad { user_id })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        RESPUESTAS
            .get(funcion)
            .cloned()
            .ok_or_else(|| TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            })
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }

    /// Los dos ficheros sintéticos que el oráculo entrega en el dorado. Cualquier otra URL se
    /// rechaza: el Campus de mentira no tiene más ficheros.
    fn descargar(&self, url: &str, max_bytes: usize) -> Result<BytesDescargados, TransporteError> {
        let (contenido, media_type) = match url {
            URL_TEXTO => (TEXTO.as_bytes().to_vec(), "text/plain"),
            URL_HTML => (HTML.as_bytes().to_vec(), "text/html"),
            _ => return Err(TransporteError::DescargaNoDisponible),
        };
        if contenido.len() > max_bytes {
            return Err(TransporteError::FicheroDemasiadoGrande);
        }
        Ok(BytesDescargados {
            contenido,
            media_type: Some(media_type.to_owned()),
            url_final: url.to_owned(),
        })
    }
}

#[test]
fn el_registro_de_contenidos_reproduce_el_texto_del_oraculo() {
    let (secreto, _) = secreto_y_ahora();
    if std::env::var(VARIABLE_DEL_SECRETO).as_deref() != Ok(secreto) {
        return con_el_secreto_en_otro_proceso(secreto);
    }
    let casos = DORADO["casos"].as_array().expect("casos es una lista");
    let (_, ahora) = secreto_y_ahora();
    let transporte = Guion;
    let registro = Registro::del_piloto();
    let contexto = Contexto {
        transporte: &transporte,
        ahora,
        alcance: None,
    };
    let mut cubiertos = 0usize;
    let mut fallos: Vec<String> = Vec::new();
    for caso in casos {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let herramienta = caso["herramienta"]
            .as_str()
            .expect("cada caso tiene herramienta");
        let esperado = caso["texto"].as_str().expect("cada caso tiene texto");
        let pedido = Pedido {
            nombre: herramienta,
            argumentos: &caso["argumentos"],
        };
        assert!(
            registro.contiene(herramienta),
            "el registro no despacha {herramienta} ({nombre})"
        );
        let obtenido = match registro.invocar(&pedido, &contexto) {
            Ok(respuesta) => respuesta.texto,
            Err(error) => error.texto_wire(),
        };
        if obtenido == esperado {
            cubiertos += 1;
        } else {
            fallos.push(format!(
                "--- {nombre} ({herramienta})\nargumentos: {}\ndorado:\n{esperado}\nregistro:\n{obtenido}",
                caso["argumentos"]
            ));
        }
    }
    assert!(
        fallos.is_empty(),
        "{} casos no coinciden por el registro:\n\n{}",
        fallos.len(),
        fallos.join("\n\n")
    );
    assert_eq!(
        cubiertos,
        casos.len(),
        "se perdieron casos por el camino: {cubiertos} de {}",
        casos.len()
    );
    // 26 son los casos de las cuatro: 7 de `list_course_contents`, 5 de `list_course_resources`,
    // 9 de `read_course_resource` y 5 de `get_submission_status`.
    assert_eq!(cubiertos, 26, "el dorado cambió de tamaño");
}

/// Un transporte que no sabe descargar: el caso del binario sintético, que no tiene ficheros.
#[derive(Debug)]
struct SinFicheros;

impl TransporteCampus for SinFicheros {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad { user_id: 4242 })
    }

    fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        Err(TransporteError::FuncionNoDisponible {
            funcion: funcion.to_owned(),
        })
    }
}

#[test]
fn la_lectura_de_recursos_esta_registrada_y_falla_cerrada_sin_descarga() {
    // El envoltorio existe; lo que no puede pasar es que un transporte sin descarga invente
    // bytes. El mensaje es el del error del trait, no un texto nuevo.
    let registro = Registro::del_piloto();
    for herramienta in [
        "list_course_contents",
        "list_course_resources",
        "read_course_resource",
        "get_submission_status",
    ] {
        assert!(
            registro.contiene(herramienta),
            "{herramienta} debería estar registrada"
        );
    }

    let contexto = Contexto {
        transporte: &SinFicheros,
        ahora: 0,
        alcance: None,
    };
    let error = registro
        .invocar(
            &Pedido {
                nombre: "read_course_resource",
                argumentos: &serde_json::json!({"resource_token": "no-es-un-token"}),
            },
            &contexto,
        )
        .expect_err("la referencia no vale");
    // Con un token inválido ni siquiera se llega a la descarga: la referencia se resuelve antes.
    assert!(
        error.texto_wire().contains("referencia ha caducado"),
        "{}",
        error.texto_wire()
    );
}

/// Relanza esta misma prueba en un proceso hijo con `MCP_USC_STATE_SECRET` puesto.
///
/// `Referencias` del registro se construye una vez por proceso leyendo esa variable, y
/// `std::env::set_var` es `unsafe` desde la edición 2024 —y este crate prohíbe `unsafe`—, así que
/// la única forma de que los tokens del dorado coincidan es arrancar otro proceso con el entorno
/// ya correcto.
fn con_el_secreto_en_otro_proceso(secreto: &str) {
    let ejecutable = std::env::current_exe().expect("la prueba sabe dónde vive su ejecutable");
    let salida = Command::new(ejecutable)
        .args(["--exact", PRUEBA, "--nocapture"])
        .env(VARIABLE_DEL_SECRETO, secreto)
        .output()
        .expect("se puede relanzar la prueba");
    assert!(
        salida.status.success(),
        "la prueba en el proceso hijo falló ({}):\n--- stdout ---\n{}\n--- stderr ---\n{}",
        salida.status,
        String::from_utf8_lossy(&salida.stdout),
        String::from_utf8_lossy(&salida.stderr)
    );
}
