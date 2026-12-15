//! Ejecutar un binario del artefacto con límite de tiempo y mirar qué deja detrás.
//!
//! El verificador habla con el servidor por stdio con [`crate::stdio::Sesion`]; esto es para los
//! binarios que contestan y salen (`--version`, `--resumen`, `manifest`), donde lo que importa es la
//! salida, el código y si el proceso se lleva algo vivo al salir.
//!
//! El límite se cumple matando el hijo: una verificación que espera para siempre no es una
//! verificación. Y si el proceso deja un hijo corriendo, se dice: un artefacto que abre una ventana
//! escondida o un ayudante que sobrevive no se da por bueno.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

/// Lo que devolvió el proceso.
#[derive(Debug)]
pub(crate) struct Salida {
    /// Si terminó con código 0.
    pub exito: bool,
    /// Su código, si lo hubo (una señal no lo deja).
    pub codigo: Option<i32>,
    /// Lo que escribió en stdout, entero.
    pub stdout: String,
    /// Lo que escribió en stderr, entero.
    pub stderr: String,
    /// Qué quedó vivo después de que saliera.
    pub hijos: Hijos,
}

/// Qué quedó vivo después de que el proceso saliera.
#[derive(Debug)]
pub(crate) enum Hijos {
    /// Nada: el binario no deja procesos detrás.
    Ninguno,
    /// Estos procesos siguen vivos en el grupo del hijo.
    Quedan(Vec<u32>),
    /// No se pudo mirar, y se dice por qué en vez de suponer que no hay nada.
    NoSePudoMirar(String),
}

/// El código de salida, en texto, para un detalle de comprobación.
#[must_use]
pub(crate) fn codigo_texto(salida: &Salida) -> String {
    match salida.codigo {
        Some(codigo) => codigo.to_string(),
        None => "una señal, sin código".to_owned(),
    }
}

/// Ejecuta el binario con límite y recoge lo que escriba.
///
/// `quitar` son variables de entorno que se borran para el hijo: es como se comprueba que la ventana
/// no abre nada cuando no hay pantalla.
///
/// # Errors
///
/// Si el binario no se puede ejecutar o no termina dentro del límite (entonces se le mata).
pub(crate) fn ejecutar(
    ruta: &Path,
    argumentos: &[&str],
    quitar: &[&str],
    limite: Duration,
) -> Result<Salida, String> {
    let mut orden = Command::new(ruta);
    orden
        .args(argumentos)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for clave in quitar {
        orden.env_remove(clave);
    }
    // En Unix, el hijo estrena grupo de procesos con su propio pid: así, cuando haya salido, se
    // puede preguntar al sistema si alguien del grupo sigue vivo.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        orden.process_group(0);
    }
    let mut hijo = orden
        .spawn()
        .map_err(|error| format!("no se pudo ejecutar {}: {error}", ruta.display()))?;
    let pid = hijo.id();
    let salida_estandar = hijo
        .stdout
        .take()
        .ok_or_else(|| "el hijo no tiene stdout".to_owned())?;
    let error_estandar = hijo
        .stderr
        .take()
        .ok_or_else(|| "el hijo no tiene stderr".to_owned())?;
    let de_stdout = leer(salida_estandar);
    let de_stderr = leer(error_estandar);
    let estado = esperar(&mut hijo, limite, ruta)?;
    // Los dos hilos lectores terminan cuando el hijo cierra sus tuberías; si no lo hacen, el margen
    // evita quedarse esperándolos y el aviso de hijos vivos dirá lo que pasa.
    let margen = Duration::from_secs(2);
    let stdout = recoger(&de_stdout, margen);
    let stderr = recoger(&de_stderr, margen);
    Ok(Salida {
        exito: estado.success(),
        codigo: estado.code(),
        stdout,
        stderr,
        hijos: vivos(pid),
    })
}

/// Lee un flujo entero en otro hilo y lo manda cuando llega al final.
fn leer(mut flujo: impl Read + Send + 'static) -> Receiver<String> {
    let (emisor, receptor) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = flujo.read_to_end(&mut bytes);
        let _ = emisor.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receptor
}

/// Lo que el hilo lector haya mandado dentro del margen; vacío si no llegó.
fn recoger(receptor: &Receiver<String>, margen: Duration) -> String {
    // Tanto el plazo agotado como el hilo que se fue sin mandar nada valen lo mismo aquí: no hay
    // texto que devolver, y `String::default()` es exactamente eso.
    receptor.recv_timeout(margen).unwrap_or_default()
}

/// Espera al hijo con límite; si se pasa, lo mata.
fn esperar(hijo: &mut Child, limite: Duration, ruta: &Path) -> Result<ExitStatus, String> {
    let arranque = Instant::now();
    loop {
        match hijo.try_wait() {
            Ok(Some(estado)) => return Ok(estado),
            Ok(None) => {
                if arranque.elapsed() >= limite {
                    let _ = hijo.kill();
                    let _ = hijo.wait();
                    return Err(format!(
                        "{} no terminó en {limite:?} y se le mató",
                        ruta.display()
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(format!("no se pudo esperar al hijo: {error}")),
        }
    }
}

/// Los procesos que siguen vivos en el grupo del hijo, que es el suyo propio.
#[cfg(unix)]
fn vivos(grupo: u32) -> Hijos {
    let salida = match Command::new("ps").args(["-A", "-o", "pid=,pgid="]).output() {
        Ok(salida) if salida.status.success() => salida,
        Ok(salida) => {
            return Hijos::NoSePudoMirar(format!("ps salió con {}", salida.status));
        }
        Err(error) => return Hijos::NoSePudoMirar(format!("no se pudo ejecutar ps: {error}")),
    };
    let mut quedan = Vec::new();
    for linea in String::from_utf8_lossy(&salida.stdout).lines() {
        let mut campos = linea.split_whitespace();
        let (Some(pid), Some(suyo)) = (campos.next(), campos.next()) else {
            continue;
        };
        let (Ok(pid), Ok(suyo)) = (pid.parse::<u32>(), suyo.parse::<u32>()) else {
            continue;
        };
        if suyo == grupo && pid != grupo {
            quedan.push(pid);
        }
    }
    if quedan.is_empty() {
        Hijos::Ninguno
    } else {
        Hijos::Quedan(quedan)
    }
}

#[cfg(not(unix))]
fn vivos(_grupo: u32) -> Hijos {
    Hijos::NoSePudoMirar(
        "este sistema no ofrece una forma de mirar los procesos de un grupo sin dependencias nuevas"
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn recoge_la_salida_y_el_codigo() {
        let salida = ejecutar(
            Path::new("sh"),
            &["-c", "printf hola; printf mal >&2; exit 3"],
            &[],
            Duration::from_secs(10),
        )
        .expect("se ejecuta");
        assert_eq!(salida.stdout, "hola");
        assert_eq!(salida.stderr, "mal");
        assert!(!salida.exito);
        assert_eq!(codigo_texto(&salida), "3");
        assert!(matches!(
            salida.hijos,
            Hijos::Ninguno | Hijos::NoSePudoMirar(_)
        ));
    }

    #[test]
    fn un_binario_que_no_existe_no_se_ejecuta() {
        let error = ejecutar(
            Path::new("/no/existe/campus-usc-ui"),
            &["--version"],
            &[],
            Duration::from_secs(1),
        )
        .expect_err("tiene que fallar");
        assert!(error.contains("campus-usc-ui"), "{error}");
    }
}
