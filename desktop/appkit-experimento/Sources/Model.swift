// The state a window paints, decoded from the Python engine. Nothing here decides anything:
// the wording, the states and the order of the login live in campus_usc_core.onboarding, and
// this file only gives them types.

import Foundation

struct Action: Decodable {
    let action: String
    let text: String

    enum CodingKeys: String, CodingKey {
        case action
        case text
    }
}

struct Connection: Decodable {
    let id: String
    let title: String
    let state: String
    let value: String
    let detail: String
    let external: Bool
}

struct Writes: Decodable {
    let enabled: Bool
    let title: String
    let detail: String
}

struct Screen: Decodable {
    let title: String
    let explanation: String
    let state: String
    let notices: [String]
    let primary: Action?
    let secondary: [Action]
    let campusState: String
    let connections: [Connection]
    let writes: Writes

    enum CodingKeys: String, CodingKey {
        case title, explanation, state, notices, primary, secondary, connections, writes
        case campusState = "campus_state"
    }
}

struct Failure: Decodable {
    let title: String
    let explanation: String
    let code: String
    let fix: String?
}

struct Summary: Decodable {
    let title: String
    let detail: String
}

struct UIState: Decodable {
    let screen: Screen
    var busy: Bool
    var status: String
    var result: Summary?
    var failure: Failure?
    let campusState: String
    let connections: [Connection]

    enum CodingKeys: String, CodingKey {
        case screen, busy, status, result, failure, connections
        case campusState = "campus_state"
    }
}

/// Fictional states for `--demo` and the screenshots: no engine, no network, no account.
/// The names are invented; nothing here resembles a real student.
enum Demo {
    static func state(_ name: String) -> UIState {
        let campus: Connection
        let email = Connection(
            id: "email",
            title: "Correo de la USC",
            state: "unavailable",
            value: "No configurado (opcional)",
            detail: "El correo de la USC se conecta desde tu asistente de correo, con su propio "
                + "consentimiento. Esta ventana nunca pide ni guarda esa contraseña.",
            external: true
        )
        var primary: Action? = Action(action: "log_in", text: "Entrar en el Campus")
        var secondary: [Action] = []
        var failure: Failure?
        var result: Summary?
        var status = ""
        let busy = false
        switch name {
        case "connected":
            campus = Connection(
                id: "campus", title: "Campus Virtual", state: "connected",
                value: "Conectado · Ada Lovelace",
                detail: "La sesión está guardada en el llavero de este equipo.", external: false
            )
            primary = Action(action: "done", text: "Hecho")
            secondary = [Action(action: "log_out", text: "Cerrar la sesión de este equipo")]
            result = Summary(
                title: "Sesión iniciada: Ada Lovelace",
                detail: "Se entró con la ventana del navegador. Cuenta: Ada Lovelace."
            )
        case "expired":
            campus = Connection(
                id: "campus", title: "Campus Virtual", state: "expired",
                value: "Sesión caducada",
                detail: "La sesión guardada ya no vale. Vuelve a entrar para renovarla.",
                external: false
            )
            primary = Action(action: "log_in", text: "Entrar en el Campus")
            secondary = [Action(action: "reconnect", text: "Probar la cuenta recordada")]
            status = "La sesión guardada ya no vale: vuelve a entrar."
        case "connecting":
            campus = Connection(
                id: "campus", title: "Campus Virtual", state: "connecting",
                value: "Conectando…",
                detail: "Se está abriendo el acceso oficial. La contraseña se escribe en la web "
                    + "de la USC.",
                external: false
            )
            primary = nil
            status = "Abriendo la web oficial de la USC: escribe ahí la contraseña y acepta el aviso."
        case "error":
            campus = Connection(
                id: "campus", title: "Campus Virtual", state: "error",
                value: "No se pudo conectar",
                detail: "El último intento no terminó. Vuelve a intentarlo.", external: false
            )
            failure = Failure(
                title: "No hay navegador para abrir la ventana de acceso",
                explanation: "Este equipo no tiene Chrome, Edge, Brave ni el navegador incluido. "
                    + "Puedes descargar el navegador de acceso (unos 160 MB, solo para entrar) o "
                    + "entrar desde otro equipo.",
                code: "no_browser",
                fix: "descargar_navegador"
            )
            primary = Action(action: "install_browser", text: "Descargar el navegador de acceso")
        default:
            campus = Connection(
                id: "campus", title: "Campus Virtual", state: "disconnected",
                value: "Sin conexión",
                detail: "Todavía no hay ninguna sesión guardada en este equipo.", external: false
            )
        }
        let screen = Screen(
            title: "Entrar en el Campus",
            explanation: "La contraseña y el aviso del móvil se escriben en la web oficial de la "
                + "USC, nunca aquí. Al terminar, la sesión queda en el llavero de este equipo.",
            state: "ready",
            notices: ["La primera vez siempre abre la ventana oficial."],
            primary: primary,
            secondary: secondary,
            campusState: campus.state,
            connections: [campus, email],
            writes: Writes(
                enabled: false,
                title: "Escrituras académicas desactivadas",
                detail: "Esta instalación solo lee. Mensajes, entregas y cuestionarios no se "
                    + "tocan, y activarlo es una decisión aparte que no se toma desde esta pantalla."
            )
        )
        return UIState(
            screen: screen,
            busy: busy,
            status: status,
            result: result,
            failure: failure,
            campusState: campus.state,
            connections: [campus, email]
        )
    }

    /// The states the snapshots walk through, in the order a person meets them.
    static let states = ["disconnected", "connecting", "connected", "expired", "error"]
}
