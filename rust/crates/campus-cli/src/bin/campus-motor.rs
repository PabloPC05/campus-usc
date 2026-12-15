//! `campus-motor`: el motor por líneas JSON que conduce la ventana nativa (#51).
//!
//! Sin argumentos habla el protocolo por stdio —una orden por línea por la entrada, una respuesta
//! por línea por la salida— y termina con código 0 cuando la entrada se cierra. Ni daemon, ni hilo
//! de fondo, ni temporizador: la ventana lanza un proceso por orden y lo cierra al leer la
//! respuesta.
//!
//! Las órdenes y su documento están en [`campus_auth::motor`]; aquí solo se compone el motor, se
//! elige el flujo (el bloqueado, que es el único que hay en esta distribución), se monta la lectura
//! vertical si hay una autorización de alcance (`--alcance`) y se contestan las dos órdenes de
//! diagnóstico: `--help` y `--doctor`. Ninguna salida de este programa lleva un secreto, y ninguna
//! de sus órdenes habla con la USC sin que se lo pidan con `read_course` y una asignatura declarada.
//!
//! `--pruebas` existe para que las pruebas y la integración continua no lean el llavero de nadie:
//! cambia el llavero del sistema por uno en memoria y el estado por un directorio temporal. Es la
//! única forma de usar este binario sin tocar lo que hay en el equipo de una persona.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use serde_json::Value;

use campus_auth::TransporteCampus;
use campus_auth::acceso::{
    FlujoTokenPegado, FuenteDeSesion, TokenPegado, origen_de_la_credencial, sesion_en_el_entorno,
};
use campus_auth::almacen::{Almacen, LlaveroMemoria, Politica, politica_desde_entorno};
use campus_auth::contrato::EstadoCorreo;
use campus_auth::flujo::ProveedorBloqueado;
use campus_auth::generacion::Generaciones;
use campus_auth::http::cliente::Configuracion;
use campus_auth::http::politica::DESTINO_CAMPUS;
use campus_auth::http::{ClienteHttp, PoliticaDestinos, TransporteHttp};
use campus_auth::llavero::LlaveroSistema;
use campus_auth::motor::{MotorDeSesion, PROTOCOLO, atender_lineas};
use campus_auth::permisos;
use campus_auth::reloj::{Reloj, RelojSistema};
use campus_auth::sesion::{Ambito, Consentimiento, FlujoOficial, Gestor};
use campus_auth::sin_credencial::SinCredencial;
use campus_auth::vertical::LecturaVertical;
use campus_core::alcance::Alcance;
use serde_json::json;

/// El nombre del programa, para los mensajes de uso.
const PROGRAMA: &str = "campus-motor";

/// La persona por defecto cuando el entorno no dice quién está delante.
const PERSONA_POR_DEFECTO: &str = "persona";

/// El código de salida de un uso equivocado: no es un fallo del motor, es una orden mal escrita.
const SALIDA_DE_USO: u8 = 2;

/// El código de salida cuando la autorización de alcance no se puede leer (`EX_NOINPUT`).
const SALIDA_SIN_ENTRADA: u8 = 66;

/// El código de salida cuando la autorización de alcance no vale (`EX_CONFIG`).
const SALIDA_CONFIGURACION: u8 = 78;

/// El código de salida cuando el token pegado no sirve.
const SALIDA_TOKEN: u8 = 1;

/// Lo que se lee en `--help`.
const AYUDA: &str = "\
campus-motor: el motor de sesión de la ventana nativa, por líneas JSON.

