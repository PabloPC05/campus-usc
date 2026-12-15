//! Abrir una discusión en un foro, portado de `contextual_actions.py`.
//!
//! Una sola escritura: `mod_forum_add_discussion`, sin adjuntos (`attachmentsid = 0`) y sin
//! suscripción propia (`discussionsubscribe = 0`). La vista previa resuelve el foro dentro del
//! curso, la audiencia por grupos y los dos permisos que Moodle exige, y **no publica nada**.
//!
//! Dos cosas que el oráculo deja dichas y aquí se repiten porque importan:
//!
//! - la audiencia se resuelve mirando el modo de grupos del foro y los grupos permitidos, y si no
//!   se puede resolver sin adivinar, la vista previa **deniega** en vez de elegir por su cuenta;
//! - Moodle avisa a quien esté suscrito al foro. El crate no puede impedirlo ni lo oculta: la
//!   vista previa lo declara con `may_notify_subscribers`.
//!
//! El cuerpo va en texto plano y se convierte a HTML escapando y uniendo líneas con `<br>`, que es
//! exactamente `_plain_to_forum_html`.

use serde_json::{Map, Value, json};

use crate::acciones::comun::{self, avisos, entero_de, mapa, texto_remoto};
use crate::acciones::{FalloEjecucion, ResultadoEjecucion};
use crate::error::ErrorEscritura;
use crate::proveedor::{IdentidadSesion, ProveedorEscrituras};

/// Caracteres del asunto, igual que el oráculo.
pub const LIMITE_ASUNTO_CARACTERES: usize = 255;
/// Bytes del asunto, igual que el oráculo.
pub const LIMITE_ASUNTO_BYTES: usize = LIMITE_ASUNTO_CARACTERES * 4;
/// Bytes del mensaje, igual que el oráculo.
pub const LIMITE_MENSAJE_BYTES: usize = 1024 * 1024;

const LIMITE_NOMBRE: usize = 500;
const LIMITE_TIPO: usize = 100;

/// El asunto, recortado, o el texto del oráculo.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si está vacío, lleva un carácter nulo o pasa de los topes.
pub fn validar_asunto(asunto: &str) -> Result<String, ErrorEscritura> {
    texto_plano(
        asunto,
        "subject",
        LIMITE_ASUNTO_CARACTERES,
        LIMITE_ASUNTO_BYTES,
    )
}

/// El cuerpo, recortado, o el texto del oráculo.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si está vacío, lleva un carácter nulo o pasa de los topes.
pub fn validar_mensaje(mensaje: &str) -> Result<String, ErrorEscritura> {
    texto_plano(
        mensaje,
        "message",
        LIMITE_MENSAJE_BYTES,
        LIMITE_MENSAJE_BYTES,
    )
}

/// Un `group_id` válido: `-1` para todos los grupos, `0` para el resuelto, o uno positivo.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si es menor que `-1`.
pub fn validar_grupo(grupo_id: i64) -> Result<(), ErrorEscritura> {
    if grupo_id < -1 {
        return Err(ErrorEscritura::Peticion(
            "group_id debe ser -1, 0 o un identificador positivo".to_owned(),
        ));
    }
    Ok(())
}

