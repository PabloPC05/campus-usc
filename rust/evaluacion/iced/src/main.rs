use iced::widget::{button, column, text};
use iced::{Element, Task};

fn main() -> iced::Result {
    iced::application("Campus USC", update, view).run()
}

#[derive(Debug, Clone)]
enum Message {}

fn update(_state: &mut (), _message: Message) -> Task<Message> {
    Task::none()
}

fn view(_state: &()) -> Element<'_, Message> {
    column![
        text("Entrar en el Campus").size(20),
        text("Campus Virtual: Sin conexión"),
        text("Correo de la USC: No configurado (opcional)"),
        button("Entrar en el Campus"),
    ]
    .padding(24)
    .spacing(10)
    .into()
}
