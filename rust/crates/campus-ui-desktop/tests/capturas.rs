//! Capturas sintéticas de la ventana, generadas de verdad y no dibujadas a mano.
//!
//! Compila solo con la función `capturas`, que es la única que trae `wgpu`:
//!
//! ```sh
//! UPDATE_SNAPSHOTS=1 cargo test -p campus-ui-desktop --features capturas --test capturas
//! ```
//!
//! Las imágenes salen en `tests/snapshots/` y son el mismo `Panel` que se pinta en pantalla, con
//! datos inventados de las fixtures. No se ejecutan en CI a propósito: necesitan GPU (Metal,
//! Vulkan o DX12) y una máquina que la tenga; compilarlas allí costaría minutos en tres sistemas
//! para no poder ejecutarlas.
#![cfg(feature = "capturas")]

use campus_ui_desktop::escrituras::{Demostracion, SoloLectura};
use campus_ui_desktop::motor::Sintetico;
use campus_ui_desktop::{Panel, Reloj};
use campus_ui_state::{Documento, EstadoCorreo, Modo, Tema};
use eframe::egui;
use egui_kittest::{Harness, SnapshotResults};

fn panel(
    motor: Sintetico,
    escrituras: Box<dyn campus_ui_desktop::Escrituras>,
    tema: Tema,
) -> Panel {
    Panel::nuevo(
        Box::new(motor),
        escrituras,
        Modo::Fixtures,
        tema,
        Reloj::fijo(1_500),
    )
}

fn capturar(nombre: &str, panel: Panel, resultados: &mut SnapshotResults) {
    let mut arnés = Harness::builder()
        .with_size(egui::vec2(560.0, 700.0))
        .wgpu()
        .build_eframe(|_cc| panel);
    arnés.run();
    arnés.snapshot(nombre);
    // Todas las capturas se juntan en un solo resultado: kittest compara y actualiza así.
    resultados.extend_harness(&mut arnés);
}

#[test]
fn capturas_de_los_estados_sinteticos() {
    let mut resultados = SnapshotResults::default();
    capturar(
        "desconectado_claro",
        panel(Sintetico::nuevo(), Box::new(SoloLectura), Tema::Claro),
        &mut resultados,
    );
    capturar(
        "desconectado_oscuro",
        panel(Sintetico::nuevo(), Box::new(SoloLectura), Tema::Oscuro),
        &mut resultados,
    );
    capturar(
        "conectando_claro",
        panel(Sintetico::conectando(), Box::new(SoloLectura), Tema::Claro),
        &mut resultados,
    );
    capturar(
        "conectado_oscuro",
        panel(
            Sintetico::con_documento(Documento::desde_json(&serde_json::json!({
                "title": "Entrar en el Campus",
                "state": "ready",
                "explanation": "La contraseña y el aviso del móvil se escriben en la web oficial de la USC, nunca aquí. Al terminar, la sesión queda en el llavero de este equipo.",
                "secondary": [{"action": "log_out", "text": "Cerrar la sesión de este equipo"}],
                "notices": ["Ya hay una sesión guardada en este equipo."],
                "writes": {"enabled": false},
                "campus_state": "connected",
                "session": {"present": true, "credential": "keyring"}
            }))),
            Box::new(SoloLectura),
            Tema::Oscuro,
        ),
        &mut resultados,
    );
    capturar(
        "caducado_correo_roto_claro",
        panel(
            Sintetico::caducado().con_correo(EstadoCorreo::Error),
            Box::new(SoloLectura),
            Tema::Claro,
        ),
        &mut resultados,
    );
    capturar(
        "sin_navegador_alto_contraste",
        panel(
            Sintetico::sin_navegador(),
            Box::new(SoloLectura),
            Tema::AltoContraste,
        ),
        &mut resultados,
    );
    capturar(
        "aprobacion_claro",
        panel(
            Sintetico::nuevo(),
            Box::new(Demostracion::nueva(2_000)),
            Tema::Claro,
        ),
        &mut resultados,
    );
    capturar(
        "aprobacion_oscuro",
        panel(
            Sintetico::nuevo(),
            Box::new(Demostracion::nueva(2_000)),
            Tema::Oscuro,
        ),
        &mut resultados,
    );
    resultados.unwrap();
}
