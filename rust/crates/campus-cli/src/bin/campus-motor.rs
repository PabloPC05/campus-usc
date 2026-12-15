//! `campus-motor`: el motor por líneas JSON que conduce la ventana nativa (#51).
//!
//! Sin argumentos habla el protocolo por stdio —una orden por línea por la entrada, una respuesta
//! por línea por la salida— y termina con código 0 cuando la entrada se cierra. Ni daemon, ni hilo
//! de fondo, ni temporizador: la ventana lanza un proceso por orden y lo cierra al leer la
//! respuesta.
//!
//! Las órdenes y su documento están en [`campus_auth::motor`]; aquí solo se compone el motor, se
//! elige el flujo (el bloqueado, que es el único que hay en esta distribución) y se contestan las
//! dos órdenes de diagnóstico: `--help` y `--doctor`. Ninguna salida de este programa lleva un
//! secreto, y ninguna de sus órdenes habla con la USC.
//!
//! `--pruebas` existe para que las pruebas y la integración continua no lean el llavero de nadie:
//! cambia el llavero del sistema por uno en memoria y el estado por un directorio temporal. Es la
//! única forma de usar este binario sin tocar lo que hay en el equipo de una persona.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use campus_auth::almacen::{Almacen, LlaveroMemoria, Politica, politica_desde_entorno};
use campus_auth::contrato::EstadoCorreo;
use campus_auth::flujo::ProveedorBloqueado;
use campus_auth::generacion::Generaciones;
use campus_auth::llavero::LlaveroSistema;
use campus_auth::motor::{MotorDeSesion, PROTOCOLO, atender_lineas};
use campus_auth::permisos;
use campus_auth::reloj::{Reloj, RelojSistema};
use campus_auth::sesion::{FlujoOficial, Gestor};

/// El nombre del programa, para los mensajes de uso.
const PROGRAMA: &str = "campus-motor";

/// La persona por defecto cuando el entorno no dice quién está delante.
const PERSONA_POR_DEFECTO: &str = "persona";

/// El código de salida de un uso equivocado: no es un fallo del motor, es una orden mal escrita.
const SALIDA_DE_USO: u8 = 2;

/// Lo que se lee en `--help`.
const AYUDA: &str = "\
campus-motor: el motor de sesión de la ventana nativa, por líneas JSON.

Uso:
  campus-motor [--por NOMBRE] [--pruebas]
  campus-motor --doctor
  campus-motor --help

Sin argumentos habla el protocolo por stdio: una orden por línea por la entrada y una respuesta
por línea por la salida, y termina cuando la entrada se cierra.