Uso:
  campus-motor [--por NOMBRE] [--pruebas] [--alcance RUTA]
  campus-motor --guardar-token [--por NOMBRE] [--pruebas]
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
  {\"command\": \"read_preflight\", \"course_id\": N}   la asignatura declarada, sin red
  {\"command\": \"read_course\", \"course_id\": N}      la lectura vertical de esa asignatura

Opciones:
  --por NOMBRE    quién consiente en este equipo (por defecto, el usuario del sistema)
  --alcance RUTA  la autorización de alcance escrita a mano (JSON con «curso_maximo_autorizado»
                  y la lista «cursos»); sin ella no se lee ninguna asignatura
  --guardar-token lee un token REST de la entrada estándar (nunca de un argumento), lo guarda en
                  el llavero de este equipo y termina; no abre nada ni habla con el Campus
  --pruebas       solo pruebas: llavero en memoria, estado en un directorio temporal y ningún
                  transporte real; no toca el llavero del sistema ni la red
  --doctor        una línea con el llavero compilado, la política, el protocolo y el flujo
  --help          esto mismo

Códigos de salida: 0 bien, 1 el token no sirvió, 2 uso equivocado, 66 la autorización de alcance
no se pudo leer, 78 la autorización de alcance no vale.
";

/// Lo que el programa necesita saber para montar el motor.
struct Opciones {
    /// Quién consiente en este equipo.
    por: String,
    /// Si el llavero y el estado van a un doble de pruebas.
    pruebas: bool,
    /// La autorización de alcance, si alguien la escribió y la nombró.
    alcance: Option<PathBuf>,
    /// Si esta ejecución guarda un token leído de la entrada y termina.
    guardar_token: bool,
}

impl Opciones {
    /// Las opciones por defecto: la persona del entorno y el llavero del sistema.
    fn por_defecto() -> Self {
        Self {
            por: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .unwrap_or_else(|_| PERSONA_POR_DEFECTO.to_owned()),
            pruebas: false,
            alcance: None,
            guardar_token: false,
        }
    }
}

fn main() -> ExitCode {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    match ejecutar(&argumentos) {
        Ok(codigo) => codigo,
        Err(fallo) => {
            escribir_error(&format!("{PROGRAMA}: {}", fallo.mensaje));
            ExitCode::from(fallo.codigo)
        }
    }
}

/// Un fallo de arranque con su código de salida, para que un guion pueda distinguirlos.
///
/// Los códigos son los mismos que usa `campus-mcp-rs doctor --alcance`: 66 cuando el fichero no se
/// puede leer, 78 cuando lo que dice no vale, 2 cuando la línea de órdenes está mal escrita.
struct Fallo {
    mensaje: String,
    codigo: u8,
}

impl Fallo {
    fn uso(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            codigo: SALIDA_DE_USO,
        }
    }

    fn entrada(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            codigo: SALIDA_SIN_ENTRADA,
        }
    }

    fn configuracion(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
            codigo: SALIDA_CONFIGURACION,
        }
    }
}

