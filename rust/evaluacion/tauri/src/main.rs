//! Sonda de Tauri 2: el mismo contenido, dentro del WebView del sistema.
//!
//! No es la interfaz del producto. Mide tamaño, memoria en reposo y tiempo hasta que la página
//! está cargada. La diferencia con las otras sondas hay que decirla: aquí el árbol de
//! accesibilidad no lo construye Rust, lo construye el WebView (WKWebView, WebView2,
//! WebKitGTK) a partir del HTML, y no hay forma de leerlo ni de probarlo desde este proceso.
//!
//! ```sh
//! ./tauri-probe --listo    # imprime «listo <ms>» cuando la página terminó de cargar
//! ./tauri-probe --reposo   # se queda en reposo para medir la memoria
//! ```

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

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
    // El reloj empieza antes de crear la ventana: lo que se mide es el arranque entero.
    let inicio = Instant::now();
    let anunciado = AtomicBool::new(false);
    let resultado = tauri::Builder::default()
        .on_page_load(move |ventana, carga| {
            if anunciado.swap(true, Ordering::SeqCst)
                || carga.event() != tauri::webview::PageLoadEvent::Finished
            {
                return;
            }
            println!("listo {}", inicio.elapsed().as_millis());
            let _ = std::io::stdout().flush();
            if salir_al_listo {
                let _ = ventana.close();
            }
        })
        .run(tauri::generate_context!());
    if let Err(error) = resultado {
        eprintln!("la sonda falló: {error}");
        std::process::exit(1);
    }
}
