//! Sonda de egui/eframe: una ventana con el mismo contenido que las demás sondas.
//!
//! No es la interfaz del producto. Sirve para medir, en igualdad de condiciones, lo que cuesta
//! un toolkit: tamaño del binario, memoria en reposo y tiempo hasta el primer fotograma.
//!
//! ```sh
//! ./egui-probe --listo    # imprime «listo <ms>» al primer fotograma y sale
//! ./egui-probe --reposo   # se queda en reposo para medir la memoria
//! ```

use std::io::Write;
use std::time::Instant;

struct Sonda {
    inicio: Instant,
    listo: bool,
    salir_al_listo: bool,
}

impl eframe::App for Sonda {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _marco: &mut eframe::Frame) {
        if !self.listo {
            self.listo = true;
            println!("listo {}", self.inicio.elapsed().as_millis());
            let _ = std::io::stdout().flush();
            if self.salir_al_listo {
                ui.ctx()
                    .send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            }
        }
        ui.heading("Entrar en el Campus");
        ui.add_space(8.0);
        ui.label("Campus Virtual · Sin conexión");
        ui.label("Correo de la USC · No configurado (opcional)");
        ui.add_space(12.0);
        let _ = ui.button("Entrar en el Campus");
    }
}

fn main() -> eframe::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut salir_al_listo = false;
    let mut reposo = false;
    while let Some(argumento) = args.next() {
        match argumento.as_str() {
            "--listo" => salir_al_listo = true,
            "--reposo" => reposo = true,
            otro => {
                eprintln!("argumento desconocido: {otro}");
                std::process::exit(2);
            }
        }
    }
    let _ = reposo;
    // El reloj empieza antes de crear la ventana: lo que se mide es el arranque entero.
    let inicio = Instant::now();
    let opciones = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([520.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Sonda egui",
        opciones,
        Box::new(|_cc| {
            Ok(Box::new(Sonda {
                inicio,
                listo: false,
                salir_al_listo,
            }))
        }),
    )
}
