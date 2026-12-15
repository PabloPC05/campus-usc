//! Las lecturas P1 de contenidos: secciones y módulos, recursos y estado de una entrega.
//!
//! Port de la mitad de `campus_usc_core.collaboration` que mira el contenido de una materia, de
//! `campus_usc_core.service._register_result_resources` y de
//! `campus_usc_core.assignments.get_submission_status`. Los mismos argumentos, los mismos límites
//! y los mismos textos de error que el oráculo.
//!
//! ## Lo que se pide y lo que no
//!
//! - [`contenidos`] y [`recursos`] salen de **una sola** llamada a `core_course_get_contents`: la
//!   segunda no vuelve a preguntar, filtra los ficheros de la primera. Paginan en el servidor
//!   —`offset`/`limit` se aplican aquí— y lo dicen en `server_side_pagination: false`.
//! - Ninguna de las tres descarga nada. Las URLs de fichero se comprueban contra la política de
//!   destinos del Campus y, si pasan, se cambian por una referencia firmada
//!   ([`crate::ficheros`]): una URL con `token=` en la consulta no sale nunca al JSON.
//! - [`estado_de_entrega`] es una lectura REST pura. En modo sesión no se abre la página de la
//!   tarea, porque abrirla registra una visita y puede tocar la finalización: se falla cerrada con
//!   el texto del oráculo.
//!
//! La política de destinos del crate es un poco **más estricta** que `security.validate_usc_url`:
//! además de `token`, `apikey`, `auth`, `key`, `password` y `sesskey` rechaza `api_key`,
//! `checksum`, `client_secret`, `enrolmentkey`, `moodlesession` y `signature`. Es a propósito —una
//! sola lista para todo el crate— y no cambia ninguno de los dorados, que solo usan parámetros
//! neutros.
//!
//! Nada de esto escribe: no hay una sola llamada a una capacidad de `Acceso::Accion`.

use std::sync::LazyLock;

use campus_core::html::html_to_text;
use campus_core::lecturas::{avisos_de_tareas, sanear_remoto};
use campus_core::madrid::isoformat;
use serde_json::{Map, Value, json};

use crate::MetodoAcceso;
use crate::TransporteCampus;
use crate::ficheros::{Referencia, Referencias};
use crate::http::PoliticaDestinos;
use crate::servicio::ServicioError;

/// El máximo de elementos que devuelve una página, como en el oráculo.
pub const MAX_PAGINA: i64 = 100;

/// El máximo de elementos anidados que se copian de un módulo o de un listado de avisos.
pub const MAX_ANIDADO: usize = 100;

/// El recorte por defecto de un texto de Moodle.
pub const MAX_TEXTO: usize = 12_000;

/// La función de Moodle de la que salen las dos lecturas de contenido.
pub const CONTENIDOS: &str = "core_course_get_contents";

/// La función de Moodle del estado de una entrega.
pub const ESTADO_DE_ENTREGA: &str = "mod_assign_get_submission_status";

/// Los tipos de módulo que, sin ficheros propios, se pueden abrir como un recurso.
const MODULOS_CON_REFERENCIA: [&str; 5] = ["book", "folder", "page", "resource", "url"];

/// La política de destinos del Campus, construida una vez.
static DESTINOS: LazyLock<PoliticaDestinos> = LazyLock::new(PoliticaDestinos::campus_usc);

/// `list_course_contents`: secciones, actividades, páginas, enlaces y ficheros visibles.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si el curso, la sección o la paginación no valen,
/// [`ServicioError::Dominio`] si Moodle no devuelve una lista de secciones y
/// [`ServicioError::Transporte`] si el Campus no contesta.
pub fn contenidos(
    transporte: &dyn TransporteCampus,
    curso: i64,
    seccion: Option<i64>,
    offset: i64,
    limite: i64,
    referencias: &Referencias,
    ahora: i64,
) -> Result<Value, ServicioError> {
    let curso = positivo(curso, "course_id")?;
    let (offset, limite) = paginacion(offset, limite)?;
    let (payload, modulos) = secciones_de(transporte, curso, seccion)?;
    let total = i64::try_from(modulos.len()).unwrap_or(i64::MAX);
    let recortados: Vec<Value> = recortar(modulos, offset, limite);
    let mut resultado = pagina(&recortados, offset, limite, total, &avisos(&payload));
    resultado.insert("downloaded".to_owned(), json!(false));
    let mut resultado = Value::Object(resultado);
    registrar_recursos(&mut resultado, referencias, ahora);
    Ok(resultado)
}