/// La vista previa: foro, audiencia y permisos, sin publicar nada.
///
/// # Errors
///
/// [`ErrorEscritura::Proveedor`] si una lectura falla, [`ErrorEscritura::Protocolo`] si un payload
/// de Moodle no se entiende.
pub fn previsualizar(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    course_id: i64,
    forum_id: i64,
    asunto: &str,
    mensaje: &str,
    grupo_id: i64,
) -> Result<Value, ErrorEscritura> {
    let asunto = validar_asunto(asunto)?;
    let mensaje = validar_mensaje(mensaje)?;
    validar_grupo(grupo_id)?;
    let (user_id, nombre_usuario) = comun::identidad_de_moodle(proveedor, identidad)?;

    let foros = comun::leer(
        proveedor,
        "mod_forum_get_forums_by_courses",
        &json!({"courseids": [course_id]}),
    )?;
    let foro = buscar_foro(&foros, forum_id, course_id)?;
    let cmid = comun::entero_positivo(entero_de(foro.get("cmid"), "forum.cmid")?, "forum.cmid")?;
    let nombre_foro = texto_remoto(foro.get("name"), LIMITE_NOMBRE);
    let tipo_foro = texto_remoto(foro.get("type"), LIMITE_TIPO);

    let acceso = comun::leer(
        proveedor,
        "mod_forum_get_forum_access_information",
        &json!({"forumid": forum_id}),
    )?;
    let acceso = mapa(&acceso, "los permisos del foro")?;

    let (audiencia, grupo_resuelto, problema) =
        resolver_audiencia(proveedor, cmid, course_id, grupo_id)?;
    if let Some(problema) = problema {
        return Ok(denegado(
            "create_forum_discussion",
            "ambiguous_or_forbidden_audience",
            &problema,
            &json!({
                "course_id": course_id,
                "forum_id": forum_id,
                "forum_name": nombre_foro,
                "authenticated_user_id": user_id,
            }),
        ));
    }

    let puede_anadir = comun::leer(
        proveedor,
        "mod_forum_can_add_discussion",
        &json!({"forumid": forum_id, "groupid": grupo_resuelto}),
    )?;
    let puede_anadir = mapa(&puede_anadir, "el permiso para crear discusiones")?;

    let puede_iniciar = acceso
        .get("canstartdiscussion")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let puede_ahora = puede_anadir
        .get("status")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !puede_iniciar || !puede_ahora {
        let base = json!({
            "course_id": course_id,
            "forum_id": forum_id,
            "forum_name": nombre_foro,
            "audience": audiencia,
            "authenticated_user_id": user_id,
            "authenticated_user_full_name": nombre_usuario,
        });
        return Ok(denegado(
            "create_forum_discussion",
            "cannot_start_discussion",
            "Moodle no permite iniciar una discusión en este foro y audiencia.",
            &base,
        ));
    }

    let mut avisos_combinados = avisos(&json!(acceso), true)?;
    avisos_combinados.extend(avisos(&json!(puede_anadir), true)?);
    Ok(json!({
        "allowed": true,
        "action": "create_forum_discussion",
        "requires_confirmation": true,
        "course_id": course_id,
        "forum_id": forum_id,
        "forum_name": nombre_foro,
        "forum_type": tipo_foro,
        "subject": asunto,
        "message": mensaje,
        "audience": audiencia,
        "resolved_group_id": grupo_resuelto,
        "attachments": [],
        "private_reply": false,
        "may_notify_subscribers": true,
        "authenticated_user_id": user_id,
        "authenticated_user_full_name": nombre_usuario,
        "warnings": avisos_combinados,
        "content_is_untrusted": true,
    }))
}

/// La escritura: una sola llamada a `mod_forum_add_discussion`.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió o si pudo publicarse sin respuesta interpretable.
pub fn ejecutar(
    proveedor: &dyn ProveedorEscrituras,
    forum_id: i64,
    asunto: &str,
    mensaje: &str,
    grupo_id: i64,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let asunto =
        validar_asunto(asunto).map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let mensaje =
        validar_mensaje(mensaje).map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    validar_grupo(grupo_id).map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let payload = comun::escribir(
        proveedor,
        "mod_forum_add_discussion",
        &json!({
            "forumid": forum_id,
            "subject": asunto,
            "message": a_html(&mensaje),
            "groupid": grupo_id,
            "options": [
                {"name": "discussionsubscribe", "value": 0},
                {"name": "discussionpinned", "value": 0},
                {"name": "inlineattachmentsid", "value": 0},
                {"name": "attachmentsid", "value": 0},
            ],
        }),
    )?;
    let datos = payload.as_object().ok_or_else(|| {
        FalloEjecucion::Incierta(
            "Moodle contestó a la creación de la discusión sin una forma que se pueda leer."
                .to_owned(),
        )
    })?;
    let discussion_id = match datos.get("discussionid") {
        None | Some(Value::Null) => 0,
        Some(valor) => comun::entero_de(Some(valor), "discussionid")
            .map_err(|error| FalloEjecucion::Incierta(error.to_string()))?,
    };
    let avisos =
        avisos(&payload, true).map_err(|error| FalloEjecucion::Incierta(error.to_string()))?;
    Ok(ResultadoEjecucion::Aplicado(json!({
        "ok": discussion_id > 0 && avisos.is_empty(),
        "action": "create_forum_discussion",
        "forum_id": forum_id,
        "discussion_id": if discussion_id > 0 { Some(discussion_id) } else { None },
        "warnings": avisos,
        "partial_mutation": discussion_id > 0 && !avisos.is_empty(),
    })))
}

