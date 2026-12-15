//! SHA-1, porque los `id` de un hilo tienen que ser los mismos entre motores.
//!
//! El motor de referencia deriva el identificador de un hilo como
//! `cuenta:sha1(raíz)[:10]`, y eso es parte del contrato de comportamiento: dos motores distintos
//! sobre el mismo buzón tienen que producir el mismo hilo, o un cliente ve dos conversaciones
//! donde hay una. Con una dependencia de criptografía sería una línea; sin ella son ochenta, y
//! estas ochenta están probadas con los vectores de la RFC 3174.
//!
//! **No se usa como primitiva de seguridad.** SHA-1 está roto para firmar y aquí no firma nada.
//! Etiqueta un grupo de mensajes —y lo peor que puede pasar con una colisión es que dos hilos se
//! junten en la vista— y, en `campus-transporte`, identifica el contenido exacto de un envío para
//! que una aprobación humana no valga para otro mensaje. Eso segundo es una comprobación de
//! coherencia contra el descuido y contra el cambio de contenido entre lo que se enseñó y lo que se
//! manda; **no** es una firma: quien pueda cambiar el plan puede recalcular la huella. La garantía
//! real de ese flujo es que no hay transporte que envíe.

/// El hash SHA-1 de esos bytes, en hexadecimal minúscula.
#[must_use]
pub fn sha1_hex(datos: &[u8]) -> String {
    let resumen = sha1(datos);
    let mut salida = String::with_capacity(40);
    for byte in resumen {
        use std::fmt::Write as _;
        let _ = write!(salida, "{byte:02x}");
    }
    salida
}

/// Los primeros 10 caracteres hexadecimales, que es lo que usa el contrato para el hilo.
#[must_use]
pub fn huella_corta(datos: &[u8]) -> String {
    sha1_hex(datos).chars().take(10).collect()
}

/// El resumen SHA-1 en binario.
#[must_use]
pub fn sha1(datos: &[u8]) -> [u8; 20] {
    let mut estado: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut bloque = [0u8; 64];
    let mut resto = datos;

    while resto.len() >= 64 {
        let (cabecera, cola) = resto.split_at(64);
        bloque.copy_from_slice(cabecera);
        comprimir(&mut estado, &bloque);
        resto = cola;
    }

    // Relleno: un `1`, ceros y la longitud en bits al final, en big endian.
    let bits = u64::try_from(datos.len())
        .unwrap_or(u64::MAX)
        .wrapping_mul(8);
    let mut final_ = Vec::with_capacity(128);
    final_.extend_from_slice(resto);
    final_.push(0x80);
    while final_.len() % 64 != 56 {
        final_.push(0);
    }
    final_.extend_from_slice(&bits.to_be_bytes());
    for trozo in final_.as_chunks::<64>().0 {
        bloque.copy_from_slice(trozo);
        comprimir(&mut estado, &bloque);
    }

    let mut salida = [0u8; 20];
    for (indice, palabra) in estado.iter().enumerate() {
        salida[indice * 4..indice * 4 + 4].copy_from_slice(&palabra.to_be_bytes());
    }
    salida
}

fn comprimir(estado: &mut [u32; 5], bloque: &[u8; 64]) {
    let mut palabras = [0u32; 80];
    for (indice, trozo) in bloque.as_chunks::<4>().0.iter().enumerate() {
        palabras[indice] = u32::from_be_bytes([trozo[0], trozo[1], trozo[2], trozo[3]]);
    }
    for indice in 16..80 {
        let x = palabras[indice - 3]
            ^ palabras[indice - 8]
            ^ palabras[indice - 14]
            ^ palabras[indice - 16];
        palabras[indice] = x.rotate_left(1);
    }

    // Las cinco palabras del estado, por índice: `[a, b, c, d, e]` sin cinco nombres de una letra.
    let mut v = *estado;
    for (indice, palabra) in palabras.iter().enumerate() {
        let (funcion, constante) = match indice {
            0..=19 => ((v[1] & v[2]) | ((!v[1]) & v[3]), 0x5A82_7999_u32),
            20..=39 => (v[1] ^ v[2] ^ v[3], 0x6ED9_EBA1),
            40..=59 => ((v[1] & v[2]) | (v[1] & v[3]) | (v[2] & v[3]), 0x8F1B_BCDC),
            _ => (v[1] ^ v[2] ^ v[3], 0xCA62_C1D6),
        };
        let temporal = v[0]
            .rotate_left(5)
            .wrapping_add(funcion)
            .wrapping_add(v[4])
            .wrapping_add(constante)
            .wrapping_add(*palabra);
        v[4] = v[3];
        v[3] = v[2];
        v[2] = v[1].rotate_left(30);
        v[1] = v[0];
        v[0] = temporal;
    }

    for (indice, palabra) in v.iter().enumerate() {
        estado[indice] = estado[indice].wrapping_add(*palabra);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_vectores_de_la_rfc_3174() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        let millon = vec![b'a'; 1_000_000];
        assert_eq!(
            sha1_hex(&millon),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn la_huella_corta_es_lo_que_usa_el_contrato() {
        let huella = huella_corta(b"<raiz@usc.test>");
        assert_eq!(huella.len(), 10);
        assert!(huella.chars().all(|caracter| caracter.is_ascii_hexdigit()));
        assert_eq!(huella, huella_corta(b"<raiz@usc.test>"));
        assert_ne!(huella, huella_corta(b"<otra@usc.test>"));
    }
}
