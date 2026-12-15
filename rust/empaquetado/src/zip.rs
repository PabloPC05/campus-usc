//! Escritor de `.zip` sin comprimir (método «stored») y determinista.
//!
//! Windows descomprime `.zip` sin instalar nada —`Expand-Archive`, el Explorador, `tar.exe`— y no
//! descomprime `.tar` con doble clic. Por eso Windows lleva zip y macOS/Linux llevan tar.
//!
//! Sin compresión por la misma razón que el tar: deflate es una dependencia grande para una
//! herramienta de desarrollo, y un binario de Rust ya viene comprimido por dentro. Lo que sí se
//! cuida es el determinismo: fecha fija, sin extra fields, sin comentario y atributos externos con
//! el modo POSIX para que quien descomprima en un sistema con permisos se lleve el `0755`.

use crate::archivo::{Entrada, Error};
use crate::crc32::crc32;

const FIRMA_LOCAL: u32 = 0x0403_4b50;
const FIRMA_CENTRAL: u32 = 0x0201_4b50;
const FIRMA_FIN: u32 = 0x0605_4b50;
/// Versión 2.0, hecha en Unix (3): así los atributos externos llevan el modo POSIX.
const HECHO_EN: u16 = 0x0314;
const VERSION_NEEDED: u16 = 20;
const METODO_STORED: u16 = 0;

/// Escribe las entradas como un `.zip` sin comprimir.
///
/// # Errors
///
/// Si un nombre no es una ruta relativa simple, si la fecha no se puede representar o si el
/// contenido no cabe en ZIP (sin zip64, 4 GiB por fichero).
pub(crate) fn escribir(entradas: &[Entrada<'_>], epoch: u64) -> Result<Vec<u8>, Error> {
    crate::archivo::comprobar(entradas, 0)?;
    if entradas
        .iter()
        .any(|entrada| u32::try_from(entrada.contenido.len()).is_err())
    {
        return Err(Error::Nombre {
            nombre: "contenido de más de 4 GiB".to_owned(),
            maximo: 0,
        });
    }
    let (hora, fecha) = fecha_dos(epoch)?;
    let total_entradas = u16::try_from(entradas.len()).map_err(|_| Error::Nombre {
        nombre: "demasiados ficheros para un zip sin zip64".to_owned(),
        maximo: 0,
    })?;

    let mut local = Vec::new();
    let mut central = Vec::new();
    for entrada in entradas {
        let nombre = entrada.nombre.as_bytes();
        let tamano = u32::try_from(entrada.contenido.len()).unwrap_or(u32::MAX);
        let crc = crc32(entrada.contenido);
        let desplazamiento = u32::try_from(local.len()).unwrap_or(u32::MAX);
        // Bit 11: el nombre va en UTF-8. Sin él, un nombre con acentos se lee como CP437 y sale
        // con mojibake en herramientas que sí respetan el estándar (Python `zipfile`, por ejemplo).
        let banderas: u16 = if entrada.nombre.is_ascii() { 0 } else { 0x0800 };

        // Cabecera local.
        local.extend_from_slice(&FIRMA_LOCAL.to_le_bytes());
        local.extend_from_slice(&VERSION_NEEDED.to_le_bytes());
        local.extend_from_slice(&banderas.to_le_bytes());
        local.extend_from_slice(&METODO_STORED.to_le_bytes());
        local.extend_from_slice(&hora.to_le_bytes());
        local.extend_from_slice(&fecha.to_le_bytes());
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&tamano.to_le_bytes());
        local.extend_from_slice(&tamano.to_le_bytes());
        local.extend_from_slice(&(nombre.len() as u16).to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes()); // extra
        local.extend_from_slice(nombre);
        local.extend_from_slice(entrada.contenido);

        // Entrada del directorio central.
        central.extend_from_slice(&FIRMA_CENTRAL.to_le_bytes());
        central.extend_from_slice(&HECHO_EN.to_le_bytes());
        central.extend_from_slice(&VERSION_NEEDED.to_le_bytes());
        central.extend_from_slice(&banderas.to_le_bytes());
        central.extend_from_slice(&METODO_STORED.to_le_bytes());
        central.extend_from_slice(&hora.to_le_bytes());
        central.extend_from_slice(&fecha.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&tamano.to_le_bytes());
        central.extend_from_slice(&tamano.to_le_bytes());
        central.extend_from_slice(&(nombre.len() as u16).to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes()); // extra
        central.extend_from_slice(&0_u16.to_le_bytes()); // comentario
        central.extend_from_slice(&0_u16.to_le_bytes()); // disco
        central.extend_from_slice(&0_u16.to_le_bytes()); // atributos internos
        // Atributos externos: modo POSIX en la mitad alta, con el bit de fichero normal.
        central.extend_from_slice(&((entrada.modo | 0o100_000) << 16).to_le_bytes());
        central.extend_from_slice(&desplazamiento.to_le_bytes());
        central.extend_from_slice(nombre);
    }

    let tamano_central = u32::try_from(central.len()).map_err(|_| Error::Nombre {
        nombre: "directorio central de más de 4 GiB".to_owned(),
        maximo: 0,
    })?;
    let inicio_central = u32::try_from(local.len()).map_err(|_| Error::Nombre {
        nombre: "archivo de más de 4 GiB".to_owned(),
        maximo: 0,
    })?;

    local.extend_from_slice(&central);
    local.extend_from_slice(&FIRMA_FIN.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes()); // este disco
    local.extend_from_slice(&0_u16.to_le_bytes()); // disco del central
    local.extend_from_slice(&total_entradas.to_le_bytes());
    local.extend_from_slice(&total_entradas.to_le_bytes());
    local.extend_from_slice(&tamano_central.to_le_bytes());
    local.extend_from_slice(&inicio_central.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes()); // comentario
    Ok(local)
}

