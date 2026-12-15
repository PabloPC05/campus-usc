//! Un cerrojo exclusivo entre procesos, portable: un archivo que solo uno consigue crear.
//!
//! Lo usan el almacén de credenciales y la generación de sesión, porque los dos hacen
//! leer-modificar-escribir sobre un archivo. Con dos procesos vivos —el servidor MCP, la CLI, una
//! ventana de escritorio— dos lecturas simultáneas hacen que la segunda escritura pise la primera:
//! eso es una actualización perdida, y el archivo sigue siendo válido mientras miente.
//!
//! No se usa `flock` ni `LockFileEx`: el primero no existe fuera de POSIX y el segundo solo en
//! Windows, así que ninguno sirve aquí. El cerrojo **es** el archivo: quien lo crea con
//! `create_new` (que es `O_EXCL`) lo tiene, y el sistema de archivos decide el ganador. Dentro va
//! quién es y cuándo lo tomó, para que el cerrojo de un proceso que murió se pueda reconocer y
//! apartar en vez de bloquear el programa para siempre.
//!
//! Port de `campus_usc_core.filelock` (#40), con las tres reglas que importan intactas:
//!
//! * **Nunca se roba un cerrojo joven.** Uno creado hace menos de [`ESTANCAMIENTO`] segundos es de
//!   alguien que está trabajando, aunque su `pid` ya no exista (otro contenedor, otra máquina, un
//!   `pid` reciclado). Solo pasado ese tiempo —o, si el archivo no se puede leer, cuando su fecha
//!   de modificación es igual de vieja— se aparta con `rename`, que es atómico: solo un proceso
//!   puede llevárselo y el resto vuelve a intentar crear el suyo. Y lo apartado se **confirma**:
//!   si el archivo que el `rename` movió no es el que se juzgó —porque en medio otro proceso apartó
//!   el abandonado y creó el suyo— se devuelve a su sitio y no se borra ([`confirmar_apartado`]).
//!   Sin esa comprobación, el `rename` se llevaba el cerrojo *nuevo* y esta regla era mentira.
//! * **Se suelta solo si sigue siendo nuestro.** Quien tomó por encima un cerrojo abandonado es
//!   ahora el dueño, y borrarlo dejaría dos dueños a la vez.
//! * **Falla cerrado y no lanza.** Si no se consigue dentro de [`ESPERA`] segundos, `tomar` da un
//!   cerrojo no obtenido. Un disco raro o una carpeta sin permiso no pueden tumbar la orden que
//!   pedía el cerrojo; quien llama decide qué hacer con un `false`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::azar;
use crate::reloj::{Reloj, RelojSistema, segundos_de};

/// Lo que se espera entre intentos: el cerrojo se tiene milisegundos, no segundos.
pub const SONDA: Duration = Duration::from_millis(10);

/// Segundos tras los cuales un cerrojo se considera abandonado.
pub const ESTANCAMIENTO: f64 = 30.0;

/// Segundos que se espera a que otro proceso suelte el cerrojo.
pub const ESPERA: f64 = 5.0;

/// El prefijo de los temporales del motor, para que un barrido de la caché recoja lo que deje un
/// corte de luz entre el `rename` y el borrado.
pub const PREFIJO_APARTADO: &str = ".stale-";

/// Un nombre nuevo para un intento: el `pid` y un aleatorio, que no se repiten.
#[must_use]
pub fn token() -> String {
    format!("{}-{}", std::process::id(), azar::hex(16))
}

/// Quién tiene el cerrojo, o `None` si no se puede leer (a medias, ajeno, inexistente).
#[must_use]
pub fn duenio(ruta: &Path) -> Option<Map<String, Value>> {
    let texto = fs::read_to_string(ruta).ok()?;
    let documento = serde_json::from_str::<Value>(&texto).ok()?;
    documento.as_object().cloned()
}

/// Un cerrojo sobre una ruta del sistema de archivos.
#[derive(Debug, Clone)]
pub struct Cerrojo {
    ruta: PathBuf,
    estancamiento: f64,
    espera: f64,
}

