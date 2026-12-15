//! Escritor de `.tar` (ustar POSIX), sin comprimir y determinista.
//!
//! Por qué tar y no tar.gz: comprimir exige una implementación de deflate, que es una dependencia
//! grande para una herramienta de desarrollo. Un `.tar` sin comprimir se escribe con aritmética de
//! bloques, sale idéntico byte a byte entre dos ejecuciones y lo descomprime `tar` en los tres
//! sistemas (Windows 10 1803 o posterior lo trae en `C:\Windows\System32\tar.exe`). El precio es el
//! tamaño: el binario pesa lo mismo que pesa, no lo que pesa comprimido.
//!
//! Todo va fijado a propósito —uid y gid a 0, sin `uname`/`gname`, `mtime` igual a la fecha que se
//! pide— para que dos empaquetados del mismo binario den el mismo sha256.

use crate::archivo::{Entrada, Error, relleno};

const BLOQUE: usize = 512;
const MAXIMO_NOMBRE: usize = 100;

/// Escribe las entradas como un `.tar`.
///
/// # Errors
///
/// Si un nombre no es una ruta relativa simple o pasa de 100 bytes.
pub(crate) fn escribir(entradas: &[Entrada<'_>], epoch: u64) -> Result<Vec<u8>, Error> {
    crate::archivo::comprobar(entradas, MAXIMO_NOMBRE)?;
    let mut salida = Vec::with_capacity(entradas.iter().map(|e| e.contenido.len() + 1024).sum());
    for entrada in entradas {
        salida.extend_from_slice(&cabecera(entrada, epoch));
        salida.extend_from_slice(entrada.contenido);
        salida.resize(
            salida.len() + relleno(entrada.contenido.len() as u64, BLOQUE as u64),
            0,
        );
    }
    // El final de un tar son dos bloques de ceros.
    salida.resize(salida.len() + BLOQUE * 2, 0);
    Ok(salida)
}

fn cabecera(entrada: &Entrada<'_>, epoch: u64) -> [u8; BLOQUE] {
    let mut bloque = [0_u8; BLOQUE];
    let nombre = entrada.nombre.as_bytes();
    bloque[..nombre.len()].copy_from_slice(nombre);
    escribir_octal(&mut bloque[100..108], u64::from(entrada.modo));
    escribir_octal(&mut bloque[108..116], 0); // uid
    escribir_octal(&mut bloque[116..124], 0); // gid
    escribir_octal(&mut bloque[124..136], entrada.contenido.len() as u64);
    escribir_octal(&mut bloque[136..148], epoch);
    // El checksum se calcula con su propio campo a espacios.
    for byte in &mut bloque[148..156] {
        *byte = b' ';
    }
    bloque[156] = b'0'; // fichero normal
    bloque[257..263].copy_from_slice(b"ustar\0");
    bloque[263..265].copy_from_slice(b"00");
    let suma: u64 = bloque.iter().map(|byte| u64::from(*byte)).sum();
    // POSIX: seis dígitos octales, un NUL y un espacio. El campo mide ocho bytes.
    escribir_octal(&mut bloque[148..155], suma);
    bloque[155] = b' ';
    bloque
}

/// Escribe un número en octal con un `NUL` al final, como pide ustar.
fn escribir_octal(campo: &mut [u8], valor: u64) {
    let digitos = campo.len() - 1;
    let texto = format!("{valor:0digitos$o}");
    // Un valor que no cabe se satura a ceros aquí y lo detecta la prueba de ida y vuelta; los
    // tamaños que maneja un artefacto (miles de millones como mucho) caben de sobra en once
    // dígitos octales, que son 8 GiB.
    let bytes = texto.as_bytes();
    let desde = bytes.len().saturating_sub(digitos);
    campo[..digitos].copy_from_slice(&bytes[desde..]);
    campo[digitos] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entradas() -> Vec<Entrada<'static>> {
        vec![
            Entrada {
                nombre: "campus-usc-mcp",
                modo: 0o755,
                contenido: b"binario falso",
            },
            Entrada {
                nombre: "LEEME.md",
                modo: 0o644,
                contenido: b"lee esto",
            },
        ]
    }

    #[test]
    fn dos_empaquetados_del_mismo_contenido_son_identicos() {
        let uno = escribir(&entradas(), 315_532_800).expect("tar");
        let otro = escribir(&entradas(), 315_532_800).expect("tar");
        assert_eq!(uno, otro);
    }

    #[test]
    fn el_tamano_es_multiplo_de_bloque_y_acaba_en_dos_bloques_de_ceros() {
        let datos = escribir(&entradas(), 1_765_000_000).expect("tar");
        assert_eq!(datos.len() % BLOQUE, 0);
        let cola = &datos[datos.len() - BLOQUE * 2..];
        assert!(cola.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn la_cabecera_lleva_ustar_y_el_checksum_correcto() {
        let datos = escribir(&entradas(), 1_765_000_000).expect("tar");
        assert_eq!(&datos[257..263], b"ustar\0");
        assert_eq!(datos[154], 0, "el checksum acaba en NUL");
        assert_eq!(datos[155], b' ', "y su último byte es un espacio");
        assert_eq!(&datos[263..265], b"00");
        let mut copia: [u8; BLOQUE] = datos[..BLOQUE].try_into().expect("cabecera");
        // Seis dígitos octales, NUL y espacio: el NUL no se puede pasar por `from_utf8`.
        let declarado = std::str::from_utf8(&copia[148..154]).expect("octal");
        let declarado = u64::from_str_radix(declarado.trim(), 8).expect("número");
        for byte in &mut copia[148..156] {
            *byte = b' ';
        }
        let suma: u64 = copia.iter().map(|byte| u64::from(*byte)).sum();
        assert_eq!(declarado, suma);
    }

    #[test]
    fn el_contenido_se_puede_encontrar_donde_dice_la_cabecera() {
        let datos = escribir(&entradas(), 1_765_000_000).expect("tar");
        let contenido = b"binario falso";
        let posicion = datos
            .windows(contenido.len())
            .position(|ventana| ventana == contenido)
            .expect("el contenido está");
        assert_eq!(posicion, BLOQUE, "el primero va justo tras su cabecera");
        // Y el segundo, en el bloque siguiente redondeado.
        let segundo = datos
            .windows(b"lee esto".len())
            .position(|ventana| ventana == b"lee esto")
            .expect("el segundo está");
        assert_eq!(segundo, 3 * BLOQUE);
    }

    // El archivo lo abre la herramienta del sistema, que es la que va a usar quien descargue esto.
    #[test]
    fn tar_lee_el_archivo() {
        use std::process::Command;

        if Command::new("tar").arg("--version").output().is_err() {
            eprintln!("omitida: no hay `tar` en este sistema");
            return;
        }
        let datos = escribir(&entradas(), 1_765_000_000).expect("tar");
        let ruta = std::env::temp_dir().join(format!("campus-tar-{}.tar", std::process::id()));
        std::fs::write(&ruta, &datos).expect("escribir el tar");
        let salida = Command::new("tar")
            .arg("-tf")
            .arg(&ruta)
            .output()
            .expect("ejecutar tar");
        let listado = String::from_utf8_lossy(&salida.stdout);
        std::fs::remove_file(&ruta).ok();
        assert!(salida.status.success(), "tar no abrió el archivo");
        assert!(listado.contains("campus-usc-mcp"), "{listado}");
        assert!(listado.contains("LEEME.md"), "{listado}");
    }

    #[test]
    fn un_nombre_largo_no_se_escribe() {
        let largo = "x".repeat(101);
        let entradas = [Entrada {
            nombre: &largo,
            modo: 0o644,
            contenido: b"",
        }];
        assert!(escribir(&entradas, 0).is_err());
    }
}
