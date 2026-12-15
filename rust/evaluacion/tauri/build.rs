//! Script de construcción de la sonda: genera el contexto de Tauri desde `tauri.conf.json`.

fn main() {
    tauri_build::build();
}
