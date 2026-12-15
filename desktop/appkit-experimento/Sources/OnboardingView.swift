// The window: AppKit controls, system colours, system fonts and VoiceOver labels.
//
// Design rules this file follows, and why (see docs/ONBOARDING-ESCRITORIO.md for the reasoning):
//
// * It is a stock AppKit window with stock controls. No web view, no custom drawing, no
//   animation: `NSColor.labelColor`, `NSColor.secondaryLabelColor` and
//   `NSFont.preferredFont(forTextStyle:)` make light/dark, the system text size and the
//   accessibility contrast settings the person already chose apply without this code knowing
//   about them.
// * One primary action, visually and by keyboard: Return triggers it, Escape cancels a running
//   attempt, Tab walks the controls and Cmd+W closes the window (which does not log out).
// * Every control carries an accessibility label and help text, and each connection row is a
//   group whose label is the whole sentence ("Campus Virtual: Conectado · Ada Lovelace"), so
//   VoiceOver reads a state, not a pile of loose words.
// * No timer, no polling, no spinner at rest: the progress indicator only animates while an
//   answer is on its way, and stops the moment the engine answers.

import AppKit

final class ConnectionRow: NSView {
    private let dot = NSView()
    private let title = NSTextField(labelWithString: "")
    private let value = NSTextField(labelWithString: "")
    private let detail = NSTextField(labelWithString: "")

    init(_ connection: Connection) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.wantsLayer = true
        dot.layer?.cornerRadius = 4
        dot.layer?.backgroundColor = ConnectionRow.colour(for: connection.state).cgColor

        title.translatesAutoresizingMaskIntoConstraints = false
        title.font = NSFont.preferredFont(forTextStyle: .headline)
        title.textColor = .labelColor
        title.stringValue = connection.title
        title.setAccessibilityLabel(connection.title)

        value.translatesAutoresizingMaskIntoConstraints = false
        value.font = NSFont.preferredFont(forTextStyle: .body)
        value.textColor = .labelColor
        value.stringValue = connection.value
        value.lineBreakMode = .byWordWrapping
        value.maximumNumberOfLines = 0

        detail.translatesAutoresizingMaskIntoConstraints = false
        detail.font = NSFont.preferredFont(forTextStyle: .footnote)
        detail.textColor = .secondaryLabelColor
        detail.stringValue = connection.detail
        detail.lineBreakMode = .byWordWrapping
        detail.maximumNumberOfLines = 0

        addSubview(dot)
        addSubview(title)
        addSubview(value)
        addSubview(detail)

        NSLayoutConstraint.activate([
            dot.leadingAnchor.constraint(equalTo: leadingAnchor),
            dot.topAnchor.constraint(equalTo: title.firstBaselineAnchor, constant: -5),
            dot.widthAnchor.constraint(equalToConstant: 8),
            dot.heightAnchor.constraint(equalToConstant: 8),

            title.leadingAnchor.constraint(equalTo: dot.trailingAnchor, constant: 8),
            title.topAnchor.constraint(equalTo: topAnchor),
            title.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),

            value.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            value.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 2),
            value.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),

            detail.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            detail.topAnchor.constraint(equalTo: value.bottomAnchor, constant: 2),
            detail.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            detail.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])

        // The row is one group with the whole sentence: the three labels inside it would be
        // noise for VoiceOver, which is why they are hidden from the accessibility tree.
        for label in [title, value, detail] {
            label.setAccessibilityElement(false)
        }
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("\(connection.title): \(connection.value)")
        setAccessibilityHelp(connection.detail)
    }

    required init?(coder: NSCoder) { nil }

    static func colour(for state: String) -> NSColor {
        switch state {
        case "connected": return .systemGreen
        case "expired": return .systemOrange
        case "error": return .systemRed
        case "connecting", "reconnecting": return .systemBlue
        default: return .tertiaryLabelColor
        }
    }
}

final class OnboardingViewController: NSViewController {
    var onAction: ((String) -> Void)?
    var onClose: (() -> Void)?
    private let stack = NSStackView()
    private var state: UIState?
    private var primaryButton: NSButton?
    private var cancelButton: NSButton?

