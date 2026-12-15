//! Las seis lecturas P1 de mensajería y foros: los mensajes de la cuenta, las conversaciones, los
//! foros, sus discusiones, los avisos de los foros de novedades y la búsqueda de destinatarios.
//!
//! Port de `campus_usc_core.collaboration` (mensajes, conversaciones, foros y discusiones),
//! `UscService.list_announcements` con `RestMoodleGateway.announcements`, y
//! `UscService.search_message_contacts` con `RestMoodleGateway.search_message_contacts`. Cada
//! función pública es una herramienta del oráculo, con sus argumentos, sus límites, sus textos de
//! error y su JSON en el mismo orden de claves.
//!
//! ## Por qué estas lecturas no pasan por `call_student_read`
//!
//! La lectura genérica del oráculo devuelve `{function, category, result}` con el payload saneado
//! tal cual. Estas seis no: el oráculo las normaliza a mano —mensaje a mensaje, foro a foro— porque
//! el payload de Moodle esconde los campos útiles en tres o cuatro nombres distintos y porque
//! `list_messages` necesita una segunda consulta para saber qué mensajes están sin leer. Se baja
//! al transporte con [`TransporteCampus::invocar`] y se construye el JSON aquí, igual que hace el
//! oráculo con `invoke`.
//!
//! Nada de esto escribe. El oráculo no marca leídos los mensajes: `list_messages` pregunta dos
//! veces (`read=2` y luego `read=0`) en vez de tocar `core_message_mark_message_read`, y
//! `search_message_contacts` devuelve IDs sin enviar nada.
//!
//! ## Lo que queda pendiente, y por qué
//!
//! `list_forums` tiene en el oráculo una segunda rama para la sesión HTTP/AJAX: en vez de pedir
//! `mod_forum_get_forums_by_courses` lee `core_courseformat_get_state` y devuelve foros sin
//! `forum_id`, solo con el CMID (`session_forums` de `campus_usc_core.session_course_state`). Esa
//! rama no se porta aquí: vive en el módulo de estado de curso de la sesión, que es otro encargo, y
//! el piloto P1 corre sobre el webservice REST (`docs/PARITY-LEDGER.md`). Esta función usa siempre
//! el camino REST. En cambio `list_announcements` y `search_message_contacts` sí distinguen el
//! motor, porque el oráculo cambia de comportamiento en ambos sentidos: los avisos fallan cerrados
//! sin token REST y los contactos usan otra función en sesión.
//!
//! ## Una diferencia de representación, no de comportamiento
//!
//! Cuando un campo que el oráculo pasa por `str()` es un objeto o una lista, el oráculo lo rinde
//! como `repr` de Python (`{'a': 1}`) y aquí se rinde como JSON (`{"a":1}`). Solo se alcanza con
//! payloads que Moodle no manda —los nombres, los textos y los tipos de un foro son cadenas—, y
//! queda anotado aquí en vez de esconderse.

use std::collections::BTreeMap;

use campus_core::html::{LIMITE_POR_DEFECTO, html_to_text};
use campus_core::madrid::isoformat;
use serde_json::{Map, Value, json};

use crate::servicio::ServicioError;
use crate::{MetodoAcceso, TransporteCampus, TransporteError};

/// `MAX_PAGE_SIZE`: el techo de una página de mensajes, foros o discusiones.
const MAX_PAGINA: i64 = 100;
/// `MAX_COURSE_IDS`: el techo de cursos que se pueden pedir de una vez.
const MAX_CURSOS: usize = 100;
/// `MAX_NESTED_ITEMS`: el techo de miembros y avisos anidados.
const MAX_ANIDADOS: usize = 100;
/// `MAX_TEXT_LENGTH`: el recorte de un texto largo de Moodle.
const MAX_TEXTO: usize = 12_000;
/// Los segundos de un día, para el corte por antigüedad de los avisos.
const SEGUNDOS_DIA: i64 = 86_400;

/// Los términos con los que el oráculo reconoce un foro de novedades (`_ANNOUNCEMENT_TERMS`).
const TERMINOS_DE_AVISOS: [&str; 7] = [
    "announcement",
    "anuncio",
    "aviso",
    "news",
    "noticia",
    "nova",
    "novedad",
];

/// El único host del Campus que admite `validate_usc_url(..., campus=True)`.
const HOST_DEL_CAMPUS: &str = "cv.usc.es";

/// Las claves de consulta que el oráculo no admite en una URL del Campus.
const CLAVES_SECRETAS_DE_URL: [&str; 8] = [
    "access_token",
    "apikey",
    "auth",
    "key",
    "password",
    "sesskey",
    "token",
    "wstoken",
];

fn identidad(transporte: &dyn TransporteCampus) -> Result<i64, ServicioError> {
    let identidad = transporte.identidad()?;
    if identidad.user_id <= 0 {
        return Err(ServicioError::Dominio(
            "Moodle no devolvió una identidad válida.".to_owned(),
        ));
    }
    Ok(identidad.user_id)
}

fn argumento(mensaje: &str) -> ServicioError {
    ServicioError::Argumento(mensaje.to_owned())
}

/// `_pagination`: el desplazamiento no negativo y el límite entre 1 y 100.
fn paginacion(offset: i64, limite: i64) -> Result<(i64, i64), ServicioError> {
    if offset < 0 {
        return Err(argumento("offset debe ser un entero no negativo"));
    }
    if !(1..=MAX_PAGINA).contains(&limite) {
        return Err(argumento(&format!(
            "limit debe estar entre 1 y {MAX_PAGINA}"
        )));
    }
    Ok((offset, limite))
}

/// `bool(valor)` de Python: lo vacío y el cero son falsos, y `"false"` no.
fn es_verdadero(valor: &Value) -> bool {
    match valor {
        Value::Null => false,
        Value::Bool(valor) => *valor,
        Value::Number(numero) => numero.as_f64().is_some_and(|numero| numero != 0.0),
        Value::String(texto) => !texto.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(mapa) => !mapa.is_empty(),
    }
}

