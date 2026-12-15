//! La búsqueda de texto del Campus: el motor puro y la lectura que lo alimenta.
//!
//! Port de `campus_usc_core.text_search` y de la herramienta `search_campus_content` del servidor
//! MCP. Son dos piezas y viven separadas a propósito:
//!
//! 1. [`motor`] recibe textos ya extraídos —lo que `core_course_get_contents` dijo de cada
//!    asignatura— y no sabe de transporte, ni de red, ni de MCP. Se prueba sin un solo fixture.
//! 2. [`buscar_contenido`] es la lectura: valida los argumentos, pide las asignaturas y sus
//!    contenidos al [`TransporteCampus`], deja que el motor busque y da forma a la respuesta con
//!    las mismas claves y en el mismo orden que el oráculo.
//!
//! Lo que se copia del oráculo y no se interpreta: la aritmética de la puntuación, el desempate
//! por nombre de curso y nombre de la entrada, la paginación sobre el total ya puntuado y los
//! topes de 5 páginas de 100 módulos por asignatura. Lo que no se toca: leer contenidos no abre
//! ninguna página, no marca nada como leído y no descarga un PDF.
//!
//! ## Por qué el motor está aquí y no en `campus-core`
//!
//! El sitio natural sería `campus-core::busqueda`, pero el `lib.rs` de ese crate todavía no declara
//! el módulo, y añadirlo es un cambio de un fichero que no se toca desde aquí. El motor es puro
//! igual —no menciona el transporte en ninguna línea— y, en cuanto exista la declaración, se mueve
//! sin tocar una sola expresión: solo cambian las rutas del `use`.

use campus_core::valores::{como_entero, o, python_str};
use reqwest::Url;
use serde_json::{Map, Value, json};

use crate::http::politica::PoliticaDestinos;
use crate::servicio::ServicioError;
use crate::{TransporteCampus, TransporteError};

/// La función de Moodle de la que sale todo el corpus. Es la única fuente que se declara.
pub const FUNCION_DE_CONTENIDOS: &str = "core_course_get_contents";

/// Los módulos que se piden por página. Es el tope de `list_course_contents`.
pub const PAGINA_DE_MODULOS: i64 = 100;

/// Las páginas que se leen de cada asignatura: 500 módulos, y lo que no cabe se declara.
pub const MAX_PAGINAS: i64 = 5;

/// Los resultados que devuelve la herramienta si no se pide otra cosa.
pub const RESULTADOS_POR_DEFECTO: i64 = 20;

/// El máximo de resultados que acepta una llamada.
pub const MAX_RESULTADOS: i64 = 50;

/// Las asignaturas que se miran si no se pide otra cosa.
pub const CURSOS_POR_DEFECTO: i64 = 10;

/// El máximo de asignaturas que acepta una llamada.
pub const MAX_CURSOS: i64 = 40;

/// El desplazamiento máximo que acepta una llamada.
pub const MAX_DESPLAZAMIENTO: i64 = 1_000;

/// El texto que acompaña a la respuesta: ni una página abierta, ni un PDF leído.
pub const PRACTICAS: &str = "solo lectura: no abre páginas, no marca nada como leído, no lee PDF";

/// El error que se apunta en `problemas` cuando una asignatura pedida no es de la cuenta.
pub const CURSO_AJENO: &str = "esa asignatura no está entre tus cursos";

/// Los módulos que se copian de cada actividad: el mismo techo que `MAX_NESTED_ITEMS`.
const MAX_FICHEROS: usize = 100;

/// `search_campus_content`: busca un texto en lo que el Campus ya dijo de cada asignatura.
///
/// Los argumentos se validan en el mismo orden y con los mismos textos que el oráculo, porque el
/// mensaje también es contrato. `ids_de_curso` en `None` significa «todas las asignaturas en
/// curso»; un identificador que no está entre ellas no es un error, es un aviso en `problemas`.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si la consulta está vacía, no tiene ninguna letra o número, el
/// tipo no se conoce o un tope se sale de rango; [`ServicioError::Transporte`] si no hay sesión
/// (sin sesión no hay resultado parcial, igual que en el oráculo) o si falla la lista de cursos;
/// [`ServicioError::Dominio`] si Moodle devuelve una forma que no se puede leer.
pub fn buscar_contenido(
    transporte: &dyn TransporteCampus,
    consulta: &str,
    ids_de_curso: Option<&[i64]>,
    tipo: Option<&str>,
    limite: i64,
    offset: i64,
    max_cursos: i64,
) -> Result<Value, ServicioError> {
    if consulta.trim().is_empty() {
        return Err(ServicioError::Argumento(
            "Escribe qué buscar: por ejemplo «sockets»".to_owned(),
        ));
    }
    let limite = acotado(limite, 1, MAX_RESULTADOS, "limit")?;
    let max_cursos = acotado(max_cursos, 1, MAX_CURSOS, "max_courses")?;
    let offset = acotado(offset, 0, MAX_DESPLAZAMIENTO, "offset")?;
    let buscado = motor::normalizar_tipo(tipo).map_err(ServicioError::Argumento)?;
    let palabras = motor::palabras_de_consulta(consulta);
    if palabras.is_empty() {
        return Err(ServicioError::Argumento(
            "La búsqueda necesita al menos una letra o un número".to_owned(),
        ));
    }

    let cursos = crate::servicio::listar_cursos(transporte, false)?;
    let (elegidos, recortadas, ausentes) = cursos_elegidos(&cursos, ids_de_curso, max_cursos);
    let mut problemas: Vec<Value> = ausentes
        .iter()
        .map(|curso_id| json!({"curso_id": curso_id, "error": CURSO_AJENO}))
        .collect();
    let mut entradas: Vec<motor::Entrada> = Vec::new();
    let mut incompleto = false;
    for curso in &elegidos {
        let curso_id = curso.get("id").and_then(Value::as_i64).unwrap_or_default();
        match modulos_del_curso(transporte, curso_id) {
            Ok((items, parcial)) => {
                incompleto = incompleto || parcial;
                entradas.extend(motor::entradas_de(&Value::Object(curso.clone()), &items));
            }
            // Un fallo del Campus se apunta y la búsqueda sigue con las demás asignaturas; sin
            // sesión o con una forma que no se puede leer, no hay resultado parcial y sube.
            Err(Fallo::Apunta(error)) => {
                problemas.push(json!({"curso_id": curso_id, "error": error.mensaje()}));
            }
            Err(Fallo::Sube(error)) => return Err(error),
        }
    }

    let (aciertos, total) = motor::buscar(
        &entradas,
        consulta,
        buscado.as_deref(),
        usize::try_from(limite).unwrap_or_default(),
        usize::try_from(offset).unwrap_or_default(),
    );
    let mostrados = i64::try_from(aciertos.len()).unwrap_or_default();
    let siguiente = offset + mostrados;
    let truncado = incompleto || siguiente < i64::try_from(total).unwrap_or(i64::MAX);
    let resultados: Vec<Value> = aciertos
        .iter()
        .map(|acierto| acierto_a_json(&entradas[acierto.indice], acierto, &palabras))
        .collect();

    let parcial = !problemas.is_empty() || incompleto;
    let mut salida = Map::new();
    salida.insert("consulta".to_owned(), json!(consulta));
    salida.insert("resultados".to_owned(), Value::Array(resultados));
    salida.insert("total".to_owned(), json!(total));
    salida.insert("mostrados".to_owned(), json!(mostrados));
    salida.insert(
        "siguiente_offset".to_owned(),
        if siguiente < i64::try_from(total).unwrap_or(i64::MAX) {
            json!(siguiente)
        } else {
            Value::Null
        },
    );
    salida.insert("truncado".to_owned(), json!(truncado));
    salida.insert(
        "asignaturas".to_owned(),
        json!(i64::try_from(elegidos.len()).unwrap_or_default()),
    );
    salida.insert("asignaturas_recortadas".to_owned(), json!(recortadas));
    salida.insert("problemas".to_owned(), Value::Array(problemas));
    salida.insert(
        "limites".to_owned(),
        json!({
            "resultados": limite,
            "asignaturas": max_cursos,
            "modulos_por_asignatura": PAGINA_DE_MODULOS * MAX_PAGINAS,
        }),
    );
    salida.insert("fuentes".to_owned(), json!([FUNCION_DE_CONTENIDOS]));
    salida.insert("parcial".to_owned(), json!(parcial));
    salida.insert("practicas".to_owned(), json!(PRACTICAS));
    salida.insert("content_is_untrusted".to_owned(), json!(true));
    Ok(Value::Object(salida))
}

