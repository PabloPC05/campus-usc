//! `list_student_capabilities`: el catálogo de la superficie genérica y qué tiene habilitado el
//! token configurado.
//!
//! Port de `UscService.list_student_capabilities` y de `capability_catalog`. La tabla de
//! capacidades ya vive en [`campus_core::capacidades`] (incrustada del mismo dorado con el que se
//! genera el catálogo), así que aquí solo queda lo que depende del Campus: comprobar que la
//! credencial vale, preguntar qué funciones anuncia el token y marcar cada una.
//!
//! Dos cosas se mantienen en el orden del oráculo a propósito:
//!
//! 1. Primero se habla con el Campus y después se validan los argumentos. Suena al revés, pero es
//!    lo que hace el oráculo: sin sesión, `list_student_capabilities` falla por la sesión y no por
//!    la categoría que le hayas pedido.
//! 2. `access` se valida antes que `category`, igual que en `capability_catalog`.
//!
//! Con sesión HTTP/AJAX la disponibilidad no se puede saber: esa ruta no expone la lista de
//! funciones del token. El oráculo devuelve `null` en cada capacidad y `availability_known` en
//! falso, y aquí se hace lo mismo en vez de suponer que todo está habilitado.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use campus_core::capacidades::{Acceso, Capacidad, catalogo};
use serde_json::{Value, json};

use crate::servicio::ServicioError;
use crate::{MetodoAcceso, TransporteCampus};

const CATALOGO: &str = include_str!("../../../fixtures/golden/student_capabilities.json");

/// El aviso que acompaña al catálogo, copiado del oráculo.
pub const NOTA: &str = "La disponibilidad real depende de los permisos, plugins y contexto Moodle. \
Las acciones siempre exigen preview y confirmación.";

/// Las acciones que la interfaz genérica puede ejecutar con preview y confirmación.
static ACCIONES_GENERICAS: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
    let catalogo: Value = serde_json::from_str(CATALOGO)
        .unwrap_or_else(|error| panic!("el catálogo de capacidades no es JSON válido: {error}"));
    catalogo
        .get("generic_actions")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("el catálogo de capacidades no tiene `generic_actions`"))
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
});

/// Las categorías que existen, para comprobar una `category` pedida.
#[must_use]
pub fn categorias() -> BTreeSet<&'static str> {
    catalogo()
        .iter()
        .map(|capacidad: &Capacidad| capacidad.categoria.as_str())
        .collect()
}

/// `available_functions()`: qué funciones declara habilitadas el token configurado.
///
/// Devuelve `None` cuando el motor no puede saberlo —la sesión HTTP/AJAX— y el conjunto de nombres
/// cuando sí. Que el `site_info` no traiga la lista es un error del protocolo, no «ninguna
/// disponible»: confundir las dos cosas haría que el catálogo mintiera.
///
/// # Errors
///
/// [`ServicioError::Dominio`] si el `site_info` no trae la lista de funciones, y las del transporte
/// si el Campus no contesta.
pub fn funciones_disponibles(
    transporte: &dyn TransporteCampus,
) -> Result<Option<BTreeSet<String>>, ServicioError> {
    if transporte.metodo() == MetodoAcceso::SesionHttp {
        return Ok(None);
    }
    let sitio = transporte.invocar("core_webservice_get_site_info", &json!({}))?;
    let Some(Value::Array(lista)) = sitio.get("functions") else {
        return Err(ServicioError::Dominio(
            "Moodle no informó las funciones habilitadas para el token.".to_owned(),
        ));
    };
    Ok(Some(
        lista
            .iter()
            .filter_map(|item| item.get("name").and_then(Value::as_str))
            .map(str::to_owned)
            .collect(),
    ))
}

/// `list_student_capabilities`: el catálogo filtrado y marcado según el token.
///
/// # Errors
///
/// [`ServicioError::Argumento`] con el texto del oráculo si `access` o `category` no existen, además
/// de las de [`funciones_disponibles`] y de [`TransporteCampus::estado`].
pub fn listar_capacidades(
    transporte: &dyn TransporteCampus,
    categoria: Option<&str>,
    acceso: Option<&str>,
    solo_disponibles: bool,
) -> Result<Value, ServicioError> {
    transporte.estado(false)?;
    let disponibles = funciones_disponibles(transporte)?;
    let items = catalogo_filtrado(categoria, acceso, disponibles.as_ref())?;
    let items: Vec<Value> = if solo_disponibles && disponibles.is_some() {
        items
            .into_iter()
            .filter(|item| item.get("available_for_configured_token") == Some(&json!(true)))
            .collect()
    } else {
        items
    };
    Ok(json!({
        "items": items,
        "count": items.len(),
        "availability_known": disponibles.is_some(),
        "available_only_applied": solo_disponibles && disponibles.is_some(),
        "note": NOTA,
    }))
}

