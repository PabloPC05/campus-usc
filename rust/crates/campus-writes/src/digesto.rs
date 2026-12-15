//! Serialización canónica, digesto y comparación en tiempo constante.
//!
//! El token de confirmación se liga a `{"action": …, "payload": …}` con la **misma** regla que el
//! oráculo: `json.dumps(..., ensure_ascii=False, sort_keys=True, separators=(",", ":"))` y SHA-256
//! hexadecimal. `fixtures/digestos.json` guarda digestos calculados por el Python de #34 y las
//! pruebas comparan byte a byte, así que la regla no se puede «arreglar» por accidente.
//!
//! Dos límites, dichos enteros: los tokens de Rust **nunca** cruzan al Python (cada proceso acuña
//! los suyos), y la comparación con el oráculo cubre enteros, texto, booleanos, nulos, listas y
//! objetos. Los flotantes y los caracteres de control quedan fuera de la comparación, aunque la
//! regla de Rust los serialice de forma estable.

use serde_json::Value;
use sha2::{Digest, Sha256};

const HEX: &[u8; 16] = b"0123456789abcdef";

/// JSON compacto con las claves de cada objeto ordenadas por punto de código.
#[must_use]
pub fn canonico(valor: &Value) -> String {
    let mut salida = String::new();
    escribir(valor, &mut salida);
    salida
}

/// SHA-256 en hexadecimal minúscula.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digesto = Sha256::digest(bytes);
    let mut salida = String::with_capacity(64);
    for byte in digesto {
        salida.push(char::from(HEX[usize::from(byte >> 4)]));
        salida.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    salida
}

/// El digesto de una acción y su payload: lo que se guarda en el token.
#[must_use]
pub fn digesto_de(accion: &str, payload: &Value) -> String {
    let mut sobre = serde_json::Map::new();
    sobre.insert("action".to_owned(), Value::String(accion.to_owned()));
    sobre.insert("payload".to_owned(), payload.clone());
    sha256_hex(canonico(&Value::Object(sobre)).as_bytes())
}

/// Base64 con el alfabeto URL-safe y sin relleno, como `secrets.token_urlsafe`.
#[must_use]
pub fn base64_url(bytes: &[u8]) -> String {
    const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut salida = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for trozo in bytes.chunks(3) {
        let b0 = u32::from(trozo[0]);
        let b1 = trozo.get(1).map_or(0, |byte| u32::from(*byte));
        let b2 = trozo.get(2).map_or(0, |byte| u32::from(*byte));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        salida.push(char::from(ALFABETO[((triple >> 18) & 0x3f) as usize]));
        salida.push(char::from(ALFABETO[((triple >> 12) & 0x3f) as usize]));
        if trozo.len() > 1 {
            salida.push(char::from(ALFABETO[((triple >> 6) & 0x3f) as usize]));
        }
        if trozo.len() > 2 {
            salida.push(char::from(ALFABETO[(triple & 0x3f) as usize]));
        }
    }
    salida
}

/// Compara dos cadenas sin cortocircuitar por el primer byte distinto.
///
/// La longitud sí se compara de golpe: no es un secreto (los digestos miden siempre lo mismo) y
/// así la función no necesita longitudes iguales para ser útil.
#[must_use]
pub fn igualdad_constante(izquierda: &str, derecha: &str) -> bool {
    let izquierda = izquierda.as_bytes();
    let derecha = derecha.as_bytes();
    if izquierda.len() != derecha.len() {
        return false;
    }
    let mut diferencia = 0u8;
    for (a, b) in izquierda.iter().zip(derecha) {
        diferencia |= a ^ b;
    }
    diferencia == 0
}

fn escribir(valor: &Value, salida: &mut String) {
    match valor {
        Value::Null => salida.push_str("null"),
        Value::Bool(cierto) => salida.push_str(if *cierto { "true" } else { "false" }),
        Value::Number(numero) => salida.push_str(&numero.to_string()),
        Value::String(texto) => escribir_texto(texto, salida),
        Value::Array(elementos) => {
            salida.push('[');
            for (indice, elemento) in elementos.iter().enumerate() {
                if indice > 0 {
                    salida.push(',');
                }
                escribir(elemento, salida);
            }
            salida.push(']');
        }
        Value::Object(mapa) => {
            let mut claves: Vec<&String> = mapa.keys().collect();
            claves.sort_unstable();
            salida.push('{');
            for (indice, clave) in claves.iter().enumerate() {
                if indice > 0 {
                    salida.push(',');
                }
                escribir_texto(clave, salida);
                salida.push(':');
                escribir(&mapa[*clave], salida);
            }
            salida.push('}');
        }
    }
}

fn escribir_texto(texto: &str, salida: &mut String) {
    salida.push('"');
    for caracter in texto.chars() {
        match caracter {
            '"' => salida.push_str("\\\""),
            '\\' => salida.push_str("\\\\"),
            '\n' => salida.push_str("\\n"),
            '\r' => salida.push_str("\\r"),
            '\t' => salida.push_str("\\t"),
            '\u{08}' => salida.push_str("\\b"),
            '\u{0c}' => salida.push_str("\\f"),
            control if (control as u32) < 0x20 => {
                salida.push_str("\\u");
                for desplazamiento in [12, 8, 4, 0] {
                    let nibble = ((control as u32) >> desplazamiento) & 0x0f;
                    salida.push(char::from(HEX[nibble as usize]));
                }
            }
            otro => salida.push(otro),
        }
    }
    salida.push('"');
}

#[cfg(test)]
mod pruebas {
    use serde_json::json;

    use super::{base64_url, canonico, digesto_de, igualdad_constante, sha256_hex};

    #[test]
    fn el_digesto_del_texto_vacio_es_el_de_la_norma() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex("abc".as_bytes()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn las_claves_se_ordenan_en_todo_el_arbol() {
        let valor = json!({"b": {"d": 1, "c": [{"z": 2, "a": 3}]}, "a": "texto"});
        assert_eq!(
            canonico(&valor),
            r#"{"a":"texto","b":{"c":[{"a":3,"z":2}],"d":1}}"#
        );
    }

    #[test]
    fn el_texto_se_escapa_como_lo_hace_python() {
        let valor = json!({"k": "a\tb\nc\"d\\e\u{1}fñ"});
        assert_eq!(canonico(&valor), "{\"k\":\"a\\tb\\nc\\\"d\\\\e\\u0001fñ\"}");
    }

    #[test]
    fn el_token_urlsafe_no_lleva_relleno() {
        assert_eq!(base64_url(&[]), "");
        assert_eq!(base64_url(b"f"), "Zg");
        assert_eq!(base64_url(b"fo"), "Zm8");
        assert_eq!(base64_url(b"foo"), "Zm9v");
        assert_eq!(base64_url(&[0xff, 0xfe, 0xfd]), "__79");
    }

    #[test]
    fn la_comparacion_no_distingue_por_prefijo() {
        assert!(igualdad_constante("abc", "abc"));
        assert!(!igualdad_constante("abc", "abd"));
        assert!(!igualdad_constante("abc", "ab"));
        assert!(!igualdad_constante("", "a"));
    }

    #[test]
    fn el_digesto_de_una_accion_liga_accion_y_payload() {
        let uno = digesto_de(
            "contextual.mark_course_self_completed",
            &json!({"course_id": 1}),
        );
        let otro = digesto_de("quiz.finish", &json!({"course_id": 1}));
        assert_ne!(uno, otro);
        assert_eq!(uno.len(), 64);
    }
}
