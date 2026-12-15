//! Los permisos del sistema de archivos, plataforma a plataforma.
//!
//! En Unix es `0600` para el archivo y `0700` para la carpeta. En Windows no hay `chmod`: la
//! herencia de la carpeta de datos deja entrar a más gente de la que debería, así que la carpeta se
//! cierra con `icacls` a la cuenta actual, sin `unsafe` propio y con el resultado comprobado.
//!
//! Lo que esto **no** es: una auditoría de la ACL. En Windows [`es_privado`] ejecuta `icacls` y
//! busca en el texto de la respuesta los grupos amplios conocidos (`Everyone`, `BUILTIN\Users`,
//! `Usuarios`, `AUTENTICADO`); una ACL rara que no los nombre pasaría la comprobación. Sirve para
//! detectar el caso normal —la herencia de `C:\Users\<persona>` abierta a `Users`—, no para
//! certificar una máquina. En Unix sí se leen los bits de permiso de verdad.
//!
//! Ninguna de estas funciones crea nada: trabajan sobre rutas que ya existen, y devuelven el error
//! del sistema de archivos tal cual en vez de tragárselo.

use std::io;
use std::path::Path;

/// Los permisos de una carpeta de datos: solo su dueño puede entrar, listarla y recorrerla.
pub const MODO_DIRECTORIO: u32 = 0o700;

/// Los permisos de un archivo con datos de una persona: solo su dueño lo lee y lo escribe.
pub const MODO_ARCHIVO: u32 = 0o600;

/// Deja `ruta` con los permisos de una carpeta privada.
///
/// En Unix pone `0700`. En Windows quita la herencia y concede control total solo a la cuenta
/// actual, con `icacls`.
///
/// # Errors
///
/// El error del sistema de archivos si la ruta no existe o no se puede cambiar; en Windows, además,
/// si `icacls` no está o termina con error.
pub fn preparar_directorio(ruta: &Path) -> io::Result<()> {
    aplicar(ruta, MODO_DIRECTORIO)
}

/// Deja `ruta` con los permisos de un archivo privado.
///
/// En Unix pone `0600`. En Windows cierra la herencia y concede el archivo solo a la cuenta actual.
///
/// # Errors
///
/// Las mismas que [`preparar_directorio`].
pub fn proteger_archivo(ruta: &Path) -> io::Result<()> {
    aplicar(ruta, MODO_ARCHIVO)
}

/// Si solo su dueño puede mirar dentro.
///
/// En Unix compara los bits de permiso (`modo & 0o077 == 0`, igual para archivo y carpeta). En
/// Windows le pregunta a `icacls` y lee el texto de la respuesta, con las limitaciones que cuenta el
/// módulo.
///
/// # Errors
///
/// Si la ruta no existe o no se puede consultar.
pub fn es_privado(ruta: &Path) -> io::Result<bool> {
    privado(ruta)
}

/// El modo POSIX de `ruta`, en `u32`, con los bits de tipo de archivo ya quitados.
///
/// En Windows no hay nada equivalente —la ACL no se traduce a un número— y devuelve `Ok(None)`.
///
/// # Errors
///
/// Si la ruta no existe o no se puede consultar.
pub fn modo_de(ruta: &Path) -> io::Result<Option<u32>> {
    modo(ruta)
}

// --- Unix ---------------------------------------------------------------------------------------

#[cfg(unix)]
fn aplicar(ruta: &Path, modo: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(modo))
}

#[cfg(unix)]
fn modo(ruta: &Path) -> io::Result<Option<u32>> {
    use std::os::unix::fs::PermissionsExt as _;

    Ok(Some(std::fs::metadata(ruta)?.permissions().mode() & 0o777))
}

/// Los bits de permiso de «grupo» y de «otros»: si alguno está encendido, la ruta no es privada.
#[cfg(unix)]
const MASCARA_AJENOS: u32 = 0o077;

#[cfg(unix)]
fn privado(ruta: &Path) -> io::Result<bool> {
    // Los tres bits de «grupo» y «otros» a cero, y el dueño entra: es la misma cuenta para un
    // archivo 0600 y para una carpeta 0700, así que una sola comparación sirve para las dos.
    Ok(match modo(ruta)? {
        Some(modo) => modo & MASCARA_AJENOS == 0,
        None => false,
    })
}

// --- Windows ------------------------------------------------------------------------------------

/// El programa con el que se cierran los permisos en Windows.
#[cfg(windows)]
const ICACLS: &str = "icacls";

