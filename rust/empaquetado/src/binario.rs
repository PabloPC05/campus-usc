//! Qué es el fichero que se empaqueta: contenedor y arquitectura, leídos de sus primeros bytes.
//!
//! Sin esto, `empaquetar` acepta cualquier cosa: se puede meter un Mach-O de macOS en un artefacto
//! que dice `windows-x64`, y el manifiesto afirmaría un triple que el fichero no tiene. La revisión
//! del piloto lo encontró: la comprobación del manifiesto era circular, porque el manifiesto lo
//! escribe esta misma herramienta desde su tabla de destinos.
//!
//! La comprobación de aquí **no** es circular: mira el fichero. No ejecuta nada y no necesita el
//! sistema del destino; basta con leer las cabeceras de Mach-O, ELF y PE.

use crate::destinos::Destino;

/// El contenedor de un ejecutable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Contenedor {
    /// Mach-O (macOS).
    MachO,
    /// ELF (Linux).
    Elf,
    /// PE/COFF (Windows).
    Pe,
}

impl Contenedor {
    fn nombre(self) -> &'static str {
        match self {
            Self::MachO => "Mach-O (macOS)",
            Self::Elf => "ELF (Linux)",
            Self::Pe => "PE (Windows)",
        }
    }

    /// El contenedor que corresponde a la plataforma del destino.
    fn esperado(destino: Destino) -> Self {
        match destino.plataforma {
            "darwin" => Self::MachO,
            "linux" => Self::Elf,
            _ => Self::Pe,
        }
    }
}

/// Lo que se ha podido leer del fichero.
#[derive(Clone, Debug)]
pub(crate) struct Descripcion {
    /// El contenedor.
    pub(crate) contenedor: Contenedor,
    /// Las arquitecturas que lleva dentro: una, o varias si es un binario universal.
    pub(crate) maquinas: Vec<&'static str>,
    /// Si es un binario universal (varias arquitecturas en el mismo fichero).
    pub(crate) universal: bool,
}

impl Descripcion {
    fn texto(&self) -> String {
        let maquinas = if self.maquinas.is_empty() {
            "arquitectura desconocida".to_owned()
        } else {
            self.maquinas.join("+")
        };
        let universal = if self.universal { ", universal" } else { "" };
        format!("{} {maquinas}{universal}", self.contenedor.nombre())
    }
}

/// Lee el contenedor y las arquitecturas de los primeros bytes.
///
/// # Errors
///
/// Si el fichero no es un ejecutable de los tres que se distribuyen.
pub(crate) fn describir(bytes: &[u8]) -> Result<Descripcion, String> {
    if bytes.starts_with(&[0x7F, b'E', b'L', b'F']) {
        return describir_elf(bytes);
    }
    if bytes.starts_with(&[0xCF, 0xFA, 0xED, 0xFE]) || bytes.starts_with(&[0xCE, 0xFA, 0xED, 0xFE])
    {
        return describir_macho(bytes);
    }
    if bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        return describir_universal(bytes);
    }
    if bytes.starts_with(b"MZ") {
        return describir_pe(bytes);
    }
    Err(
        "no es un ejecutable Mach-O, ELF ni PE: ¿seguro que es el binario y no un script o un \
         fichero de texto?"
            .to_owned(),
    )
}

fn describir_elf(bytes: &[u8]) -> Result<Descripcion, String> {
    let maquina = match bytes.get(18..20) {
        Some(campo) => match (bytes.get(5), campo[0], campo[1]) {
            // e_ident[EI_DATA] = 1 es little-endian; el resto de los casos se lee al revés.
            (Some(1), bajo, alto) => u16::from_le_bytes([bajo, alto]),
            (Some(_), bajo, alto) => u16::from_be_bytes([bajo, alto]),
            (None, _, _) => return Err("el ELF no llega al campo de máquina".to_owned()),
        },
        None => return Err("el ELF está truncado".to_owned()),
    };
    let maquina = match maquina {
        0x3E => "x86_64",
        0xB7 => "arm64",
        otra => {
            return Err(format!(
                "ELF para una máquina que no se distribuye (0x{otra:04X})"
            ));
        }
    };
    Ok(Descripcion {
        contenedor: Contenedor::Elf,
        maquinas: vec![maquina],
        universal: false,
    })
}