/// `str(valor)` de Python para lo que Moodle manda de verdad: textos, números y booleanos.
fn texto(valor: &Value) -> String {
    match valor {
        Value::String(texto) => texto.clone(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(numero) => numero.to_string(),
        Value::Null => String::new(),
        otro => otro.to_string(),
    }
}

/// `int(valor)` de Python, con el `0` del oráculo cuando no se puede leer.
fn entero(valor: Option<&Value>) -> i64 {
    match valor {
        None | Some(Value::Null | Value::Array(_) | Value::Object(_)) => 0,
        Some(Value::Bool(valor)) => i64::from(*valor),
        Some(Value::Number(numero)) => numero.as_i64().unwrap_or_else(|| entero_de_decimal(numero)),
        Some(Value::String(texto)) => entero_de_texto(texto),
    }
}

fn entero_de_texto(texto: &str) -> i64 {
    let limpio = texto.trim();
    let (negativo, resto) = match limpio.strip_prefix('-') {
        Some(resto) => (true, resto),
        None => (false, limpio.strip_prefix('+').unwrap_or(limpio)),
    };
    if resto.is_empty()
        || !resto
            .chars()
            .all(|caracter| caracter.is_ascii_digit() || caracter == '_')
    {
        return 0;
    }
    // Python admite guiones bajos entre dígitos como separador: `int("1_0")` es 10.
    let digitos: String = resto.chars().filter(|caracter| *caracter != '_').collect();
    let valor = digitos.parse::<i64>().unwrap_or_default();
    if negativo {
        valor.checked_neg().unwrap_or_default()
    } else {
        valor
    }
}

/// `int()` de un número con decimales: se trunca hacia cero, como Python.
#[allow(clippy::cast_possible_truncation)]
fn entero_de_decimal(numero: &serde_json::Number) -> i64 {
    numero.as_f64().map_or(0, |decimal| decimal.trunc() as i64)
}

/// `int(x or 0)`: el valor si es verdadero y cero si no, que es lo que hace `forum.get("course",
/// forum.get("courseid", 0)) or 0` —el valor por defecto solo entra cuando la clave no está—.
fn entero_verdadero(valor: Option<&Value>) -> i64 {
    match valor {
        Some(valor) if es_verdadero(valor) => entero(Some(valor)),
        _ => 0,
    }
}

/// El primer valor verdadero de las claves dadas: el `a or b or c` del oráculo.
fn primero_verdadero<'a>(mapa: &'a Map<String, Value>, claves: &[&str]) -> Option<&'a Value> {
    claves
        .iter()
        .find_map(|clave| mapa.get(*clave).filter(|valor| es_verdadero(valor)))
}

/// `_text(valor, limit=limite)`: nada si es nulo, y si no el texto plano de Moodle.
fn html_o_vacio(valor: Option<&Value>, limite: usize) -> String {
    match valor.filter(|valor| !valor.is_null()) {
        Some(valor) => {
            let crudo = texto(valor);
            html_to_text(Some(&crudo), limite)
        }
        None => String::new(),
    }
}

/// `_timestamp` de la colaboración: una marca de Moodle en hora de Madrid, o `null`.
fn marca(valor: Option<&Value>) -> Value {
    let segundos = entero(valor);
    if segundos <= 0 {
        return Value::Null;
    }
    isoformat(segundos).map_or(Value::Null, |texto| json!(texto))
}

/// `_safe_campus_url`: la URL tal cual si el Campus la admite, y `null` si no.
///
/// Es `validate_usc_url(valor, campus=True)`, que **devuelve la cadena sin tocarla**: lo único que
/// hace es comprobar esquema, host, credenciales embebidas, puerto y parámetros de credencial. Se
/// reimplementa aquí, y no se reutiliza [`crate::http::politica::PoliticaDestinos`], porque aquella
/// política es configurable a propósito —las pruebas apuntan a `127.0.0.1`— y su lista de
/// parámetros secretos es más ancha que la del oráculo.
fn url_de_campus(valor: Option<&Value>) -> Value {
    let Some(Value::String(url)) = valor else {
        return Value::Null;
    };
    if url.is_empty() || !url_es_del_campus(url) {
        return Value::Null;
    }
    json!(url)
}

fn url_es_del_campus(url: &str) -> bool {
    let Ok(analizada) = reqwest::Url::parse(url) else {
        return false;
    };
    let host = analizada.host_str().unwrap_or_default().to_lowercase();
    let host = host.trim_end_matches('.');
    let host_admitido = host == HOST_DEL_CAMPUS || host.ends_with(&format!(".{HOST_DEL_CAMPUS}"));
    let sin_credenciales = analizada.username().is_empty() && analizada.password().is_none();
    // `port()` devuelve `None` cuando el puerto es el del esquema, así que `:443` también pasa.
    let puerto_admitido = analizada.port().is_none_or(|puerto| puerto == 443);
    let sin_parametros_secretos = !analizada
        .query_pairs()
        .any(|(clave, _)| CLAVES_SECRETAS_DE_URL.contains(&clave.to_lowercase().as_str()));
    analizada.scheme() == "https"
        && host_admitido
        && sin_credenciales
        && puerto_admitido
        && sin_parametros_secretos
}

/// `_warnings`: los avisos de Moodle, recortados y marcados.
fn avisos(payload: &Value) -> Vec<Value> {
    let Some(Value::Array(lista)) = payload.as_object().and_then(|mapa| mapa.get("warnings"))
    else {
        return Vec::new();
    };
    lista
        .iter()
        .take(MAX_ANIDADOS)
        .filter_map(Value::as_object)
        .map(|aviso| {
            json!({
                "code": html_o_vacio(
                    primero_verdadero(aviso, &["warningcode", "code"]),
                    200,
                ),
                "message": html_o_vacio(aviso.get("message"), 2_000),
                "content_is_untrusted": true,
            })
        })
        .collect()
}

/// `_page_result`: la página con la forma que el oráculo devuelve siempre.
fn pagina_normalizada(
    items: Vec<Value>,
    offset: i64,
    limite: i64,
    total: Option<i64>,
    avisos: Vec<Value>,
    servidor: bool,
) -> Value {
    let devueltos = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let hay_mas = total.map_or(devueltos == limite, |total| offset + devueltos < total);
    let siguiente = if hay_mas {
        json!(offset + devueltos)
    } else {
        Value::Null
    };
    let mut salida = Map::new();
    salida.insert("items".to_owned(), Value::Array(items));
    salida.insert("offset".to_owned(), json!(offset));
    salida.insert("limit".to_owned(), json!(limite));
    salida.insert("returned".to_owned(), json!(devueltos));
    salida.insert("total_count".to_owned(), json!(total));
    salida.insert("has_more".to_owned(), json!(hay_mas));
    salida.insert("next_offset".to_owned(), siguiente);
    salida.insert("server_side_pagination".to_owned(), json!(servidor));
    salida.insert("warnings".to_owned(), Value::Array(avisos));
    salida.insert("content_is_untrusted".to_owned(), json!(true));
    Value::Object(salida)
}

/// `_mapping_items`: los objetos de una lista de Moodle, con el mensaje del oráculo si no lo es.
fn lista_con_clave(
    payload: &Value,
    clave: &str,
    permitir_lista: bool,
) -> Result<Vec<Map<String, Value>>, ServicioError> {
    let candidato: Option<Value> = match payload {
        Value::Array(items) if permitir_lista => Some(Value::Array(items.clone())),
        Value::Object(mapa) => Some(mapa.get(clave).cloned().unwrap_or(Value::Null)),
        _ => None,
    };
    let Some(Value::Array(items)) = candidato else {
        return Err(ServicioError::Dominio(format!(
            "Moodle no devolvió una lista válida en {clave}."
        )));
    };
    Ok(items
        .into_iter()
        .filter_map(|item| match item {
            Value::Object(mapa) => Some(mapa),
            _ => None,
        })
        .collect())
}