impl Cerrojo {
    /// Un cerrojo sobre `ruta`, con los límites por defecto.
    #[must_use]
    pub fn nueva(ruta: impl Into<PathBuf>) -> Self {
        Self {
            ruta: ruta.into(),
            estancamiento: ESTANCAMIENTO,
            espera: ESPERA,
        }
    }

    /// Cambia cuánto se espera y a partir de cuándo se considera abandonado.
    #[must_use]
    pub fn con_limites(mut self, estancamiento: f64, espera: f64) -> Self {
        self.estancamiento = estancamiento.max(0.0);
        self.espera = espera.max(0.0);
        self
    }

    /// La ruta del archivo que hace de cerrojo.
    #[must_use]
    pub fn ruta(&self) -> &Path {
        &self.ruta
    }

    /// Intenta tomarlo; el valor devuelto lo suelta al salir del ámbito.
    ///
    /// No devuelve error a propósito: «no lo conseguí» no es una excepción, es una respuesta que
    /// quien llama tiene que mirar.
    #[must_use]
    pub fn tomar(&self) -> Tomado {
        let token = token();
        let obtenido = self.adquirir(&token);
        Tomado {
            ruta: self.ruta.clone(),
            token,
            obtenido,
        }
    }

    fn adquirir(&self, token: &str) -> bool {
        let limite = std::time::Instant::now() + Duration::from_secs_f64(self.espera);
        let carpeta_ok = self
            .ruta
            .parent()
            .is_none_or(|carpeta| fs::create_dir_all(carpeta).is_ok());
        if !carpeta_ok {
            return false;
        }
        loop {
            match crear(&self.ruta, token) {
                Ok(true) => return true,
                Ok(false) => {
                    if self.apartar_si_abandonado(token) {
                        continue; // ya está apartado: el siguiente `crear` decide el ganador
                    }
                }
                Err(()) => return false,
            }
            if std::time::Instant::now() >= limite {
                return false;
            }
            std::thread::sleep(SONDA);
        }
    }

    /// Aparta el cerrojo de un proceso muerto; `true` si este proceso se lo llevó.
    ///
    /// Para saber la edad se prefiere lo que el propio cerrojo dice (`created_at`); un archivo que
    /// no se puede leer se juzga por su fecha de modificación. Si no hay forma de saber la edad, no
    /// se toca: un cerrojo que no se puede leer no es una invitación.
    ///
    /// El movimiento **no** basta por sí solo: entre el juicio y el `rename` cabe que otro proceso
    /// aparte el abandonado y cree el suyo, y entonces el `rename` se llevaría el nuevo. Lo decide
    /// [`confirmar_apartado`], ya sobre el archivo apartado.
    fn apartar_si_abandonado(&self, token: &str) -> bool {
        let abandonado = duenio(&self.ruta);
        let Some(edad) = edad(&self.ruta, abandonado.as_ref()) else {
            return false;
        };
        if edad < self.estancamiento {
            return false;
        }
        if duenio(&self.ruta) != abandonado {
            return false; // cambió entre la lectura y ahora: no es el que juzgamos
        }
        let apartado = self.ruta.with_file_name(format!(
            "{PREFIJO_APARTADO}{}-{token}",
            self.ruta
                .file_name()
                .map_or("cerrojo", |nombre| nombre.to_str().unwrap_or("cerrojo"))
        ));
        if fs::rename(&self.ruta, &apartado).is_err() {
            return false;
        }
        confirmar_apartado(abandonado.as_ref(), &apartado, &self.ruta)
    }
}