/// `_bounded`: un entero dentro de lo que la herramienta promete, o un error que se lee.
fn acotado(valor: i64, bajo: i64, alto: i64, nombre: &str) -> Result<i64, ServicioError> {
    if valor < bajo || valor > alto {
        return Err(ServicioError::Argumento(format!(
            "{nombre} debe estar entre {bajo} y {alto}"
        )));
    }
    Ok(valor)
}

/// `_wanted_courses`: las asignaturas que se miran, si hubo que recortar y cuáles faltan.
fn cursos_elegidos(
    cursos: &[Map<String, Value>],
    ids: Option<&[i64]>,
    max_cursos: i64,
) -> (Vec<Map<String, Value>>, bool, Vec<i64>) {
    let queridos = ids.unwrap_or(&[]);
    let mut elegidos: Vec<Map<String, Value>> = cursos
        .iter()
        .filter(|curso| {
            queridos.is_empty()
                || curso
                    .get("id")
                    .and_then(Value::as_i64)
                    .is_some_and(|id| queridos.contains(&id))
        })
        .cloned()
        .collect();
    elegidos.sort_by_key(|curso| {
        motor::plegar(&motor::titulo_de_curso(
            curso.get("full_name").and_then(Value::as_str),
        ))
    });
    let mut ausentes: Vec<i64> = queridos
        .iter()
        .copied()
        .filter(|id| {
            !elegidos
                .iter()
                .any(|curso| curso.get("id").and_then(Value::as_i64) == Some(*id))
        })
        .collect();
    ausentes.sort_unstable();
    ausentes.dedup();
    let tope = usize::try_from(max_cursos).unwrap_or_default();
    let recortadas = elegidos.len() > tope;
    elegidos.truncate(tope);
    (elegidos, recortadas, ausentes)
}

/// Qué hace la búsqueda con un fallo al leer una asignatura.
///
/// La distinción es la del oráculo, no una comodidad: `CampusError` y `ValueError` se apuntan en
/// `problemas` y la búsqueda sigue, mientras que quedarse sin sesión o recibir una forma que no se
/// puede leer no dejan resultado parcial y el error sube tal cual.
#[derive(Debug)]
enum Fallo {
    /// Se apunta en `problemas` y se sigue con las demás asignaturas.
    Apunta(ServicioError),
    /// Sube sin resultado parcial.
    Sube(ServicioError),
}

/// `_course_items`: los módulos de una asignatura página a página, y si el Campus dio solo una parte.
///
/// La paginación la hace el oráculo en memoria —Moodle devuelve la asignatura entera y se corta
/// aquí—, así que se piden cinco páginas de cien módulos y, si al acabar quedan más, se dice.
fn modulos_del_curso(
    transporte: &dyn TransporteCampus,
    curso: i64,
) -> Result<(Vec<Value>, bool), Fallo> {
    let mut items: Vec<Value> = Vec::new();
    let mut offset = 0i64;
    for _ in 0..MAX_PAGINAS {
        let payload = match transporte.invocar(
            FUNCION_DE_CONTENIDOS,
            &json!({"courseid": curso, "options": []}),
        ) {
            Ok(payload) => payload,
            Err(TransporteError::SinSesion) => {
                return Err(Fallo::Sube(ServicioError::Transporte(
                    TransporteError::SinSesion,
                )));
            }
            Err(error) => return Err(Fallo::Apunta(ServicioError::Transporte(error))),
        };
        let secciones = match secciones_de(&payload) {
            Ok(secciones) => secciones,
            Err(error) => return Err(Fallo::Sube(error)),
        };
        let pagina = pagina_de_contenidos(&secciones, curso, offset, PAGINA_DE_MODULOS);
        let vacia = pagina.items.is_empty();
        items.extend(pagina.items);
        if !pagina.has_more || vacia {
            return Ok((items, false));
        }
        offset = pagina.next_offset.unwrap_or(offset);
    }
    Ok((items, true))
}

