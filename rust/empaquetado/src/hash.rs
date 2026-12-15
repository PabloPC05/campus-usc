//! SHA-256 en Rust puro.
//!
//! No se trae un crate de criptografía por una razón de tamaño y de superficie: empaquetar
//! necesita un hash, no una biblioteca criptográfica, y el hash del artefacto se contrasta además
//! con la herramienta del sistema (`shasum -a 256` o `sha256sum`) en la verificación y en CI. Si
//! los dos números no coinciden, la prueba falla; no se confía solo en esta implementación.
//!
//! Los vectores de las pruebas son los de FIPS 180-4 / RFC 6234.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const SEMILLA: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// Un SHA-256 incremental.
#[derive(Clone, Debug)]
pub(crate) struct Sha256 {
    estado: [u32; 8],
    bloque: [u8; 64],
    en_bloque: usize,
    bytes: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Sha256 {
    /// Un hash vacío.
    #[must_use]
    pub(crate) fn nuevo() -> Self {
        Self {
            estado: SEMILLA,
            bloque: [0; 64],
            en_bloque: 0,
            bytes: 0,
        }
    }

    /// Añade datos.
    pub(crate) fn actualizar(&mut self, datos: &[u8]) {
        self.bytes = self.bytes.wrapping_add(datos.len() as u64);
        let mut resto = datos;
        if self.en_bloque > 0 {
            let faltan = 64 - self.en_bloque;
            let tomo = faltan.min(resto.len());
            self.bloque[self.en_bloque..self.en_bloque + tomo].copy_from_slice(&resto[..tomo]);
            self.en_bloque += tomo;
            resto = &resto[tomo..];
            if self.en_bloque == 64 {
                let bloque = self.bloque;
                comprimir(&mut self.estado, &bloque);
                self.en_bloque = 0;
            }
        }
        while resto.len() >= 64 {
            let mut bloque = [0_u8; 64];
            bloque.copy_from_slice(&resto[..64]);
            comprimir(&mut self.estado, &bloque);
            resto = &resto[64..];
        }
        if !resto.is_empty() {
            self.bloque[..resto.len()].copy_from_slice(resto);
            self.en_bloque = resto.len();
        }
    }

    /// Cierra el hash y devuelve los 32 bytes.
    #[must_use]
    pub(crate) fn terminar(mut self) -> [u8; 32] {
        let bits = self.bytes.wrapping_mul(8);
        let mut cierre = [0_u8; 72];
        cierre[0] = 0x80;
        let relleno = if self.en_bloque < 56 {
            56 - self.en_bloque
        } else {
            120 - self.en_bloque
        };
        // `bits` y el relleno se escriben sobre un búfer que ya está alineado: `en_bloque`
        // siempre está en 0..64, así que el total cabe en 72 bytes.
        self.actualizar(&cierre[..relleno]);
        let largo = bits.to_be_bytes();
        self.actualizar(&largo);
        debug_assert_eq!(
            self.en_bloque, 0,
            "el cierre tiene que dejar bloques completos"
        );
        let mut salida = [0_u8; 32];
        for (indice, palabra) in self.estado.iter().enumerate() {
            salida[indice * 4..indice * 4 + 4].copy_from_slice(&palabra.to_be_bytes());
        }
        salida
    }
}

// Los ocho registros del SHA-256 se llaman `a`..`h` en FIPS 180-4 y en cualquier referencia del
// algoritmo: renombrarlos a palabras haría la función más difícil de comparar con la especificación.
#[allow(clippy::many_single_char_names)]
fn comprimir(estado: &mut [u32; 8], bloque: &[u8; 64]) {
    let mut w = [0_u32; 64];
    for (indice, palabra) in w.iter_mut().take(16).enumerate() {
        let base = indice * 4;
        *palabra = u32::from_be_bytes([
            bloque[base],
            bloque[base + 1],
            bloque[base + 2],
            bloque[base + 3],
        ]);
    }
    for indice in 16..64 {
        let s0 = w[indice - 15].rotate_right(7)
            ^ w[indice - 15].rotate_right(18)
            ^ (w[indice - 15] >> 3);
        let s1 =
            w[indice - 2].rotate_right(17) ^ w[indice - 2].rotate_right(19) ^ (w[indice - 2] >> 10);
        w[indice] = w[indice - 16]
            .wrapping_add(s0)
            .wrapping_add(w[indice - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *estado;
    for indice in 0..64 {
        let sigma1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let elegido = (e & f) ^ ((!e) & g);
        let t1 = h
            .wrapping_add(sigma1)
            .wrapping_add(elegido)
            .wrapping_add(K[indice])
            .wrapping_add(w[indice]);
        let sigma0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let mayoritario = (a & b) ^ (a & c) ^ (b & c);
        let t2 = sigma0.wrapping_add(mayoritario);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }

    for (indice, valor) in [a, b, c, d, e, f, g, h].into_iter().enumerate() {
        estado[indice] = estado[indice].wrapping_add(valor);
    }
}

/// El hash de unos bytes.
#[must_use]
pub(crate) fn sha256(datos: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::nuevo();
    hash.actualizar(datos);
    hash.terminar()
}

/// El hash de un fichero, leído por trozos.
///
/// # Errors
///
/// Si el fichero no se puede abrir o leer.
pub(crate) fn sha256_archivo(ruta: &Path) -> std::io::Result<[u8; 32]> {
    let mut hash = Sha256::nuevo();
    let mut lector = BufReader::with_capacity(64 * 1024, File::open(ruta)?);
    let mut trozo = vec![0_u8; 64 * 1024];
    loop {
        let leidos = lector.read(&mut trozo)?;
        if leidos == 0 {
            break;
        }
        hash.actualizar(&trozo[..leidos]);
    }
    Ok(hash.terminar())
}

/// Los 32 bytes en hexadecimal minúscula, como los escribe `shasum -a 256`.
#[must_use]
pub(crate) fn hex(digest: &[u8]) -> String {
    use std::fmt::Write;

    let mut texto = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Escribir en el `String` en vez de concatenar un `format!` por byte.
        let _ = write!(texto, "{byte:02x}");
    }
    texto
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash_hex(datos: &[u8]) -> String {
        hex(&sha256(datos))
    }

    #[test]
    fn vectores_de_fips_180_4() {
        assert_eq!(
            hash_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn el_millon_de_aes() {
        let datos = vec![b'a'; 1_000_000];
        assert_eq!(
            hash_hex(&datos),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn incremental_y_de_una_vez_dan_lo_mismo() {
        let datos: Vec<u8> = (0..1000_u32).map(|valor| (valor % 251) as u8).collect();
        let de_una_vez = sha256(&datos);
        for paso in [1, 3, 63, 64, 65, 127, 128, 999] {
            let mut hash = Sha256::nuevo();
            for trozo in datos.chunks(paso) {
                hash.actualizar(trozo);
            }
            assert_eq!(hash.terminar(), de_una_vez, "trozo de {paso}");
        }
    }

    #[test]
    fn el_hash_del_fichero_coincide_con_el_de_memoria() {
        let carpeta = std::env::temp_dir().join(format!("campus-hash-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).expect("carpeta temporal");
        let ruta = carpeta.join("datos.bin");
        let datos: Vec<u8> = (0..200_000_u32).map(|valor| (valor % 256) as u8).collect();
        std::fs::write(&ruta, &datos).expect("escritura");
        let del_fichero = sha256_archivo(&ruta).expect("hash del fichero");
        assert_eq!(del_fichero, sha256(&datos));
        std::fs::remove_dir_all(&carpeta).ok();
    }

    #[test]
    fn los_bloques_de_64_no_se_desalinean() {
        for longitud in [0, 1, 55, 56, 57, 63, 64, 65, 119, 120, 128, 129] {
            let datos = vec![0x5a; longitud];
            let mut hash = Sha256::nuevo();
            for byte in &datos {
                hash.actualizar(&[*byte]);
            }
            assert_eq!(hash.terminar(), sha256(&datos), "longitud {longitud}");
        }
    }
}