/// La hora y la fecha en el formato de MS-DOS: dos segundos de resolución, desde 1980.
fn fecha_dos(epoch: u64) -> Result<(u16, u16), Error> {
    let fecha = crate::fechas::desde_epoch(epoch);
    let (mut anio, mut mes, mut dia) = (fecha.anio, fecha.mes, fecha.dia);
    if anio < 1980 {
        // ZIP no sabe escribir fechas anteriores a 1980: se fija el mínimo en vez de mentir.
        anio = 1980;
        mes = 1;
        dia = 1;
    }
    if anio > 2107 {
        return Err(Error::Fecha { epoch });
    }
    let hora = fecha.hora;
    // El campo de segundos de MS-DOS guarda medios segundos: 0..29.
    let segundo = fecha.segundo / 2;
    let hora_dos = ((hora as u16) << 11) | ((fecha.minuto as u16) << 5) | (segundo as u16);
    let fecha_dos = (((anio - 1980) as u16) << 9) | ((mes as u16) << 5) | (dia as u16);
    Ok((hora_dos, fecha_dos))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entradas() -> Vec<Entrada<'static>> {
        vec![
            Entrada {
                nombre: "campus-usc-mcp.exe",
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
        let uno = escribir(&entradas(), 1_765_000_000).expect("zip");
        let otro = escribir(&entradas(), 1_765_000_000).expect("zip");
        assert_eq!(uno, otro);
    }

    #[test]
    fn empieza_por_la_firma_local_y_acaba_por_la_del_fin() {
        let datos = escribir(&entradas(), 1_765_000_000).expect("zip");
        assert_eq!(&datos[..4], &FIRMA_LOCAL.to_le_bytes());
        let ultimo = &datos[datos.len() - 22..datos.len() - 18];
        assert_eq!(ultimo, &FIRMA_FIN.to_le_bytes());
        let entradas_declaradas =
            u16::from_le_bytes([datos[datos.len() - 12], datos[datos.len() - 11]]);
        assert_eq!(entradas_declaradas, 2);
    }

    #[test]
    fn el_contenido_va_tal_cual_sin_comprimir() {
        let datos = escribir(&entradas(), 1_765_000_000).expect("zip");
        assert!(
            datos
                .windows(b"binario falso".len())
                .any(|ventana| ventana == b"binario falso")
        );
    }

    // Las fechas de MS-DOS son campos empaquetados en bits: la prueba se lee mejor escribiéndolas
    // como los campos que son (año, mes, día) que en hexadecimal.
    #[allow(clippy::decimal_bitwise_operands)]
    #[test]
    fn la_fecha_de_dos_cuadra_con_fechas_conocidas() {
        // 1980-01-01 00:00:00 UTC
        assert_eq!(fecha_dos(315_532_800).expect("fecha"), (0, (1 << 5) | 1));
        // 2025-12-06 05:46:40 UTC — epoch 1765000000, segundos pares (40).
        let (hora, fecha) = fecha_dos(1_765_000_000).expect("fecha");
        assert_eq!(fecha, ((2025 - 1980) << 9) | (12 << 5) | 6);
        assert_eq!(hora, (5 << 11) | (46 << 5) | 20);
    }

    #[test]
    fn antes_de_1980_se_satura_y_despues_de_2107_se_rechaza() {
        let (_, fecha) = fecha_dos(0).expect("epoch 0 se satura");
        assert_eq!(fecha, (1 << 5) | 1, "1980-01-01");
        assert!(fecha_dos(5_000_000_000).is_err());
    }

    #[test]
    fn los_atributos_llevan_el_modo_posix() {
        let datos = escribir(&entradas(), 1_765_000_000).expect("zip");
        // El primer registro del directorio central está tras la cabecera local y su contenido.
        let inicio = datos
            .windows(4)
            .position(|ventana| ventana == FIRMA_CENTRAL.to_le_bytes())
            .expect("directorio central");
        let atributos = u32::from_le_bytes([
            datos[inicio + 38],
            datos[inicio + 39],
            datos[inicio + 40],
            datos[inicio + 41],
        ]);
        assert_eq!(atributos, (0o100_755) << 16);
    }

    #[test]
    fn un_nombre_con_acentos_va_marcado_como_utf8() {
        let entradas = [Entrada {
            nombre: "ñandú/LEEME.md",
            modo: 0o644,
            contenido: b"lee esto",
        }];
        let datos = escribir(&entradas, 1_765_000_000).expect("zip");
        let banderas_local = u16::from_le_bytes([datos[6], datos[7]]);
        assert_eq!(
            banderas_local & 0x0800,
            0x0800,
            "bit 11 en la cabecera local"
        );
        let inicio = datos
            .windows(4)
            .position(|ventana| ventana == FIRMA_CENTRAL.to_le_bytes())
            .expect("directorio central");
        let banderas_central = u16::from_le_bytes([datos[inicio + 8], datos[inicio + 9]]);
        assert_eq!(
            banderas_central & 0x0800,
            0x0800,
            "bit 11 en el directorio central"
        );

        let ascii = [Entrada {
            nombre: "LEEME.md",
            modo: 0o644,
            contenido: b"lee esto",
        }];
        let datos = escribir(&ascii, 1_765_000_000).expect("zip");
        assert_eq!(u16::from_le_bytes([datos[6], datos[7]]) & 0x0800, 0);
    }

    // `unzip -t` verifica el CRC de cada entrada: si el CRC-32 propio estuviera mal, aquí falla.
    #[test]
    fn unzip_verifica_el_archivo() {
        use std::process::Command;

        if Command::new("unzip").arg("-v").output().is_err() {
            eprintln!("omitida: no hay `unzip` en este sistema");
            return;
        }
        let datos = escribir(&entradas(), 1_765_000_000).expect("zip");
        let ruta = std::env::temp_dir().join(format!("campus-zip-{}.zip", std::process::id()));
        std::fs::write(&ruta, &datos).expect("escribir el zip");
        let salida = Command::new("unzip")
            .arg("-t")
            .arg(&ruta)
            .output()
            .expect("ejecutar unzip");
        std::fs::remove_file(&ruta).ok();
        assert!(
            salida.status.success(),
            "unzip encontró un error: {}",
            String::from_utf8_lossy(&salida.stdout)
        );
        assert!(
            String::from_utf8_lossy(&salida.stdout).contains("No errors detected"),
            "unzip tiene que decir que no hay errores"
        );
    }

    #[test]
    fn un_nombre_con_punto_punto_se_rechaza() {
        let entradas = [Entrada {
            nombre: "../fuera",
            modo: 0o644,
            contenido: b"",
        }];
        assert!(escribir(&entradas, 0).is_err());
    }
}
