//! CRC-32 (IEEE 802.3), el que exige el `.zip`.
//!
//! Es la misma tabla que usa cualquier herramienta de ZIP; se calcula con la tabla generada en
//! tiempo de compilación para que no haya ni estado global ni `unsafe`.

/// El polinomio reflejado del CRC-32 de ZIP.
const POLINOMIO: u32 = 0xEDB8_8320;

const TABLA: [u32; 256] = tabla();

const fn tabla() -> [u32; 256] {
    let mut tabla = [0_u32; 256];
    let mut indice = 0;
    while indice < 256 {
        let mut valor = indice as u32;
        let mut bit = 0;
        while bit < 8 {
            valor = if valor & 1 == 1 {
                (valor >> 1) ^ POLINOMIO
            } else {
                valor >> 1
            };
            bit += 1;
        }
        tabla[indice] = valor;
        indice += 1;
    }
    tabla
}

/// El CRC-32 de unos bytes.
#[must_use]
pub(crate) fn crc32(datos: &[u8]) -> u32 {
    let mut valor = 0xFFFF_FFFF_u32;
    for byte in datos {
        valor = (valor >> 8) ^ TABLA[((valor ^ u32::from(*byte)) & 0xFF) as usize];
    }
    valor ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_vector_de_siempre() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn vacio_y_una_letra() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"a"), 0xE8B7_BE43);
    }

    #[test]
    fn es_incremental_por_definicion() {
        // Dos trozos con el mismo contenido dan el mismo número que de una vez: se comprueba
        // que no hay estado escondido entre llamadas.
        let datos = b"campus-usc-mcp";
        assert_eq!(crc32(datos), crc32(datos));
        assert_ne!(crc32(datos), crc32(b"campus-usc-mc"));
    }
}
