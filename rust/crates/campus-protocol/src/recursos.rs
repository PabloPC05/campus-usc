//! Los recursos MCP del piloto, copiados del oráculo.
//!
//! Un recurso MCP es un cuerpo de texto con un `uri` fijo que el cliente puede leer cuando quiera,
//! sin llamar a ninguna herramienta. El oráculo declara cuatro en `mcp/src/mcp_usc/server.py`
//! (`usc://about`, `usc://safety`, `usc://compatibility`, `usc://workflows`) y el piloto sirve
//! **dos**. La razón de las dos ausencias está escrita en
//! [`crate::recursos::MOTIVO_EXCLUSION`] y, más despacio, en `rust/docs/RECURSOS-PROMPTS.md`:
//! sus cuerpos afirman que el servidor tiene 100 herramientas y que su SDK es `mcp-python`, y
//! servirlos desde aquí sería mentir sobre el alcance de este binario. Eso es exactamente lo que
//! el piloto ya evita en sus instrucciones de saludo y en `manifest`.
//!
//! Los datos no se reescriben a mano: `rust/fixtures/protocol/recursos/` guarda lo que devuelve el
//! oráculo, y lo genera `rust/tools/python-oracle/make_recursos_prompts_goldens.py`. Si el oráculo
//! cambia un título, un `mimeType` o una coma de un cuerpo, la prueba de contrato se pone roja.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;

const LISTA: &str = include_str!("../../../fixtures/protocol/recursos/lista.json");
const CUERPOS: &str = include_str!("../../../fixtures/protocol/recursos/cuerpos.json");

/// Los recursos que este binario **sirve**, en el orden del oráculo.
///
/// Son los dos cuyo cuerpo se puede entregar siempre y sin mentir: `usc://safety` es texto de
/// política que ya se cumple aquí, y `usc://workflows` es el catálogo de los cuatro prompts que sí
/// se sirven más abajo. El orden es el de `resources/list` en el oráculo, no el alfabético.
pub const SERVIDOS: [&str; 2] = ["usc://safety", "usc://workflows"];

/// Los recursos del oráculo que el piloto **no** sirve, cada uno con su motivo.
///
/// El motivo viaja en el error de `resources/read`, no solo en la documentación: si un cliente lee
/// el catálogo de `usc://workflows` y pide uno de estos dos `uri`, tiene que recibir una
/// explicación y no un «no existe».
pub const MOTIVO_EXCLUSION: [(&str, &str); 2] = [
    (
        "usc://about",
        "El piloto no sirve usc://about: su cuerpo es el inventario del proyecto Python, con 100 \
         herramientas y 54 lecturas que este binario no implementa. Servirlo tal cual diría que \
         existen herramientas que aquí no están, y reescribirlo sería inventar el contrato. Ver \
         rust/docs/RECURSOS-PROMPTS.md.",
    ),
    (
        "usc://compatibility",
        "El piloto no sirve usc://compatibility: su cuerpo declara el SDK mcp-python 1.29.x, un \
         intérprete de Python >=3.11 y 100 herramientas. Aquí el SDK es rmcp, no hay Python y hay \
         cuatro herramientas. Ver rust/docs/RECURSOS-PROMPTS.md.",
    ),
];

/// El cuerpo de un recurso y el `mimeType` con el que el oráculo lo sirve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cuerpo {
    /// El texto exacto que devuelve `resources/read`.
    pub texto: String,
    /// Su `mimeType`, tal y como lo anuncia `resources/list`.
    pub mime_type: String,
}

/// Las cuatro entradas de `resources/list` del oráculo, en su orden.
///
/// Se publica entera —incluidos los dos recursos que el piloto no sirve— para que la prueba de
/// contrato pueda comparar el catálogo completo y no solo el trozo que se anuncia.
#[must_use]
pub fn del_oraculo() -> &'static [Value] {
    static LISTA_JSON: LazyLock<Vec<Value>> = LazyLock::new(|| {
        serde_json::from_str(LISTA)
            .unwrap_or_else(|error| panic!("la lista de recursos del oráculo no es JSON: {error}"))
    });
    &LISTA_JSON
}

/// Las entradas de `resources/list` que anuncia el binario, en el orden del oráculo.
#[must_use]
pub fn anunciados() -> &'static [Value] {
    static ANUNCIADOS: LazyLock<Vec<Value>> = LazyLock::new(|| {
        del_oraculo()
            .iter()
            .filter(|entrada| uri(entrada).is_some_and(|uri| SERVIDOS.contains(&uri)))
            .cloned()
            .collect()
    });
    &ANUNCIADOS
}