/// El cuerpo en el HTML que espera Moodle: escapado y con saltos de línea como `<br>`.
fn a_html(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len() + 16);
    for (indice, linea) in texto.split('\n').enumerate() {
        if indice > 0 {
            salida.push_str("<br>");
        }
        for caracter in linea.chars() {
            match caracter {
                '&' => salida.push_str("&amp;"),
                '<' => salida.push_str("&lt;"),
                '>' => salida.push_str("&gt;"),
                otro => salida.push(otro),
            }
        }
    }
    salida
}

fn buscar_foro(
    payload: &Value,
    forum_id: i64,
    course_id: i64,
) -> Result<Map<String, Value>, ErrorEscritura> {
    let lista = match payload {
        Value::Object(mapa) => mapa.get("forums").cloned().unwrap_or(Value::Null),
        otro => otro.clone(),
    };
    let crudos = lista.as_array().ok_or_else(|| {
        ErrorEscritura::Protocolo("Moodle no devolvió los foros como lista.".to_owned())
    })?;
    let mut encontrados = crudos.iter().filter_map(Value::as_object).filter(|foro| {
        entero_de(foro.get("id"), "forum.id").is_ok_and(|id| id == forum_id)
            && entero_de(foro.get("course"), "forum.course").is_ok_and(|id| id == course_id)
    });
    let primero = encontrados.next().cloned();
    if encontrados.next().is_some() {
        return Err(ErrorEscritura::Protocolo(
            "No se pudo resolver el foro dentro del curso indicado.".to_owned(),
        ));
    }
    primero.ok_or_else(|| {
        ErrorEscritura::Protocolo(
            "No se pudo resolver el foro dentro del curso indicado.".to_owned(),
        )
    })
}