fn describir_macho(bytes: &[u8]) -> Result<Descripcion, String> {
    let campo = bytes
        .get(4..8)
        .ok_or_else(|| "el Mach-O está truncado".to_owned())?;
    let cpu = u32::from_le_bytes([campo[0], campo[1], campo[2], campo[3]]);
    let maquina = match cpu {
        0x0100_0007 => "x86_64",
        0x0100_000C => "arm64",
        otra => {
            return Err(format!(
                "Mach-O para una CPU que no se distribuye (0x{otra:08X}); ¿un binario de 32 bits?"
            ));
        }
    };
    Ok(Descripcion {
        contenedor: Contenedor::MachO,
        maquinas: vec![maquina],
        universal: false,
    })
}

fn describir_universal(bytes: &[u8]) -> Result<Descripcion, String> {
    let cuenta = bytes
        .get(4..8)
        .map(|campo| u32::from_be_bytes([campo[0], campo[1], campo[2], campo[3]]))
        .ok_or_else(|| "el Mach-O universal está truncado".to_owned())?;
    let mut maquinas = Vec::new();
    for indice in 0..cuenta.min(8) {
        let base = 8 + indice as usize * 20;
        let Some(campo) = bytes.get(base..base + 4) else {
            return Err("el Mach-O universal está truncado".to_owned());
        };
        let cpu = u32::from_be_bytes([campo[0], campo[1], campo[2], campo[3]]);
        match cpu {
            0x0100_0007 => maquinas.push("x86_64"),
            0x0100_000C => maquinas.push("arm64"),
            _ => {}
        }
    }
    if maquinas.is_empty() {
        return Err(
            "el Mach-O universal no lleva ninguna arquitectura que se distribuya".to_owned(),
        );
    }
    Ok(Descripcion {
        contenedor: Contenedor::MachO,
        maquinas,
        universal: true,
    })
}

fn describir_pe(bytes: &[u8]) -> Result<Descripcion, String> {
    let desplazamiento = bytes
        .get(0x3C..0x40)
        .map(|campo| u32::from_le_bytes([campo[0], campo[1], campo[2], campo[3]]) as usize)
        .ok_or_else(|| "el PE está truncado antes de la cabecera".to_owned())?;
    let firma = bytes
        .get(desplazamiento..desplazamiento + 4)
        .ok_or_else(|| "el PE apunta a una cabecera que no está".to_owned())?;
    if firma != b"PE\0\0" {
        return Err("el fichero empieza por MZ pero no es un PE".to_owned());
    }
    let campo = bytes
        .get(desplazamiento + 4..desplazamiento + 6)
        .ok_or_else(|| "el PE está truncado en la máquina".to_owned())?;
    let maquina = match u16::from_le_bytes([campo[0], campo[1]]) {
        0x8664 => "x86_64",
        0xAA64 => "arm64",
        otra => {
            return Err(format!(
                "PE para una máquina que no se distribuye (0x{otra:04X})"
            ));
        }
    };
    Ok(Descripcion {
        contenedor: Contenedor::Pe,
        maquinas: vec![maquina],
        universal: false,
    })
}

