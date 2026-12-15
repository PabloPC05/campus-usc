//! `campus-usc-ui`: abre la ventana del Campus cuando alguien la pide.
//!
//! No se lanza desde el servidor MCP ni al listar herramientas: es un binario aparte y solo se
//! ejecuta a mano. Tiene tres modos y **el de por defecto es el cerrado**, igual que el del
//! servidor:
//!
//! * `cerrado` (por defecto): no hay motor de acceso, ni sesión, ni datos, ni red. La ventana lo
//!   dice y no ofrece nada que necesite una sesión; lo único que sigue estando es la explicación de
//!   dónde va la credencial.
//! * `fixtures` (`--demostracion` o `--estado FICHERO`): el Campus sintético de este crate. Es una
//!   demostración y la ventana lo dice en su cabecera.
//! * `motor` (`--motor PROGRAMA`): habla el contrato de líneas JSON de #40 con el programa que se
//!   le pase; ese programa es de otra línea del piloto y es el que entra y guarda la sesión.
//!
//! Códigos de salida: 0 normal, 2 argumentos mal, 1 si la ventana no pudo abrirse.

use std::path::PathBuf;

use campus_ui_desktop::escrituras::{Demostracion, SoloLectura};
use campus_ui_desktop::motor::{Motor, Proceso, Sintetico};
use campus_ui_desktop::{Panel, Reloj};
use campus_ui_state::{Documento, Modo, Tema};
use serde_json::Value;

const EXIT_ARGUMENTOS: u8 = 2;
const EXIT_VENTANA: u8 = 1;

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
    if let Err(motivo) = opciones.validar() {
        eprintln!("{motivo}");
        eprintln!("{AYUDA}");
        return std::process::ExitCode::from(EXIT_ARGUMENTOS);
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
Uso: campus-usc-ui [opciones]

  --modo MODO          cerrado (por defecto), fixtures o motor
  --demostracion       atajo del modo fixtures: datos inventados, ninguna red
  --estado FICHERO     enseña el documento de estado JSON de ese fichero (modo fixtures)
  --motor PROGRAMA     habla el contrato de líneas JSON de #40 con ese programa (modo motor)
  --motor-arg ARG      un argumento para el programa del motor (repetible)
  --tema TEMA          claro, oscuro o alto-contraste
  --resumen            imprime las pantallas como texto y no abre ninguna ventana
  -h, --ayuda          esta ayuda

Modos:
  cerrado    no hay sesión, ni datos, ni red: la ventana no ofrece nada que necesite una sesión
  fixtures   el Campus sintético de las fixtures: es una demostración y se dice en la ventana
  motor      el acceso lo lleva un programa aparte; esta ventana solo pide la orden y pinta";

struct Opciones {
    modo: Option<Modo>,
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
            modo: None,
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
                "--modo" => {
                    let valor = argumentos.next().ok_or("--modo necesita un valor")?;
                    self.modo = Some(
                        Modo::desde_clave(&valor)
                            .ok_or_else(|| format!("modo desconocido: {valor}"))?,
                    );
                }
                "--demostracion" => self.demostracion = true,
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
                "-h" | "--ayuda" => self.ayuda = true,
                otro => return Err(format!("argumento desconocido: {otro}")),
            }
        }
        Ok(())
    }

    /// El modo que toca. Lo que se pide manda; si no se pide nada, `--motor` es el modo motor y las
    /// fixtures son el modo de demostración, pero sin nada de eso el modo es el cerrado.
    fn modo(&self) -> Modo {
        if let Some(modo) = self.modo {
            return modo;
        }
        if self.motor.is_some() {
            Modo::Motor
        } else if self.demostracion || self.estado.is_some() {
            Modo::Fixtures
        } else {
            Modo::Cerrado
        }
    }

    /// Que lo pedido no se contradiga. Un modo cerrado con motor o con un fichero de estado no es
    /// «más seguro»: es un binario que diría una cosa y haría otra, y eso no se acepta.
    fn validar(&self) -> Result<(), String> {
        let modo = self.modo();
        if modo != Modo::Motor && self.motor.is_some() {
            return Err(format!(
                "--motor es del modo motor, y el modo que has pedido es «{}»",
                modo.clave()
            ));
        }
        if modo != Modo::Fixtures && self.estado.is_some() {
            return Err(format!(
                "--estado es del modo fixtures, y el modo que has pedido es «{}»",
                modo.clave()
            ));
        }
        if modo == Modo::Motor && self.motor.is_none() {
            return Err("el modo motor necesita --motor PROGRAMA".to_owned());
        }
        Ok(())
    }

    fn motor(&self) -> Box<dyn Motor> {
        if let Some(programa) = &self.motor {
            return Box::new(
                Proceso::nuevo(programa.clone()).con_argumentos(self.argumentos_motor.clone()),
            );
        }
        if let Some(ruta) = &self.estado {
            return match std::fs::read_to_string(ruta) {
                Ok(texto) => {
                    let valor: Value = serde_json::from_str(&texto).unwrap_or(Value::Null);
                    Box::new(Sintetico::con_documento(Documento::desde_json(&valor)))
                }
                Err(error) => {
                    // Se dice y se sigue con el estado sintético sin conexión: lo que no se hace
                    // es callarlo y enseñar otra cosa como si fuera ese fichero.
                    eprintln!(
                        "aviso: no se pudo leer el fichero de estado ({error}); se enseña el \
                         estado sintético sin conexión"
                    );
                    Box::new(Sintetico::nuevo())
                }
            };
        }
        Box::new(Sintetico::nuevo())
    }

    fn construir(self) -> Panel {
        let modo = self.modo();
        if modo == Modo::Cerrado {
            // Sin motor de acceso ni siquiera se construye uno: no hay nada que consultar.
            return Panel::cerrado(self.tema, Reloj::del_sistema());
        }
        let escrituras: Box<dyn campus_ui_desktop::Escrituras> = if modo == Modo::Fixtures {
            // La demostración enseña el diálogo de aprobación con una petición inventada; con un
            // motor de verdad las escrituras siguen apagadas, porque encenderlas es la fase 3.
            Box::new(Demostracion::default())
        } else {
            Box::new(SoloLectura)
        };
        Panel::nuevo(
            self.motor(),
            escrituras,
            modo,
            self.tema,
            Reloj::del_sistema(),
        )
    }
}