/// `_extract_list`: como [`lista_con_clave`], pero con el otro mensaje del oráculo.
fn extraer_lista(
    payload: &Value,
    claves: &[&str],
) -> Result<Vec<Map<String, Value>>, ServicioError> {
    let valor = match payload {
        Value::Object(mapa) => claves
            .iter()
            .find_map(|clave| match mapa.get(*clave) {
                Some(Value::Array(items)) => Some(Value::Array(items.clone())),
                _ => None,
            })
            .unwrap_or_else(|| payload.clone()),
        otro => otro.clone(),
    };
    let Value::Array(items) = valor else {
        return Err(ServicioError::Dominio(
            "Moodle devolvió una lista con un formato inesperado.".to_owned(),
        ));
    };
    Ok(items
        .into_iter()
        .filter_map(|item| match item {
            Value::Object(mapa) => Some(mapa),
            _ => None,
        })
        .collect())
}

/// `_normalise_message`: un mensaje de Moodle con los nombres del oráculo.
fn normalizar_mensaje(mensaje: &Map<String, Value>) -> Value {
    json!({
        "message_id": entero(primero_verdadero(mensaje, &["id", "messageid"])),
        "conversation_id": entero(primero_verdadero(
            mensaje,
            &["conversationid", "conversation_id"],
        )),
        "user_id_from": entero(primero_verdadero(mensaje, &["useridfrom", "userfrom"])),
        "user_id_to": entero(primero_verdadero(mensaje, &["useridto", "userto"])),
        "text": html_o_vacio(
            primero_verdadero(mensaje, &["text", "fullmessage", "smallmessage", "message"]),
            MAX_TEXTO,
        ),
        "created_at": marca(primero_verdadero(mensaje, &["timecreated", "created"])),
        "is_read": primero_verdadero(mensaje, &["isread", "read"]).is_some_and(es_verdadero),
        "content_is_untrusted": true,
    })
}

/// `_normalise_member`: un participante visible de una conversación.
fn normalizar_miembro(miembro: &Map<String, Value>) -> Value {
    json!({
        "user_id": entero(primero_verdadero(miembro, &["id", "userid"])),
        "full_name": html_o_vacio(primero_verdadero(miembro, &["fullname", "name"]), 500),
        "profile_url": url_de_campus(primero_verdadero(
            miembro,
            &["profileurl", "profileimageurl", "profileimageurlsmall"],
        )),
        "content_is_untrusted": true,
    })
}

/// `_normalise_forum`: un foro visible.
fn normalizar_foro(foro: &Map<String, Value>) -> Value {
    json!({
        "forum_id": entero(foro.get("id")),
        "course_id": entero(primero_verdadero(foro, &["course", "courseid"])),
        "course_module_id": entero(foro.get("cmid")),
        // El valor por defecto de `get(..., True)` solo entra si la clave no está: con `null`
        // delante, el oráculo devuelve `false`.
        "instance_id_available": foro
            .get("instance_id_available")
            .is_none_or(es_verdadero),
        "id_is_course_module": foro.get("id_is_course_module").is_some_and(es_verdadero),
        "type": html_o_vacio(foro.get("type"), 100),
        "name": html_o_vacio(foro.get("name"), 500),
        "intro": html_o_vacio(foro.get("intro"), MAX_TEXTO),
        "can_create_discussions": foro.get("cancreatediscussions").is_some_and(es_verdadero),
        "content_is_untrusted": true,
    })
}

/// `_normalise_discussion`: una discusión de foro, con su autor y sus recuentos.
fn normalizar_discusion(discusion: &Map<String, Value>) -> Value {
    let autor = primero_verdadero(discusion, &["user", "author"]);
    let nombre_del_autor = match autor {
        Some(Value::Object(mapa)) => mapa.get("fullname"),
        otro => otro,
    };
    json!({
        "discussion_id": entero(primero_verdadero(
            discusion,
            &["discussion", "discussionid", "id"],
        )),
        "forum_id": entero(primero_verdadero(discusion, &["forum", "forumid"])),
        "course_id": entero(primero_verdadero(discusion, &["course", "courseid"])),
        "title": html_o_vacio(primero_verdadero(discusion, &["name", "subject"]), 1_000),
        "message": html_o_vacio(discusion.get("message"), MAX_TEXTO),
        "author": html_o_vacio(
            match primero_verdadero(discusion, &["userfullname"]) {
                Some(nombre) => Some(nombre),
                None => nombre_del_autor,
            },
            500,
        ),
        "author_user_id": entero(discusion.get("userid")),
        "created_at": marca(discusion.get("created")),
        "modified_at": marca(primero_verdadero(discusion, &["timemodified", "modified"])),
        "reply_count": entero(discusion.get("numreplies")),
        "unread_count": entero(discusion.get("numunread")),
        "is_pinned": discusion.get("pinned").is_some_and(es_verdadero),
        "is_locked": discusion.get("locked").is_some_and(es_verdadero),
        "url": url_de_campus(primero_verdadero(discusion, &["discussionurl", "url"])),
        "content_is_untrusted": true,
    })
}

/// La segunda consulta de `list_messages`: qué IDs de la página están sin leer.
///
/// Se pide con los mismos filtros que la primera —dirección y tipo—, con `read: 0` y las primeras
/// cincuenta de la página, porque el oráculo no marca leídos los mensajes para averiguarlo.
fn ids_sin_leer(
    transporte: &dyn TransporteCampus,
    user_id: i64,
    direccion: &str,
    tipo: &str,
    mas_recientes: bool,
) -> Result<Vec<i64>, ServicioError> {
    let payload = transporte.invocar(
        "core_message_get_messages",
        &json!({
            "useridto": if direccion == "received" { user_id } else { 0 },
            "useridfrom": if direccion == "sent" { user_id } else { 0 },
            "type": tipo,
            "read": 0,
            "newestfirst": mas_recientes,
            "limitfrom": 0,
            "limitnum": 50,
        }),
    )?;
    Ok(lista_con_clave(&payload, "messages", false)?
        .iter()
        .map(|mensaje| entero(primero_verdadero(mensaje, &["id", "messageid"])))
        .collect())
}

