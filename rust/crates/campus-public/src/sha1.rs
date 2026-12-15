//! SHA-1, para el identificador estable de un evento del calendario.
//!
//! El oráculo calcula el UID con `hashlib.sha1(...).hexdigest()[:20]`. Un identificador de
//! evento no es una firma ni un secreto —lo dice el propio oráculo—, así que aquí hay una
//! implementación propia de 40 líneas en vez de una dependencia más en el `Cargo.lock`. Los
//! dorados del oráculo comprueban cada digest que se publica: si esto se equivoca, fallan.

const H0: u32 = 0x6745_2301;
const H1: u32 = 0xEFCD_AB89;
const H2: u32 = 0x98BA_DCFE;
const H3: u32 = 0x1032_5476;
const H4: u32 = 0xC3D2_E1F0;

/// El resumen de `texto` en hexadecimal minúsculo, 40 caracteres.
pub(crate) fn hex(texto: &str) -> String {
    let resumen = resumen(texto.as_bytes());
    let mut salida = String::with_capacity(40);
    for byte in resumen {
        use std::fmt::Write as _;
        let _ = write!(salida, "{byte:02x}");
    }
    salida
}

fn resumen(datos: &[u8]) -> [u8; 20] {
    let mut mensaje = datos.to_vec();
    let bits = (datos.len() as u64).wrapping_mul(8);
    mensaje.push(0x80);
    while mensaje.len() % 64 != 56 {
        mensaje.push(0);
    }
    mensaje.extend_from_slice(&bits.to_be_bytes());

    let mut estado = [H0, H1, H2, H3, H4];
    for bloque in mensaje.chunks(64) {
        comprimir(&mut estado, bloque);
    }
    let mut salida = [0_u8; 20];
    for (indice, palabra) in estado.iter().enumerate() {
        salida[indice * 4..indice * 4 + 4].copy_from_slice(&palabra.to_be_bytes());
    }
    salida
}

#[allow(
    clippy::many_single_char_names,
    reason = "a, b, c, d, e y w son los nombres de la especificación: renombrarlos esconde el algoritmo"
)]
fn comprimir(estado: &mut [u32; 5], bloque: &[u8]) {
    let mut w = [0_u32; 80];
    for (indice, trozo) in bloque.chunks(4).enumerate() {
        let mut palabra = [0_u8; 4];
        palabra.copy_from_slice(trozo);
        w[indice] = u32::from_be_bytes(palabra);
    }
    for indice in 16..80 {
        w[indice] =
            (w[indice - 3] ^ w[indice - 8] ^ w[indice - 14] ^ w[indice - 16]).rotate_left(1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *estado;
    for (indice, palabra) in w.iter().enumerate() {
        let (f, k) = match indice {
            0..=19 => ((b & c) | (!b & d), 0x5A82_7999_u32),
            20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6),
        };
        let temporal = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(*palabra);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = temporal;
    }
    estado[0] = estado[0].wrapping_add(a);
    estado[1] = estado[1].wrapping_add(b);
    estado[2] = estado[2].wrapping_add(c);
    estado[3] = estado[3].wrapping_add(d);
    estado[4] = estado[4].wrapping_add(e);
}

#[cfg(test)]
mod pruebas {
    use super::hex;

    #[test]
    fn reproduce_los_vectores_de_la_rfc() {
        assert_eq!(hex(""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            hex("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }
}