/// `list_course_resources`: los ficheros descargables, con su referencia local.
///
/// Devuelve metadatos y referencias, no cuerpos: `downloaded` es siempre `false` y aquí no se
/// escribe nada en disco.
///
/// # Errors
///
/// Las mismas que [`contenidos`].
pub fn recursos(
    transporte: &dyn TransporteCampus,
    curso: i64,
    seccion: Option<i64>,
    offset: i64,
    limite: i64,
    referencias: &Referencias,
    ahora: i64,
) -> Result<Value, ServicioError> {
    let curso = positivo(curso, "course_id")?;
    let (offset, limite) = paginacion(offset, limite)?;
    let (payload, modulos) = secciones_de(transporte, curso, seccion)?;
    let mut ficheros: Vec<Value> = Vec::new();
    for modulo in modulos.iter().filter_map(Value::as_object) {
        let Some(Value::Array(lista)) = modulo.get("files") else {
            continue;
        };
        for fichero in lista.iter().filter_map(Value::as_object) {
            if !verdadero(fichero.get("url")) {
                continue;
            }
            let mut item = Map::new();
            item.insert("course_id".to_owned(), json!(curso));
            copiar(modulo, "section_id", &mut item);
            copiar(modulo, "section_name", &mut item);
            copiar(modulo, "module_id", &mut item);
            copiar(modulo, "module_type", &mut item);
            item.insert(
                "module_name".to_owned(),
                modulo.get("name").cloned().unwrap_or_default(),
            );
            for (clave, valor) in fichero {
                item.insert(clave.clone(), valor.clone());
            }
            item.insert("content_is_untrusted".to_owned(), json!(true));
            ficheros.push(Value::Object(item));
        }
    }
    let total = i64::try_from(ficheros.len()).unwrap_or(i64::MAX);
    let recortados = recortar(ficheros, offset, limite);
    let mut resultado = pagina(&recortados, offset, limite, total, &avisos(&payload));
    resultado.insert("downloaded".to_owned(), json!(false));
    let mut resultado = Value::Object(resultado);
    registrar_recursos(&mut resultado, referencias, ahora);
    Ok(resultado)
}

/// `get_submission_status`: borrador, ficheros, texto, feedback y permisos de una entrega.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si no se da ninguno de los dos identificadores o si
/// `assignment_id` no es positivo, [`ServicioError::Dominio`] si Moodle devuelve el estado con una
/// forma inesperada y [`ServicioError::NoDisponible`] si hay que abrir la página de la tarea.
pub fn estado_de_entrega(
    transporte: &dyn TransporteCampus,
    tarea: Option<i64>,
    modulo: Option<i64>,
) -> Result<Value, ServicioError> {
    let sesion = transporte.metodo() == MetodoAcceso::SesionHttp;
    if sesion && tarea.is_some() {
        return Err(ServicioError::Argumento(
            "En modo sesión usa assignment_id=null y el course_module_id mostrado por Moodle."
                .to_owned(),
        ));
    }
    let Some(tarea) = tarea else {
        if modulo.is_none() {
            return Err(ServicioError::Argumento(
                "Se requiere assignment_id o course_module_id".to_owned(),
            ));
        }
        if !sesion {
            return Err(ServicioError::Dominio(
                "El token REST requiere assignment_id.".to_owned(),
            ));
        }
        return Err(ServicioError::NoDisponible(
            "La pagina de la tarea puede registrar vista/completion. Usa primero \
             preview_inspect_submission_status y luego inspect_submission_status."
                .to_owned(),
        ));
    };
    let tarea = positivo(tarea, "assignment_id")?;
    let payload = transporte.invocar(
        ESTADO_DE_ENTREGA,
        &json!({"assignid": tarea, "userid": 0, "groupid": 0}),
    )?;
    normalizar_estado(tarea, &payload)
}