/// La entrada de `resources/list` de un `uri`, si el oráculo la tiene.
#[must_use]
pub fn entrada(uri_buscado: &str) -> Option<&'static Value> {
    del_oraculo()
        .iter()
        .find(|entrada| uri(entrada) == Some(uri_buscado))
}

/// El cuerpo de un recurso servido, o `None` si el piloto no lo sirve.
#[must_use]
pub fn cuerpo(uri_buscado: &str) -> Option<&'static Cuerpo> {
    static CUERPOS_JSON: LazyLock<HashMap<String, Cuerpo>> = LazyLock::new(|| {
        let crudo: Value = serde_json::from_str(CUERPOS)
            .unwrap_or_else(|error| panic!("los cuerpos de los recursos no son JSON: {error}"));
        let Value::Object(mapa) = crudo else {
            panic!("los cuerpos de los recursos tienen que ser un objeto")
        };
        mapa.into_iter()
            .map(|(uri, cuerpo)| {
                let texto = cuerpo
                    .get("texto")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("el cuerpo de {uri} no tiene texto"));
                let mime_type = cuerpo
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("el cuerpo de {uri} no tiene mimeType"));
                (
                    uri,
                    Cuerpo {
                        texto: texto.to_owned(),
                        mime_type: mime_type.to_owned(),
                    },
                )
            })
            .collect()
    });
    CUERPOS_JSON.get(uri_buscado)
}

/// El motivo, ya redactado, por el que el piloto no sirve un `uri` del oráculo.
#[must_use]
pub fn motivo_exclusion(uri_buscado: &str) -> Option<&'static str> {
    MOTIVO_EXCLUSION
        .iter()
        .find(|(uri, _)| *uri == uri_buscado)
        .map(|(_, motivo)| *motivo)
}

/// El `uri` de una entrada de `resources/list`.
fn uri(entrada: &Value) -> Option<&str> {
    entrada.get("uri").and_then(Value::as_str)
}

#[cfg(test)]
mod pruebas {
    use super::{MOTIVO_EXCLUSION, SERVIDOS, anunciados, cuerpo, del_oraculo, entrada};

    #[test]
    fn el_oraculo_declara_cuatro_recursos_y_el_piloto_sirve_dos() {
        assert_eq!(del_oraculo().len(), 4);
        assert_eq!(anunciados().len(), SERVIDOS.len());
        let motivos: Vec<&str> = MOTIVO_EXCLUSION.iter().map(|(uri, _)| *uri).collect();
        assert_eq!(motivos, vec!["usc://about", "usc://compatibility"]);
    }

    #[test]
    fn lo_anunciado_es_lo_servido_y_en_el_orden_del_oraculo() {
        let anunciados: Vec<&str> = anunciados()
            .iter()
            .filter_map(|entrada| entrada.get("uri").and_then(serde_json::Value::as_str))
            .collect();
        assert_eq!(anunciados, SERVIDOS.to_vec());
        // Y el orden relativo es el del oráculo, no el de la constante por casualidad.
        let del_oraculo: Vec<&str> = del_oraculo()
            .iter()
            .filter_map(|entrada| entrada.get("uri").and_then(serde_json::Value::as_str))
            .collect();
        let esperado: Vec<&str> = del_oraculo
            .into_iter()
            .filter(|uri| SERVIDOS.contains(uri))
            .collect();
        assert_eq!(anunciados, esperado);
    }

    #[test]
    fn cada_recurso_servido_tiene_cuerpo_y_cada_excluido_tiene_motivo() {
        for uri in SERVIDOS {
            let cuerpo = cuerpo(uri).unwrap_or_else(|| panic!("{uri} no tiene cuerpo"));
            assert!(!cuerpo.texto.is_empty(), "{uri} sirve un cuerpo vacío");
            assert!(
                entrada(uri).is_some(),
                "{uri} no está en la lista del oráculo"
            );
            assert!(cuerpo.mime_type.contains('/'), "{uri} no tiene mime type");
        }
        for (uri, _) in MOTIVO_EXCLUSION {
            assert!(
                cuerpo(uri).is_none(),
                "{uri} está excluido pero tiene cuerpo"
            );
            assert!(
                entrada(uri).is_some(),
                "{uri} no está en la lista del oráculo"
            );
        }
    }
}
