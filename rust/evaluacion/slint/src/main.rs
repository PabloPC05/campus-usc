slint::slint! {
    import { VerticalBox, Button } from "std-widgets.slint";
    export component AppWindow inherits Window {
        title: "Campus USC";
        width: 560px; height: 420px;
        VerticalBox {
            Text { text: "Entrar en el Campus"; font-size: 20px; }
            Text { text: "Campus Virtual: Sin conexión"; }
            Text { text: "Correo de la USC: No configurado (opcional)"; }
            Button { text: "Entrar en el Campus"; }
        }
    }
}
fn main() -> Result<(), slint::PlatformError> {
    let app = AppWindow::new()?;
    app.run()
}
