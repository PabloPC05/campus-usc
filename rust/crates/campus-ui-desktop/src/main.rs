//! `campus-usc-ui`: abre la ventana del Campus cuando alguien la pide.
//!
//! No se lanza desde el servidor MCP ni al listar herramientas: es un binario aparte y solo se
//! ejecuta a mano.
//!
//! **Por defecto la ventana no inventa nada**: habla el contrato de líneas JSON de #40 con
//! `campus-motor`, el motor de sesión que está al lado de este binario, que es el que decide los
//! estados, abre la página oficial cuando una persona pide entrar y guarda la sesión en el llavero.
//! Esta ventana no sabe entrar en el Campus: solo pide y pinta. Si el motor no está, se dice y no se
//! abre nada —no se cae al Campus de mentira, que sería el peor de los desenlaces posibles.
//!
//! `--demostracion` es el modo con datos inventados: lee las fixtures de este crate y lo anuncia en
//! la propia ventana. Ni red, ni sesión, ni llavero, ni correo. Existe para enseñar la interfaz y
//! para las pruebas, y hay que pedirlo por su nombre.
//!
//! Códigos de salida: 0 normal, 2 argumentos mal, 1 si la ventana no pudo abrirse o si el motor no
//! está donde tiene que estar.

use std::path::PathBuf;

use campus_ui_desktop::escrituras::{Demostracion, SoloLectura};
use campus_ui_desktop::motor::{Motor, Proceso, Sintetico};
use campus_ui_desktop::{Panel, Reloj};
use campus_ui_state::{Documento, Tema};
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
    let resumen = opciones.resumen;
    let panel = match opciones.construir() {
        Ok(panel) => panel,
        Err(motivo) => {
            eprintln!("{motivo}");
            return std::process::ExitCode::from(EXIT_VENTANA);
        }
    };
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
Uso: campus-usc-ui [opciones]

  --demostracion       estado sintético y diálogo de aprobación de ejemplo, sin motor
  --estado FICHERO     enseña el documento de estado JSON de ese fichero
  --motor PROGRAMA     habla el contrato de líneas JSON de #40 con ese programa
                       (por defecto, `campus-motor` al lado de este binario)
  --motor-arg ARG      un argumento para el programa del motor (repetible)
  --tema TEMA          claro, oscuro o alto-contraste
  --resumen            imprime la pantalla como texto y no abre ninguna ventana
  -h, --ayuda          esta ayuda";

/// El motor que se usa cuando nadie pasa `--motor`: `campus-motor`, al lado de este binario.
///
/// Se resuelve por la ruta del ejecutable y no por el `PATH` a propósito: las dos piezas se
/// distribuyen juntas, y un `campus-motor` de otra instalación —o uno de pruebas— no debería
/// contestar por esta ventana. Si no está, se dice exactamente eso y no se abre nada.
fn motor_por_defecto() -> Result<PathBuf, String> {
    let ejecutable = std::env::current_exe()
        .map_err(|error| format!("No se pudo saber dónde está esta ventana: {error}"))?;
    let carpeta = ejecutable.parent().ok_or_else(|| {
        "La ruta de esta ventana no tiene carpeta; no se puede buscar el motor al lado.".to_owned()
    })?;
    let nombre = if cfg!(windows) {
        "campus-motor.exe"
    } else {
        "campus-motor"
    };
    let ruta = carpeta.join(nombre);
    if !ruta.is_file() {
        return Err(format!(
            "No está el motor de sesión: falta «{}». Esta ventana no inventa el estado del Campus; \
             instala el paquete completo o pásale el programa con `--motor`, y para ver la interfaz \
             con datos inventados usa `--demostracion`.",
            ruta.display()
        ));
    }
    Ok(ruta)
}

struct Opciones {
    motor: Option<PathBuf>,
    argumentos_motor: Vec<String>,
    estado: Option<PathBuf>,
    tema: Tema,
    resumen: bool,
    demostracion: bool,
    ayuda: bool,
}

impl Opciones {
    fn por_defecto() -> Self {
        Self {
            motor: None,
            argumentos_motor: Vec::new(),
            estado: None,
            tema: Tema::Claro,
            resumen: false,
            demostracion: false,
            ayuda: false,
        }
    }

    fn leer(&mut self, argumentos: impl Iterator<Item = String>) -> Result<(), String> {
        let mut argumentos = argumentos;
        while let Some(argumento) = argumentos.next() {
            match argumento.as_str() {
                // La última bandera gana: pedir la demostración es pedir que no haya motor.
                "--demostracion" => {
                    self.demostracion = true;
                    self.motor = None;
                    self.estado = None;
                }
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
                "-h" | "--ayuda" => self.ayuda = true,
                otro => return Err(format!("argumento desconocido: {otro}")),
            }
        }
        Ok(())
    }

    fn motor(&self) -> Result<Box<dyn Motor>, String> {
        if let Some(programa) = &self.motor {
            return Ok(Box::new(
                Proceso::nuevo(programa.clone()).con_argumentos(self.argumentos_motor.clone()),
            ));
        }
        if let Some(ruta) = &self.estado
            && let Ok(texto) = std::fs::read_to_string(ruta)
        {
            let valor: Value = serde_json::from_str(&texto).unwrap_or_else(|_| Value::Null);
            return Ok(Box::new(Sintetico::con_documento(Documento::desde_json(
                &valor,
            ))));
        }
        if self.demostracion {
            return Ok(Box::new(Sintetico::nuevo()));
        }
        Ok(Box::new(
            Proceso::nuevo(motor_por_defecto()?).con_argumentos(self.argumentos_motor.clone()),
        ))
    }

    fn construir(self) -> Result<Panel, String> {
        let con_motor_de_verdad =
            self.motor.is_none() && !self.demostracion && self.estado.is_none();
        let escrituras: Box<dyn campus_ui_desktop::Escrituras> = if con_motor_de_verdad {
            // Con el motor de verdad, las escrituras siguen apagadas: encenderlas es la fase 3 y
            // necesita el modelo de confirmación, no un interruptor en esta ventana.
            Box::new(SoloLectura)
        } else if self.demostracion {
            Box::new(Demostracion::default())
        } else {
            Box::new(SoloLectura)
        };
        let motor = self.motor()?;
        let panel = Panel::nuevo(motor, escrituras, self.tema, Reloj::del_sistema());
        if self.demostracion {
            Ok(panel.con_aviso(AVISO_DEMOSTRACION))
        } else {
            Ok(panel)
        }
    }
}