/// Una sola llamada a `core_course_get_contents`, con los módulos ya normalizados.
fn secciones_de(
    transporte: &dyn TransporteCampus,
    curso: i64,
    seccion: Option<i64>,
) -> Result<(Value, Vec<Value>), ServicioError> {
    let opciones = match seccion {
        None => json!([]),
        Some(seccion) => {
            let seccion = positivo(seccion, "section_id")?;
            json!([{"name": "sectionid", "value": seccion.to_string()}])
        }
    };
    let payload =
        transporte.invocar(CONTENIDOS, &json!({"courseid": curso, "options": opciones}))?;
    let mut modulos: Vec<Value> = Vec::new();
    for seccion in lista_de_secciones(&payload)? {
        let Some(seccion) = seccion.as_object() else {
            continue;
        };
        let Some(Value::Array(crudos)) = seccion.get("modules") else {
            continue;
        };
        for modulo in crudos.iter().filter_map(Value::as_object) {
            modulos.push(normalizar_modulo(modulo, seccion, curso));
        }
    }
    Ok((payload, modulos))
}

/// `_mapping_items(payload, "sections", allow_list=True)`.
fn lista_de_secciones(payload: &Value) -> Result<&Vec<Value>, ServicioError> {
    let candidato = match payload {
        Value::Object(mapa) => mapa.get("sections"),
        Value::Array(_) => Some(payload),
        _ => None,
    };
    match candidato {
        Some(Value::Array(secciones)) => Ok(secciones),
        _ => Err(ServicioError::Dominio(
            "Moodle no devolvió una lista válida en sections.".to_owned(),
        )),
    }
}

/// `_normalise_module`: un módulo con su sección, su descripción y sus ficheros.
fn normalizar_modulo(
    modulo: &Map<String, Value>,
    seccion: &Map<String, Value>,
    curso: i64,
) -> Value {
    let ficheros = ficheros_de(modulo);
    let descargable = ficheros
        .iter()
        .any(|fichero| fichero.get("url").is_some_and(|url| verdadero(Some(url))));
    let truncados = modulo
        .get("contents")
        .and_then(Value::as_array)
        .is_some_and(|contenidos| contenidos.len() > MAX_ANIDADO);
    json!({
        "course_id": curso,
        "section_id": entero(seccion.get("id")),
        "section_number": entero(seccion.get("section")),
        "section_name": texto(seccion.get("name"), 500),
        "module_id": entero(modulo.get("id")),
        "instance_id": entero(modulo.get("instance")),
        "module_type": texto(modulo.get("modname"), 100),
        "name": texto(modulo.get("name"), 1_000),
        "description": texto(modulo.get("description"), MAX_TEXTO),
        "url": url_del_campus(modulo.get("url")),
        "visible": visible(modulo),
        "availability": texto(modulo.get("availabilityinfo"), 2_000),
        "files": ficheros,
        "files_truncated": truncados,
        "downloadable": descargable,
        "content_is_untrusted": true,
    })
}

/// `_module_files`: los ficheros del módulo, con su techo de anidamiento.
fn ficheros_de(modulo: &Map<String, Value>) -> Vec<Value> {
    let Some(Value::Array(contenidos)) = modulo.get("contents") else {
        return Vec::new();
    };
    contenidos
        .iter()
        .take(MAX_ANIDADO)
        .filter_map(Value::as_object)
        .map(normalizar_fichero)
        .collect()
}