/// `capability_catalog`: las capacidades ordenadas por categoría y nombre, ya marcadas.
fn catalogo_filtrado(
    categoria: Option<&str>,
    acceso: Option<&str>,
    disponibles: Option<&BTreeSet<String>>,
) -> Result<Vec<Value>, ServicioError> {
    let acceso_pedido = match acceso {
        None => None,
        Some("read") => Some(Acceso::Lectura),
        Some("action") => Some(Acceso::Accion),
        Some(_) => {
            return Err(ServicioError::Argumento(
                "access debe ser read o action".to_owned(),
            ));
        }
    };
    if let Some(categoria) = categoria
        && !categorias().contains(categoria)
    {
        return Err(ServicioError::Argumento(
            "category no pertenece al catálogo estudiantil".to_owned(),
        ));
    }
    let mut tabla: Vec<&Capacidad> = catalogo().iter().collect();
    tabla.sort_by(|una, otra| {
        una.categoria
            .cmp(&otra.categoria)
            .then_with(|| una.funcion.cmp(&otra.funcion))
    });
    Ok(tabla
        .into_iter()
        .filter(|capacidad| {
            categoria.is_none_or(|categoria| capacidad.categoria == categoria)
                && acceso_pedido.is_none_or(|acceso| capacidad.acceso == acceso)
        })
        .map(|capacidad| {
            let consecuencia = capacidad
                .consecuencia
                .as_ref()
                .filter(|texto| !texto.is_empty())
                .map_or(Value::Null, |texto| json!(texto));
            let disponible = disponibles.map_or(Value::Null, |nombres| {
                json!(nombres.contains(&capacidad.funcion))
            });
            json!({
                "function": capacidad.funcion,
                "category": capacidad.categoria,
                "access": capacidad.acceso.como_texto(),
                "description": capacidad.descripcion,
                "consequence": consecuencia,
                "destructive": capacidad.destructiva,
                "generic_execution_supported": ACCIONES_GENERICAS.contains(&capacidad.funcion),
                "available_for_configured_token": disponible,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use campus_core::capacidades::catalogo;

    use super::*;

    #[test]
    fn el_catalogo_sale_ordenado_por_categoria_y_funcion() {
        let items = catalogo_filtrado(None, None, None).expect("el catálogo entero es válido");
        assert_eq!(items.len(), catalogo().len());
        let orden: Vec<(String, String)> = items
            .iter()
            .map(|item| {
                (
                    item["category"].as_str().unwrap_or_default().to_owned(),
                    item["function"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let mut esperado = orden.clone();
        esperado.sort();
        assert_eq!(orden, esperado);
    }

    #[test]
    fn una_categoria_desconocida_es_un_error_de_argumento() {
        let error = catalogo_filtrado(Some("quizzes"), None, None)
            .expect_err("quizzes no es una categoría del catálogo");
        assert_eq!(
            error.mensaje(),
            "category no pertenece al catálogo estudiantil"
        );
    }

    #[test]
    fn el_acceso_se_valida_antes_que_la_categoria() {
        let error = catalogo_filtrado(Some("quizzes"), Some("write"), None)
            .expect_err("los dos argumentos están mal");
        assert_eq!(error.mensaje(), "access debe ser read o action");
    }

    #[test]
    fn una_lectura_no_lleva_consecuencia() {
        let items =
            catalogo_filtrado(Some("account"), Some("read"), None).expect("la categoría existe");
        assert_eq!(items.len(), 9);
        assert!(items.iter().all(|item| item["consequence"].is_null()));
        assert!(
            items
                .iter()
                .all(|item| item["available_for_configured_token"].is_null())
        );
    }

    #[test]
    fn las_acciones_genericas_son_las_del_oraculo() {
        assert_eq!(ACCIONES_GENERICAS.len(), 12);
        assert!(ACCIONES_GENERICAS.contains("core_message_mark_message_read"));
        assert!(!ACCIONES_GENERICAS.contains("core_user_get_user_preferences"));
    }
}
