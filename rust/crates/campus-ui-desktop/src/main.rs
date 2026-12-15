//! `campus-usc-ui`: abre la ventana del Campus cuando alguien la pide.
//!
//! No se lanza desde el servidor MCP ni al listar herramientas: es un binario aparte y solo se
//! ejecuta a mano. Por defecto arranca en modo cerrado: sin motor de acceso, sin sesión, sin datos y
//! sin red. Para ver el Campus sintético hay que pedirlo (`--modo fixtures`), y entonces la ventana
//! lo dice y lee las fixtures de este crate: ni red, ni llavero, ni correo. Con `--motor` habla el
//! contrato de líneas JSON de #40 con el programa que se le pase; ese programa es de otra línea del
//! piloto.
//!
//! Códigos de salida: 0 normal, 2 argumentos mal, 1 si la ventana no pudo abrirse.
//!
//! Dos opciones contestan y salen sin abrir ventana: `--resumen` (la pantalla como texto) y
//! `--version` (nombre y versión del workspace).

use std::path::PathBuf;

use campus_ui_desktop::escrituras::{Demostracion, SoloLectura};
use campus_ui_desktop::motor::{Motor, Proceso, Sintetico};
use campus_ui_desktop::{Panel, Reloj};
use campus_ui_state::{Documento, Modo, Tema};
use serde_json::Value;

const EXIT_ARGUMENTOS: u8 = 2;
const EXIT_VENTANA: u8 = 1;

/// La demostración no habla con nada y lo dice en la propia ventana.
const AVISO_DEMOSTRACION: &str = "Demostración: los datos son inventados y no hay ninguna sesión \
                                   ni ninguna escritura real detrás.";