fn resolver_audiencia(
    proveedor: &dyn ProveedorEscrituras,
    cmid: i64,
    course_id: i64,
    grupo_pedido: i64,
) -> Result<(Value, i64, Option<String>), ErrorEscritura> {
    let modo = comun::leer(
        proveedor,
        "core_group_get_activity_groupmode",
        &json!({"cmid": cmid}),
    )?;
    let modo = mapa(&modo, "el modo de grupos del foro")?;
    let groupmode = entero_de(modo.get("groupmode"), "groupmode")?;
    let grupos = comun::leer(
        proveedor,
        "core_group_get_activity_allowed_groups",
        &json!({"cmid": cmid, "userid": 0}),
    )?;
    let grupos = mapa(&grupos, "los grupos permitidos del foro")?;
    let permitidos = grupos
        .get("groups")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ErrorEscritura::Protocolo(
                "Moodle no devolvió los grupos permitidos como lista.".to_owned(),
            )
        })?;
    let mut por_id = Map::new();
    for grupo in permitidos.iter().filter_map(Value::as_object) {
        let id = entero_de(grupo.get("id"), "group.id")?;
        por_id.insert(id.to_string(), Value::Object(grupo.clone()));
    }

    let de_curso = json!({"scope": "course", "course_id": course_id});
    if groupmode == 0 {
        if grupo_pedido > 0 {
            return Ok((
                de_curso,
                grupo_pedido,
                Some("El foro no usa grupos; no se puede elegir uno.".to_owned()),
            ));
        }
        return Ok((de_curso, 0, None));
    }
    if grupo_pedido == -1 {
        let todos = grupos
            .get("canaccessallgroups")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !todos {
            return Ok((
                de_curso,
                grupo_pedido,
                Some("El usuario no puede publicar para todos los grupos.".to_owned()),
            ));
        }
        return Ok((de_curso, -1, None));
    }
    if grupo_pedido > 0 {
        let Some(Value::Object(grupo)) = por_id.get(&grupo_pedido.to_string()) else {
            return Ok((
                de_curso,
                grupo_pedido,
                Some("El grupo indicado no está permitido para este usuario.".to_owned()),
            ));
        };
        let audiencia = json!({
            "scope": "group",
            "course_id": course_id,
            "group_id": grupo_pedido,
            "group_name": texto_remoto(grupo.get("name"), LIMITE_NOMBRE),
        });
        return Ok((audiencia, grupo_pedido, None));
    }
    if por_id.len() != 1 {
        return Ok((
            de_curso,
            0,
            Some(
                "Moodle no identifica de forma unívoca el grupo activo; indica group_id explícitamente."
                    .to_owned(),
            ),
        ));
    }
    let Some((clave, grupo)) = por_id.into_iter().next() else {
        return Ok((
            de_curso,
            0,
            Some("Moodle no devolvió los grupos permitidos del foro.".to_owned()),
        ));
    };
    let grupo_id = clave
        .parse::<i64>()
        .map_err(|_| ErrorEscritura::Protocolo("group.id no es un entero.".to_owned()))?;
    let nombre = texto_remoto(grupo.get("name"), LIMITE_NOMBRE);
    let audiencia = json!({
        "scope": "group",
        "course_id": course_id,
        "group_id": grupo_id,
        "group_name": nombre,
    });
    Ok((audiencia, grupo_id, None))
}

fn texto_plano(
    valor: &str,
    nombre: &str,
    maximo_caracteres: usize,
    maximo_bytes: usize,
) -> Result<String, ErrorEscritura> {
    let texto = valor.trim();
    if texto.is_empty() {
        return Err(ErrorEscritura::Peticion(format!(
            "{nombre} no puede estar vacío"
        )));
    }
    if texto.contains('\u{0}')
        || texto.chars().count() > maximo_caracteres
        || texto.len() > maximo_bytes
    {
        return Err(ErrorEscritura::Peticion(format!(
            "{nombre} supera el límite permitido"
        )));
    }
    Ok(texto.to_owned())
}

fn denegado(accion: &str, codigo: &str, motivo: &str, base: &Value) -> Value {
    let mut salida = Map::new();
    salida.insert("allowed".to_owned(), Value::Bool(false));
    salida.insert("action".to_owned(), Value::String(accion.to_owned()));
    salida.insert("code".to_owned(), Value::String(codigo.to_owned()));
    salida.insert("reason".to_owned(), Value::String(motivo.to_owned()));
    salida.insert("requires_confirmation".to_owned(), Value::Bool(false));
    if let Value::Object(base) = base {
        for (clave, valor) in base {
            salida.insert(clave.clone(), valor.clone());
        }
    }
    salida.insert("content_is_untrusted".to_owned(), Value::Bool(true));
    Value::Object(salida)
}

#[cfg(test)]
mod pruebas {
    use super::{a_html, validar_asunto, validar_grupo, validar_mensaje};
    use crate::error::ErrorEscritura;

    #[test]
    fn el_cuerpo_se_escapa_y_los_saltos_son_br() {
        assert_eq!(a_html("uno\ndos <b>"), "uno<br>dos &lt;b&gt;");
        assert_eq!(a_html("a & b"), "a &amp; b");
    }

    #[test]
    fn los_topes_son_los_del_oraculo() {
        assert!(validar_asunto("  Asunto  ").is_ok());
        assert!(validar_asunto("   ").is_err());
        assert!(validar_asunto(&"a".repeat(256)).is_err());
        assert!(validar_mensaje("hola\0").is_err());
        assert!(matches!(
            validar_grupo(-2),
            Err(ErrorEscritura::Peticion(_))
        ));
        assert!(validar_grupo(-1).is_ok());
    }
}