/// `list_messages`: el flujo de mensajes de la cuenta, sin marcar nada como leído.
///
/// Moodle 4 guarda el estado de lectura aparte y deja `timeread` vacío, así que la única respuesta
/// fiable es el propio filtro: o se pregunta por una página ya filtrada —y entonces `is_read` es el
/// filtro—, o se pregunta aparte por los no leídos de la página. Es exactamente lo que hace el
/// oráculo, y por eso hay casos con dos consultas.
///
/// # Errors
///
/// [`ServicioError::Argumento`] con el texto del oráculo si la dirección, el tipo, el estado o la
/// paginación no valen, y [`ServicioError::Dominio`] si Moodle no devuelve `messages` como lista.
pub fn mensajes(
    transporte: &dyn TransporteCampus,
    direccion: &str,
    tipo: &str,
    estado: &str,
    offset: i64,
    limite: i64,
    mas_recientes: bool,
) -> Result<Value, ServicioError> {
    let user_id = identidad(transporte)?;
    let (offset, limite) = paginacion(offset, limite)?;
    if !matches!(direccion, "received" | "sent") {
        return Err(argumento("direction debe ser received o sent"));
    }
    if !matches!(tipo, "conversations" | "notifications" | "both") {
        return Err(argumento(
            "message_type debe ser conversations, notifications o both",
        ));
    }
    let leido = match estado {
        "unread" => 0,
        "read" => 1,
        "all" => 2,
        _ => return Err(argumento("read_status debe ser unread, read o all")),
    };
    let useridto = if direccion == "received" { user_id } else { 0 };
    let useridfrom = if direccion == "sent" { user_id } else { 0 };
    let payload = transporte.invocar(
        "core_message_get_messages",
        &json!({
            "useridto": useridto,
            "useridfrom": useridfrom,
            "type": tipo,
            "read": leido,
            "newestfirst": mas_recientes,
            "limitfrom": offset,
            "limitnum": limite,
        }),
    )?;
    let crudos = lista_con_clave(&payload, "messages", false)?;
    let tope = usize::try_from(limite).unwrap_or(usize::MAX);
    let mut normalizados: Vec<Value> = crudos.iter().take(tope).map(normalizar_mensaje).collect();
    if estado == "read" || estado == "unread" {
        let conocido = estado == "read";
        for mensaje in &mut normalizados {
            if let Value::Object(mapa) = mensaje {
                mapa.insert("is_read".to_owned(), json!(conocido));
            }
        }
    } else if !normalizados.is_empty() {
        let sin_leer = ids_sin_leer(transporte, user_id, direccion, tipo, mas_recientes)?;
        for mensaje in &mut normalizados {
            let id = entero(mensaje.get("message_id"));
            if let Value::Object(mapa) = mensaje {
                mapa.insert("is_read".to_owned(), json!(!sin_leer.contains(&id)));
            }
        }
    }
    Ok(pagina_normalizada(
        normalizados,
        offset,
        limite,
        None,
        avisos(&payload),
        true,
    ))
}

