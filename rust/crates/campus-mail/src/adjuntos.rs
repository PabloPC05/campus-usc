//! Adjuntos: quién es adjunto de verdad y cómo se escribe en disco sin salirse del sitio.
//!
//! Dos reglas que este módulo existe para cumplir:
//!
//! 1. **La firma en línea no es un adjunto.** Una imagen con `Content-ID` que se pinta en el cuerpo
//!    se marca `incrustado` y no se descarga sola; si alguien la quiere, la pide por su índice.
//! 2. **Una descarga no escribe donde le digan.** El nombre que manda el remitente es **dato no
//!    confiable**: `../../.ssh/authorized_keys`, una ruta absoluta, un nombre reservado de Windows o
//!    un enlace simbólico no pueden acabar en una escritura fuera del directorio elegido. El nombre
//!    se sanea, el destino se comprueba y el fichero se crea con `create_new` (sin sobrescribir) y
//!    con permisos de propietario.
//!
//! Nada de esto abre una conexión: descargar es pedirle el adjunto al motor y escribir lo que
//! devuelva. La descarga es **explícita**, nunca parte de una búsqueda ni de una lectura.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::codificacion::{CodificacionError, base64_decodificar};
use crate::contrato::{Operacion, validar_respuesta};
use crate::motor::{MotorCorreo, MotorError};

/// El número máximo de caracteres de un nombre de fichero saneado.
pub const MAX_NOMBRE: usize = 120;

/// El máximo de bytes, que es lo que limita el sistema de ficheros (255 en la mayoría).
///
/// Sin esto, 120 caracteres de cuatro bytes son 480 bytes y la escritura falla con `ENAMETOOLONG`:
/// un nombre «seguro» que no se puede escribir no sirve de nada.
pub const MAX_BYTES_NOMBRE: usize = 200;

/// Los nombres que Windows no deja usar, ni con extensión.
const RESERVADOS: [&str; 25] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "CONIN$",
    "CONOUT$", "CLOCK$",
];