/// Atiende los argumentos y, si toca, habla el protocolo hasta el fin de la entrada.
fn ejecutar(argumentos: &[String]) -> Result<ExitCode, Fallo> {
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
            "--guardar-token" => opciones.guardar_token = true,
            "--alcance" => {
                indice += 1;
                let ruta = argumentos.get(indice).ok_or_else(|| {
                    Fallo::uso("«--alcance» necesita una ruta: --alcance alcance.json")
                })?;
                opciones.alcance = Some(PathBuf::from(ruta));
            }
            "--por" => {
                indice += 1;
                let nombre = argumentos
                    .get(indice)
                    .ok_or_else(|| Fallo::uso("«--por» necesita un nombre: --por \"$USER\""))?;
                nombre.clone_into(&mut opciones.por);
            }
            otro => {
                return Err(Fallo::uso(format!(
                    "no conozco «{otro}»; --help dice lo que hay"
                )));
            }
        }
        indice += 1;
    }
    // La carpeta de `--pruebas` vive en esta función a propósito: se crea aquí y se borra al volver
    // de aquí, que es también lo que pasa al cerrarse la entrada. Quien la use tiene que quedarse
    // con el `MotorDeSesion` mientras tanto, porque el estado vive dentro.
    let carpeta = if opciones.pruebas {
        Some(CarpetaDePruebas::nueva().map_err(Fallo::configuracion)?)
    } else {
        None
    };
    let gestor = match carpeta.as_ref() {
        Some(carpeta) => gestor_en_memoria(carpeta.ruta()),
        None => Gestor::desde_entorno(),
    };
    // El gestor se comparte: es el mismo almacén para la sesión y para la fuente de credencial que
    // consulta el transporte en cada petición. No se copia ningún secreto para montar el motor.
    let gestor = Arc::new(gestor);
    let flujo: Arc<dyn FlujoOficial> = Arc::new(ProveedorBloqueado::nuevo());
    let mut motor = MotorDeSesion::nuevo(
        Arc::clone(&gestor),
        flujo,
        EstadoCorreo::NoDisponible,
        &opciones.por,
    );
    // `--guardar-token` es un modo aparte: lee una línea de la entrada, guarda la sesión y termina.
    // No habla el protocolo, no monta la lectura y no abre nada.
    if opciones.guardar_token {
        return guardar_token(&gestor, &opciones.por);
    }
    // La lectura solo se monta si alguien escribió una autorización de alcance. Sin ella, el motor
    // contesta `state` con `lectura.declarados: 0` y las dos órdenes de lectura fallan cerradas:
    // no hay ninguna asignatura declarada que leer.
    if let Some(ruta) = opciones.alcance.as_deref() {
        let alcance = Alcance::desde_json(&leer_autorizacion(ruta)?).map_err(|error| {
            Fallo::configuracion(format!(
                "la autorización de {} no sirve: {error}",
                ruta.display()
            ))
        })?;
        let lectura =
            lectura_vertical(Arc::clone(&gestor), alcance, opciones.pruebas).map_err(|error| {
                Fallo::configuracion(format!("no se pudo montar la lectura: {error}"))
            })?;
        motor = motor.con_lectura(Arc::new(lectura));
    }
    let entrada = io::stdin().lock();
    let mut salida = io::stdout();
    atender_lineas(&mut motor, entrada, &mut salida)
        .map_err(|error| Fallo::configuracion(format!("no se pudo hablar por stdio: {error}")))?;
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
        // Sin `recursive`: si la carpeta de este pid ya existe, esto falla en vez de reutilizarla.
        std::fs::DirBuilder::new()
            .mode(permisos::MODO_DIRECTORIO)
            .create(ruta)
            .map_err(|error| format!("no se pudo crear {}: {error}", ruta.display()))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(ruta)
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

/// La autorización de alcance escrita a mano, leída del fichero que nombró la persona.
///
/// Un fichero que no se puede leer es un fallo de arranque y no una lectura sin alcance: quien lo
/// nombró esperaba que se usara, y seguir sin él sería leer con menos guardas de las que pidió.
fn leer_autorizacion(ruta: &Path) -> Result<String, Fallo> {
    std::fs::read_to_string(ruta).map_err(|error| {
        Fallo::entrada(format!(
            "no se pudo leer la autorización de {}: {error}",
            ruta.display()
        ))
    })
}

