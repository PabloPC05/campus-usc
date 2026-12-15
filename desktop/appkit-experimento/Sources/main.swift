// Entry point: one window, one short-lived engine process per action, nothing at rest.
//
// Modes, because a packaging needs more than a window:
//   (no arguments)        the real onboarding, talking to campus_usc_core.onboarding.engine
//   --demo <state>        fictional data, no engine; state is one of disconnected, connecting,
//                         connected, expired, error
//   --snapshot <folder>   writes one PNG per state, light and dark, from the real view
//   --self-test           asserts the accessibility tree and the keyboard contract, prints JSON
//   --measure             prints startup, peak RSS and child-process count, then quits

import AppKit
import Darwin

private let launchUptime = ProcessInfo.processInfo.systemUptime

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow!
    private var controller: OnboardingViewController!
    private let engine = EngineClient()
    private var lastState: UIState?

    func applicationDidFinishLaunching(_ notification: Notification) {
        buildWindow()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        // Two commands, both once: what the screen shows now, and whether the stored session
        // still works. After this the window is completely idle — no timers, no polling.
        send("state", then: { [weak self] in self?.send("check_session") })
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) { engine.stop() }

    private func buildWindow() {
        controller = OnboardingViewController()
        controller.onAction = { [weak self] action in self?.perform(action) }
        controller.onClose = { [weak self] in self?.closeWindow() }
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 560, height: 520),
            styleMask: [.titled, .closable, .miniaturizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Campus USC"
        window.contentViewController = controller
        window.center()
        window.setAccessibilityLabel("Acceso al Campus de la USC")
        window.standardWindowButton(.zoomButton)?.isEnabled = false
        render(Demo.state("disconnected"), busy: true, status: "Comprobando el estado…")
    }

    private func perform(_ action: String) {
        switch action {
        case "use_safari":
            send("log_in", arguments: ["safari": true], closeWhenConnected: true)
        case "log_in":
            send("log_in", arguments: ["safari": false], closeWhenConnected: true)
        case "reconnect":
            send("reconnect")
        case "log_out":
            send("log_out", arguments: ["remote": true])
        case "install_browser":
            send("install_browser")
        case "cancel":
            engine.cancel()
        case "done":
            closeWindow()
        default:
            break
        }
    }

    private func send(_ command: String, arguments: [String: Any] = [:],
                      closeWhenConnected: Bool = false, then: (() -> Void)? = nil) {
        if let current = lastState {
            render(current, busy: true, status: waitingText(for: command))
        }
        engine.send(
            command,
            arguments,
            onStatus: { [weak self] text in
                guard let self, let current = self.lastState else { return }
                self.render(current, busy: true, status: text)
            },
            onState: { [weak self] state in
                guard let self else { return }
                self.render(state, busy: false, status: "")
                then?()
                if closeWhenConnected, state.campusState == "connected" {
                    // The GUI and the isolated browser are gone the moment the login ends:
                    // nothing stays open to watch over a session that is already stored.
                    self.closeWindow()
                }
            },
            onError: { [weak self] failure in
                guard let self else { return }
                var text = "No se pudo hablar con el motor de acceso."
                switch failure {
                case .pythonMissing(let path): text = "No encuentro el motor en \(path)."
                case .cannotStart(let reason): text = "El motor no arrancó: \(reason)."
                case .noAnswer(let reason): text = "El motor no respondió: \(reason)."
                case .invalidAnswer(let reason): text = "Respuesta ilegible del motor: \(reason)."
                }
                self.showEngineFailure(text)
            }
        )
    }

    private func waitingText(for command: String) -> String {
        switch command {
        case "log_in": return "Abriendo la web oficial de la USC…"
        case "reconnect": return "Probando la cuenta recordada, sin abrir ventana…"
        case "log_out": return "Cerrando la sesión…"
        case "install_browser": return "Descargando el navegador de acceso (unos 160 MB)…"
        case "check_session": return "Comprobando el estado…"
        default: return "Un momento…"
        }
    }

    private func showEngineFailure(_ text: String) {
        var state = lastState ?? Demo.state("disconnected")
        state.failure = Failure(
            title: "No se pudo hablar con el motor de acceso",
            explanation: text,
            code: "engine_unavailable",
            fix: nil
        )
        state.status = ""
        render(state, busy: false, status: "")
    }

    private func render(_ state: UIState, busy: Bool, status: String) {
        var shown = state
        shown.busy = busy
        shown.status = status
        lastState = state
        controller.render(shown)
        controller.focusPrimary()
    }

    private func closeWindow() {
        engine.cancel()
        window.close()
        NSApp.terminate(nil)
    }
}

/// A window with fictional data and no engine at all: what a screenshot shows.
final class DemoDelegate: NSObject, NSApplicationDelegate {
    private let stateName: String
    private var window: NSWindow!

    init(stateName: String) { self.stateName = stateName }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let controller = OnboardingViewController()
        controller.onClose = { NSApp.terminate(nil) }
        controller.onAction = { _ in }
        controller.render(Demo.state(stateName))
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 560, height: 520),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        window.title = "Campus USC"
        window.contentViewController = controller
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        controller.focusPrimary()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

// --- modes ---------------------------------------------------------------------------------

private func buildMenu(_ app: NSApplication) {
    let mainMenu = NSMenu()
    let appItem = NSMenuItem()
    mainMenu.addItem(appItem)
    let appMenu = NSMenu()
    appMenu.addItem(
        withTitle: "Cerrar la ventana", action: #selector(NSWindow.performClose(_:)),
        keyEquivalent: "w"
    )
    appMenu.addItem(NSMenuItem.separator())
    appMenu.addItem(
        withTitle: "Salir de Campus USC", action: #selector(NSApplication.terminate(_:)),
        keyEquivalent: "q"
    )
    appItem.submenu = appMenu
    app.mainMenu = mainMenu
}