/// Por qué no se pudo descargar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DescargaError {
    /// El nombre no deja nada usable después de sanearlo.
    #[error("el nombre del adjunto no deja un fichero usable: {0}")]
    NombreInvalido(String),
    /// El destino se sale del directorio permitido.
    #[error("el destino se sale del directorio permitido: {}", .0.display())]
    FueraDelDirectorio(PathBuf),
    /// Ya hay algo en ese nombre, y sobrescribir no es cosa de una descarga.
    #[error("ya existe un fichero en {}", .0.display())]
    YaExiste(PathBuf),
    /// El adjunto pasa del tope del contrato.
    #[error("el adjunto de {bytes} bytes pasa del tope de {tope}")]
    DemasiadoGrande {
        /// Lo que mide.
        bytes: usize,
        /// El tope del contrato.
        tope: usize,
    },
    /// El motor dice unos bytes y manda otros.
    #[error("el adjunto declara {declarado} bytes y trae {real}")]
    TamanoIncoherente {
        /// Lo que declaró.
        declarado: usize,
        /// Lo que llegó.
        real: usize,
    },
    /// El contenido no es base64.
    #[error("{0}")]
    Base64(#[from] CodificacionError),
    /// El motor no pudo dar el adjunto.
    #[error("{0}")]
    Motor(#[from] MotorError),
    /// La respuesta del motor no cumple el contrato.
    #[error("la respuesta del adjunto no cumple el contrato: {0}")]
    Contrato(String),
    /// No se pudo escribir.
    #[error("no se pudo escribir el adjunto: {0}")]
    Escritura(String),
}

/// Sanea el nombre que propone el remitente hasta uno que se pueda escribir sin sorpresas.
///
/// No es cosmético: es la barrera contra una ruta relativa, una absoluta, un nombre reservado del
/// sistema o un nombre que empieza por punto. Cuando no queda nada, devuelve `adjunto`.
#[must_use]
pub fn nombre_seguro(propuesto: &str) -> String {
    // Solo el último componente: cualquier separador se descarta con todo lo que lleve delante.
    let ultimo = propuesto
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(propuesto)
        .trim();
    // Un `C:` de unidad también es una ruta, no un nombre.
    let sin_unidad = match ultimo.split_once(':') {
        Some((antes, despues)) if antes.len() == 1 => despues,
        _ => ultimo,
    };
    let mut limpio: String = sin_unidad
        .chars()
        .filter(|caracter| {
            !caracter.is_control() && !matches!(caracter, '<' | '>' | '"' | '|' | '?' | '*' | ':')
        })
        .collect();
    limpio = limpio
        .trim_matches(|caracter: char| caracter == '.' || caracter.is_whitespace())
        .to_string();
    if limpio.is_empty() {
        return "adjunto".to_owned();
    }
    if es_reservado(&limpio) {
        limpio = format!("_{limpio}");
    }
    if limpio.chars().count() > MAX_NOMBRE || limpio.len() > MAX_BYTES_NOMBRE {
        limpio = recortar_con_extension(&limpio);
    }
    if limpio.is_empty() {
        return "adjunto".to_owned();
    }
    limpio
}

fn es_reservado(nombre: &str) -> bool {
    let tallo = nombre
        .split_once('.')
        .map_or(nombre, |(antes, _)| antes)
        .to_ascii_uppercase();
    RESERVADOS.contains(&tallo.as_str())
}

fn recortar_con_extension(nombre: &str) -> String {
    let (tallo, extension) = match nombre.rsplit_once('.') {
        Some((tallo, extension)) if !tallo.is_empty() && extension.len() <= 16 => {
            (tallo, Some(extension))
        }
        _ => (nombre, None),
    };
    let hueco = extension.map_or(MAX_NOMBRE, |extension| {
        MAX_NOMBRE.saturating_sub(extension.len() + 1)
    });
    // Se corta por caracteres **y** por bytes: el sistema de ficheros cuenta bytes, no caracteres.
    let mut recortado = String::new();
    for caracter in tallo.chars().take(hueco) {
        let extra = caracter.len_utf8() + extension.map_or(0, |extension| extension.len() + 1);
        if recortado.len() + extra > MAX_BYTES_NOMBRE {
            break;
        }
        recortado.push(caracter);
    }
    match extension {
        Some(extension) => format!("{recortado}.{extension}"),
        None => recortado,
    }
}

/// El directorio donde se permite escribir, ya comprobado.
#[derive(Debug, Clone)]
pub struct DestinoDescarga {
    directorio: PathBuf,
}

impl DestinoDescarga {
    /// Abre un destino de descarga, creando el directorio si no existe.
    ///
    /// # Errors
    ///
    /// [`DescargaError::Escritura`] si el directorio no se puede crear o no es un directorio, o si
    /// su ruta no se puede resolver.
    pub fn nuevo(directorio: impl Into<PathBuf>) -> Result<Self, DescargaError> {
        let propuesto = directorio.into();
        std::fs::create_dir_all(&propuesto).map_err(|fallo| {
            DescargaError::Escritura(format!("no se pudo crear {}: {fallo}", propuesto.display()))
        })?;
        let absoluto = propuesto.canonicalize().map_err(|fallo| {
            DescargaError::Escritura(format!(
                "no se pudo resolver {}: {fallo}",
                propuesto.display()
            ))
        })?;
        if !absoluto.is_dir() {
            return Err(DescargaError::Escritura(format!(
                "{} no es un directorio",
                absoluto.display()
            )));
        }
        Ok(Self {
            directorio: absoluto,
        })
    }

    /// El directorio, ya resuelto.
    #[must_use]
    pub fn directorio(&self) -> &Path {
        &self.directorio
    }

    /// La ruta que le tocaría a ese nombre, comprobando que no se sale del directorio.
    ///
    /// # Errors
    ///
    /// [`DescargaError::FueraDelDirectorio`] si la ruta resuelta no cuelga del directorio.
    pub fn ruta_para(&self, nombre: &str) -> Result<PathBuf, DescargaError> {
        let seguro = nombre_seguro(nombre);
        let ruta = self.directorio.join(&seguro);
        let padre = ruta.parent().unwrap_or_else(|| Path::new(""));
        if padre != self.directorio {
            return Err(DescargaError::FueraDelDirectorio(ruta));
        }
        if ruta
            .components()
            .any(|componente| matches!(componente, std::path::Component::ParentDir))
        {
            return Err(DescargaError::FueraDelDirectorio(ruta));
        }
        Ok(ruta)
    }

    /// Escribe el adjunto con ese nombre y devuelve la ruta.
    ///
    /// # Errors
    ///
    /// [`DescargaError::DemasiadoGrande`] si pasa del tope,
    /// [`DescargaError::YaExiste`] si ya hay un fichero (o un enlace) en esa ruta,
    /// [`DescargaError::FueraDelDirectorio`] si el nombre intentara salirse, y
    /// [`DescargaError::Escritura`] si el sistema no deja escribir.
    pub fn escribir(&self, nombre: &str, datos: &[u8]) -> Result<PathBuf, DescargaError> {
        if datos.len() > crate::contrato::LIMITES.adjunto_bytes {
            return Err(DescargaError::DemasiadoGrande {
                bytes: datos.len(),
                tope: crate::contrato::LIMITES.adjunto_bytes,
            });
        }
        let ruta = self.ruta_para(nombre)?;
        let mut opciones = OpenOptions::new();
        opciones.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opciones.mode(0o600);
        }
        let mut fichero = match opciones.open(&ruta) {
            Ok(fichero) => fichero,
            Err(fallo) if fallo.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(DescargaError::YaExiste(ruta));
            }
            Err(fallo) => {
                return Err(DescargaError::Escritura(format!(
                    "no se pudo crear {}: {fallo}",
                    ruta.display()
                )));
            }
        };
        fichero.write_all(datos).map_err(|fallo| {
            DescargaError::Escritura(format!("no se pudo escribir {}: {fallo}", ruta.display()))
        })?;
        Ok(ruta)
    }
}

