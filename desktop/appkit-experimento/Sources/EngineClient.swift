// One short-lived Python process per command: the window holds no engine while it is idle.
//
// Energy is the reason for that shape. A long-lived engine would be a resident Python (~30 MB)
// and a live child process for as long as the window is open, which is exactly what this
// desktop shell must not have. So every action starts the engine, gets one answer and lets it
// exit; at rest the application has no children, no timers and no background work.
//
// The engine is the same `campus_usc_core.onboarding.engine` the Tk fallback uses, so the
// wording, the states and the login ladder cannot drift between the two shells.

import Darwin
import Foundation

enum EngineFailure: Error {
    case pythonMissing(String)
    case cannotStart(String)
    case noAnswer(String)
    case invalidAnswer(String)
}

final class EngineClient {
    private let python: String
    private var process: Process?
    private var stdin: FileHandle?
    private var buffer = Data()
    private var finished = false
    private var stderrTail = ""
    private var onStatus: ((String) -> Void)?
    private var onState: ((UIState) -> Void)?
    private var onError: ((EngineFailure) -> Void)?

    /// The interpreter is the one the package was installed into. A packaged app must set
    /// `CAMPUS_USC_PYTHON` to the runtime it ships; development uses the checkout's venv.
    init(python: String? = nil) {
        let environment = ProcessInfo.processInfo.environment
        self.python = python ?? environment["CAMPUS_USC_PYTHON"] ?? "/usr/bin/python3"
    }

    var isRunning: Bool { process?.isRunning ?? false }

    func send(
        _ command: String,
        _ arguments: [String: Any] = [:],
        onStatus: @escaping (String) -> Void,
        onState: @escaping (UIState) -> Void,
        onError: @escaping (EngineFailure) -> Void
    ) {
        guard process == nil else { return }
        finished = false
        buffer.removeAll()
        stderrTail = ""
        self.onStatus = onStatus
        self.onState = onState
        self.onError = onError

        guard FileManager.default.isExecutableFile(atPath: python) else {
            onError(.pythonMissing(python))
            reset()
            return
        }

        let task = Process()
        task.executableURL = URL(fileURLWithPath: python)
        task.arguments = ["-m", "campus_usc_core.onboarding.engine"]
        var environment = ProcessInfo.processInfo.environment
        environment["PYTHONUNBUFFERED"] = "1"
        task.environment = environment

        let input = Pipe()
        let output = Pipe()
        let errors = Pipe()
        task.standardInput = input
        task.standardOutput = output
        task.standardError = errors
        stdin = input.fileHandleForWriting

        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty else { return }
            self?.consume(data)
        }
        errors.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty, let text = String(data: data, encoding: .utf8) else { return }
            self?.stderrTail = String((self?.stderrTail ?? "") + text).suffix(2000).description
        }
        task.terminationHandler = { [weak self] _ in
            DispatchQueue.main.async { self?.terminated() }
        }

        do {
            try task.run()
        } catch {
            onError(.cannotStart(String(describing: error)))
            reset()
            return
        }
        process = task

        var document: [String: Any] = ["command": command]
        for (key, value) in arguments { document[key] = value }
        guard
            let data = try? JSONSerialization.data(withJSONObject: document, options: []),
            var line = String(data: data, encoding: .utf8)
        else {
            onError(.cannotStart("no se pudo serializar la orden"))
            stop()
            return
        }
        line += "\n"
        input.fileHandleForWriting.write(Data(line.utf8))
    }

    /// The cooperative cancel: the engine sets the same flag the login ladder checks between
    /// steps, so nothing is stored and the isolated browser is left to close by itself.
    func cancel() {
        guard let task = process, task.isRunning else { return }
        kill(task.processIdentifier, SIGINT)
    }

    func stop() {
        stdin?.closeFile()
        stdin = nil
        guard let task = process, task.isRunning else { return }
        kill(task.processIdentifier, SIGTERM)
    }

    // --- inside ---------------------------------------------------------------------

    private func consume(_ data: Data) {
        buffer.append(data)
        while let newline = buffer.firstIndex(of: 0x0A) {
            let lineData = buffer[buffer.startIndex..<newline]
            buffer.removeSubrange(buffer.startIndex...newline)
            guard let text = String(data: lineData, encoding: .utf8), !text.isEmpty else {
                continue
            }
            guard let payload = try? JSONSerialization.jsonObject(with: Data(text.utf8))
                as? [String: Any], let type = payload["type"] as? String
            else {
                continue
            }
            switch type {
            case "status":
                let message = payload["text"] as? String ?? ""
                DispatchQueue.main.async { self.onStatus?(message) }
            case "state":
                guard let statePayload = payload["state"] as? [String: Any],
                    let stateData = try? JSONSerialization.data(withJSONObject: statePayload),
                    let state = try? JSONDecoder().decode(UIState.self, from: stateData)
                else {
                    DispatchQueue.main.async { self.fail(.invalidAnswer("estado ilegible")) }
                    return
                }
                DispatchQueue.main.async {
                    self.finished = true
                    self.onState?(state)
                    self.closeInput()
                }
            case "error":
                let message = payload["message"] as? String ?? "error del motor"
                DispatchQueue.main.async { self.fail(.noAnswer(message)) }
                return
            default:
                continue
            }
        }
    }

    private func terminated() {
        if !finished, let handler = onError {
            handler(.noAnswer(stderrTail.isEmpty ? "el motor terminó sin respuesta" : stderrTail))
        }
        reset()
    }

    private func fail(_ failure: EngineFailure) {
        guard !finished else { return }
        finished = true
        onError?(failure)
        closeInput()
    }

    private func closeInput() {
        stdin?.closeFile()
        stdin = nil
    }

    private func reset() {
        process = nil
        closeInput()
        onStatus = nil
        onState = nil
        onError = nil
        buffer.removeAll()
    }
}
