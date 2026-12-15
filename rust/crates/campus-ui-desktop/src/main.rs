//! `campus-usc-ui`: abre la ventana del Campus cuando alguien la pide.
//!
//! No se lanza desde el servidor MCP ni al listar herramientas: es un binario aparte y solo se
//! ejecuta a mano. Sin `--motor`, la ventana habla con un motor sintético que lee las fixtures de
//! este crate: ni red, ni sesión, ni llavero, ni correo. Con `--motor` habla el contrato de líneas
//! JSON de #40 con el programa que se le pase; ese programa es de otra línea del piloto.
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

  --demostracion       estado sintético y diálogo de aprobación de ejemplo (por defecto)
  --estado FICHERO     enseña el documento de estado JSON de ese fichero
  --motor PROGRAMA     habla el contrato de líneas JSON de #40 con ese programa
  --motor-arg ARG      un argumento para el programa del motor (repetible)
  --tema TEMA          claro, oscuro o alto-contraste
  --resumen            imprime la pantalla como texto y sale sin abrir ninguna ventana
  --version            imprime «campus-usc-ui <versión del workspace>» y sale sin abrir ventana
  -h, --ayuda          esta ayuda";

// Cuatro banderas de línea de órdenes (`--resumen`, `--demostracion`, `--ayuda`, `--version`), que son
// independientes entre sí: convertirlas en enumeraciones inventaría exclusiones que la interfaz no
// tiene. La compuerta del piloto es `clippy -D warnings`, y este aviso es de estilo, no de corrección.
#[allow(clippy::struct_excessive_bools)]
struct Opciones {
    motor: Option<PathBuf>,
    argumentos_motor: Vec<String>,
    estado: Option<PathBuf>,
    tema: Tema,
    resumen: bool,
    demostracion: bool,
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
            demostracion: true,
            ayuda: false,
            version: false,
        }
    }

    fn leer(&mut self, argumentos: impl Iterator<Item = String>) -> Result<(), String> {
        let mut argumentos = argumentos;
        while let Some(argumento) = argumentos.next() {
            match argumento.as_str() {
                "--demostracion" => self.demostracion = true,
                "--estado" => {
                    let ruta = argumentos.next().ok_or("--estado necesita un fichero")?;
                    self.estado = Some(PathBuf::from(ruta));
                }
                "--motor" => {
                    let programa = argumentos.next().ok_or("--motor necesita un programa")?;
                    self.motor = Some(PathBuf::from(programa));
                    self.demostracion = false;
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
        let escrituras: Box<dyn campus_ui_desktop::Escrituras> = if self.motor.is_some() {
            // Con un motor de verdad, las escrituras siguen apagadas: encenderlas es la fase 3 y
            // necesita el modelo de confirmación, no un interruptor en esta ventana.
            Box::new(SoloLectura)
        } else if self.demostracion {
            Box::new(Demostracion::default())
        } else {
            Box::new(SoloLectura)
        };
        // El modo se elige por lo que el binario tiene de verdad: un motor externo es `Motor`, los
        // datos inventados son `Fixtures` y lo demás es el modo cerrado, que no ofrece sesión.
        let modo = if self.motor.is_some() {
            Modo::Motor
        } else if self.demostracion {
            Modo::Fixtures
        } else {
            Modo::Cerrado
        };
        let panel = Panel::nuevo(
            self.motor(),
            escrituras,
            modo,
            self.tema,
            Reloj::del_sistema(),
        );
        if self.motor.is_none() && self.demostracion {
            panel.con_aviso(AVISO_DEMOSTRACION)
        } else {
            panel
        }
    }
}