/// Una página de `list_course_contents`, con lo que el oráculo pone en `_page_result`.
#[derive(Debug, Clone, PartialEq)]
struct Pagina {
    /// Los módulos de esta página.
    items: Vec<Value>,
    /// Si queda alguno detrás.
    has_more: bool,
    /// Dónde empieza la página siguiente, cuando la hay.
    next_offset: Option<i64>,
}

fn pagina_de_contenidos(secciones: &[Value], curso: i64, offset: i64, limite: i64) -> Pagina {
    let modulos = modulos_de(secciones, curso);
    let total = i64::try_from(modulos.len()).unwrap_or(i64::MAX);
    let desde = usize::try_from(offset)
        .unwrap_or_default()
        .min(modulos.len());
    let hasta = usize::try_from(offset.saturating_add(limite))
        .unwrap_or(usize::MAX)
        .min(modulos.len());
    let items = modulos[desde..hasta].to_vec();
    let devueltos = i64::try_from(items.len()).unwrap_or_default();
    let has_more = offset.saturating_add(devueltos) < total;
    Pagina {
        items,
        has_more,
        next_offset: has_more.then_some(offset.saturating_add(devueltos)),
    }
}

/// `_mapping_items(payload, "sections", allow_list=True)`: las secciones del payload, o el error
/// del oráculo cuando la forma no es la que Moodle promete.
fn secciones_de(payload: &Value) -> Result<Vec<Value>, ServicioError> {
    let crudas = match payload {
        Value::Array(items) => Value::Array(items.clone()),
        Value::Object(mapa) => mapa.get("sections").cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let Value::Array(items) = crudas else {
        return Err(ServicioError::Dominio(
            "Moodle no devolvió una lista válida en sections.".to_owned(),
        ));
    };
    Ok(items
        .into_iter()
        .filter(serde_json::Value::is_object)
        .collect())
}

/// `_course_modules`: los módulos de todas las secciones, en el orden en que llegan.
fn modulos_de(secciones: &[Value], curso: i64) -> Vec<Value> {
    let mut modulos: Vec<Value> = Vec::new();
    for seccion in secciones {
        let Some(seccion) = seccion.as_object() else {
            continue;
        };
        let Some(Value::Array(crudos)) = seccion.get("modules") else {
            continue;
        };
        for modulo in crudos {
            if let Some(modulo) = modulo.as_object() {
                modulos.push(modulo_buscable(modulo, seccion, curso));
            }
        }
    }
    modulos
}

/// `_normalise_module`: un módulo de Moodle con los nombres que come el motor.
///
/// Solo se copian los campos que la búsqueda lee (`name`, `section_name`, `module_type`,
/// `module_id`, `section_id`, `description` y los nombres de fichero): el listado completo, con
/// cuotas y marcas de descarga, es otra lectura. El texto pasa por `html_to_text`, así que un
/// nombre con etiquetas llega en plano.
fn modulo_buscable(modulo: &Map<String, Value>, seccion: &Map<String, Value>, curso: i64) -> Value {
    let tipo = texto(modulo.get("modname"), 100);
    let ficheros = ficheros_de(modulo);
    // `_register_result_resources` del oráculo quita la URL del módulo cuando no trae ficheros y
    // es de los tipos que se abren por dentro; su enlace se reconstruye con el id y el tipo.
    let url = if ficheros.is_empty() && abre_por_dentro(&tipo) {
        None
    } else {
        url_del_campus(modulo.get("url"))
    };
    json!({
        "course_id": curso,
        "section_id": entero(seccion.get("id")),
        "section_number": entero(seccion.get("section")),
        "section_name": texto(seccion.get("name"), 500),
        "module_id": entero(modulo.get("id")),
        "instance_id": entero(modulo.get("instance")),
        "module_type": tipo,
        "name": texto(modulo.get("name"), 1_000),
        "description": texto(modulo.get("description"), 12_000),
        "url": match url {
            Some(url) => json!(url),
            None => Value::Null,
        },
        "files": ficheros,
        "content_is_untrusted": true,
    })
}

/// Los módulos que Moodle abre dentro del propio Campus y que, sin ficheros, pierden su URL.
fn abre_por_dentro(tipo: &str) -> bool {
    matches!(tipo, "book" | "folder" | "page" | "resource" | "url")
}

/// `_module_files`: los nombres de los ficheros de un módulo, con su techo.
fn ficheros_de(modulo: &Map<String, Value>) -> Vec<Value> {
    let Some(Value::Array(contenidos)) = modulo.get("contents") else {
        return Vec::new();
    };
    contenidos
        .iter()
        .take(MAX_FICHEROS)
        .filter_map(Value::as_object)
        .map(|contenido| {
            json!({
                "file_name": texto(o(contenido.get("filename"), contenido.get("name")), 1_000),
            })
        })
        .collect()
}

/// `_text`: el texto plano de un campo de Moodle, con su recorte.
fn texto(valor: Option<&Value>, limite: usize) -> String {
    campus_core::html::html_to_text(Some(&python_str(valor)), limite)
}

/// `_integer`: un entero de Moodle, o `0` cuando el campo no es un número.
fn entero(valor: Option<&Value>) -> i64 {
    como_entero(valor).unwrap_or_default()
}

/// `_safe_campus_url`: la URL del módulo, y solo si pasa la política de destinos del Campus.
///
/// La política es la del transporte (`https` y solo `cv.usc.es`, sin credenciales embebidas, sin
/// puertos raros y sin parámetros de secreto en la consulta) y es algo más estricta que el
/// `validate_usc_url` del oráculo: además rechaza `checksum`, `signature` y `api_key`. Un enlace
/// que no la pasa se descarta aquí y el módulo se queda con el que se construye con su id.
fn url_del_campus(valor: Option<&Value>) -> Option<String> {
    let Some(Value::String(texto)) = valor else {
        return None;
    };
    if texto.is_empty() {
        return None;
    }
    let url = Url::parse(texto).ok()?;
    PoliticaDestinos::campus_usc().validar(&url).ok()?;
    Some(texto.clone())
}

/// `_hit_payload`: un resultado con las claves y el orden del oráculo.
fn acierto_a_json(
    entrada: &motor::Entrada,
    acierto: &motor::Acierto,
    palabras: &[String],
) -> Value {
    let respaldo = motor::url_del_curso(&entrada.curso);
    let enlace = entrada.url.trim();
    let url = if motor::es_url_del_campus(enlace) {
        enlace.to_owned()
    } else {
        respaldo
    };
    let tipo = if entrada.etiqueta_de_tipo.is_empty() {
        motor::etiqueta_de_tipo(&entrada.tipo_de_modulo, None)
    } else {
        entrada.etiqueta_de_tipo.clone()
    };
    json!({
        "curso": motor::titulo_de_curso(entrada.curso.get("full_name").and_then(Value::as_str)),
        "curso_id": como_entero(entrada.curso.get("id")).unwrap_or_default(),
        "tipo": tipo,
        "nombre": entrada.nombre,
        "seccion": entrada.seccion,
        "module_id": match entrada.module_id {
            Some(id) => json!(id),
            None => Value::Null,
        },
        "url": url,
        "fragmento": motor::fragmento(entrada, palabras),
        "coincidencias": acierto.coincidencias,
        "puntuacion": acierto.puntuacion,
        "content_is_untrusted": true,
    })
}

/// El motor puro de la búsqueda: port de `campus_usc_core.text_search`.
///
/// Recibe textos ya extraídos y devuelve entradas y aciertos; no hay aquí una sola línea que hable
/// con el Campus, con el disco o con el reloj, así que se prueba sin fixtures y sin transporte.
pub mod motor {
    use campus_core::html::html_to_text;
    use campus_core::valores::{colapsar_espacios, como_entero, o, python_str, truthy};
    use serde_json::Value;

    /// La dirección del Campus: la única que se enseña y la única que se abre.
    pub const URL_DEL_CAMPUS: &str = "https://cv.usc.es";

    /// Los otros nombres con los que el Campus se sirve a sí mismo, sin TLS.
    const OTROS_NOMBRES_DEL_CAMPUS: [&str; 1] = ["http://cv.usc.es/"];

    /// Los resultados que devuelve la búsqueda si no se le dice otra cosa.
    pub const RESULTADOS_POR_DEFECTO: usize = 20;

    /// El máximo de resultados del motor, que es el de la línea de órdenes del oráculo.
    pub const MAX_RESULTADOS: usize = 200;

    /// El máximo de asignaturas del motor, que es el de la línea de órdenes del oráculo.
    pub const MAX_CURSOS: usize = 40;

    /// Las celdas del fragmento que se enseña de una coincidencia.
    pub const CELDAS_DEL_FRAGMENTO: usize = 160;

    /// El recorte por defecto de un nombre o una descripción en una sola línea.
    pub const LIMITE_DE_LINEA: usize = 160;

    /// De qué clase es una entrada del corpus.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Clase {
        /// Una sección de la asignatura.
        Seccion,
        /// Una actividad que no es un material.
        Actividad,
        /// Un material: un módulo que se abre por dentro o un fichero suyo.
        Material,
    }

    impl Clase {
        /// El nombre que usa el oráculo para la clase, que también se compara en los filtros.
        #[must_use]
        pub fn como_texto(self) -> &'static str {
            match self {
                Self::Seccion => "seccion",
                Self::Actividad => "actividad",
                Self::Material => "material",
            }
        }
    }

    /// Una cosa que se puede encontrar: una sección, una actividad o un fichero.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Entrada {
        /// El curso normalizado al que pertenece, con `id`, `full_name` y `url`.
        pub curso: Value,
        /// Si es una sección, una actividad o un material.
        pub clase: Clase,
        /// El nombre que se enseña.
        pub nombre: String,
        /// La sección en la que está.
        pub seccion: String,
        /// El tipo de módulo de Moodle (`resource`, `forum`, `seccion`…).
        pub tipo_de_modulo: String,
        /// Cómo se llama ese tipo para una persona (`ficheiro`, `foro`…).
        pub etiqueta_de_tipo: String,
        /// El id de la actividad, si Moodle lo dio.
        pub module_id: Option<i64>,
        /// El enlace del Campus que se enseña.
        pub url: String,
        /// La descripción que escribió el profesorado, en texto plano.
        pub descripcion: String,
        /// La actividad a la que pertenece un fichero.
        pub contexto: String,
        /// El nombre del fichero, cuando la entrada es un fichero.
        pub fichero: String,
        /// El texto del documento, solo cuando la superficie lo leyó.
        pub texto: String,
        /// Si el documento era más largo que el límite de lectura.
        pub texto_recortado: bool,
    }

    /// Un resultado: qué entrada encaja, cuánto y por qué campos.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Acierto {
        /// La posición de la entrada en la lista que se le pasó a [`buscar`].
        pub indice: usize,
        /// La puntuación, que es lo que ordena los resultados.
        pub puntuacion: i64,
        /// Los campos por los que coincidió, en el orden del oráculo.
        pub coincidencias: Vec<String>,
    }

    /// `fold`: sin tildes y sin mayúsculas, para comparar «Práctica», «practica» y «PRÁCTICA».
    ///
    /// Es la misma operación que [`campus_core::decimal::clave`] —NFKD, sin diacríticos y con
    /// *case folding* completo—, más el colapso de espacios que aquí no cambia nada: todo nombre y
    /// toda descripción entran por [`una_linea`], que ya los deja en una sola línea de espacios
    /// simples. Se reutiliza en vez de duplicar la normalización Unicode, y no se añade ninguna
    /// dependencia.
    #[must_use]
    pub fn plegar(valor: &str) -> String {
        campus_core::decimal::clave(valor)
    }

    /// `course_title`: el nombre del curso sin los corchetes que añade Moodle: «Redes».
    #[must_use]
    pub fn titulo_de_curso(nombre: Option<&str>) -> String {
        let texto = nombre.unwrap_or_default();
        let mut salida = String::with_capacity(texto.len());
        let mut resto = texto;
        while let Some(posicion) = resto.find('[') {
            salida.push_str(&resto[..posicion]);
            if let Some(largo) = corchete_de_curso(&resto[posicion..]) {
                // Los espacios de antes del corchete se van con él.
                let recorte = salida.trim_end().len();
                salida.truncate(recorte);
                resto = &resto[posicion + largo..];
            } else {
                salida.push('[');
                resto = &resto[posicion + 1..];
            }
        }
        salida.push_str(resto);
        salida.trim().to_owned()
    }

    /// El largo del corchete de curso académico que empieza en `texto`, si empieza uno.
    fn corchete_de_curso(texto: &str) -> Option<usize> {
        let bytes = texto.as_bytes();
        if bytes.first() != Some(&b'[') {
            return None;
        }
        let resto = &bytes[1..];
        let largo = if matches!(resto.first(), Some(b'G' | b'g')) {
            // «G4012224», con tres caracteres más y una letra opcional.
            let mut usado = 1;
            if !son(resto, usado, 4, u8::is_ascii_digit) {
                return None;
            }
            usado += 4;
            if !son(resto, usado, 3, u8::is_ascii_alphanumeric) {
                return None;
            }
            usado += 3;
            if resto.get(usado).is_some_and(u8::is_ascii_alphabetic) {
                usado += 1;
            }
            usado
        } else {
            // «2026/2027».
            if !son(resto, 0, 4, u8::is_ascii_digit) || resto.get(4) != Some(&b'/') {
                return None;
            }
            if !son(resto, 5, 4, u8::is_ascii_digit) {
                return None;
            }
            9
        };
        (resto.get(largo) == Some(&b']')).then_some(largo + 2)
    }

    fn son(bytes: &[u8], desde: usize, cuantos: usize, condicion: fn(&u8) -> bool) -> bool {
        bytes
            .get(desde..desde + cuantos)
            .is_some_and(|trozo| trozo.iter().all(condicion))
    }

    /// `one_line`: un nombre o una descripción en una sola línea, sin controles y sin HTML.
    #[must_use]
    pub fn una_linea(valor: Option<&Value>, limite: usize) -> String {
        una_linea_de_texto(&python_str(valor), limite)
    }

    /// [`una_linea`] sobre un texto ya convertido.
    #[must_use]
    pub fn una_linea_de_texto(texto: &str, limite: usize) -> String {
        let limpio = quitar_controles(texto);
        let plano = html_to_text(Some(&limpio), limite);
        colapsar_espacios(&quitar_controles(&plano))
    }

    /// Los controles C0 (salvo tabulador y salto de línea), DEL y C1: ni ESC ni OSC.
    fn quitar_controles(texto: &str) -> String {
        texto
            .chars()
            .filter(|caracter| {
                !matches!(
                    u32::from(*caracter),
                    0x00..=0x08 | 0x0b..=0x1f | 0x7f..=0x9f
                )
            })
            .collect()
    }

    /// `is_campus_url`: un enlace del Campus, y solo del Campus.
    #[must_use]
    pub fn es_url_del_campus(valor: &str) -> bool {
        let del_campus = format!("{URL_DEL_CAMPUS}/");
        valor.starts_with(&del_campus)
            || OTROS_NOMBRES_DEL_CAMPUS
                .iter()
                .any(|nombre| valor.starts_with(nombre))
    }

    /// `positive_int`: un id de Moodle como número positivo, o `None` si no lo es.
    #[must_use]
    pub fn entero_positivo(valor: Option<&Value>) -> Option<i64> {
        let valor = valor.filter(|valor| truthy(Some(valor)))?;
        let numero = match valor {
            // `int(True)` es 1 en Python, y el `or` de arriba ya dejó fuera el falso.
            Value::Bool(_) => return Some(1),
            otro => como_entero(Some(otro))?,
        };
        (numero > 0).then_some(numero)
    }

    /// `course_url`: la página del curso, o el Campus a secas cuando no hay identificador.
    #[must_use]
    pub fn url_del_curso(curso: &Value) -> String {
        let respaldo = match entero_positivo(curso.get("id")) {
            Some(id) => format!("{URL_DEL_CAMPUS}/course/view.php?id={id}"),
            None => URL_DEL_CAMPUS.to_owned(),
        };
        let url = una_linea(curso.get("url"), 2_048);
        if es_url_del_campus(&url) {
            url
        } else {
            respaldo
        }
    }

    /// `safe_campus_url`: el enlace dado si es del Campus; si no, el del curso.
    #[must_use]
    pub fn url_del_enlace(curso: &Value, dado: Option<&Value>) -> String {
        let url = una_linea(dado, 2_048);
        if es_url_del_campus(&url) {
            url
        } else {
            url_del_curso(curso)
        }
    }

    /// `activity_url`: el enlace de la actividad, con su id y su tipo de Moodle.
    #[must_use]
    pub fn url_de_actividad(curso: &Value, item: &Value) -> String {
        let tipo = una_linea(item.get("module_type"), 100);
        let modulo = entero_positivo(o(item.get("module_id"), item.get("id")));
        match modulo {
            Some(id) if es_tipo_para_url(&tipo) => {
                format!("{URL_DEL_CAMPUS}/mod/{tipo}/view.php?id={id}")
            }
            _ => url_del_curso(curso),
        }
    }

    /// `re.fullmatch(r"[a-z0-9_]+", tipo)`: el tipo sirve para componer una ruta.
    fn es_tipo_para_url(tipo: &str) -> bool {
        !tipo.is_empty()
            && tipo.chars().all(|caracter| {
                caracter.is_ascii_lowercase() || caracter.is_ascii_digit() || caracter == '_'
            })
    }

    /// `type_label`: cómo se llama ese tipo de actividad para una persona.
    #[must_use]
    pub fn etiqueta_de_tipo(tipo: &str, dada: Option<&Value>) -> String {
        let texto = una_linea(dada, LIMITE_DE_LINEA);
        if !texto.is_empty() {
            return texto;
        }
        match etiqueta_de_modulo(tipo) {
            Some(etiqueta) => etiqueta.to_owned(),
            None if tipo.is_empty() => "elemento".to_owned(),
            None => tipo.to_owned(),
        }
    }

    /// Las etiquetas del oráculo: castellano, gallego y el nombre de Moodle.
    fn etiqueta_de_modulo(tipo: &str) -> Option<&'static str> {
        Some(match tipo {
            "assign" => "tarea",
            "book" => "libro",
            "chat" => "chat",
            "choice" => "consulta",
            "data" => "base de datos",
            "feedback" | "survey" => "encuesta",
            "folder" => "cartafol",
            "forum" => "foro",
            "glossary" => "glosario",
            "h5pactivity" => "h5p",
            "label" => "etiqueta",
            "lesson" => "lección",
            "lti" => "ferramenta",
            "page" => "página",
            "quiz" => "cuestionario",
            "resource" => "ficheiro",
            "scorm" => "scorm",
            "url" => "enlace",
            "wiki" => "wiki",
            "workshop" => "taller",
            _ => return None,
        })
    }

    /// `normalise_kind`: el tipo pedido como palabra llana o como nombre de módulo de Moodle.
    ///
    /// # Errors
    ///
    /// Devuelve el mensaje del oráculo cuando el tipo no existe: es un error que se le enseña a la
    /// persona, con las palabras que sí entiende.
    pub fn normalizar_tipo(valor: Option<&str>) -> Result<Option<String>, String> {
        let Some(valor) = valor else {
            return Ok(None);
        };
        let plegado = plegar(valor);
        let plegado = plegado.trim();
        if plegado.is_empty() {
            return Ok(None);
        }
        if let Some(tipo) = tipo_llano(plegado) {
            return Ok(Some(tipo.to_owned()));
        }
        if es_tipo_de_modulo(plegado) {
            return Ok(Some(plegado.to_owned()));
        }
        Err(format!(
            "No conozco el tipo «{valor}». Prueba material, actividad, foro, tarea, cuestionario, \
             seccion o el nombre de una actividad de Moodle (resource, folder…)."
        ))
    }

    /// `TYPE_WORDS`: las palabras llanas para el tipo.
    fn tipo_llano(palabra: &str) -> Option<&'static str> {
        Some(match palabra {
            "archivo" | "archivos" | "documento" | "documentos" | "ficheiro" | "ficheiros"
            | "file" | "files" | "material" | "materiales" => "material",
            "actividad" | "actividades" | "activity" | "activities" => "actividad",
            "seccion" | "seccions" | "secciones" | "section" | "sections" | "tema" | "temas" => {
                "seccion"
            }
            "foro" | "foros" | "forum" | "forums" => "foro",
            "cuestionario" | "cuestionarios" | "quiz" | "quizzes" => "cuestionario",
            "assign" | "entrega" | "entregas" | "tarea" | "tareas" => "tarea",
            _ => return None,
        })
    }

    /// `MODULE_TYPES`: los tipos de actividad que conoce Moodle.
    pub fn es_tipo_de_modulo(tipo: &str) -> bool {
        matches!(
            tipo,
            "assign"
                | "book"
                | "chat"
                | "choice"
                | "data"
                | "feedback"
                | "folder"
                | "forum"
                | "glossary"
                | "h5pactivity"
                | "label"
                | "lesson"
                | "lti"
                | "page"
                | "quiz"
                | "resource"
                | "scorm"
                | "survey"
                | "url"
                | "wiki"
                | "workshop"
        )
    }

    /// `MATERIAL_MODULES`: los módulos que se leen dentro del Campus.
    #[must_use]
    pub fn es_material(tipo: &str) -> bool {
        matches!(
            tipo,
            "book" | "folder" | "h5pactivity" | "lti" | "page" | "resource" | "scorm" | "url"
        )
    }

    /// `entries_for`: las entradas buscables de un curso, ya con sus secciones y sus ficheros.
    ///
    /// `items` son los módulos de `core_course_get_contents`, con los nombres que les pone el
    /// oráculo (`name`, `section_name`, `module_type`, `module_id`, `description`, `files`).
    #[must_use]
    pub fn entradas_de(curso: &Value, items: &[Value]) -> Vec<Entrada> {
        let mut entradas: Vec<Entrada> = Vec::new();
        let mut secciones: Vec<String> = Vec::new();
        for item in items {
            let Some(mapa) = item.as_object() else {
                continue;
            };
            let nombre = {
                let texto = una_linea(mapa.get("name"), LIMITE_DE_LINEA);
                if texto.is_empty() {
                    "(sen nome)".to_owned()
                } else {
                    texto
                }
            };
            let seccion = una_linea(mapa.get("section_name"), LIMITE_DE_LINEA);
            let tipo_de_modulo = una_linea(o(mapa.get("module_type"), mapa.get("type")), 100);
            let module_id = entero_positivo(o(mapa.get("module_id"), mapa.get("id")));
            let crudo = o(mapa.get("activity_url"), mapa.get("url"));
            let url = match crudo {
                Some(valor) if truthy(Some(valor)) => url_del_enlace(curso, Some(valor)),
                _ => url_de_actividad(curso, item),
            };
            if !seccion.is_empty() && !secciones.contains(&plegar(&seccion)) {
                secciones.push(plegar(&seccion));
                entradas.push(Entrada {
                    curso: curso.clone(),
                    clase: Clase::Seccion,
                    nombre: seccion.clone(),
                    seccion: seccion.clone(),
                    tipo_de_modulo: "seccion".to_owned(),
                    etiqueta_de_tipo: "sección".to_owned(),
                    module_id: entero_positivo(mapa.get("section_id")),
                    url: url_del_curso(curso),
                    descripcion: String::new(),
                    contexto: String::new(),
                    fichero: String::new(),
                    texto: String::new(),
                    texto_recortado: false,
                });
            }
            let clase = if es_material(&tipo_de_modulo) {
                Clase::Material
            } else {
                Clase::Actividad
            };
            entradas.push(Entrada {
                curso: curso.clone(),
                clase,
                nombre: nombre.clone(),
                seccion: seccion.clone(),
                tipo_de_modulo: tipo_de_modulo.clone(),
                etiqueta_de_tipo: etiqueta_de_tipo(&tipo_de_modulo, mapa.get("module_type_label")),
                module_id,
                url: url.clone(),
                descripcion: una_linea(mapa.get("description"), LIMITE_DE_LINEA),
                contexto: String::new(),
                fichero: String::new(),
                texto: String::new(),
                texto_recortado: false,
            });
            let Some(Value::Array(ficheros)) = mapa.get("files") else {
                continue;
            };
            for fichero in ficheros {
                let Some(fichero) = fichero.as_object() else {
                    continue;
                };
                let nombre_del_fichero = una_linea(
                    o(fichero.get("file_name"), fichero.get("name")),
                    LIMITE_DE_LINEA,
                );
                // La actividad de arriba ya lleva ese nombre: no se repite.
                if nombre_del_fichero.is_empty()
                    || plegar(&nombre).contains(plegar(&nombre_del_fichero).as_str())
                {
                    continue;
                }
                entradas.push(Entrada {
                    curso: curso.clone(),
                    clase: Clase::Material,
                    nombre: nombre_del_fichero.clone(),
                    seccion: seccion.clone(),
                    tipo_de_modulo: tipo_de_modulo.clone(),
                    etiqueta_de_tipo: "material".to_owned(),
                    module_id,
                    url: url.clone(),
                    descripcion: String::new(),
                    contexto: nombre.clone(),
                    fichero: nombre_del_fichero,
                    texto: String::new(),
                    texto_recortado: false,
                });
            }
        }
        entradas
    }

    /// `query_words`: las palabras de la consulta, ya plegadas: lo que se busca de verdad.
    #[must_use]
    pub fn palabras_de_consulta(consulta: &str) -> Vec<String> {
        let plegado = plegar(consulta);
        let mut palabras: Vec<String> = Vec::new();
        let mut actual = String::new();
        for caracter in plegado.chars() {
            if caracter.is_ascii_alphanumeric() {
                actual.push(caracter);
            } else if !actual.is_empty() {
                palabras.push(std::mem::take(&mut actual));
            }
        }
        if !actual.is_empty() {
            palabras.push(actual);
        }
        palabras
    }

    /// `matches_kind`: si una entrada es del tipo pedido (`None` es «de todo»).
    #[must_use]
    pub fn coincide_con_tipo(entrada: &Entrada, buscado: Option<&str>) -> bool {
        let Some(buscado) = buscado else {
            return true;
        };
        match buscado {
            "material" => entrada.clase == Clase::Material || es_material(&entrada.tipo_de_modulo),
            "actividad" => entrada.clase == Clase::Actividad,
            "seccion" => entrada.clase == Clase::Seccion,
            "foro" => entrada.tipo_de_modulo == "forum",
            "cuestionario" => entrada.tipo_de_modulo == "quiz",
            "tarea" => entrada.tipo_de_modulo == "assign",
            otro => entrada.tipo_de_modulo == otro || entrada.clase.como_texto() == otro,
        }
    }

    /// Los campos plegados de una entrada, y el pajar donde se buscan las palabras.
    struct Plegada {
        nombre: String,
        descripcion: String,
        seccion: String,
        fichero: String,
        contexto: String,
        texto: String,
        pajar: String,
    }

    fn plegar_entrada(entrada: &Entrada) -> Plegada {
        let nombre = plegar(&entrada.nombre);
        let descripcion = plegar(&entrada.descripcion);
        let seccion = plegar(&entrada.seccion);
        let fichero = plegar(&entrada.fichero);
        let contexto = plegar(&entrada.contexto);
        let texto = plegar(&entrada.texto);
        let pajar = [&nombre, &descripcion, &seccion, &fichero, &contexto, &texto]
            .into_iter()
            .filter(|parte| !parte.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        Plegada {
            nombre,
            descripcion,
            seccion,
            fichero,
            contexto,
            texto,
            pajar,
        }
    }

    /// `_score`: la puntuación de una entrada y los campos por los que coincidió.
    ///
    /// La aritmética es la del oráculo y no se redondea: nombre exacto 120, empieza por la
    /// consulta 70, la contiene 50, todas las palabras 30 y cada palabra suelta 8; sección 18,
    /// fichero 14, descripción 12, módulo 4 y texto del documento 22. Una entrada que coincide
    /// sin sumar nada vale 1.
    fn puntuar(plegada: &Plegada, palabras: &[String], frase: &str) -> (i64, Vec<String>) {
        let mut puntuacion = 0i64;
        let mut encontrados: Vec<String> = Vec::new();
        let en_nombre = palabras
            .iter()
            .filter(|palabra| plegada.nombre.contains(palabra.as_str()))
            .count();
        if plegada.nombre == frase {
            puntuacion += 120;
            encontrados.push("nombre".to_owned());
        } else if plegada.nombre.starts_with(frase) {
            puntuacion += 70;
            encontrados.push("nombre".to_owned());
        } else if plegada.nombre.contains(frase) {
            puntuacion += 50;
            encontrados.push("nombre".to_owned());
        } else if en_nombre == palabras.len() {
            puntuacion += 30;
            encontrados.push("nombre".to_owned());
        } else if en_nombre > 0 {
            puntuacion += 8 * i64::try_from(en_nombre).unwrap_or_default();
            encontrados.push("nombre".to_owned());
        }
        if plegada.seccion.contains(frase) {
            puntuacion += 18;
            encontrados.push("seccion".to_owned());
        }
        let en_descripcion = plegada.descripcion.contains(frase);
        if en_descripcion {
            puntuacion += 12;
            encontrados.push("descripcion".to_owned());
        }
        if plegada.fichero.contains(frase) {
            puntuacion += 14;
            encontrados.push("fichero".to_owned());
        }
        if plegada.contexto.contains(frase) {
            puntuacion += 4;
            encontrados.push("modulo".to_owned());
        }
        if plegada.texto.contains(frase) {
            puntuacion += 22;
            encontrados.push("texto".to_owned());
        }
        let palabras_en_descripcion = palabras
            .iter()
            .filter(|palabra| plegada.descripcion.contains(palabra.as_str()))
            .count();
        if palabras_en_descripcion > 0 && !en_descripcion {
            puntuacion += 2 * i64::try_from(palabras_en_descripcion).unwrap_or_default();
            encontrados.push("descripcion".to_owned());
        }
        (if puntuacion == 0 { 1 } else { puntuacion }, encontrados)
    }

    /// `_window`: un trozo del texto alrededor de la primera palabra de la consulta.
    fn ventana(texto: &str, palabras: &[String], celdas: usize) -> String {
        let trozos: Vec<&str> = texto.split_whitespace().collect();
        if trozos.is_empty() {
            return String::new();
        }
        let posicion = trozos
            .iter()
            .position(|trozo| {
                let plegado = plegar(trozo);
                palabras
                    .iter()
                    .any(|palabra| plegado.contains(palabra.as_str()))
            })
            .unwrap_or(0);
        let inicio = posicion.saturating_sub(5);
        let fin = (posicion + 16).min(trozos.len());
        let mut trozo = trozos[inicio..fin].join(" ");
        if inicio > 0 {
            trozo = format!("…{trozo}");
        }
        if fin < trozos.len() {
            trozo.push('…');
        }
        if trozo.chars().count() <= celdas {
            return trozo;
        }
        let recorte: String = trozo
            .chars()
            .take(celdas.saturating_sub(1).max(1))
            .collect();
        format!("{}…", recorte.trim_end())
    }

    /// `snippet`: el fragmento que se enseña de una entrada, donde coincidió o su descripción.
    #[must_use]
    pub fn fragmento(entrada: &Entrada, palabras: &[String]) -> String {
        for texto in [
            &entrada.texto,
            &entrada.descripcion,
            &entrada.fichero,
            &entrada.nombre,
        ] {
            if !texto.is_empty()
                && palabras
                    .iter()
                    .any(|palabra| plegar(texto).contains(palabra.as_str()))
            {
                return ventana(texto, palabras, CELDAS_DEL_FRAGMENTO);
            }
        }
        let fuente = if entrada.descripcion.is_empty() {
            &entrada.nombre
        } else {
            &entrada.descripcion
        };
        una_linea_de_texto(fuente, CELDAS_DEL_FRAGMENTO)
    }

    /// `search`: los resultados de una consulta, ordenados, y cuántos hay en total.
    ///
    /// El orden depende solo de la puntuación, del nombre del curso, del nombre de la entrada y
    /// del id de la actividad, así que paginar con `offset` no vuelve a puntuar desde cero y dos
    /// llamadas seguidas no bailan.
    #[must_use]
    pub fn buscar(
        entradas: &[Entrada],
        consulta: &str,
        tipo: Option<&str>,
        limite: usize,
        offset: usize,
    ) -> (Vec<Acierto>, usize) {
        let palabras = palabras_de_consulta(consulta);
        if palabras.is_empty() {
            return (Vec::new(), 0);
        }
        let frase = palabras.join(" ");
        let mut candidatos: Vec<(Acierto, String, String, i64)> = Vec::new();
        for (indice, entrada) in entradas.iter().enumerate() {
            if !coincide_con_tipo(entrada, tipo) {
                continue;
            }
            let plegada = plegar_entrada(entrada);
            if !palabras
                .iter()
                .all(|palabra| plegada.pajar.contains(palabra.as_str()))
            {
                continue;
            }
            let (puntuacion, coincidencias) = puntuar(&plegada, &palabras, &frase);
            candidatos.push((
                Acierto {
                    indice,
                    puntuacion,
                    coincidencias,
                },
                plegar(&titulo_de_curso(
                    entrada.curso.get("full_name").and_then(Value::as_str),
                )),
                plegada.nombre,
                entrada.module_id.unwrap_or_default(),
            ));
        }
        candidatos.sort_by(|izquierda, derecha| {
            derecha
                .0
                .puntuacion
                .cmp(&izquierda.0.puntuacion)
                .then_with(|| izquierda.1.cmp(&derecha.1))
                .then_with(|| izquierda.2.cmp(&derecha.2))
                .then_with(|| izquierda.3.cmp(&derecha.3))
        });
        let total = candidatos.len();
        let elegidos = candidatos
            .into_iter()
            .skip(offset)
            .take(limite)
            .map(|candidato| candidato.0)
            .collect();
        (elegidos, total)
    }

    /// `readable_document`: si el documento es de un tipo que se puede leer como texto.
    #[must_use]
    pub fn documento_legible(nombre: &str, tipo_mime: &str) -> bool {
        let sufijo = sufijo_de(nombre.trim_end_matches('/'));
        if SUFIJOS_DE_TEXTO.contains(&sufijo.as_str()) {
            return true;
        }
        let tipo = tipo_mime.to_lowercase();
        let tipo = tipo.split(';').next().unwrap_or_default();
        tipo == "application/pdf"
            || tipo.starts_with("text/")
            || matches!(
                tipo,
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                    | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                    | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            )
    }

    /// Los sufijos que se pueden leer como texto, en minúsculas.
    const SUFIJOS_DE_TEXTO: [&str; 16] = [
        ".csv", ".docx", ".htm", ".html", ".json", ".md", ".pdf", ".pptx", ".py", ".r", ".rst",
        ".tex", ".txt", ".xlsx", ".xml", ".yaml",
    ];

    /// `PurePosixPath(nombre).suffix`: lo que hay detrás del último punto del último tramo.
    fn sufijo_de(nombre: &str) -> String {
        let ultimo = nombre.rsplit('/').next().unwrap_or_default().to_lowercase();
        match ultimo.rfind('.') {
            // Un fichero que empieza por punto no tiene sufijo: `.bashrc` son todo nombre.
            Some(0) | None => String::new(),
            Some(posicion) => ultimo[posicion..].to_owned(),
        }
    }
}