/// Cierra un apartado: decide si lo que el `rename` movió era lo que se juzgó abandonado.
///
/// Es el segundo tiempo de [`Cerrojo::tomar`], separado para poder ejercerlo sin carreras. Recibe
/// el registro que se juzgó (`esperado`), la ruta a la que fue a parar (`apartado`) y el sitio del
/// que salió (`sitio`), y dice si el cerrojo apartado se puede dar por bueno —y por tanto borrar—
/// o hay que devolverlo.
///
/// Si el token del apartado no es el esperado, el `rename` se llevó un cerrojo ajeno y vivo: se
/// intenta devolver a su sitio y se devuelve `false` **sin borrarlo** (borrarlo sería liberar el
/// cerrojo de otro proceso). La devolución usa un enlace duro, no un `rename`, porque un `rename`
/// pisa el nombre si alguien lo ocupó mientras tanto; si el hueco está ocupado o el sistema de
/// archivos no admite enlaces duros, el apartado se queda donde está —el barrido de la caché
/// recoge los `.stale-`— y el fallo se informa por el valor de retorno, nunca con un pánico.
///
/// Un cerrojo que no se pudo leer al juzgarlo llega aquí con `esperado` a `None`; si tampoco se
/// puede leer apartado, las dos lecturas coinciden y se da por bueno como siempre: si no, un
/// archivo ilegible bloquearía el programa para siempre.
#[must_use]
pub fn confirmar_apartado(
    esperado: Option<&Map<String, Value>>,
    apartado: &Path,
    sitio: &Path,
) -> bool {
    let movido = duenio(apartado);
    if token_de(movido.as_ref()) != token_de(esperado) {
        if fs::hard_link(apartado, sitio).is_ok() {
            let _ = fs::remove_file(apartado);
        }
        return false;
    }
    let _ = fs::remove_file(apartado);
    true
}

/// El token de un registro de cerrojo, si lo lleva.
fn token_de(registro: Option<&Map<String, Value>>) -> Option<&str> {
    registro
        .and_then(|registro| registro.get("token"))
        .and_then(Value::as_str)
}

/// Un cerrojo tomado (o no): lo suelta al salir del ámbito si de verdad era suyo.
#[derive(Debug)]
pub struct Tomado {
    ruta: PathBuf,
    token: String,
    obtenido: bool,
}

impl Tomado {
    /// Si se consiguió. Un `false` no significa «sigue adelante»: significa que otro lo tiene.
    #[must_use]
    pub fn obtenido(&self) -> bool {
        self.obtenido
    }
}

impl Drop for Tomado {
    fn drop(&mut self) {
        if !self.obtenido {
            return;
        }
        let actual = duenio(&self.ruta);
        let Some(actual) = actual else {
            return; // ajeno o ilegible: no es nuestro para borrarlo
        };
        if actual.get("token").and_then(Value::as_str) != Some(self.token.as_str()) {
            return; // otro lo tomó por encima: borrarlo dejaría dos dueños
        }
        let _ = fs::remove_file(&self.ruta);
    }
}

/// Crea el cerrojo; `false` si ya existe, `Err` si el sistema de archivos no deja ni intentarlo.
fn crear(ruta: &Path, token: &str) -> Result<bool, ()> {
    let mut fichero = match crear_exclusivo(ruta) {
        Ok(fichero) => fichero,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(_) => return Err(()),
    };
    let documento = json!({
        "lock": ruta.file_name().map(|nombre| nombre.to_string_lossy().into_owned()),
        "token": token,
        "pid": std::process::id(),
        "created_at": RelojSistema.ahora(),
    });
    if fichero.write_all(documento.to_string().as_bytes()).is_err() {
        drop(fichero);
        let _ = fs::remove_file(ruta);
        return Err(());
    }
    Ok(true)
}

#[cfg(unix)]
fn crear_exclusivo(ruta: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt as _;

    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(ruta)
}

#[cfg(not(unix))]
fn crear_exclusivo(ruta: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ruta)
}

/// Segundos que lleva tomado el cerrojo, o `None` si no hay forma de saberlo.
fn edad(ruta: &Path, registro: Option<&Map<String, Value>>) -> Option<f64> {
    if let Some(creado) = registro
        .and_then(|registro| registro.get("created_at"))
        .and_then(Value::as_f64)
    {
        return Some((RelojSistema.ahora() - creado).max(0.0));
    }
    let modificado = fs::metadata(ruta).ok()?.modified().ok()?;
    Some((RelojSistema.ahora() - segundos_de(modificado)).max(0.0))
}