/// `_normalise_file`: la metadata de un fichero, con su URL ya comprobada.
fn normalizar_fichero(fichero: &Map<String, Value>) -> Value {
    let crudo = fichero.get("fileurl").or_else(|| fichero.get("url"));
    let url = url_del_campus(crudo);
    json!({
        "type": texto(fichero.get("type"), 100),
        "file_name": texto_o(fichero.get("filename"), fichero.get("name"), 1_000),
        "file_path": texto(fichero.get("filepath"), 2_000),
        "mime_type": texto(fichero.get("mimetype"), 200),
        "file_size": entero(fichero.get("filesize")).max(0),
        "url": url,
        "url_was_rejected": verdadero(crudo) && url_del_campus(crudo).is_none(),
        "created_at": marca(fichero.get("timecreated")),
        "modified_at": marca(fichero.get("timemodified")),
        "is_external": verdadero(fichero.get("isexternalfile")),
        "content_is_untrusted": true,
    })
}

/// `_register_result_resources`: las URLs salen del JSON y en su sitio entra una referencia.
fn registrar_recursos(resultado: &mut Value, referencias: &Referencias, ahora: i64) {
    let Some(Value::Array(items)) = resultado.get_mut("items") else {
        return;
    };
    for item in items.iter_mut().filter_map(Value::as_object_mut) {
        let con_ficheros = matches!(item.get("files"), Some(Value::Array(_)));
        if !con_ficheros {
            registrar_recurso(item, referencias, ahora);
            continue;
        }
        let vacio = item
            .get("files")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
        if let Some(Value::Array(ficheros)) = item.get_mut("files") {
            for fichero in ficheros.iter_mut().filter_map(Value::as_object_mut) {
                registrar_recurso(fichero, referencias, ahora);
            }
        }
        if vacio && modulo_con_referencia(item) {
            registrar_recurso(item, referencias, ahora);
        }
    }
}

/// `_register_resource`: cambia `url` por `resource_token` y `source_url` en el mismo objeto.
fn registrar_recurso(item: &mut Map<String, Value>, referencias: &Referencias, ahora: i64) {
    // `shift_remove` y no `remove`: con `preserve_order`, `remove` mueve el último elemento al
    // hueco que deja y cambiaría el orden de las claves respecto al oráculo.
    let Some(url) = item.shift_remove("url") else {
        return;
    };
    let Some(url) = url
        .as_str()
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
    else {
        return;
    };
    let referencia = Referencia {
        url,
        filename: primero_verdadero(item, &["file_name", "name"])
            .map_or_else(|| "resource".to_owned(), |valor| cadena(Some(valor))),
        media_type: primero_verdadero(item, &["mime_type"])
            .map_or_else(String::new, |valor| cadena(Some(valor))),
        declared_size: item.get("file_size").and_then(Value::as_i64).unwrap_or(0),
    };
    item.insert(
        "resource_token".to_owned(),
        json!(referencias.emitir(&referencia, ahora)),
    );
    item.insert("source_url".to_owned(), json!(referencia.url));
}

fn modulo_con_referencia(item: &Map<String, Value>) -> bool {
    item.get("module_type")
        .and_then(Value::as_str)
        .is_some_and(|tipo| MODULOS_CON_REFERENCIA.contains(&tipo))
}

/// `_page_result`: la página de un listado con su paginación y sus avisos.
fn pagina(
    items: &[Value],
    offset: i64,
    limite: i64,
    total: i64,
    avisos: &[Value],
) -> Map<String, Value> {
    let devueltos = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let siguiente = offset.saturating_add(devueltos);
    let hay_mas = siguiente < total;
    let mut salida = Map::new();
    salida.insert("items".to_owned(), json!(items));
    salida.insert("offset".to_owned(), json!(offset));
    salida.insert("limit".to_owned(), json!(limite));
    salida.insert("returned".to_owned(), json!(devueltos));
    salida.insert("total_count".to_owned(), json!(total));
    salida.insert("has_more".to_owned(), json!(hay_mas));
    salida.insert(
        "next_offset".to_owned(),
        if hay_mas {
            json!(siguiente)
        } else {
            Value::Null
        },
    );
    salida.insert("server_side_pagination".to_owned(), json!(false));
    salida.insert("warnings".to_owned(), json!(avisos));
    salida.insert("content_is_untrusted".to_owned(), json!(true));
    salida
}