/// Los grupos amplios que, si aparecen en la salida de `icacls`, dejan la ruta en no privada.
///
/// En minúsculas porque la comparación es textual y no distingue mayúsculas: `Todos`/`Everyone` es
/// el mismo grupo con distinto idioma de sistema, y `Usuarios` es `Users` en español.
#[cfg(windows)]
const GRUPOS_AMPLIOS: [&str; 4] = ["everyone", "builtin\\users", "usuarios", "autenticado"];

#[cfg(windows)]
fn aplicar(ruta: &Path, _modo: u32) -> io::Result<()> {
    // En Windows la herencia se cierra siempre; `(OI)(CI)` solo tiene sentido en una carpeta, y
    // eso lo dice el sistema de archivos, no el número de modo (que allí no existe).
    let carpeta = std::fs::metadata(ruta)?.is_dir();
    let cuenta = cuenta_actual()?;
    let permiso = if carpeta {
        format!("{cuenta}:(OI)(CI)F")
    } else {
        format!("{cuenta}:F")
    };
    let argumentos = [
        ruta.as_os_str().to_owned(),
        std::ffi::OsString::from("/inheritance:r"),
        std::ffi::OsString::from("/grant:r"),
        std::ffi::OsString::from(permiso),
    ];
    icacls(&argumentos).map(|_| ())
}

#[cfg(windows)]
fn modo(ruta: &Path) -> io::Result<Option<u32>> {
    // Se comprueba que la ruta está —el mismo error que da Unix cuando no está— y aun así no hay
    // número que devolver: la ACL de NTFS no se traduce a un modo.
    std::fs::metadata(ruta)?;
    Ok(None)
}

#[cfg(windows)]
fn privado(ruta: &Path) -> io::Result<bool> {
    // Primero, que la ruta exista: así una ruta que no está falla con el error del sistema de
    // archivos (el mismo que en Unix) y no con lo que `icacls` tenga a bien contestar.
    std::fs::metadata(ruta)?;
    let argumentos = [ruta.as_os_str().to_owned()];
    let salida = icacls(&argumentos)?;
    let texto = String::from_utf8_lossy(&salida.stdout).to_lowercase();
    Ok(!GRUPOS_AMPLIOS.iter().any(|grupo| texto.contains(grupo)))
}

#[cfg(windows)]
fn cuenta_actual() -> io::Result<String> {
    let nombre = std::env::var("USERNAME").map_err(|_| {
        io::Error::other(
            "no se sabe qué cuenta de Windows es la actual (falta USERNAME): sin eso no se puede \
             cerrar la herencia de la carpeta de credenciales",
        )
    })?;
    let limpio = nombre.trim();
    if limpio.is_empty() {
        return Err(io::Error::other(
            "USERNAME está vacío: sin saber la cuenta actual no se puede cerrar la herencia de la \
             carpeta de credenciales",
        ));
    }
    Ok(limpio.to_owned())
}

#[cfg(windows)]
fn icacls(argumentos: &[std::ffi::OsString]) -> io::Result<std::process::Output> {
    let salida = std::process::Command::new(ICACLS)
        .args(argumentos)
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => io::Error::new(
                io::ErrorKind::NotFound,
                "no se encontró «icacls» en este Windows: sin él no se pueden cerrar los permisos \
                 de la carpeta de credenciales",
            ),
            _ => error,
        })?;
    let estado = salida.status;
    if estado.success() {
        return Ok(salida);
    }
    Err(io::Error::other(format!(
        "«icacls» terminó con {estado} y no cambió los permisos de la ruta de credenciales"
    )))
}

// --- Todo lo demás ------------------------------------------------------------------------------

#[cfg(not(any(unix, windows)))]
fn aplicar(ruta: &Path, _modo: u32) -> io::Result<()> {
    // Aquí no hay permisos POSIX ni ACL de Windows que tocar: solo se comprueba que la ruta está,
    // que es lo que se puede prometer.
    std::fs::metadata(ruta)?;
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn modo(ruta: &Path) -> io::Result<Option<u32>> {
    std::fs::metadata(ruta)?;
    Ok(None)
}

#[cfg(not(any(unix, windows)))]
fn privado(ruta: &Path) -> io::Result<bool> {
    std::fs::metadata(ruta)?;
    // Sin forma de consultarlo, se dice que no: lo prudente es no darlo por privado.
    Ok(false)
}