    override func loadView() {
        let root = NSView()
        root.translatesAutoresizingMaskIntoConstraints = false
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 24),
            stack.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -24),
            stack.topAnchor.constraint(equalTo: root.topAnchor, constant: 22),
            stack.bottomAnchor.constraint(lessThanOrEqualTo: root.bottomAnchor, constant: -22),
            root.widthAnchor.constraint(greaterThanOrEqualToConstant: 520),
        ])
        view = root
    }

    func render(_ state: UIState) {
        self.state = state
        _ = view  // loads the view on demand, the same on macOS 12 and 14
        for child in stack.arrangedSubviews {
            stack.removeArrangedSubview(child)
            child.removeFromSuperview()
        }
        primaryButton = nil
        cancelButton = nil

        stack.addArrangedSubview(heading(state.screen.title, style: .title2, weight: .semibold))
        stack.addArrangedSubview(paragraph(state.screen.explanation, secondary: false))
        stack.addArrangedSubview(separator())

        for connection in state.screen.connections {
            stack.addArrangedSubview(ConnectionRow(connection))
        }
        stack.addArrangedSubview(separator())

        if let failure = state.failure {
            stack.addArrangedSubview(errorHeading(failure.title))
            stack.addArrangedSubview(paragraph(failure.explanation, secondary: false))
            stack.addArrangedSubview(
                paragraph("Código: \(failure.code.isEmpty ? "desconocido" : failure.code)",
                          secondary: true)
            )
        }
        if let result = state.result {
            stack.addArrangedSubview(heading(result.title, style: .headline, weight: .semibold))
            stack.addArrangedSubview(paragraph(result.detail, secondary: true))
        }
        if !state.status.isEmpty {
            stack.addArrangedSubview(progressLine(state.status))
        }
        for notice in state.screen.notices {
            stack.addArrangedSubview(paragraph("· \(notice)", secondary: true))
        }

        stack.addArrangedSubview(separator())
        stack.addArrangedSubview(paragraph(state.screen.writes.title, secondary: true))
        stack.addArrangedSubview(paragraph(state.screen.writes.detail, secondary: true))
        stack.addArrangedSubview(
            paragraph(
                "La sesión se guarda en el llavero del sistema; ninguna contraseña se escribe aquí.",
                secondary: true
            )
        )

        let buttons = NSStackView()
        buttons.orientation = .horizontal
        buttons.spacing = 8
        buttons.translatesAutoresizingMaskIntoConstraints = false
        if state.busy || !state.status.isEmpty && state.screen.primary == nil {
            buttons.addArrangedSubview(actionButton("Cancelar", action: "cancel", primary: false,
                                                    escape: true))
        } else {
            if let primary = state.screen.primary {
                let button = actionButton(primary.text, action: primary.action, primary: true,
                                          escape: false)
                primaryButton = button
                buttons.addArrangedSubview(button)
            }
            for secondary in state.screen.secondary {
                buttons.addArrangedSubview(
                    actionButton(secondary.text, action: secondary.action, primary: false,
                                 escape: false, destructive: secondary.action == "log_out")
                )
            }
        }
        let close = NSButton(title: "Cerrar", target: self, action: #selector(closeTapped))
        close.bezelStyle = .rounded
        close.setAccessibilityLabel("Cerrar la ventana sin cerrar la sesión")
        close.setAccessibilityHelp("Cerrar la ventana no cierra tu sesión del Campus.")
        buttons.addArrangedSubview(close)
        stack.addArrangedSubview(buttons)

        view.window?.initialFirstResponder = primaryButton ?? close
        view.window?.makeFirstResponder(primaryButton ?? close)
    }

    // --- pieces ------------------------------------------------------------------------

    private func heading(_ text: String, style: NSFont.TextStyle, weight: NSFont.Weight) -> NSTextField {
        let label = NSTextField(labelWithString: text)
        let size = NSFont.preferredFont(forTextStyle: style).pointSize
        label.font = NSFont.systemFont(ofSize: size, weight: weight)
        label.textColor = .labelColor
        label.lineBreakMode = .byWordWrapping
        label.maximumNumberOfLines = 0
        label.setAccessibilityLabel(text)
        return label
    }

    private func paragraph(_ text: String, secondary: Bool) -> NSTextField {
        let label = NSTextField(wrappingLabelWithString: text)
        label.font = NSFont.preferredFont(forTextStyle: secondary ? .footnote : .body)
        label.textColor = secondary ? .secondaryLabelColor : .labelColor
        label.isSelectable = false
        label.setAccessibilityLabel(text)
        return label
    }

    private func errorHeading(_ text: String) -> NSView {
        let row = NSStackView()
        row.orientation = .horizontal
        row.spacing = 6
        if let symbol = NSImage(systemSymbolName: "exclamationmark.triangle.fill",
                                accessibilityDescription: "Aviso") {
            let icon = NSImageView(image: symbol)
            icon.contentTintColor = .systemRed
            icon.setAccessibilityLabel("Aviso")
            row.addArrangedSubview(icon)
        }
        row.addArrangedSubview(heading(text, style: .headline, weight: .semibold))
        return row
    }

    private func progressLine(_ text: String) -> NSView {
        let row = NSStackView()
        row.orientation = .horizontal
        row.spacing = 8
        let spinner = NSProgressIndicator()
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isIndeterminate = true
        spinner.setAccessibilityLabel("En curso")
        // A spinner is the only animation here, and it exists only while there is an answer
        // on its way. At rest there is nothing moving on this screen.
        spinner.startAnimation(nil)
        row.addArrangedSubview(spinner)
        row.addArrangedSubview(paragraph(text, secondary: false))
        return row
    }

    private func separator() -> NSBox {
        let line = NSBox()
        line.boxType = .separator
        line.translatesAutoresizingMaskIntoConstraints = false
        line.setAccessibilityElement(false)  // decorative: VoiceOver reads the rows, not the rule
        return line
    }

    private func actionButton(
        _ title: String,
        action: String,
        primary: Bool,
        escape: Bool,
        destructive: Bool = false
    ) -> NSButton {
        let button = NSButton(title: title, target: self, action: #selector(buttonTapped(_:)))
        button.bezelStyle = .rounded
        button.identifier = NSUserInterfaceItemIdentifier(action)
        button.keyEquivalent = escape ? "\u{1b}" : (primary ? "\r" : "")
        button.setAccessibilityLabel(title)
        if destructive {
            button.hasDestructiveAction = true
        }
        if primary {
            button.setAccessibilityHelp("Acción principal de esta pantalla.")
        }
        return button
    }

    // --- actions -----------------------------------------------------------------------

    @objc private func buttonTapped(_ sender: NSButton) {
        guard let action = sender.identifier?.rawValue else { return }
        if action == "done" {
            onClose?()
            return
        }
        onAction?(action)
    }

    @objc private func closeTapped() { onClose?() }

    func focusPrimary() {
        if let button = primaryButton {
            view.window?.makeFirstResponder(button)
        }
    }

    /// Everything VoiceOver stops at, collected so a test can assert it instead of hoping.
    ///
    /// `NSButton.isAccessibilityElement()` reports `false` even for a button VoiceOver reads
    /// happily, so the walk classifies by type: a button and a connection row must be labelled,
    /// a separator (the only `NSBox` here) is decoration and is not counted.
    func accessibilityReport() -> [String: Any] {
        var buttons: [[String: String]] = []
        var groups: [[String: String]] = []
        var unlabelled: [String] = []
        func walk(_ view: NSView) {
            if let button = view as? NSButton {
                let label = button.accessibilityLabel() ?? ""
                buttons.append([
                    "title": button.title,
                    "label": label,
                    "key": button.keyEquivalent,
                ])
                if label.isEmpty { unlabelled.append("button:\(button.title)") }
            } else if let row = view as? ConnectionRow {
                let label = row.accessibilityLabel() ?? ""
                groups.append(["label": label])
                if label.isEmpty { unlabelled.append("row") }
            }
            for child in view.subviews { walk(child) }
        }
        walk(view)
        return ["buttons": buttons, "groups": groups, "unlabelled": unlabelled]
    }
}