/// `list_conversation_messages`: los mensajes y los miembros visibles de una conversación.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si el identificador no es positivo, la paginación no vale o
/// `time_from` es negativo, y [`ServicioError::Dominio`] si el payload no tiene la forma esperada.
pub fn mensajes_de_conversacion(
    transporte: &dyn TransporteCampus,
    conversacion: i64,
    offset: i64,
    limite: i64,
    mas_recientes: bool,
    desde: i64,
) -> Result<Value, ServicioError> {
    let user_id = identidad(transporte)?;
    if conversacion <= 0 {
        return Err(argumento("conversation_id debe ser un entero positivo"));
    }
    let (offset, limite) = paginacion(offset, limite)?;
    if desde < 0 {
        return Err(argumento("time_from debe ser un timestamp no negativo"));
    }
    let payload = transporte.invocar(
        "core_message_get_conversation_messages",
        &json!({
            "currentuserid": user_id,
            "convid": conversacion,
            "limitfrom": offset,
            "limitnum": limite,
            "newest": mas_recientes,
            "timefrom": desde,
        }),
    )?;
    let crudos = lista_con_clave(&payload, "messages", false)?;
    let miembros_crudos = payload
        .as_object()
        .and_then(|mapa| mapa.get("members"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let miembros: Vec<Value> = miembros_crudos
        .as_array()
        .map(|items| {
            items
                .iter()
                .take(MAX_ANIDADOS)
                .filter_map(Value::as_object)
                .map(normalizar_miembro)
                .collect()
        })
        .unwrap_or_default();
    let tope = usize::try_from(limite).unwrap_or(usize::MAX);
    let mut resultado = pagina_normalizada(
        crudos.iter().take(tope).map(normalizar_mensaje).collect(),
        offset,
        limite,
        None,
        avisos(&payload),
        true,
    );
    if let Value::Object(mapa) = &mut resultado {
        mapa.insert("members".to_owned(), Value::Array(miembros));
        mapa.insert(
            "members_truncated".to_owned(),
            json!(longitud(&miembros_crudos) > MAX_ANIDADOS),
        );
    }
    Ok(resultado)
}

/// `len()` de Python sobre un valor JSON.
fn longitud(valor: &Value) -> usize {
    match valor {
        Value::Array(items) => items.len(),
        Value::Object(mapa) => mapa.len(),
        Value::String(texto) => texto.chars().count(),
        Value::Null | Value::Bool(_) | Value::Number(_) => 0,
    }
}

/// `list_forums`: los foros visibles, opcionalmente restringidos a unas materias.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si la paginación no vale, hay más de 100 cursos o alguno no es
/// positivo, y [`ServicioError::Dominio`] si Moodle no devuelve `forums` como lista.
pub fn foros(
    transporte: &dyn TransporteCampus,
    cursos: Option<&[i64]>,
    offset: i64,
    limite: i64,
) -> Result<Value, ServicioError> {
    let (offset, limite) = paginacion(offset, limite)?;
    let lista = cursos.unwrap_or_default();
    if lista.len() > MAX_CURSOS {
        return Err(argumento(&format!(
            "course_ids no puede superar {MAX_CURSOS} elementos"
        )));
    }
    let mut ids: Vec<i64> = Vec::new();
    for curso in lista {
        if *curso <= 0 {
            return Err(argumento("course_id debe ser un entero positivo"));
        }
        if !ids.contains(curso) {
            ids.push(*curso);
        }
    }
    let payload = transporte.invocar(
        "mod_forum_get_forums_by_courses",
        &json!({ "courseids": ids }),
    )?;
    let crudos = lista_con_clave(&payload, "forums", true)?;
    let total = i64::try_from(crudos.len()).unwrap_or(i64::MAX);
    let desde = usize::try_from(offset).unwrap_or(usize::MAX);
    let tope = usize::try_from(limite).unwrap_or(usize::MAX);
    let items: Vec<Value> = crudos
        .iter()
        .skip(desde)
        .take(tope)
        .map(normalizar_foro)
        .collect();
    Ok(pagina_normalizada(
        items,
        offset,
        limite,
        Some(total),
        avisos(&payload),
        false,
    ))
}

/// `list_forum_discussions`: las discusiones de un foro con la paginación nativa de Moodle.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si el foro no es positivo, la página o el grupo son negativos o
/// `per_page` sale de 1..100, y [`ServicioError::Dominio`] si el payload no trae `discussions`.
pub fn discusiones(
    transporte: &dyn TransporteCampus,
    foro: i64,
    pagina: i64,
    por_pagina: i64,
    orden: i64,
    grupo: i64,
) -> Result<Value, ServicioError> {
    if foro <= 0 {
        return Err(argumento("forum_id debe ser un entero positivo"));
    }
    if pagina < 0 {
        return Err(argumento("page debe ser un entero no negativo"));
    }
    let (_, por_pagina) = paginacion(0, por_pagina)?;
    if grupo < 0 {
        return Err(argumento("group_id debe ser un entero no negativo"));
    }
    let payload = transporte.invocar(
        "mod_forum_get_forum_discussions",
        &json!({
            "forumid": foro,
            "sortorder": orden,
            "page": pagina,
            "perpage": por_pagina,
            "groupid": grupo,
        }),
    )?;
    let crudos = lista_con_clave(&payload, "discussions", false)?;
    let tope = usize::try_from(por_pagina).unwrap_or(usize::MAX);
    Ok(pagina_normalizada(
        crudos.iter().take(tope).map(normalizar_discusion).collect(),
        pagina.saturating_mul(por_pagina),
        por_pagina,
        None,
        avisos(&payload),
        true,
    ))
}

/// `campus.list_courses(include_archived=False)`: los cursos del timeline, crudos.
///
/// Crudos a propósito: `list_announcements` necesita el `fullname` tal cual llega para ponerlo en
/// `course_name`, y normalizarlos antes cambiaría el texto. Si el token no habilita la
/// clasificación del timeline, el oráculo cae a `core_enrol_get_users_courses` y filtra los cursos
/// ya terminados; aquí se hace lo mismo.
fn cursos_crudos(
    transporte: &dyn TransporteCampus,
    ahora: i64,
) -> Result<Vec<Map<String, Value>>, ServicioError> {
    let argumentos = json!({
        "classification": "inprogress",
        "limit": 0,
        "offset": 0,
        "sort": "fullname",
        "customfieldname": "",
        "customfieldvalue": "",
    });
    match transporte.invocar(
        "core_course_get_enrolled_courses_by_timeline_classification",
        &argumentos,
    ) {
        Ok(payload) => extraer_lista(&payload, &["courses"]),
        Err(TransporteError::FuncionNoDisponible { .. }) => {
            let user_id = identidad(transporte)?;
            let crudo = transporte.invocar(
                "core_enrol_get_users_courses",
                &json!({ "userid": user_id }),
            )?;
            Ok(extraer_lista(&crudo, &["courses"])?
                .into_iter()
                .filter(|curso| curso_vigente(curso, ahora))
                .collect())
        }
        Err(error) => Err(ServicioError::Transporte(error)),
    }
}

/// `_course_is_current`: visible y sin fecha de fin, o con una que no ha pasado.
fn curso_vigente(curso: &Map<String, Value>, ahora: i64) -> bool {
    if curso.get("hidden") == Some(&Value::Bool(true)) {
        return false;
    }
    match curso.get("enddate") {
        Some(fin) if es_verdadero(fin) => entero(Some(fin)) >= ahora,
        _ => true,
    }
}

/// `_is_announcement_forum`: de tipo novedades o con un término de avisos en el nombre.
///
/// El tipo se compara tal cual —`str(forum.get("type") or "")` del oráculo, sin pasar por el texto
/// plano— y el nombre sí pasa por `html_to_text` antes de buscar los términos: un `Aviso <b>real</b>`
/// tiene que contar como aviso. El oráculo compara con `casefold()`; aquí se usa el paso a
/// minúsculas de Rust, que para los siete términos (todos en ASCII) da lo mismo.
fn es_foro_de_avisos(foro: &Map<String, Value>) -> bool {
    let tipo = match primero_verdadero(foro, &["type"]) {
        Some(tipo) => texto(tipo).to_lowercase(),
        None => String::new(),
    };
    if tipo == "news" {
        return true;
    }
    let nombre = html_o_vacio(foro.get("name"), 500).to_lowercase();
    TERMINOS_DE_AVISOS
        .iter()
        .any(|termino| nombre.contains(termino))
}

/// `RestMoodleGateway.announcements`: las discusiones de los foros de novedades, ya ordenadas.
///
/// `nombres` es el mapa de `course_id` a nombre de la materia, que el oráculo calcula a partir de
/// los cursos ya filtrados y copia **sin sanear** en cada aviso.
fn avisos_de_los_foros(
    transporte: &dyn TransporteCampus,
    cursos: &[Map<String, Value>],
    nombres: &BTreeMap<i64, String>,
    limite: i64,
) -> Result<Vec<Value>, ServicioError> {
    let ids: Vec<i64> = cursos
        .iter()
        .map(|curso| entero(curso.get("id")))
        .filter(|id| *id > 0)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let payload = transporte.invocar(
        "mod_forum_get_forums_by_courses",
        &json!({ "courseids": ids }),
    )?;
    let crudos = extraer_lista(&payload, &["forums"])?;
    let mut avisos: Vec<Value> = Vec::new();
    for foro in crudos.iter().filter(|foro| es_foro_de_avisos(foro)) {
        if i64::try_from(avisos.len()).unwrap_or(i64::MAX) >= limite {
            break;
        }
        let foro_id = entero(foro.get("id"));
        if foro_id <= 0 {
            continue;
        }
        let pendientes = limite - i64::try_from(avisos.len()).unwrap_or(i64::MAX);
        let payload = transporte.invocar(
            "mod_forum_get_forum_discussions",
            &json!({
                "forumid": foro_id,
                "sortorder": -1,
                "page": 0,
                "perpage": pendientes,
            }),
        )?;
        let discusiones = extraer_lista(&payload, &["discussions"])?;
        // `int(forum.get("course", forum.get("courseid", 0)) or 0)`: el valor por defecto solo
        // entra si la clave `course` no está, no si está vacía.
        let curso_id = match foro.get("course") {
            Some(valor) => entero_verdadero(Some(valor)),
            None => entero_verdadero(foro.get("courseid")),
        };
        // `str(forum.get("name") or "")`, sin pasar por `html_to_text`: el nombre del foro llega
        // al aviso tal cual lo manda Moodle.
        let nombre_del_foro = match primero_verdadero(foro, &["name"]) {
            Some(nombre) => texto(nombre),
            None => String::new(),
        };
        let nombre_del_curso = nombres.get(&curso_id).cloned().unwrap_or_default();
        for discusion in discusiones {
            let mut item = Value::Object(discusion);
            if let Value::Object(mapa) = &mut item {
                mapa.insert("course_id".to_owned(), json!(curso_id));
                mapa.insert("course_name".to_owned(), json!(nombre_del_curso.clone()));
                mapa.insert("forum_name".to_owned(), json!(nombre_del_foro.clone()));
            }
            avisos.push(item);
        }
    }
    // `sorted(..., reverse=True)` es estable: con la misma marca de tiempo, el primero que llegó
    // sigue primero.
    avisos.sort_by_key(|aviso| std::cmp::Reverse(clave_de_aviso(aviso)));
    let tope = usize::try_from(limite).unwrap_or(usize::MAX);
    avisos.truncate(tope);
    Ok(avisos)
}

/// La marca con la que el oráculo ordena los avisos: `timemodified`, `modified` o cero.
fn clave_de_aviso(aviso: &Value) -> i64 {
    match aviso.as_object() {
        Some(mapa) => entero(primero_verdadero(mapa, &["timemodified", "modified"])),
        None => 0,
    }
}

/// `normalise_announcement`: un aviso con su materia y su foro, sin sanear el nombre del curso.
fn normalizar_aviso(discusion: &Map<String, Value>, nombres: &BTreeMap<i64, String>) -> Value {
    let autor = primero_verdadero(discusion, &["userfullname", "author", "user"]);
    let curso_id = entero(discusion.get("course_id"));
    // `item.get("course_name") or course_names.get(...)`: el nombre del curso llega del foro y, si
    // no llega, de la lista de cursos. No pasa por `html_to_text`, y el oráculo tampoco lo hace.
    let nombre_del_curso = match primero_verdadero(discusion, &["course_name"]) {
        Some(nombre) => texto(nombre),
        None => nombres.get(&curso_id).cloned().unwrap_or_default(),
    };
    json!({
        "discussion_id": primero_verdadero(discusion, &["discussion", "discussionid", "id"])
            .cloned()
            .unwrap_or(Value::Null),
        "course_id": curso_id,
        "course_name": nombre_del_curso,
        "forum": match discusion.get("forum_name") {
            Some(nombre) => texto(nombre),
            None => String::new(),
        },
        "title": html_o_vacio(primero_verdadero(discusion, &["name", "subject"]), LIMITE_POR_DEFECTO),
        "author": html_o_vacio(autor, LIMITE_POR_DEFECTO),
        "message": html_o_vacio(discusion.get("message"), MAX_TEXTO),
        "created_at": marca(discusion.get("created")),
        // `domain._timestamp` de los avisos descarta `None`, `""`, `0` y `"0"` antes de convertir;
        // [`marca`] llega al mismo resultado con todo lo que Moodle manda en estos campos.
        "modified_at": marca(primero_verdadero(discusion, &["timemodified", "modified"])),
        // La URL del aviso se copia tal cual: el oráculo no la valida en este camino.
        "url": primero_verdadero(discusion, &["discussionurl", "url"])
            .cloned()
            .unwrap_or(Value::Null),
        "content_is_untrusted": true,
    })
}

/// `list_announcements`: los avisos recientes de los foros de novedades de las materias.
///
/// `ahora` es la marca de tiempo UTC en segundos; entra como argumento —igual que en
/// [`crate::servicio::listar_eventos`]— para que el corte por antigüedad sea determinista y el
/// servidor no dependa del reloj del sistema al comparar.
///
/// # Errors
///
/// [`ServicioError::Argumento`] si `since_days` sale de 1..366 o `limit` de 1..100,
/// [`ServicioError::NoDisponible`] con el texto del oráculo en modo sesión —las páginas HTML de
/// avisos pueden marcar posts como leídos— y las del transporte si Moodle no contesta.
pub fn anuncios(
    transporte: &dyn TransporteCampus,
    ahora: i64,
    cursos: Option<&[i64]>,
    desde_dias: i64,
    limite: i64,
) -> Result<Value, ServicioError> {
    if !(1..=366).contains(&desde_dias) {
        return Err(argumento("since_days debe estar entre 1 y 366"));
    }
    if !(1..=100).contains(&limite) {
        return Err(argumento("limit debe estar entre 1 y 100"));
    }
    let crudos = cursos_crudos(transporte, ahora)?;
    let buscados: Option<Vec<i64>> = cursos.map(<[i64]>::to_vec);
    let seleccionados: Vec<Map<String, Value>> = match buscados {
        Some(buscados) => crudos
            .into_iter()
            .filter(|curso| buscados.contains(&entero(curso.get("id"))))
            .collect(),
        None => crudos,
    };
    if transporte.metodo() == MetodoAcceso::SesionHttp {
        return Err(ServicioError::NoDisponible(
            "Leer anuncios mediante páginas HTML puede registrar vistas y marcar posts como \
             leídos; usa un token REST de mínimo privilegio."
                .to_owned(),
        ));
    }
    // `course_names = {int(course["id"]): course.get("fullname", "")}`, con los cursos ya
    // filtrados y el nombre sin sanear.
    let nombres: BTreeMap<i64, String> = seleccionados
        .iter()
        .map(|curso| {
            (
                entero(curso.get("id")),
                match primero_verdadero(curso, &["fullname", "full_name"]) {
                    Some(nombre) => texto(nombre),
                    None => String::new(),
                },
            )
        })
        .collect();
    let crudos_avisos = avisos_de_los_foros(transporte, &seleccionados, &nombres, limite)?;
    let corte = ahora.saturating_sub(desde_dias.saturating_mul(SEGUNDOS_DIA));
    let mut salida: Vec<Value> = Vec::new();
    for original in &crudos_avisos {
        let Some(crudo) = original.as_object() else {
            continue;
        };
        if !dentro_del_plazo(crudo, corte) {
            continue;
        }
        salida.push(normalizar_aviso(crudo, &nombres));
    }
    let tope = usize::try_from(limite).unwrap_or(usize::MAX);
    salida.truncate(tope);
    Ok(Value::Array(salida))
}

/// El corte por antigüedad: sin fecha se conserva; con fecha, solo si llega al plazo.
///
/// `modified in (None, "")` es una comparación de igualdad, así que un `0` —que es falso pero no es
/// `None`— **se filtra** por el `int(modified) >= cutoff`. Se reproduce tal cual. El oráculo compara
/// con `time.time()`, que lleva fracción; aquí el instante entra como entero desde fuera, así que la
/// comparación es entera y en el borde de un segundo los dos coinciden.
fn dentro_del_plazo(discusion: &Map<String, Value>, corte: i64) -> bool {
    let modificado = primero_verdadero(discusion, &["timemodified", "modified"])
        .or_else(|| discusion.get("created"));
    match modificado {
        None | Some(Value::Null) => true,
        Some(Value::String(texto)) if texto.is_empty() => true,
        Some(otro) => entero(Some(otro)) >= corte,
    }
}

/// `_normalise_contacts`: los contactos que Moodle devuelve, unidos y sin repetir.
fn unir_contactos(crudo: &Value, limite: i64) -> Result<Vec<Map<String, Value>>, ServicioError> {
    let candidatos: Vec<Value> = match crudo {
        Value::Object(mapa) => ["contacts", "noncontacts", "users"]
            .iter()
            .filter_map(|clave| mapa.get(*clave))
            .filter_map(Value::as_array)
            .flatten()
            .cloned()
            .collect(),
        Value::Array(items) => items.clone(),
        _ => {
            return Err(ServicioError::Dominio(
                "Moodle devolvió contactos con un formato inesperado.".to_owned(),
            ));
        }
    };
    let mut contactos: Vec<Map<String, Value>> = Vec::new();
    let mut vistos: Vec<i64> = Vec::new();
    for candidato in &candidatos {
        let Some(candidato) = candidato.as_object() else {
            continue;
        };
        let user_id = entero(primero_verdadero(candidato, &["id", "userid"]));
        if user_id <= 0 || vistos.contains(&user_id) {
            continue;
        }
        vistos.push(user_id);
        contactos.push(Map::from_iter([
            ("id".to_owned(), json!(user_id)),
            (
                "fullname".to_owned(),
                json!(html_o_vacio(
                    primero_verdadero(candidato, &["fullname", "name"]),
                    500,
                )),
            ),
            (
                "is_contact".to_owned(),
                json!(candidato.get("iscontact").is_some_and(es_verdadero)),
            ),
        ]));
        if i64::try_from(contactos.len()).unwrap_or(i64::MAX) >= limite {
            break;
        }
    }
    Ok(contactos)
}

/// `search_message_contacts`: destinatarios posibles de un mensaje, solo con IDs.
///
/// No envía nada: devuelve a quién se podría escribir. En modo sesión el oráculo usa
/// `core_message_message_search_users` con la cuenta delante; en REST,
/// `core_message_search_contacts` con solo mis cursos. El resultado tiene la misma forma.
///
/// # Errors
///
/// [`ServicioError::Argumento`] con el texto del oráculo si la consulta no llega a dos caracteres,
/// pasa de 200, o el límite sale de 1..50, y [`ServicioError::Dominio`] si el payload no tiene la
/// forma esperada.
pub fn contactos(
    transporte: &dyn TransporteCampus,
    consulta: &str,
    limite: i64,
) -> Result<Value, ServicioError> {
    let buscado = consulta.trim();
    if buscado.chars().count() < 2 {
        return Err(argumento("query debe contener al menos 2 caracteres"));
    }
    if !(1..=50).contains(&limite) {
        return Err(argumento("limit debe estar entre 1 y 50"));
    }
    let user_id = identidad(transporte)?;
    // La validación del cable (`_validate_contact_search`): el tope de 100 no se alcanza porque
    // arriba ya se limita a 50, y el de 200 caracteres sí.
    if buscado.is_empty() {
        return Err(argumento("query no puede estar vacío"));
    }
    if buscado.chars().count() > 200 {
        return Err(argumento("query no puede superar 200 caracteres"));
    }
    let crudo = if transporte.metodo() == MetodoAcceso::SesionHttp {
        transporte.invocar(
            "core_message_message_search_users",
            &json!({
                "userid": user_id,
                "search": buscado,
                "limitfrom": 0,
                "limitnum": limite,
            }),
        )?
    } else {
        transporte.invocar(
            "core_message_search_contacts",
            &json!({ "searchtext": buscado, "onlymycourses": true }),
        )?
    };
    let intermedios = unir_contactos(&crudo, limite)?;
    // La segunda pasada del servicio: otro recorte del nombre y los nombres de la herramienta.
    let tope = usize::try_from(limite).unwrap_or(usize::MAX);
    let salida: Vec<Value> = intermedios
        .iter()
        .take(tope)
        .filter_map(|contacto| {
            let user_id = entero(primero_verdadero(contacto, &["id", "userid"]));
            if user_id <= 0 {
                return None;
            }
            Some(json!({
                "user_id": user_id,
                "full_name": html_o_vacio(
                    primero_verdadero(contacto, &["fullname", "full_name"]),
                    LIMITE_POR_DEFECTO,
                ),
                "is_contact": primero_verdadero(contacto, &["iscontact", "is_contact"])
                    .is_some_and(es_verdadero),
                "content_is_untrusted": true,
            }))
        })
        .collect();
    Ok(Value::Array(salida))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Identidad, TransporteError};
    use std::sync::Mutex;

    /// Un transporte que contesta lo que se le diga y apunta lo que se le pidió.
    struct Guion {
        respuestas: Mutex<Vec<Value>>,
        pedidas: Mutex<Vec<(String, Value)>>,
        metodo: MetodoAcceso,
    }

    impl Guion {
        fn nuevo(respuestas: Vec<Value>) -> Self {
            Self {
                respuestas: Mutex::new(respuestas),
                pedidas: Mutex::new(Vec::new()),
                metodo: MetodoAcceso::WebserviceRest,
            }
        }

        fn de_sesion(respuestas: Vec<Value>) -> Self {
            Self {
                metodo: MetodoAcceso::SesionHttp,
                ..Self::nuevo(respuestas)
            }
        }
    }

    impl TransporteCampus for Guion {
        fn identidad(&self) -> Result<Identidad, TransporteError> {
            Ok(Identidad { user_id: 4242 })
        }

        fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
            self.pedidas
                .lock()
                .expect("sin envenenar")
                .push((funcion.to_owned(), argumentos.clone()));
            let mut respuestas = self.respuestas.lock().expect("sin envenenar");
            if respuestas.is_empty() {
                return Ok(json!({}));
            }
            Ok(respuestas.remove(0))
        }

        fn metodo(&self) -> MetodoAcceso {
            self.metodo
        }
    }

    #[test]
    fn un_entero_de_moodle_se_lee_como_lo_lee_python() {
        assert_eq!(entero(Some(&json!(7))), 7);
        assert_eq!(entero(Some(&json!("7"))), 7);
        assert_eq!(entero(Some(&json!(" 7 "))), 7);
        assert_eq!(entero(Some(&json!("7.5"))), 0);
        assert_eq!(entero(Some(&json!(7.9))), 7);
        assert_eq!(entero(Some(&json!(-7.9))), -7);
        assert_eq!(entero(Some(&json!(true))), 1);
        assert_eq!(entero(Some(&json!("1_0"))), 10);
        assert_eq!(entero(Some(&Value::Null)), 0);
        assert_eq!(entero(None), 0);
        assert_eq!(entero(Some(&json!([1, 2]))), 0);
    }

    #[test]
    fn lo_vacio_y_el_cero_son_falsos_y_la_palabra_false_no() {
        assert!(!es_verdadero(&json!(0)));
        assert!(!es_verdadero(&json!("")));
        assert!(!es_verdadero(&json!([])));
        assert!(!es_verdadero(&Value::Null));
        assert!(es_verdadero(&json!("false")));
        assert!(es_verdadero(&json!([0])));
    }

    #[test]
    fn la_paginacion_es_la_del_oraculo() {
        assert_eq!(
            paginacion(0, 101).expect_err("fuera de rango").mensaje(),
            "limit debe estar entre 1 y 100"
        );
        assert_eq!(
            paginacion(-1, 10).expect_err("negativo").mensaje(),
            "offset debe ser un entero no negativo"
        );
    }

    #[test]
    fn una_url_del_campus_se_copia_y_una_insegura_se_tira() {
        let buena = json!("https://cv.usc.es/mod/forum/discuss.php?d=1");
        assert_eq!(url_de_campus(Some(&buena)), buena);
        assert_eq!(
            url_de_campus(Some(&json!("http://cv.usc.es/mod/forum/discuss.php?d=1"))),
            Value::Null,
            "sin TLS no vale"
        );
        assert_eq!(
            url_de_campus(Some(&json!("https://ejemplo.gal/x"))),
            Value::Null,
            "otro host no vale"
        );
        assert_eq!(
            url_de_campus(Some(&json!("https://cv.usc.es/x?wstoken=abc"))),
            Value::Null,
            "un token en la consulta no vale"
        );
        assert_eq!(
            url_de_campus(Some(&json!("/mod/forum/discuss.php?d=1"))),
            Value::Null,
            "una URL relativa no vale"
        );
    }

    #[test]
    fn un_termino_de_avisos_basta_para_reconocer_el_foro() {
        let por_tipo = Map::from_iter([("type".to_owned(), json!("News"))]);
        let por_nombre = Map::from_iter([("name".to_owned(), json!("Avisos de <b>Álgebra</b>"))]);
        let ninguno = Map::from_iter([
            ("type".to_owned(), json!("general")),
            ("name".to_owned(), json!("Foro de dudas")),
        ]);
        assert!(es_foro_de_avisos(&por_tipo));
        assert!(es_foro_de_avisos(&por_nombre));
        assert!(!es_foro_de_avisos(&ninguno));
    }

    #[test]
    fn la_sesion_no_lee_avisos_por_el_camino_de_las_paginas() {
        let transporte = Guion::de_sesion(vec![json!({"courses": []})]);
        let error = anuncios(&transporte, 1_767_000_000, None, 30, 30)
            .expect_err("la sesión no lee avisos");
        assert!(error.mensaje().contains("token REST"));
    }

    #[test]
    fn los_contactos_repiten_el_orden_y_quitan_repetidos() {
        let crudo = json!({
            "contacts": [
                {"id": 7, "fullname": "A", "iscontact": true},
                {"id": 7, "fullname": "Repetida"}
            ],
            "users": [{"id": 0, "fullname": "Cero"}, {"userid": 9, "name": "Nueve"}]
        });
        let valores = unir_contactos(&crudo, 20).expect("payload válido");
        assert_eq!(valores.len(), 2);
        assert_eq!(valores[0]["id"], json!(7));
        assert_eq!(valores[1]["id"], json!(9));
        assert_eq!(valores[1]["fullname"], json!("Nueve"));
    }

    #[test]
    fn en_sesion_los_contactos_usan_la_busqueda_de_la_sesion() {
        let transporte = Guion::de_sesion(vec![json!({
            "contacts": [{"id": 7, "fullname": "Otra <b>Persona</b>"}]
        })]);
        let valores = contactos(&transporte, " otra ", 20).expect("los contactos se leen");
        assert_eq!(valores[0]["user_id"], json!(7));
        assert_eq!(valores[0]["full_name"], json!("Otra Persona"));
        let pedidas = transporte.pedidas.lock().expect("sin envenenar");
        assert_eq!(pedidas.len(), 1);
        assert_eq!(pedidas[0].0, "core_message_message_search_users");
        assert_eq!(pedidas[0].1["userid"], json!(4242));
        assert_eq!(pedidas[0].1["search"], json!("otra"));
        assert_eq!(pedidas[0].1["limitnum"], json!(20));
    }

    /// Un Campus sin la clasificación del timeline, que es el caso del token de mínimo privilegio.
    struct SinTimeline;

    impl TransporteCampus for SinTimeline {
        fn identidad(&self) -> Result<Identidad, TransporteError> {
            Ok(Identidad { user_id: 4242 })
        }

        fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
            match funcion {
                "core_course_get_enrolled_courses_by_timeline_classification" => {
                    Err(TransporteError::FuncionNoDisponible {
                        funcion: funcion.to_owned(),
                    })
                }
                "core_enrol_get_users_courses" => {
                    assert_eq!(argumentos["userid"], json!(4242));
                    Ok(json!({"courses": [
                        {"id": 9, "fullname": "Cálculo I", "enddate": 2_000_000_000},
                        {"id": 10, "fullname": "Terminada", "enddate": 1_000},
                        {"id": 11, "fullname": "Oculta", "hidden": true},
                    ]}))
                }
                "mod_forum_get_forums_by_courses" => {
                    assert_eq!(argumentos["courseids"], json!([9]));
                    Ok(json!({"forums": [
                        {"id": 12, "course": 9, "type": "news", "name": "Novedades"}
                    ]}))
                }
                "mod_forum_get_forum_discussions" => Ok(json!({"discussions": [
                    {"discussion": 401, "forum": 12, "name": "Hola", "message": "Texto",
                     "timemodified": 1_766_913_600}
                ]})),
                otra => Err(TransporteError::FuncionNoDisponible {
                    funcion: otra.to_owned(),
                }),
            }
        }

        fn metodo(&self) -> MetodoAcceso {
            MetodoAcceso::WebserviceRest
        }
    }

    #[test]
    fn sin_timeline_los_avisos_leen_los_cursos_matriculados_y_salten_los_terminados() {
        let valores = anuncios(&SinTimeline, 1_767_000_000, None, 30, 30)
            .expect("los avisos se leen por el camino de matrícula");
        let lista = valores.as_array().expect("los avisos son una lista");
        assert_eq!(lista.len(), 1, "solo el aviso del curso vigente");
        assert_eq!(lista[0]["course_id"], json!(9));
        assert_eq!(lista[0]["course_name"], json!("Cálculo I"));
        assert_eq!(lista[0]["forum"], json!("Novedades"));
    }
}
