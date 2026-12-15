//! Sonda de Iced 0.14: el mismo contenido que las demás sondas, con el renderizador por
//! software (`tiny-skia`), que es la variante más ligera de este toolkit.
//!
//! No es la interfaz del producto. Mide tamaño, memoria en reposo y tiempo hasta el primer
//! fotograma, y de paso deja constancia de una ausencia: Iced 0.14 no trae árbol de
//! accesibilidad —no depende de `accesskit`—, así que un lector de pantalla no tiene nada que
//! leer de esta ventana.
//!
//! ```sh
//! ./iced-probe --listo    # imprime «listo <ms>» al primer fotograma y sale
//! ./iced-probe --reposo   # se queda en reposo para medir la memoria
//! ```

use std::io::Write;
use std::time::Instant;

use iced::widget::{button, column, text};

#[derive(Debug, Clone)]
enum Mensaje {
    Fotograma,
}

struct Sonda {
    inicio: Instant,
    listo: bool,
    salir_al_listo: bool,
}

impl Sonda {
    fn update(&mut self, mensaje: Mensaje) {
        let Mensaje::Fotograma = mensaje;
        if self.listo {
            return;
        }
        self.listo = true;
        println!("listo {}", self.inicio.elapsed().as_millis());
        let _ = std::io::stdout().flush();
        if self.salir_al_listo {
            std::process::exit(0);
        }
    }

    fn view(&self) -> iced::Element<'_, Mensaje> {
        column![
            text("Entrar en el Campus").size(24),
            text("Campus Virtual · Sin conexión"),
            text("Correo de la USC · No configurado (opcional)"),
            button(text("Entrar en el Campus")),
        ]
        .spacing(8)
        .padding(16)
        .into()
    }

    fn subscription(&self) -> iced::Subscription<Mensaje> {
        iced::window::frames().map(|_| Mensaje::Fotograma)
    }
}

fn main() -> iced::Result {
    let mut args = std::env::args().skip(1);
    let mut salir_al_listo = false;
    while let Some(argumento) = args.next() {
        match argumento.as_str() {
            "--listo" => salir_al_listo = true,
            "--reposo" => {}
            otro => {
                eprintln!("argumento desconocido: {otro}");
                std::process::exit(2);
            }
        }
    }
    // El reloj empieza antes de crear la ventana: lo que se mide es el arranque entero.
    let inicio = Instant::now();
    iced::application(
        move || Sonda {
            inicio,
            listo: false,
            salir_al_listo,
        },
        Sonda::update,
        Sonda::view,
    )
    .title("Sonda iced")
    .window_size((520.0, 360.0))
    .subscription(Sonda::subscription)
    .run()
}