/// Comprueba que la descripción corresponde al destino.
///
/// # Errors
///
/// Si el contenedor no es el del sistema o la fichero no lleva la arquitectura del destino.
pub(crate) fn comprobar(descripcion: &Descripcion, destino: Destino) -> Result<String, String> {
    let esperado = Contenedor::esperado(destino);
    if descripcion.contenedor != esperado {
        return Err(format!(
            "el binario es {} y el destino {} espera {}: no se empaqueta un ejecutable con el \
             nombre del sistema equivocado",
            descripcion.contenedor.nombre(),
            destino.id,
            esperado.nombre()
        ));
    }
    if !descripcion.maquinas.contains(&destino.maquina) {
        return Err(format!(
            "el binario lleva {} y el destino {} es de {}: el artefacto diría un triple que el \
             fichero no tiene",
            descripcion.texto(),
            destino.id,
            destino.maquina
        ));
    }
    Ok(descripcion.texto())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::buscar;

    fn elf(maquina: u16) -> Vec<u8> {
        let mut bytes = vec![0_u8; 64];
        bytes[..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
        bytes[4] = 2; // 64 bits
        bytes[5] = 1; // little-endian
        bytes[18..20].copy_from_slice(&maquina.to_le_bytes());
        bytes
    }

    fn macho(cpu: u32) -> Vec<u8> {
        let mut bytes = vec![0_u8; 32];
        bytes[..4].copy_from_slice(&[0xCF, 0xFA, 0xED, 0xFE]);
        bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
        bytes
    }

    fn pe(maquina: u16) -> Vec<u8> {
        let mut bytes = vec![0_u8; 128];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&(64_u32).to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&maquina.to_le_bytes());
        bytes
    }

    #[test]
    fn reconoce_los_tres_contenedores() {
        assert_eq!(
            describir(&elf(0x3E)).expect("elf").contenedor,
            Contenedor::Elf
        );
        assert_eq!(
            describir(&macho(0x0100_000C)).expect("macho").contenedor,
            Contenedor::MachO
        );
        assert_eq!(
            describir(&pe(0x8664)).expect("pe").contenedor,
            Contenedor::Pe
        );
    }

    #[test]
    fn reconoce_la_arquitectura() {
        assert_eq!(describir(&elf(0xB7)).expect("arm").maquinas, ["arm64"]);
        assert_eq!(describir(&pe(0xAA64)).expect("arm").maquinas, ["arm64"]);
        assert_eq!(
            describir(&macho(0x0100_0007)).expect("intel").maquinas,
            ["x86_64"]
        );
    }

    #[test]
    fn un_universal_lleva_las_dos() {
        let mut bytes = vec![0_u8; 8 + 2 * 20];
        bytes[..4].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
        bytes[4..8].copy_from_slice(&2_u32.to_be_bytes());
        bytes[8..12].copy_from_slice(&0x0100_0007_u32.to_be_bytes());
        bytes[28..32].copy_from_slice(&0x0100_000C_u32.to_be_bytes());
        let descripcion = describir(&bytes).expect("universal");
        assert!(descripcion.universal);
        assert_eq!(descripcion.maquinas, ["x86_64", "arm64"]);
        assert_eq!(
            comprobar(&descripcion, buscar("macos-arm64").expect("d")).expect("vale"),
            "Mach-O (macOS) x86_64+arm64, universal"
        );
    }

    #[test]
    fn un_script_no_es_un_ejecutable() {
        let error = describir(b"#!/bin/sh\necho hola\n").expect_err("tiene que fallar");
        assert!(error.contains("no es un ejecutable"), "{error}");
    }

    #[test]
    fn un_macho_no_pasa_por_un_artefacto_de_windows() {
        let descripcion = describir(&macho(0x0100_000C)).expect("macho");
        let error = comprobar(&descripcion, buscar("windows-x64").expect("d"))
            .expect_err("tiene que fallar");
        assert!(error.contains("PE (Windows)"), "{error}");
        let otro = comprobar(&descripcion, buscar("macos-x64").expect("d"))
            .expect_err("la arquitectura no coincide");
        assert!(otro.contains("x86_64"), "{otro}");
    }

    #[test]
    fn los_ficheros_truncados_no_panican() {
        for bytes in [
            vec![],
            vec![0x7F, b'E'],
            vec![0x7F, b'E', b'L', b'F'],
            vec![b'M', b'Z'],
            vec![0xCF, 0xFA, 0xED, 0xFE],
            vec![0xCA, 0xFE, 0xBA, 0xBE],
        ] {
            assert!(describir(&bytes).is_err(), "no puede aceptar {bytes:?}");
        }
    }
}
