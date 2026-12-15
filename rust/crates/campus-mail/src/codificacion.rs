//! Codificaciones del correo, hechas a mano y con sus vectores.
//!
//! Hacen falta tres y ninguna justifica una dependencia:
//!
//! - **base64**, porque el contrato entrega el adjunto en base64 y hay que comprobar que mide lo
//!   que dice (`bytes`). Codificar y decodificar es la única forma de que eso sea una prueba y no
//!   una promesa.
//! - **quoted-printable**, porque el cuerpo de un mensaje llega así en cuanto el remitente no es
//!   ASCII.
//! - **palabras codificadas** (RFC 2047, `=?utf-8?B?…?=`), porque un asunto con acentos llega
//!   codificado y sin esto el asunto sería basura.
//!
//! Nada de esto es criptografía y nada de esto se usa para autenticar: son formatos de cable.

/// El alfabeto de base64 de la RFC 4648.
const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Por qué una cadena no se pudo decodificar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodificacionError {
    /// El texto trae un carácter que no es del alfabeto.
    #[error("base64 inválido: carácter inesperado en la posición {posicion}")]
    Base64Caracter {
        /// Posición del carácter que sobra.
        posicion: usize,
    },
    /// La longitud no cierra.
    #[error("base64 inválido: la longitud no es múltiplo de 4")]
    Base64Longitud,
    /// Una palabra codificada tiene una forma que no se entiende.
    #[error("palabra codificada inválida: {0}")]
    PalabraCodificada(String),
}

/// Codifica en base64 estándar, con relleno.
#[must_use]
pub fn base64_codificar(datos: &[u8]) -> String {
    let mut salida = String::with_capacity(datos.len().div_ceil(3) * 4);
    for trozo in datos.chunks(3) {
        let a = u32::from(trozo[0]);
        let b = trozo.get(1).map_or(0, |byte| u32::from(*byte));
        let c = trozo.get(2).map_or(0, |byte| u32::from(*byte));
        let bloque = (a << 16) | (b << 8) | c;
        salida.push(char::from(ALFABETO[((bloque >> 18) & 0x3f) as usize]));
        salida.push(char::from(ALFABETO[((bloque >> 12) & 0x3f) as usize]));
        if trozo.len() > 1 {
            salida.push(char::from(ALFABETO[((bloque >> 6) & 0x3f) as usize]));
        } else {
            salida.push('=');
        }
        if trozo.len() > 2 {
            salida.push(char::from(ALFABETO[(bloque & 0x3f) as usize]));
        } else {
            salida.push('=');
        }
    }
    salida
}

/// Decodifica base64 estándar. Acepta saltos de línea y relleno ausente.
///
/// # Errors
///
/// [`CodificacionError::Base64Caracter`] si hay un carácter fuera del alfabeto,
/// [`CodificacionError::Base64Longitud`] si los símbolos no cierran un bloque.
pub fn base64_decodificar(texto: &str) -> Result<Vec<u8>, CodificacionError> {
    let mut simbolos: Vec<u8> = Vec::with_capacity(texto.len());
    for (posicion, byte) in texto.bytes().enumerate() {
        match byte {
            b'A'..=b'Z' => simbolos.push(byte - b'A'),
            b'a'..=b'z' => simbolos.push(byte - b'a' + 26),
            b'0'..=b'9' => simbolos.push(byte - b'0' + 52),
            b'+' => simbolos.push(62),
            b'/' => simbolos.push(63),
            b'=' | b' ' | b'\t' | b'\r' | b'\n' => {}
            _ => return Err(CodificacionError::Base64Caracter { posicion }),
        }
    }
    if simbolos.len() % 4 == 1 {
        return Err(CodificacionError::Base64Longitud);
    }
    let mut salida = Vec::with_capacity(simbolos.len() / 4 * 3);
    for trozo in simbolos.chunks(4) {
        let mut bloque: u32 = 0;
        for (indice, simbolo) in trozo.iter().enumerate() {
            bloque |= u32::from(*simbolo) << (18 - 6 * indice);
        }
        salida.push(((bloque >> 16) & 0xff) as u8);
        if trozo.len() > 2 {
            salida.push(((bloque >> 8) & 0xff) as u8);
        }
        if trozo.len() > 3 {
            salida.push((bloque & 0xff) as u8);
        }
    }
    Ok(salida)
}

/// Decodifica quoted-printable (RFC 2045), incluidos los saltos suaves.
#[must_use]
pub fn quoted_printable_decodificar(texto: &str) -> Vec<u8> {
    let bytes = texto.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut indice = 0;
    while indice < bytes.len() {
        match bytes[indice] {
            b'=' => {
                let siguiente = bytes.get(indice + 1).copied();
                match siguiente {
                    // Salto suave: `=` y fin de línea no es contenido.
                    Some(b'\r') if bytes.get(indice + 2) == Some(&b'\n') => indice += 3,
                    Some(b'\n') => indice += 2,
                    Some(alto) => {
                        let bajo = bytes.get(indice + 2).copied();
                        if let (Some(alto), Some(bajo)) =
                            (valor_hex(alto), bajo.and_then(valor_hex))
                        {
                            salida.push((alto << 4) | bajo);
                            indice += 3;
                        } else {
                            // Un `=` suelto se queda como está, que es lo que hace un lector
                            // tolerante: no se inventa contenido.
                            salida.push(b'=');
                            indice += 1;
                        }
                    }
                    None => {
                        salida.push(b'=');
                        indice += 1;
                    }
                }
            }
            byte => {
                salida.push(byte);
                indice += 1;
            }
        }
    }
    salida
}

