//! Sonda de Slint 1.19 con el árbol de accesibilidad activado.
//!
//! No es la interfaz del producto: mide tamaño, memoria en reposo y tiempo hasta el primer
//! fotograma, y comprueba que la función `accessibility` compila y arranca. Slint se licencia
//! como GPL-3.0-only, royalty-free con atribución o comercial, así que esta sonda no se enlaza
//! en el producto ni se distribuye.
//!
//! ```sh
//! ./slint-probe --listo    # imprime «listo <ms>» al primer fotograma y sale
//! ./slint-probe --reposo   # se queda en reposo para medir la memoria
//! ```

use std::io::Write;
use std::time::Instant;

slint::slint! {
    // Los controles de Slint viven en su biblioteca estándar y hay que importarlos.
    import { Button } from "std-widgets.slint";

    export component Sonda inherits Window {
        title: "Sonda slint";
        width: 520px;
        height: 360px;
        in property <bool> conectado: false;
        VerticalLayout {
            padding: 16px;
            spacing: 8px;
            Text { text: "Entrar en el Campus"; font-size: 24px; }
            Text { text: "Campus Virtual · Sin conexión"; }
            Text { text: "Correo de la USC · No configurado (opcional)"; }
            Button { text: "Entrar en el Campus"; }
        }
    }
}

fn main() {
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
    let inicio = Instant::now();
    let ventana = Sonda::new().expect("no se pudo crear la ventana");
    ventana.show().expect("no se pudo mostrar la ventana");
    // El bucle de eventos tarda en arrancar: el temporizador de cero milisegundos es el primer
    // instante en que Slint ya está procesando eventos, que es lo que se quiere medir.
    let temporizador = slint::Timer::default();
    temporizador.start(
        slint::TimerMode::SingleShot,
        std::time::Duration::ZERO,
        move || {
            println!("listo {}", inicio.elapsed().as_millis());
            let _ = std::io::stdout().flush();
            if salir_al_listo {
                let _ = slint::quit_event_loop();
            }
        },
    );
    slint::run_event_loop().expect("el bucle de eventos falló");
}