/// El modo `--guardar-token`: una línea de la entrada es la credencial, y va al almacén de siempre.
///
/// Lo que este camino **no** hace: no toma el token de un argumento (quedaría en el historial del
/// shell y en la lista de procesos), no lo imprime, no lo escribe en ningún fichero propio y no
/// habla con el Campus para comprobarlo. Un token que no parece un token se rechaza sin guardarlo, y
/// el estado de la sesión queda como estaba.
fn guardar_token(gestor: &Arc<Gestor>, por: &str) -> Result<ExitCode, Fallo> {
    let mut linea = String::new();
    io::stdin().lock().read_line(&mut linea).map_err(|error| {
        Fallo::entrada(format!("no se pudo leer el token de la entrada: {error}"))
    })?;
    let token = match TokenPegado::nueva(&linea) {
        Ok(token) => token,
        Err(error) => {
            escribir(&format!(
                "{}\n",
                respuesta_de_token_erroneo(&error.to_string())
            ));
            return Ok(ExitCode::from(SALIDA_TOKEN));
        }
    };
    let Some(consentimiento) =
        Consentimiento::local(por.trim(), RelojSistema.ahora(), Ambito::Campus)
    else {
        escribir(&format!(
            "{}\n",
            json!({
                "type": "error",
                "code": "needs_person",
                "message": "Guardar una credencial necesita saber quién la autoriza en este equipo: \
                            pásalo con «--por NOMBRE».",
                "action": "dilo_quien_consiente",
            })
        ));
        return Ok(ExitCode::from(SALIDA_TOKEN));
    };
    let flujo = FlujoTokenPegado::nuevo(token);
    match gestor.autorizar(&flujo, &consentimiento) {
        Ok(_) => {
            escribir(&format!(
                "{}\n",
                json!({
                    "type": "acceso",
                    "guardado": true,
                    "metodo": "pasted_rest_token",
                    "credential": origen_de_la_credencial(gestor).como_texto(),
                    // Se dice lo que **no** se ha hecho, para que nadie crea que el token ya vale
                    // porque se haya guardado: eso lo dirá la primera lectura.
                    "nota": "el token está guardado; que valga lo dirá la primera lectura del Campus",
                })
            ));
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            escribir(&format!(
                "{}\n",
                json!({
                    "type": "error",
                    "code": error.codigo(),
                    "message": error.to_string(),
                    "action": error.accion(),
                })
            ));
            Ok(ExitCode::from(SALIDA_TOKEN))
        }
    }
}

/// El fallo de un token que no lo parece, con la forma del contrato.
fn respuesta_de_token_erroneo(mensaje: &str) -> Value {
    json!({
        "type": "error",
        "code": "token_invalido",
        "message": mensaje,
        "action": "pega_solo_el_token",
    })
}

/// La lectura vertical: el alcance, el transporte y la sesión, con el transporte que toque.
///
/// En `--pruebas` **no se construye ningún cliente HTTP**: el transporte es el cerrado, que contesta
/// `sin_sesion` a todo, así que una prueba del binario no puede acabar hablando con el Campus ni
/// abriendo un hilo de red. Fuera de `--pruebas` el cliente es el de verdad, con la política de
/// destinos del producto (solo `cv.usc.es`) y la credencial pedida al almacén en cada petición.
fn lectura_vertical(
    gestor: Arc<Gestor>,
    alcance: Alcance,
    pruebas: bool,
) -> Result<LecturaVertical, String> {
    let reloj: Arc<dyn Reloj> = Arc::new(RelojSistema);
    let transporte: Arc<dyn TransporteCampus> = if pruebas {
        Arc::new(SinCredencial::nuevo())
    } else {
        let fuente = Arc::new(FuenteDeSesion::token(Arc::clone(&gestor)));
        let cliente = ClienteHttp::nuevo(
            DESTINO_CAMPUS,
            PoliticaDestinos::campus_usc(),
            fuente,
            Configuracion::default(),
        )
        .map_err(|error| error.to_string())?;
        Arc::new(TransporteHttp::nuevo(Arc::new(cliente)).map_err(|error| error.to_string())?)
    };
    LecturaVertical::nueva(transporte, alcance, gestor, reloj).map_err(|error| error.to_string())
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
        "{PROGRAMA}: llavero={} backend={} politica={} protocolo={} flujo={flujo} sesion_entorno={}",
        LlaveroSistema::backend_compilado().clave(),
        LlaveroSistema::backend_compilado().nombre(),
        politica_en_texto(politica_desde_entorno()),
        PROTOCOLO,
        // Una sesión en `USC_MOODLE_SESSION` no se usa y el transporte la rechaza; se dice aquí
        // para que un «no hay sesión» con la variable puesta no parezca un fallo del llavero.
        if sesion_en_el_entorno() { "si" } else { "no" },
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
