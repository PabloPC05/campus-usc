//! Escribir un archivo privado de una vez, legible solo por su dueño.
//!
//! Los datos personales que este crate guarda fuera de su caché —la credencial del Campus, la
//! generación de la sesión— no son todos secretos, pero son de una persona: nadie más debería poder
//! leerlos, y un corte a mitad de escritura no puede dejar un archivo a medias que la siguiente
//! lectura tome por bueno.
//!
//! Las tres reglas, portadas de `campus_usc_core.private_file` (#34):
//!
//! * el temporal se crea en la **misma** carpeta (un `rename` entre sistemas de archivos distintos
//!   no es atómico), con 0600 **antes** de escribir nada;
//! * solo entonces ocupa su sitio, con `rename`, que es atómico;
//! * si algo falla, el archivo anterior sigue como estaba y no queda basura.
//!
//! En Windows no hay bits de permiso POSIX (`chmod` solo mueve el de solo lectura), así que allí se
//! hace lo que se puede y el resto lo decide la ACL de NTFS: la escritura atómica es la misma.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::azar;

/// Crea un archivo nuevo y exclusivo, 0600 donde eso signifique algo.
pub(crate) fn crear_exclusivo(ruta: &Path) -> std::io::Result<fs::File> {
    let mut opciones = fs::OpenOptions::new();
    opciones.write(true).create_new(true);
    aplicar_modo(&mut opciones);
    opciones.open(ruta)
}

#[cfg(unix)]
fn aplicar_modo(opciones: &mut fs::OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt as _;

    opciones.mode(0o600);
}

#[cfg(not(unix))]
fn aplicar_modo(_opciones: &mut fs::OpenOptions) {}

/// Deja `ruta` con `modo` (0700 en carpetas, 0600 en archivos), ignorando el fallo: la escritura
/// atómica y el 0600 de creación ya protegen el contenido.
pub(crate) fn permisos_de(ruta: &Path, modo: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let _ = fs::set_permissions(ruta, fs::Permissions::from_mode(modo));
    }
    #[cfg(not(unix))]
    {
        let _ = (ruta, modo);
    }
}

/// Escribe `texto` en `ruta` de una vez y legible solo por su dueño.
pub(crate) fn escribir_privado(ruta: &Path, texto: &str) -> std::io::Result<()> {
    let Some(carpeta) = ruta.parent() else {
        return Err(std::io::Error::other("sin carpeta"));
    };
    fs::create_dir_all(carpeta)?;
    permisos_de(carpeta, 0o700);
    let temporal = carpeta.join(format!(".{}-{}.tmp", nombre_de(ruta), azar::hex(8)));
    let mut fichero = crear_exclusivo(&temporal)?;
    let escrito = fichero
        .write_all(texto.as_bytes())
        .and_then(|()| fichero.sync_all());
    drop(fichero);
    if let Err(error) = escrito {
        let _ = fs::remove_file(&temporal);
        return Err(error);
    }
    fs::rename(&temporal, ruta)
}

/// El nombre del archivo, para los mensajes y para el temporal.
pub(crate) fn nombre_de(ruta: &Path) -> String {
    ruta.file_name().map_or_else(
        || "archivo".to_owned(),
        |nombre| nombre.to_string_lossy().into_owned(),
    )
}

/// `~/algo` como lo entendería una persona.
pub(crate) fn expandir_inicio(ruta: &str) -> PathBuf {
    if let (Some(resto), Some(casa)) = (ruta.strip_prefix("~/"), std::env::var_os("HOME")) {
        return PathBuf::from(casa).join(resto);
    }
    PathBuf::from(ruta)
}