/// Pide un adjunto al motor y lo escribe en el destino, solo si se pide explícitamente.
///
/// La comprobación de tamaño no es decorativa: el contrato declara `bytes` y el contenido viaja en
/// base64, así que los dos números tienen que cuadrar antes de tocar el disco.
///
/// # Errors
///
/// Lo que devuelva el motor, más [`DescargaError::TamanoIncoherente`] si `bytes` no cuadra con el
/// contenido, [`DescargaError::Base64`] si el contenido no se decodifica y las de escritura.
pub fn descargar(
    motor: &dyn MotorCorreo,
    destino: &DestinoDescarga,
    id: &str,
    indice: usize,
) -> Result<PathBuf, DescargaError> {
    let solicitud = json!({ "id": id, "indice": indice });
    let respuesta = motor.adjunto(&solicitud)?;
    validar_respuesta(Operacion::Adjunto, &respuesta)
        .map_err(|fallo| DescargaError::Contrato(fallo.mensaje))?;
    let nombre = respuesta
        .get("nombre")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let declarado = respuesta
        .get("bytes")
        .and_then(serde_json::Value::as_u64)
        .and_then(|bytes| usize::try_from(bytes).ok())
        .unwrap_or_default();
    let contenido = respuesta
        .get("contenido")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let datos = base64_decodificar(contenido)?;
    if datos.len() != declarado {
        return Err(DescargaError::TamanoIncoherente {
            declarado,
            real: datos.len(),
        });
    }
    destino.escribir(nombre, &datos)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_nombre_con_ruta_se_queda_en_el_ultimo_componente() {
        assert_eq!(
            nombre_seguro("../../.ssh/authorized_keys"),
            "authorized_keys"
        );
        assert_eq!(nombre_seguro("/etc/passwd"), "passwd");
        assert_eq!(nombre_seguro("C:\\Users\\pablo\\acta.pdf"), "acta.pdf");
        assert_eq!(nombre_seguro("acta.pdf"), "acta.pdf");
        assert_eq!(nombre_seguro("  acta.pdf  "), "acta.pdf");
    }

    #[test]
    fn un_nombre_oculto_o_reservado_se_corrige() {
        assert_eq!(nombre_seguro(".bashrc"), "bashrc");
        assert_eq!(nombre_seguro(".."), "adjunto");
        assert_eq!(nombre_seguro(""), "adjunto");
        assert_eq!(nombre_seguro("CON"), "_CON");
        assert_eq!(nombre_seguro("con.txt"), "_con.txt");
        assert_eq!(nombre_seguro("LPT1.pdf"), "_LPT1.pdf");
        assert_eq!(nombre_seguro("nom:bre?.txt"), "nombre.txt");
        assert_eq!(nombre_seguro("a\u{0}b.txt"), "ab.txt");
    }

    #[test]
    fn los_nombres_reservados_del_sistema_se_corrige_todos() {
        for reservado in ["CONIN$", "CONOUT$", "CLOCK$", "nul", "COM9.txt"] {
            let seguro = nombre_seguro(reservado);
            assert!(seguro.starts_with('_'), "{reservado} -> {seguro}");
        }
    }

    #[test]
    fn un_nombre_de_cuatro_bytes_por_caracter_no_pasa_de_los_bytes_del_sistema() {
        let largo = format!("{}.txt", "😀".repeat(200));
        let seguro = nombre_seguro(&largo);
        assert!(seguro.len() <= MAX_BYTES_NOMBRE, "{} bytes", seguro.len());
        assert!(seguro.chars().count() <= MAX_NOMBRE);
    }

    #[test]
    fn un_nombre_larguisimo_se_recorta_y_conserva_la_extension() {
        let largo = format!("{}.pdf", "a".repeat(400));
        let seguro = nombre_seguro(&largo);
        assert!(seguro.chars().count() <= MAX_NOMBRE);
        assert!(
            std::path::Path::new(&seguro)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf")),
            "{seguro}"
        );
    }
}