/// `_warnings` de `collaboration.py`: los avisos del payload, sin fallar si no son una lista.
fn avisos(payload: &Value) -> Vec<Value> {
    let Some(lista) = payload
        .as_object()
        .and_then(|mapa| mapa.get("warnings"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    lista
        .iter()
        .take(MAX_ANIDADO)
        .filter_map(Value::as_object)
        .map(|aviso| {
            json!({
                "code": texto_o(aviso.get("warningcode"), aviso.get("code"), 200),
                "message": texto(aviso.get("message"), 2_000),
                "content_is_untrusted": true,
            })
        })
        .collect()
}

/// `_normalise_status`: la forma del estado de una entrega, sin creerse nada de lo que llega.
fn normalizar_estado(tarea: i64, payload: &Value) -> Result<Value, ServicioError> {
    let Some(mapa) = payload.as_object() else {
        return Err(ServicioError::Dominio(
            "Moodle devolvió el estado con un formato inesperado.".to_owned(),
        ));
    };
    let intento = mapa.get("lastattempt").and_then(Value::as_object);
    let entrega = intento
        .and_then(|intento| {
            ["submission", "teamsubmission"]
                .iter()
                .find_map(|clave| intento.get(*clave).filter(|valor| valor.is_object()))
        })
        .cloned();
    let entrega_mapa = entrega.as_ref().and_then(Value::as_object);
    let avisos = avisos_de_tareas(payload).map_err(ServicioError::Dominio)?;
    let intento = intento.cloned().unwrap_or_default();
    let bloqueado = verdadero(intento.get("locked"));
    let feedback = mapa
        .get("feedback")
        .filter(|valor| valor.is_object())
        .map_or(Value::Null, sanear_remoto);
    Ok(json!({
        "assignment_id": tarea,
        "submission_status": entrega_mapa
            .and_then(|entrega| entrega.get("status"))
            .cloned()
            .unwrap_or(Value::Null),
        "attempt_number": entrega_mapa
            .and_then(|entrega| entrega.get("attemptnumber"))
            .cloned()
            .unwrap_or(Value::Null),
        "editable": verdadero(intento.get("canedit")) && !bloqueado,
        "can_submit": verdadero(intento.get("cansubmit")) && !bloqueado,
        "submissions_enabled": verdadero(intento.get("submissionsenabled")),
        "locked": bloqueado,
        "graded": verdadero(intento.get("graded")),
        "submission": entrega.as_ref().map_or(Value::Null, sanear_remoto),
        "feedback": feedback,
        "previous_attempts": sanear_remoto(&json!(
            mapa.get("previousattempts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        )),
        "warnings": avisos,
        "content_is_untrusted": true,
    }))
}

fn copiar(origen: &Map<String, Value>, clave: &str, destino: &mut Map<String, Value>) {
    if let Some(valor) = origen.get(clave) {
        destino.insert(clave.to_owned(), valor.clone());
    }
}

fn recortar(items: Vec<Value>, offset: i64, limite: i64) -> Vec<Value> {
    let desde = usize::try_from(offset).unwrap_or(usize::MAX);
    let cuantos = usize::try_from(limite).unwrap_or(0);
    items.into_iter().skip(desde).take(cuantos).collect()
}

/// `_positive_id`: el identificador tiene que ser positivo, con el texto del oráculo.
fn positivo(valor: i64, nombre: &str) -> Result<i64, ServicioError> {
    if valor <= 0 {
        return Err(ServicioError::Argumento(format!(
            "{nombre} debe ser un entero positivo"
        )));
    }
    Ok(valor)
}

/// `_pagination`: el desplazamiento no negativo y el tamaño de página acotado.
fn paginacion(offset: i64, limite: i64) -> Result<(i64, i64), ServicioError> {
    if offset < 0 {
        return Err(ServicioError::Argumento(
            "offset debe ser un entero no negativo".to_owned(),
        ));
    }
    if !(1..=MAX_PAGINA).contains(&limite) {
        return Err(ServicioError::Argumento(format!(
            "limit debe estar entre 1 y {MAX_PAGINA}"
        )));
    }
    Ok((offset, limite))
}

/// `_text`: el texto de un valor de Moodle, pasado por `html_to_text` y recortado.
fn texto(valor: Option<&Value>, limite: usize) -> String {
    match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texto)) => html_to_text(Some(texto), limite),
        Some(otro) => html_to_text(Some(&cadena(Some(otro))), limite),
    }
}

/// `_text(valor_a or valor_b)`: el segundo solo cuenta si el primero es falsy.
fn texto_o(primero: Option<&Value>, segundo: Option<&Value>, limite: usize) -> String {
    if verdadero(primero) {
        texto(primero, limite)
    } else {
        texto(segundo, limite)
    }
}

/// `str(valor)` de Python, sin pasar por el HTML: lo que el oráculo usa al firmar una referencia.
fn cadena(valor: Option<&Value>) -> String {
    match valor {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Bool(cierto)) => if *cierto { "True" } else { "False" }.to_owned(),
        Some(otro) => otro.to_string(),
    }
}

/// El primer valor de la lista de claves que Python tomaría por verdadero.
fn primero_verdadero<'a>(item: &'a Map<String, Value>, claves: &[&str]) -> Option<&'a Value> {
    claves
        .iter()
        .filter_map(|clave| item.get(*clave))
        .find(|valor| verdadero(Some(valor)))
}

