//! La pintura: botones propios, con el color del tema y nombre accesible.
//!
//! Los botones no son `egui::Button` por una razón concreta: el color, el anillo de foco y el
//! nombre accesible tienen que venir de [`campus_ui_state::Paleta`] y de
//! [`campus_ui_state::Boton`], no del estilo por defecto del toolkit. Además, un botón propio con
//! `Sense::CLICK` deja el orden de tabulación en manos de la vista y no del reparto geométrico del
//! toolkit.

use campus_ui_state::{Boton, Color, Paleta, Rol, RolBoton};
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo,
};

/// La altura de un control, para que el ratón y el dedo acierten sin ser un bloque.
const ALTO: f32 = 36.0;
/// Radio de las esquinas: el de Fluent (4), HIG (6) y Adwaita (6) están todos por aquí.
const RADIO: u8 = 6;

/// Convierte un color del tema en uno de egui.
#[must_use]
pub fn a_egui(color: Color) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

/// Pinta el fondo de la ventana.
pub fn fondo(ui: &Ui, paleta: Paleta) {
    ui.painter().rect_filled(
        ui.max_rect(),
        CornerRadius::ZERO,
        a_egui(paleta.color(Rol::Fondo)),
    );
}

/// Pinta un botón y devuelve su respuesta, ya con nombre accesible y estado.
pub fn boton(ui: &mut Ui, boton: &Boton, paleta: Paleta) -> Response {
    // Un botón deshabilitado no se puede pulsar ni recibe foco: no está en la pestaña.
    let sentido = if boton.habilitado {
        Sense::click()
    } else {
        Sense::hover()
    };
    let ancho = ui.available_width().clamp(180.0, 420.0);
    let (rect, respuesta) = ui.allocate_exact_size(Vec2::new(ancho, ALTO), sentido);
    respuesta.widget_info(|| {
        WidgetInfo::labeled(Role::Button, boton.habilitado, &boton.nombre_accesible)
    });
    let (relleno, tinta) = colores(boton.rol, paleta);
    let relleno = if boton.habilitado && respuesta.hovered() {
        mezclar(relleno, tinta, 0.12)
    } else {
        relleno
    };
    let (relleno, tinta) = if boton.habilitado {
        (relleno, tinta)
    } else {
        // Un control inactivo no tiene que cumplir el contraste de AA (WCAG 1.4.3 lo exceptúa),
        // pero tiene que seguir leyéndose: se apaga, no se borra.
        (
            mezclar(relleno, a_egui(paleta.color(Rol::Fondo)), 0.55),
            mezclar(tinta, a_egui(paleta.color(Rol::Fondo)), 0.35),
        )
    };
    let pintor = ui.painter();
    pintor.rect_filled(rect, CornerRadius::same(RADIO), relleno);
    pintor.rect_stroke(
        rect,
        CornerRadius::same(RADIO),
        Stroke::new(1.0, a_egui(paleta.color(Rol::Borde))),
        StrokeKind::Inside,
    );
    if respuesta.has_focus() {
        pintor.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(RADIO),
            Stroke::new(2.0, a_egui(paleta.color(Rol::Foco))),
            StrokeKind::Outside,
        );
    }
    pintor.text(
        rect.center(),
        Align2::CENTER_CENTER,
        &boton.texto,
        FontId::proportional(14.0),
        tinta,
    );
    respuesta
}

fn colores(rol: RolBoton, paleta: Paleta) -> (Color32, Color32) {
    match rol {
        RolBoton::Principal | RolBoton::Aprobar => (
            a_egui(paleta.color(Rol::Primario)),
            a_egui(paleta.color(Rol::SobrePrimario)),
        ),
        RolBoton::Secundaria | RolBoton::Rechazar | RolBoton::Tema | RolBoton::Navegacion => (
            a_egui(paleta.color(Rol::Superficie)),
            a_egui(paleta.color(Rol::Texto)),
        ),
    }
}

/// Mezcla dos colores: `peso` es cuánto del segundo se queda.
fn mezclar(base: Color32, encima: Color32, peso: f32) -> Color32 {
    let peso = peso.clamp(0.0, 1.0);
    let canal = |a: u8, b: u8| -> u8 {
        let a = f32::from(a);
        let b = f32::from(b);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let mezcla = (a + (b - a) * peso).round().clamp(0.0, 255.0) as u8;
        mezcla
    };
    Color32::from_rgb(
        canal(base.r(), encima.r()),
        canal(base.g(), encima.g()),
        canal(base.b(), encima.b()),
    )
}

/// El separador entre bloques, del color de los bordes.
pub fn separador(ui: &mut Ui, paleta: Paleta) {
    let ancho = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ancho, 9.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, a_egui(paleta.color(Rol::Borde))),
    );
}

/// El color de una fila según su tono.
#[must_use]
pub fn color_de_tono(tono: campus_ui_state::Tono, paleta: Paleta) -> Color32 {
    use campus_ui_state::Tono;
    let rol = match tono {
        Tono::Neutro => Rol::Neutro,
        Tono::EnMarcha | Tono::Caducado => Rol::Aviso,
        Tono::Bien => Rol::Bien,
        Tono::Fallo => Rol::Fallo,
    };
    a_egui(paleta.color(rol))
}

/// Un punto de color a la izquierda de una fila, para que el estado se vea de un vistazo sin
/// depender solo del color (el texto de la fila dice lo mismo).
pub fn punto(ui: &mut Ui, tono: campus_ui_state::Tono, paleta: Paleta) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 5.0, color_de_tono(tono, paleta));
}