fn main() -> std::process::ExitCode {
    let mut opciones = Opciones::por_defecto();
    if let Err(motivo) = opciones.leer(std::env::args().skip(1)) {
        eprintln!("{motivo}");
        eprintln!("{AYUDA}");
        return std::process::ExitCode::from(EXIT_ARGUMENTOS);
    }
    if opciones.ayuda {
        println!("{AYUDA}");
        return std::process::ExitCode::SUCCESS;
    }
    if opciones.version {
        println!("campus-usc-ui {}", env!("CARGO_PKG_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    let resumen = opciones.resumen;
    let panel = opciones.construir();
    if resumen {
        println!("{}", panel.resumen());
        return std::process::ExitCode::SUCCESS;
    }
    match abrir(panel) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("no se pudo abrir la ventana: {error}");
            std::process::ExitCode::from(EXIT_VENTANA)
        }
    }
}

fn abrir(panel: Panel) -> eframe::Result<()> {
    let opciones_ventana = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Campus USC")
            .with_inner_size([560.0, 640.0])
            .with_min_inner_size([420.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Campus USC",
        opciones_ventana,
        Box::new(move |_cc| Ok(Box::new(panel))),
    )
}

const AYUDA: &str = "\
La ventana se abre a demanda, solo cuando la lanza una persona: el servidor MCP no la abre nunca.

Uso: campus-usc-ui [opciones]

  --modo MODO          cerrado (por defecto), fixtures o motor
  --demostracion       lo mismo que --modo fixtures: datos inventados y aviso en la ventana
  --estado FICHERO     enseña el documento de estado JSON de ese fichero (es inventado: modo fixtures)
  --motor PROGRAMA     habla el contrato de líneas JSON de #40 con ese programa (modo motor)
  --motor-arg ARG      un argumento para el programa del motor (repetible)
  --tema TEMA          claro, oscuro o alto-contraste
  --resumen            imprime la pantalla como texto y sale sin abrir ninguna ventana
  --version            imprime «campus-usc-ui <versión del workspace>» y sale sin abrir ventana
  -h, --ayuda          esta ayuda";

// Tres banderas de línea de órdenes (`--resumen`, `--ayuda`, `--version`), que son independientes
// entre sí: convertirlas en enumeraciones inventaría exclusiones que la interfaz no tiene. La
// compuerta del piloto es `clippy -D warnings`, y este aviso es de estilo, no de corrección.
#[allow(clippy::struct_excessive_bools)]
struct Opciones {
    motor: Option<PathBuf>,
    argumentos_motor: Vec<String>,
    estado: Option<PathBuf>,
    tema: Tema,
    resumen: bool,
    /// El modo que se pidió, tal cual; `None` mientras nadie lo haya dicho.
    modo: Option<Modo>,
    ayuda: bool,
    version: bool,
}

impl Opciones {
    fn por_defecto() -> Self {
        Self {
            motor: None,
            argumentos_motor: Vec::new(),
            estado: None,
            tema: Tema::Claro,
            resumen: false,
            modo: None,
            ayuda: false,
            version: false,
        }
    }

    fn leer(&mut self, argumentos: impl Iterator<Item = String>) -> Result<(), String> {
        let mut argumentos = argumentos;
        while let Some(argumento) = argumentos.next() {
            match argumento.as_str() {
                "--demostracion" => self.modo = Some(Modo::Fixtures),
                "--modo" => {
                    let clave = argumentos.next().ok_or("--modo necesita un valor")?;
                    let modo = Modo::desde_clave(&clave).ok_or_else(|| {
                        format!("modo desconocido: {clave}; vale cerrado, fixtures o motor")
                    })?;
                    self.modo = Some(modo);
                }
                "--estado" => {
                    let ruta = argumentos.next().ok_or("--estado necesita un fichero")?;
                    self.estado = Some(PathBuf::from(ruta));
                }
                "--motor" => {
                    let programa = argumentos.next().ok_or("--motor necesita un programa")?;
                    self.motor = Some(PathBuf::from(programa));
                }
                "--motor-arg" => {
                    let valor = argumentos.next().ok_or("--motor-arg necesita un valor")?;
                    self.argumentos_motor.push(valor);
                }
                "--tema" => {
                    let valor = argumentos.next().ok_or("--tema necesita un valor")?;
                    self.tema = match valor.as_str() {
                        "claro" => Tema::Claro,
                        "oscuro" => Tema::Oscuro,
                        "alto-contraste" => Tema::AltoContraste,
                        otro => return Err(format!("tema desconocido: {otro}")),
                    };
                }
                "--resumen" => self.resumen = true,
                "--version" => self.version = true,
                "-h" | "--ayuda" => self.ayuda = true,
                otro => return Err(format!("argumento desconocido: {otro}")),
            }
        }
        self.resolver()
    }

    /// El modo que se va a construir, ya resuelto: lo que no se dijo y lo que se contradice.
    ///
    /// El de por defecto es el cerrado, igual que en el servidor MCP: un binario que no tiene sesión
    /// no puede enseñar datos como si la tuviera. Lo que se contradice no se adivina: se dice y no
    /// se arranca.
    fn resolver(&mut self) -> Result<(), String> {
        let dicho = self.modo;
        let con_motor = self.motor.is_some();
        let modo = match (dicho, con_motor) {
            (Some(Modo::Motor), false) => {
                return Err("--modo motor necesita --motor PROGRAMA".to_owned());
            }
            (Some(otro), true) if otro != Modo::Motor => {
                return Err(format!(
                    "--modo {} y --motor se contradicen: con un motor, el modo es motor",
                    otro.clave()
                ));
            }
            (Some(otro), _) => otro,
            (None, true) => Modo::Motor,
            // El documento de `--estado` es inventado, así que es la demostración y lo dice.
            (None, false) if self.estado.is_some() => Modo::Fixtures,
            (None, false) => Modo::Cerrado,
        };
        if modo == Modo::Cerrado && self.estado.is_some() {
            return Err(
                "--modo cerrado no acepta --estado: ese documento es inventado y el modo cerrado no \
                 enseña datos"
                    .to_owned(),
            );
        }
        self.modo = Some(modo);
        Ok(())
    }

    fn motor(&self) -> Box<dyn Motor> {
        if let Some(programa) = &self.motor {
            return Box::new(
                Proceso::nuevo(programa.clone()).con_argumentos(self.argumentos_motor.clone()),
            );
        }
        if let Some(ruta) = &self.estado
            && let Ok(texto) = std::fs::read_to_string(ruta)
        {
            let valor: Value = serde_json::from_str(&texto).unwrap_or_else(|_| Value::Null);
            return Box::new(Sintetico::con_documento(Documento::desde_json(&valor)));
        }
        Box::new(Sintetico::nuevo())
    }

    fn construir(self) -> Panel {
        let modo = self.modo.unwrap_or_default();
        // En cerrado no hay motor de acceso: la ventana lo dice y no enseña datos de ninguna clase.
        if !modo.admite_sesion() {
            return Panel::cerrado(self.tema, Reloj::del_sistema());
        }
        let escrituras: Box<dyn campus_ui_desktop::Escrituras> = if modo == Modo::Fixtures {
            // Sólo la demostración tiene el diálogo de aprobación de ejemplo; con un motor de
            // verdad las escrituras siguen apagadas: encenderlas es la fase 3 y necesita el modelo
            // de confirmación, no un interruptor en esta ventana.
            Box::new(Demostracion::default())
        } else {
            Box::new(SoloLectura)
        };
        let panel = Panel::nuevo(
            self.motor(),
            escrituras,
            modo,
            self.tema,
            Reloj::del_sistema(),
        );
        if modo == Modo::Fixtures {
            panel.con_aviso(AVISO_DEMOSTRACION)
        } else {
            panel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modo_con(argumentos: &[&str]) -> Result<Modo, String> {
        let mut opciones = Opciones::por_defecto();
        opciones.leer(argumentos.iter().map(|argumento| (*argumento).to_owned()))?;
        Ok(opciones.modo.unwrap_or_default())
    }

    /// La compuerta que el binario no puede perder: sin pedir nada, no hay ni datos ni sesión.
    #[test]
    fn sin_ninguna_bandera_el_modo_es_el_cerrado() {
        assert_eq!(modo_con(&[]), Ok(Modo::Cerrado));
        assert_eq!(modo_con(&["--resumen"]), Ok(Modo::Cerrado));
        assert_eq!(modo_con(&["--tema", "oscuro"]), Ok(Modo::Cerrado));
    }

    #[test]
    fn la_demostracion_y_el_motor_hay_que_pedirlos() {
        assert_eq!(modo_con(&["--modo", "fixtures"]), Ok(Modo::Fixtures));
        assert_eq!(modo_con(&["--demostracion"]), Ok(Modo::Fixtures));
        assert_eq!(
            modo_con(&["--modo", "motor", "--motor", "x"]),
            Ok(Modo::Motor)
        );
        assert_eq!(modo_con(&["--motor", "x"]), Ok(Modo::Motor));
        // Un documento de estado es inventado, así que es demostración y lo dice.
        assert_eq!(modo_con(&["--estado", "estado.json"]), Ok(Modo::Fixtures));
    }

    #[test]
    fn lo_que_se_contradice_no_arranca() {
        let casos: [&[&str]; 5] = [
            &["--modo", "cerrado", "--motor", "/no/existe"],
            &["--modo", "fixtures", "--motor", "/no/existe"],
            &["--modo", "motor"],
            &["--modo", "cerrado", "--estado", "estado.json"],
            &["--modo", "produccion"],
        ];
        for argumentos in casos {
            let resultado = modo_con(argumentos);
            assert!(
                resultado.is_err(),
                "{argumentos:?} no puede arrancar y resolvió {resultado:?}"
            );
        }
    }
}