Órdenes:
  {\"command\": \"state\"}             el documento de estado, sin abrir nada
  {\"command\": \"log_in\"}            entra por el camino oficial (requiere una persona)
  {\"command\": \"reconnect\"}         renueva con la cuenta recordada
  {\"command\": \"log_out\"}           borra la sesión de este equipo; no envía nada al Campus
  {\"command\": \"install_browser\"}   lo dice: esta distribución no descarga navegadores

Opciones:
  --por NOMBRE   quién consiente en este equipo (por defecto, el usuario del sistema)
  --pruebas      solo pruebas: llavero en memoria y estado en un directorio temporal,
                 no toca el llavero del sistema
  --doctor       una línea con el llavero compilado, la política, el protocolo y el flujo
  --help         esto mismo
";

/// Lo que el programa necesita saber para montar el motor.
struct Opciones {
    /// Quién consiente en este equipo.
    por: String,
    /// Si el llavero y el estado van a un doble de pruebas.
    pruebas: bool,
}

impl Opciones {
    /// Las opciones por defecto: la persona del entorno y el llavero del sistema.
    fn por_defecto() -> Self {
        Self {
            por: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_else(|_| PERSONA_POR_DEFECTO.to_owned()),
            pruebas: false,
        }
    }
}

fn main() -> ExitCode {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    match ejecutar(&argumentos) {
        Ok(codigo) => codigo,
        Err(mensaje) => {
            escribir_error(&format!("{PROGRAMA}: {mensaje}"));
            ExitCode::from(SALIDA_DE_USO)
        }
    }
}

/// Atiende los argumentos y, si toca, habla el protocolo hasta el fin de la entrada.
fn ejecutar(argumentos: &[String]) -> Result<ExitCode, String> {
    let mut opciones = Opciones::por_defecto();
    let mut indice = 0;
    while indice < argumentos.len() {
        match argumentos[indice].as_str() {
            "--help" | "--ayuda" | "-h" => {
                escribir(AYUDA);
                return Ok(ExitCode::SUCCESS);
            }
            "--doctor" => {
                escribir(&format!("{}\n", doctor()));
                return Ok(ExitCode::SUCCESS);
            }
            "--pruebas" => opciones.pruebas = true,
            "--por" => {
                indice += 1;
                let nombre = argumentos
                    .get(indice)
                    .ok_or_else(|| "«--por» necesita un nombre: --por \"$USER\"".to_owned())?;
                nombre.clone_into(&mut opciones.por);
            }
            otro => {
                return Err(format!("no conozco «{otro}»; --help dice lo que hay"));
            }
        }
        indice += 1;
    }
    // La carpeta de `--pruebas` vive en esta función a propósito: se crea aquí y se borra al volver
    // de aquí, que es también lo que pasa al cerrarse la entrada. Quien la use tiene que quedarse
    // con el `MotorDeSesion` mientras tanto, porque el estado vive dentro.
    let carpeta = if opciones.pruebas {
        Some(CarpetaDePruebas::nueva()?)
    } else {
        None
    };
    let gestor = match carpeta.as_ref() {
        Some(carpeta) => gestor_en_memoria(carpeta.ruta()),
        None => Gestor::desde_entorno(),
    };
    let flujo: Arc<dyn FlujoOficial> = Arc::new(ProveedorBloqueado::nuevo());
    let mut motor = MotorDeSesion::nuevo(
        Arc::new(gestor),
        flujo,
        EstadoCorreo::NoDisponible,
        &opciones.por,
    );
    let entrada = io::stdin().lock();
    let mut salida = io::stdout();
    atender_lineas(&mut motor, entrada, &mut salida)
        .map_err(|error| format!("no se pudo hablar por stdio: {error}"))?;
    // `carpeta` se suelta al salir de aquí: el directorio temporal no sobrevive al proceso, ni
    // cuando el protocolo termina por el fin de la entrada.
    Ok(ExitCode::SUCCESS)
}

/// La carpeta temporal de `--pruebas`: privada desde que nace y borrada al terminar.
///
/// No guarda secretos —el llavero de `--pruebas` está en memoria—, pero es el estado de una sesión y
/// una prueba no debe dejar estado detrás: el directorio se crea con
/// [`campus_auth::permisos::preparar_directorio`] (0700 en Unix, ACL cerrada en Windows) y se borra
/// al soltarlo. Si el borrado falla no se cambia el código de salida de nadie: lo que quede es un
/// directorio vacío y solo accesible por su dueño.
struct CarpetaDePruebas {
    ruta: PathBuf,
}

impl CarpetaDePruebas {
    /// La carpeta de este proceso: `campus-motor-pruebas-<pid>`, dentro del directorio temporal.
    fn nueva() -> Result<Self, String> {
        let ruta = std::env::temp_dir().join(format!("{PROGRAMA}-pruebas-{}", std::process::id()));
        crear_carpeta_privada(&ruta)?;
        Ok(Self { ruta })
    }

    /// Dónde vive el estado de `--pruebas`.
    fn ruta(&self) -> &Path {
        &self.ruta
    }
}

impl Drop for CarpetaDePruebas {
    fn drop(&mut self) {
        // Mejor esfuerzo: un borrado que falla no puede cambiar lo que el programa contesta.
        let _ = std::fs::remove_dir_all(&self.ruta);
    }
}

/// Crea la carpeta de una prueba ya privada, sin ventana de permisos de más.
fn crear_carpeta_privada(ruta: &Path) -> Result<(), String> {
    // En Unix se crea con el modo puesto desde el principio: un `create_dir_all` a secas deja lo
    // que diga el `umask` (0755 en muchas máquinas) y habría un instante con la carpeta abierta.
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(permisos::MODO_DIRECTORIO)
            .create(ruta)
            .map_err(|error| format!("no se pudo crear {}: {error}", ruta.display()))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(ruta)
            .map_err(|error| format!("no se pudo crear {}: {error}", ruta.display()))?;
    }
    // Y se remata con la pieza que comparten los dos sistemas: 0700 en Unix (por si el `umask` o
    // una carpeta que ya estaba dejaron más) y el cierre de la ACL heredada en Windows.
    permisos::preparar_directorio(ruta)
        .map_err(|error| format!("no se pudo proteger {}: {error}", ruta.display()))
}

/// Un gestor que no toca nada del equipo: llavero en memoria y estado dentro de `casa`.
///
/// El llavero es de memoria, así que cada proceso empieza sin sesión: es lo que una prueba necesita
/// y lo que nadie querría para su sesión de verdad.
fn gestor_en_memoria(casa: &Path) -> Gestor {
    let reloj: Arc<dyn Reloj> = Arc::new(RelojSistema);
    let almacen = Arc::new(Almacen::nuevo(
        Arc::new(LlaveroMemoria::nuevo()),
        Politica::SoloLlavero,
        Some(casa.join("credenciales.json")),
        Arc::clone(&reloj),
    ));
    let generaciones = Arc::new(Generaciones::en(casa.join("session-state.json")));
    Gestor::nuevo(almacen, generaciones, reloj)
}

/// Una línea con lo que hay compilado: llavero, política, protocolo y flujo.
///
/// No abre el llavero ni lee la sesión: solo mira de qué backend se compiló el binario, qué política
/// pide el entorno y si el flujo de este binario está disponible. Un `--doctor` que leyera la
/// credencial sería justo lo que no hay que hacer.
fn doctor() -> String {
    let flujo = ProveedorBloqueado::nuevo();
    let disponibilidad = flujo.disponibilidad();
    let flujo = if disponibilidad.disponible {
        "disponible".to_owned()
    } else {
        disponibilidad.motivo.trim().to_owned()
    };
    format!(
        "{PROGRAMA}: llavero={} backend={} politica={} protocolo={} flujo={flujo}",
        LlaveroSistema::backend_compilado().clave(),
        LlaveroSistema::backend_compilado().nombre(),
        politica_en_texto(politica_desde_entorno()),
        PROTOCOLO,
    )
}

/// La política del almacén, en las palabras que usa el contrato.
fn politica_en_texto(politica: Politica) -> &'static str {
    match politica {
        Politica::SoloLlavero => "keyring_only",
        Politica::Consistente => "consistent",
    }
}

/// Escribe una línea por la salida estándar, sin `println!`: si el tubo se cerró, no hay nada que
/// hacer y no se entra en pánico por ello.
fn escribir(texto: &str) {
    let mut salida = io::stdout();
    let _ = salida.write_all(texto.as_bytes());
    let _ = salida.flush();
}

/// Escribe una línea por la salida de error.
fn escribir_error(texto: &str) {
    let mut error = io::stderr();
    let _ = error.write_all(texto.as_bytes());
    let _ = error.write_all(b"\n");
    let _ = error.flush();
}

#[cfg(test)]
mod pruebas {
    use super::{CarpetaDePruebas, doctor};
    use campus_auth::motor::PROTOCOLO;
    use campus_auth::permisos;

    #[test]
    fn la_carpeta_de_pruebas_nace_privada_y_no_sobrevive_al_proceso() {
        let carpeta = CarpetaDePruebas::nueva().expect("se puede crear la carpeta temporal");
        let ruta = carpeta.ruta().to_owned();

        assert!(ruta.is_dir(), "existe mientras corre: {}", ruta.display());
        match permisos::modo_de(&ruta).expect("se puede consultar el modo") {
            Some(modo) => assert_eq!(modo, permisos::MODO_DIRECTORIO, "en Unix, 0700"),
            None => assert!(
                permisos::es_privado(&ruta).expect("se puede consultar la ACL"),
                "en Windows, la ACL cerrada"
            ),
        }

        drop(carpeta);

        assert!(
            !ruta.exists(),
            "al soltarla no queda estado: {}",
            ruta.display()
        );
    }

    #[test]
    fn el_doctor_dice_llavero_politica_protocolo_y_flujo() {
        let linea = doctor();

        for esperado in ["llavero=", "backend=", "politica=", "flujo="] {
            assert!(linea.contains(esperado), "falta «{esperado}»: {linea}");
        }
        assert!(
            linea.contains(&format!("protocolo={PROTOCOLO}")),
            "el protocolo va en la línea: {linea}"
        );
    }
}