fn valor_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// Decodifica un asunto con palabras codificadas (RFC 2047).
///
/// Los caracteres fuera de ASCII y las palabras `=?…?=` se sustituyen por su texto; la codificación
/// que no se conoce se deja tal cual, que es lo que hace un lector prudente: mejor un asunto raro a
/// la vista que un asunto vacío.
#[must_use]
pub fn decodificar_palabras(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    let mut pendiente_espacio = false;
    while let Some(inicio) = resto.find("=?") {
        let antes = &resto[..inicio];
        if !antes.is_empty() {
            // El espacio entre dos palabras codificadas seguidas no cuenta (RFC 2047 §6.2).
            if !(pendiente_espacio && antes.trim().is_empty()) {
                salida.push_str(antes);
            }
        }
        let Some(fin) = resto[inicio..].find("?=") else {
            salida.push_str(&resto[inicio..]);
            return salida;
        };
        let palabra = &resto[inicio..inicio + fin + 2];
        if let Some(decodificada) = decodificar_palabra(palabra) {
            salida.push_str(&decodificada);
            // Dos palabras codificadas seguidas son una sola: el espacio entre ellas no cuenta.
            pendiente_espacio = true;
        } else {
            salida.push_str(palabra);
            pendiente_espacio = false;
        }
        resto = &resto[inicio + fin + 2..];
    }
    salida.push_str(resto);
    salida
}

fn decodificar_palabra(palabra: &str) -> Option<String> {
    let interior = palabra.strip_prefix("=?")?.strip_suffix("?=")?;
    let mut partes = interior.splitn(3, '?');
    let conjunto = partes.next()?;
    let codificacion = partes.next()?;
    let datos = partes.next()?;
    let bytes = match codificacion.to_ascii_uppercase().as_str() {
        "B" => base64_decodificar(datos).ok()?,
        "Q" => quoted_printable_decodificar(&datos.replace('_', " ")),
        _ => return None,
    };
    let conjunto = conjunto.to_ascii_lowercase();
    match conjunto.as_str() {
        "utf-8" | "utf8" | "us-ascii" | "ascii" => {
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        "iso-8859-1" | "iso8859-1" | "latin1" | "latin-1" | "windows-1252" | "cp1252" => {
            Some(bytes.iter().map(|byte| char::from(*byte)).collect())
        }
        // Un conjunto que no se conoce se deja tal cual: mejor ver la palabra codificada que
        // inventar el juego de caracteres.
        _ => None,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn base64_ida_y_vuelta_con_los_vectores_de_la_rfc() {
        let casos: [(&[u8], &str); 7] = [
            (b"", ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ];
        for (datos, esperado) in casos {
            assert_eq!(base64_codificar(datos), esperado);
            assert_eq!(base64_decodificar(esperado).expect("decodifica"), datos);
        }
    }

    #[test]
    fn el_adjunto_de_las_fixtures_mide_lo_que_dice() {
        let decodificado = base64_decodificar("JVBERi0xLjQgZXNpbnRldGljbw==").expect("base64");
        assert_eq!(decodificado, b"%PDF-1.4 esintetico");
        assert_eq!(decodificado.len(), 19);
    }

    #[test]
    fn base64_tolera_saltos_de_linea_y_relleno_que_falta() {
        assert_eq!(
            base64_decodificar("Zm9v\r\nYmFy").expect("base64"),
            b"foobar"
        );
        assert_eq!(base64_decodificar("Zg").expect("base64"), b"f");
        assert_eq!(
            base64_decodificar("Z").expect_err("un símbolo solo no cierra"),
            CodificacionError::Base64Longitud
        );
        // `Zg=` es «f» con relleno corto: se acepta, que es lo que hace un lector tolerante.
        assert_eq!(base64_decodificar("Zg=").expect("base64 corto"), b"f");
        assert!(matches!(
            base64_decodificar("Zm9v!").expect_err("carácter ajeno"),
            CodificacionError::Base64Caracter { .. }
        ));
    }

    #[test]
    fn quoted_printable_resuelve_saltos_suaves_y_escapes() {
        assert_eq!(
            quoted_printable_decodificar("acta de la reuni=C3=B3n"),
            "acta de la reunión".as_bytes()
        );
        assert_eq!(
            quoted_printable_decodificar("una linea muy larga=\r\nque sigue"),
            b"una linea muy largaque sigue"
        );
        // Un `=` colgando no se come el carácter siguiente: se queda tal cual.
        assert_eq!(
            quoted_printable_decodificar("100= por ciento"),
            b"100= por ciento"
        );
    }

    #[test]
    fn un_asunto_con_acentos_se_lee() {
        assert_eq!(
            decodificar_palabras("=?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?="),
            "Acta de la reunión"
        );
        assert_eq!(
            decodificar_palabras("=?UTF-8?Q?Reuni=C3=B3n?= de coordinación"),
            "Reunión de coordinación"
        );
        // Fuera de una palabra codificada, `=C3=B3` es texto: no se toca.
        assert_eq!(
            decodificar_palabras("=?UTF-8?Q?Reuni=C3=B3n?= de coordinaci=C3=B3n"),
            "Reunión de coordinaci=C3=B3n"
        );
        assert_eq!(
            decodificar_palabras("Acta sin codificar"),
            "Acta sin codificar"
        );
        // Dos palabras codificadas seguidas se juntan sin espacio de más.
        assert_eq!(
            decodificar_palabras("=?utf-8?B?QWN0YQ==?= =?utf-8?B?ZGU=?="),
            "Actade"
        );
        // Un conjunto que no se conoce se deja tal cual en vez de inventar.
        assert_eq!(
            decodificar_palabras("=?x-rareza?B?QQ==?="),
            "=?x-rareza?B?QQ==?="
        );
    }
}
