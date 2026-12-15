//! Las piezas comunes de los dos formatos de archivo que se empaquetan.
//!
//! Un artefacto es una carpeta con los ejecutables de sus componentes y sus ficheros de texto. Se
//! empaqueta en `.tar` (macOS y Linux) o en `.zip` (Windows, porque es lo que el sistema sabe
//! descomprimir sin instalar nada). Los dos escritores comparten esta estructura de entrada para
//! que un artefacto no pueda salir distinto según el formato.

use std::fmt::{Display, Formatter};

/// Un fichero que entra en el archivo, ya en memoria.
///
/// Se empaqueta desde memoria y no desde el disco a propósito: así lo que se comprime es
/// exactamente lo que se ha medido y hasheado, sin una segunda lectura que pueda discrepar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entrada<'a> {
    /// Nombre dentro del archivo, con separador `/` y sin `./` ni rutas absolutas.
    pub nombre: &'a str,
    /// Permisos POSIX (`0o644`, `0o755`). En `.zip` van en los atributos externos.
    pub modo: u32,
    /// El contenido.
    pub contenido: &'a [u8],
}

impl Entrada<'_> {
    /// `true` si el nombre es una ruta relativa sencilla: sin `..`, sin `/` inicial y sin `\`.
    fn nombre_seguro(&self) -> bool {
        !self.nombre.is_empty()
            && !self.nombre.starts_with('/')
            && !self.nombre.contains('\\')
            && !self
                .nombre
                .split('/')
                .any(|tramo| tramo == ".." || tramo.is_empty())
    }
}

/// Lo que puede ir mal al escribir un archivo. Los dos formatos fallan por lo mismo.
#[derive(Debug)]
pub(crate) enum Error {
    /// Un nombre no cabe en el formato (tar: 100 bytes) o no es una ruta relativa.
    Nombre {
        /// El nombre que se intentó escribir.
        nombre: String,
        /// El máximo que admite el formato, o 0 si el problema es la forma.
        maximo: usize,
    },
    /// La fecha no se puede representar en el formato.
    Fecha {
        /// Los segundos desde la época que se intentaron escribir.
        epoch: u64,
    },
}

impl Display for Error {
    fn fmt(&self, salida: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nombre { nombre, maximo: 0 } => write!(
                salida,
                "«{nombre}» no es una ruta relativa simple: sin `/` inicial, sin `..` y sin `\\`"
            ),
            Self::Nombre { nombre, maximo } => {
                write!(
                    salida,
                    "«{nombre}» no cabe en el formato: {maximo} bytes como máximo"
                )
            }
            Self::Fecha { epoch } => write!(
                salida,
                "la fecha {epoch} no se puede escribir en el formato (fuera del rango representable)"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Comprueba que todas las entradas se pueden escribir en un formato dado.
pub(crate) fn comprobar(entradas: &[Entrada<'_>], maximo_nombre: usize) -> Result<(), Error> {
    for entrada in entradas {
        if !entrada.nombre_seguro() {
            return Err(Error::Nombre {
                nombre: entrada.nombre.to_owned(),
                maximo: 0,
            });
        }
        if maximo_nombre > 0 && entrada.nombre.len() > maximo_nombre {
            return Err(Error::Nombre {
                nombre: entrada.nombre.to_owned(),
                maximo: maximo_nombre,
            });
        }
    }
    Ok(())
}

/// Los bytes que faltan para completar un bloque de `bloque` bytes.
pub(crate) fn relleno(longitud: u64, bloque: u64) -> usize {
    let resto = longitud % bloque;
    if resto == 0 {
        0
    } else {
        (bloque - resto) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechaza_nombres_que_salen_de_la_carpeta() {
        for nombre in ["", "/etc/passwd", "../fuera", "a/../b", "a//b", "a\\b"] {
            let entrada = Entrada {
                nombre,
                modo: 0o644,
                contenido: b"",
            };
            assert!(!entrada.nombre_seguro(), "«{nombre}» debería rechazarse");
        }
        for nombre in ["LEEME.md", "campus-usc-mcp", "bin/campus-usc-mcp"] {
            let entrada = Entrada {
                nombre,
                modo: 0o755,
                contenido: b"",
            };
            assert!(entrada.nombre_seguro(), "«{nombre}» debería aceptarse");
        }
    }

    #[test]
    fn el_relleno_cuadra() {
        assert_eq!(relleno(0, 512), 0);
        assert_eq!(relleno(1, 512), 511);
        assert_eq!(relleno(512, 512), 0);
        assert_eq!(relleno(513, 512), 511);
    }

    #[test]
    fn un_nombre_largo_se_rechaza_con_su_maximo() {
        let largo = "x".repeat(101);
        let entradas = [Entrada {
            nombre: &largo,
            modo: 0o644,
            contenido: b"",
        }];
        match comprobar(&entradas, 100) {
            Err(Error::Nombre { maximo, .. }) => assert_eq!(maximo, 100),
            otro => panic!("se esperaba un error de nombre: {otro:?}"),
        }
    }
}