/// `bool(valor)` de Python.
fn verdadero(valor: Option<&Value>) -> bool {
    match valor {
        None | Some(Value::Null) => false,
        Some(Value::Bool(cierto)) => *cierto,
        Some(Value::Number(numero)) => numero.as_f64().is_some_and(|numero| numero != 0.0),
        Some(Value::String(texto)) => !texto.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(mapa)) => !mapa.is_empty(),
    }
}

/// `_integer`: el entero de un valor, con `0` cuando no se puede convertir.
fn entero(valor: Option<&Value>) -> i64 {
    match valor {
        Some(Value::Bool(cierto)) => i64::from(*cierto),
        Some(Value::Number(numero)) => numero.as_i64().unwrap_or_else(|| {
            // `int()` de Python trunca hacia cero y no falla con un flotante.
            #[allow(clippy::cast_possible_truncation)]
            let truncado = numero.as_f64().unwrap_or(0.0).trunc() as i64;
            truncado
        }),
        Some(Value::String(texto)) => texto.trim().parse::<i64>().unwrap_or(0),
        None | Some(Value::Null | Value::Array(_) | Value::Object(_)) => 0,
    }
}

/// `_timestamp`: la marca de Madrid en ISO 8601, o nada si no hay fecha.
fn marca(valor: Option<&Value>) -> Value {
    let marca = entero(valor);
    if marca <= 0 {
        return Value::Null;
    }
    isoformat(marca).map_or(Value::Null, |texto| json!(texto))
}

/// `_safe_campus_url`: la URL, tal cual, si pasa la política de destinos del Campus.
fn url_del_campus(valor: Option<&Value>) -> Option<String> {
    let texto = valor?.as_str().filter(|texto| !texto.is_empty())?;
    let url = reqwest::Url::parse(texto).ok()?;
    DESTINOS.validar(&url).ok()?;
    Some(texto.to_owned())
}

/// `bool(module.get("uservisible", module.get("visible", True)))`.
///
/// La clave se busca primero: en Python, un `uservisible` explícito a `null` es `False` y no deja
/// paso al `visible` de al lado.
fn visible(modulo: &Map<String, Value>) -> bool {
    if let Some(valor) = modulo.get("uservisible") {
        return verdadero(Some(valor));
    }
    modulo
        .get("visible")
        .is_none_or(|valor| verdadero(Some(valor)))
}
