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
//! Los permisos no se ponen aquí sino en [`crate::permisos`], que sí sabe lo que es un archivo
//! 0600 en Unix y qué herencia hay que cerrar con `icacls` en Windows. La escritura atómica es la
//! misma en los dos.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::azar;
use crate::permisos::{preparar_directorio, proteger_archivo};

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

/// Escribe `texto` en `ruta` de una vez y legible solo por su dueño.
pub(crate) fn escribir_privado(ruta: &Path, texto: &str) -> std::io::Result<()> {
    let Some(carpeta) = ruta.parent() else {
        return Err(std::io::Error::other("sin carpeta"));
    };
    fs::create_dir_all(carpeta)?;
    preparar_directorio(carpeta)?;
    let temporal = carpeta.join(format!(".{}-{}.tmp", nombre_de(ruta), azar::hex(8)));
    // El 0600 de `crear_exclusivo` depende del `umask`; esto lo deja exacto, y en Windows es lo que
    // cierra la herencia de la ACL. El temporal nunca llega a existir con más permisos que estos.
    let mut fichero = crear_exclusivo(&temporal)?;
    let escrito = proteger_archivo(&temporal)
        .and_then(|()| fichero.write_all(texto.as_bytes()))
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