private func png(_ state: UIState, appearance: NSAppearance.Name, to url: URL) throws {
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 560, height: 520),
        styleMask: [.titled, .closable],
        backing: .buffered,
        defer: false
    )
    window.appearance = NSAppearance(named: appearance)
    let controller = OnboardingViewController()
    window.contentViewController = controller
    controller.render(state)
    window.layoutIfNeeded()
    controller.view.layoutSubtreeIfNeeded()
    let size = controller.view.fittingSize
    window.setContentSize(NSSize(width: max(560, size.width), height: max(420, size.height)))
    window.contentView?.layoutSubtreeIfNeeded()
    guard let view = window.contentView,
        let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)
    else {
        throw NSError(domain: "campus-usc", code: 2)
    }
    view.cacheDisplay(in: view.bounds, to: rep)
    guard let data = rep.representation(using: .png, properties: [:]) else {
        throw NSError(domain: "campus-usc", code: 3)
    }
    try data.write(to: url)
}

private func jsonLine(_ payload: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]),
        let text = String(data: data, encoding: .utf8)
    else { return }
    print(text)
}

private func selfTest() -> Int32 {
    var failures: [String] = []
    var checked = 0
    for name in Demo.states {
        let controller = OnboardingViewController()
        _ = controller.view
        controller.render(Demo.state(name))
        controller.view.layoutSubtreeIfNeeded()
        let report = controller.accessibilityReport()
        let buttons = report["buttons"] as? [[String: String]] ?? []
        let groups = report["groups"] as? [[String: String]] ?? []
        let unlabelled = report["unlabelled"] as? [String] ?? []
        checked += buttons.count + groups.count
        if !unlabelled.isEmpty { failures.append("\(name): sin etiqueta \(unlabelled)") }
        if buttons.isEmpty { failures.append("\(name): ninguna acción") }
        if groups.count < 2 { failures.append("\(name): faltan las dos conexiones") }
        let primary = buttons.first { $0["key"] == "\r" }
        let busy = name == "connecting"
        if busy {
            if buttons.contains(where: { $0["key"] == "\r" }) {
                failures.append("\(name): un intento en marcha no puede tener acción principal")
            }
        } else if primary == nil {
            failures.append("\(name): falta la acción principal con Return")
        }
        let titles = buttons.map { $0["title"] ?? "" }
        if Set(titles).count != titles.count { failures.append("\(name): botones duplicados") }
    }
    jsonLine(["checks": checked, "failures": failures, "states": Demo.states])
    return failures.isEmpty ? 0 : 1
}

private func childProcessCount() -> Int {
    // libproc writes a pid_t per child; with no children it writes nothing.
    var pids = [pid_t](repeating: 0, count: 32)
    let written = pids.withUnsafeMutableBytes { raw in
        proc_listchildpids(getpid(), raw.baseAddress, Int32(raw.count))
    }
    guard written > 0 else { return 0 }
    let candidates = Int(written) / MemoryLayout<pid_t>.size
    let pages = candidates > 0 ? min(candidates, pids.count) : 0
    return pids.prefix(pages).filter { $0 > 0 }.count
}

private func measure() -> Int32 {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let controller = OnboardingViewController()
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 560, height: 520),
        styleMask: [.titled, .closable],
        backing: .buffered,
        defer: false
    )
    window.contentViewController = controller
    controller.render(Demo.state("disconnected"))
    window.layoutIfNeeded()
    controller.view.layoutSubtreeIfNeeded()
    let startup = (ProcessInfo.processInfo.systemUptime - launchUptime) * 1000
    var usage = rusage()
    getrusage(RUSAGE_SELF, &usage)
    let children = childProcessCount()
    // One idle turn of the loop, no timers: the number below is what the window costs doing
    // nothing at all, which is the state a person leaves it in while reading.
    RunLoop.current.run(until: Date().addingTimeInterval(0.25))
    var idleUsage = rusage()
    getrusage(RUSAGE_SELF, &idleUsage)
    jsonLine([
        "startup_ms": Int(startup.rounded()),
        "peak_rss_kb": Int(usage.ru_maxrss / 1024),
        "idle_rss_kb": Int(idleUsage.ru_maxrss / 1024),
        "children": Int(children),
        "engine": false,
    ])
    return 0
}

let arguments = CommandLine.arguments
let app = NSApplication.shared

if arguments.contains("--self-test") {
    app.setActivationPolicy(.accessory)
    exit(selfTest())
}
if arguments.contains("--measure") {
    exit(measure())
}
if let index = arguments.firstIndex(of: "--snapshot"), index + 1 < arguments.count {
    app.setActivationPolicy(.accessory)
    let folder = URL(fileURLWithPath: arguments[index + 1], isDirectory: true)
    try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    for name in Demo.states {
        for (appearance, suffix) in [
            (NSAppearance.Name.aqua, "claro"), (NSAppearance.Name.darkAqua, "oscuro"),
        ] {
            let url = folder.appendingPathComponent("\(name)-\(suffix).png")
            try? png(Demo.state(name), appearance: appearance, to: url)
        }
    }
    print(folder.path)
    exit(0)
}

if let index = arguments.firstIndex(of: "--demo"), index + 1 < arguments.count {
    let delegate = DemoDelegate(stateName: arguments[index + 1])
    app.delegate = delegate
    app.setActivationPolicy(.regular)
    buildMenu(app)
    app.run()
    exit(0)
}

let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
buildMenu(app)
app.run()
