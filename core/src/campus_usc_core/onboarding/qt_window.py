"""The onboarding window, in Qt: one implementation for macOS, Windows and Linux.

Why Qt and not three native shells (see docs/ONBOARDING-ESCRITORIO.md for the measurements):

* it is the only toolkit in reach that gives real assistive-technology support on all three —
  VoiceOver through the macOS bridge, UI Automation on Windows and AT-SPI on Linux — plus
  native Wayland and X11, without a web view;
* it keeps **one** window, so the wording, the states and the login ladder are not ported
  three times and cannot drift;
* it is an optional extra of the desktop packaging: the MCP server and the CLI never import it,
  so a student who only wants the assistant pays nothing for the GUI.

The rest of the rules are the earlier ones, unchanged: no timer at rest, no polling, no tray,
no resident process, the window and the isolated login browser close when the login ends, and
academic writes stay off in this screen.

Running it::

    python desktop/qt/app.py                 # the real window
    python desktop/qt/app.py --demo connected
    python desktop/qt/app.py --self-test     # accessibility + keyboard contract, JSON, exit 0/1
    python desktop/qt/app.py --snapshot docs/capturas
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path
from typing import Any

from . import presenter
from .controller import Onboarding

_STATES = ("disconnected", "connecting", "connected", "expired", "error")
_DOTS = {
    "connected": "#28a745",
    "expired": "#d97706",
    "error": "#c62828",
    "connecting": "#1d6fd8",
    "reconnecting": "#1d6fd8",
}
_CREDENTIAL_TEXT = {
    "keyring": "en el llavero del sistema",
    "private_file": "en un archivo privado",
    "environment": "en una variable de entorno",
    "request": "en esta petición",
    "none": "sin guardar",
}


def display_available() -> bool:
    """Whether a window can be opened here. Never opens one."""

    if sys.platform.startswith("linux") and not (
        os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")
    ):
        return False
    return _qt() is not None


def _qt() -> Any | None:
    try:
        from PySide6 import QtWidgets  # noqa: F401
    except Exception:  # noqa: BLE001 - no Qt is a message from the launcher, not a crash
        return None
    return QtWidgets


def _demo_state(name: str) -> dict[str, Any]:
    """Fictional data: the same shape ``Onboarding.state()`` returns, no engine involved."""

    capabilities = {
        "window": True,
        "screen": True,
        "safari_exporter": False,
        "safari_allowed": False,
        "profile_remembers": False,
        "silent_retry_pending": False,
        "window_unavailable": "",
        "methods": ["browser_window", "silent_renewal"],
        "session": {"present": name == "connected", "credential": "keyring", "generation": {}},
        "writes": presenter.writes_state(enabled=False),
    }
    screen = presenter.screen(
        capabilities,
        campus_state=name,
        identity="Ada Lovelace" if name == "connected" else "",
        email_state="unavailable",
    )
    failure = None
    if name == "error":
        failure = presenter.failure("no_browser")
    result = None
    if name == "connected":
        result = presenter.result_summary(
            {
                "method": "browser_window",
                "user_name": "Ada Lovelace",
                "identity_known": True,
                "credential": "keyring",
                "generation": {"epoch": 4},
            }
        )
    status = ""
    return {
        "screen": screen,
        "writes": screen["writes"],
        "session": screen["session"],
        "busy": name == "connecting",
        "status": status,
        "result": result,
        "failure": failure,
        "require_keyring": True,
        "campus_state": name,
        "connections": screen["connections"],
    }


def build_window(state: dict[str, Any], *, on_action: Any = None, on_close: Any = None) -> Any:
    """One window for the real onboarding and for the snapshots: same code, same wording."""

    QtWidgets = _qt()
    assert QtWidgets is not None
    from PySide6 import QtCore, QtGui

    class Window(QtWidgets.QMainWindow):
        def __init__(self) -> None:
            super().__init__()
            self.setWindowTitle("Campus USC")
            self.setAccessibleName("Acceso al Campus de la USC")
            self.setMinimumWidth(560)
            self._on_action = on_action
            self._on_close = on_close
            self.central = QtWidgets.QWidget()
            self.setCentralWidget(self.central)
            self.layout = QtWidgets.QVBoxLayout(self.central)
            self.layout.setContentsMargins(24, 22, 24, 22)
            self.layout.setSpacing(10)
            self.primary: Any = None
            self.render(state)

        def closeEvent(self, event: Any) -> None:  # noqa: N802 - Qt's name
            if self._on_close is not None:
                self._on_close()
            event.accept()

        def render(self, state: dict[str, Any]) -> None:
            while self.layout.count():
                item = self.layout.takeAt(0)
                widget = item.widget()
                if widget is not None:
                    widget.deleteLater()
            self.primary = None
            screen = state["screen"]

            self._heading(screen["title"], size=20)
            self._paragraph(screen["explanation"])
            self._rule()
            for connection in screen["connections"]:
                self._connection_row(connection)
            self._rule()

            if state.get("failure"):
                failure = state["failure"]
                self._heading("⚠︎ " + failure["title"], size=14)
                self._paragraph(failure["explanation"])
                self._paragraph(f"Código: {failure['code'] or 'desconocido'}", secondary=True)
            if state.get("result"):
                self._heading(state["result"]["title"], size=14)
                self._paragraph(state["result"]["detail"], secondary=True)
            if state.get("status"):
                self._status_line(state["status"])
            for notice in screen["notices"]:
                self._paragraph("· " + notice, secondary=True)

            self._rule()
            self._paragraph(screen["writes"]["title"], secondary=True)
            self._paragraph(screen["writes"]["detail"], secondary=True)
            self._paragraph(
                "La sesión se guarda en el llavero del sistema; ninguna contraseña "
                "se escribe aquí.",
                secondary=True,
            )

            row = QtWidgets.QHBoxLayout()
            row.setSpacing(8)
            if state["busy"]:
                row.addWidget(self._button("Cancelar", "cancel", primary=False))
            else:
                if screen["primary"]:
                    self.primary = self._button(
                        screen["primary"]["text"], screen["primary"]["action"], primary=True
                    )
                    row.addWidget(self.primary)
                for secondary in screen["secondary"]:
                    row.addWidget(
                        self._button(
                            secondary["text"],
                            secondary["action"],
                            primary=False,
                            destructive=secondary["action"] == "log_out",
                        )
                    )
            row.addWidget(self._button("Cerrar", "close", primary=False))
            row.addStretch(1)
            self.layout.addLayout(row)
            self.layout.addStretch(1)
            if self.primary is not None:
                self.primary.setFocus()

        # --- pieces -------------------------------------------------------------------

        def _heading(self, text: str, *, size: int) -> None:
            label = QtWidgets.QLabel(text)
            font = label.font()
            font.setPointSize(size)
            font.setWeight(QtGui.QFont.Weight.DemiBold)
            label.setFont(font)
            label.setWordWrap(True)
            label.setAccessibleName(text)
            label.setTextInteractionFlags(QtCore.Qt.TextInteractionFlag.NoTextInteraction)
            self.layout.addWidget(label)

        def _paragraph(self, text: str, *, secondary: bool = False) -> None:
            label = QtWidgets.QLabel(text)
            label.setWordWrap(True)
            label.setAccessibleName(text)
            if secondary:
                label.setForegroundRole(QtGui.QPalette.ColorRole.PlaceholderText)
            self.layout.addWidget(label)

        def _status_line(self, text: str) -> None:
            row = QtWidgets.QHBoxLayout()
            progress = QtWidgets.QProgressBar()
            progress.setRange(0, 0)  # indeterminate: it moves only while there is an answer
            progress.setTextVisible(False)
            progress.setMaximumWidth(120)
            progress.setAccessibleName("En curso")
            row.addWidget(progress)
            label = QtWidgets.QLabel(text)
            label.setWordWrap(True)
            label.setAccessibleName(text)
            row.addWidget(label, 1)
            self.layout.addLayout(row)

        def _connection_row(self, connection: dict[str, Any]) -> None:
            frame = QtWidgets.QFrame()
            frame.setFrameShape(QtWidgets.QFrame.Shape.NoFrame)
            frame.setAccessibleName(f"{connection['title']}: {connection['value']}")
            frame.setAccessibleDescription(connection["detail"])
            row = QtWidgets.QHBoxLayout(frame)
            row.setContentsMargins(0, 4, 0, 4)
            row.setSpacing(10)
            dot = QtWidgets.QLabel("●")
            dot.setStyleSheet(f"color: {_DOTS.get(connection['state'], '#8e8e93')};")
            dot.setAccessibleName("")
            dot.setAccessibleDescription("")
            dot.setFixedWidth(14)
            row.addWidget(dot, 0, QtCore.Qt.AlignmentFlag.AlignTop)
            column = QtWidgets.QVBoxLayout()
            column.setSpacing(1)
            title = QtWidgets.QLabel(connection["title"])
            title.setAccessibleName(connection["title"])
            value = QtWidgets.QLabel(connection["value"])
            value.setAccessibleName(connection["value"])
            value.setWordWrap(True)
            detail = QtWidgets.QLabel(connection["detail"])
            detail.setWordWrap(True)
            detail.setAccessibleName(connection["detail"])
            detail.setForegroundRole(QtGui.QPalette.ColorRole.PlaceholderText)
            column.addWidget(title)
            column.addWidget(value)
            column.addWidget(detail)
            row.addLayout(column, 1)
            self.layout.addWidget(frame)

        def _rule(self) -> None:
            line = QtWidgets.QFrame()
            line.setFrameShape(QtWidgets.QFrame.Shape.HLine)
            line.setFrameShadow(QtWidgets.QFrame.Shadow.Plain)
            line.setAccessibleName("")
            line.setFixedHeight(1)
            self.layout.addWidget(line)

        def _button(
            self,
            title: str,
            action: str,
            *,
            primary: bool,
            destructive: bool = False,
        ) -> Any:
            button = QtWidgets.QPushButton(title)
            button.setAccessibleName(title)
            if primary:
                button.setDefault(True)
                button.setAccessibleDescription("Acción principal de esta pantalla.")
            if destructive:
                button.setAccessibleDescription("Cierra la sesión guardada en este equipo.")
            button.clicked.connect(lambda: self._clicked(action))
            return button

        def _clicked(self, action: str) -> None:
            if action == "close":
                self.close()
                return
            if self._on_action is not None:
                self._on_action(action)

        def accessibility_report(self) -> dict[str, Any]:
            buttons = []
            for button in self.findChildren(QtWidgets.QPushButton):
                buttons.append(
                    {
                        "title": button.text(),
                        "label": button.accessibleName(),
                        "default": button.isDefault(),
                    }
                )
            unnamed = [
                type(widget).__name__
                for widget in self.findChildren(QtWidgets.QWidget)
                if hasattr(widget, "accessibleName")
                and widget.accessibleName() == ""
                and widget.__class__.__name__ in {"QPushButton", "QFrame"}
                # A separator is a QFrame with no layout and no name: decoration, not content.
                and (widget.__class__.__name__ != "QFrame" or widget.layout() is not None)
            ]
            groups = [
                frame.accessibleName()
                for frame in self.findChildren(QtWidgets.QFrame)
                if frame.accessibleName()
            ]
            return {"buttons": buttons, "groups": groups, "unnamed": unnamed}

    return Window()


class Application:
    """The real onboarding: one window, one thread per action, nothing at rest."""

    def __init__(self, *, minutes: int = 15) -> None:
        QtWidgets = _qt()
        assert QtWidgets is not None
        from PySide6 import QtCore

        self.QtCore = QtCore
        self.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])
        self.onboarding = Onboarding(minutes=minutes)
        self.window = build_window(
            self.onboarding.state(), on_action=self._action, on_close=self._close
        )
        self.thread = None

    def run(self) -> int:
        self.window.show()
        self.window.raise_()
        # One command, once: whether the stored session still works. After this the window has
        # no timer, no polling and no child process: it waits for the person.
        self._start(self.onboarding.check_session)
        return self.app.exec()

    def _close(self) -> None:
        self.app.quit()

    def _action(self, action: str) -> None:
        if action == "cancel":
            self.onboarding.cancel()
            self._render(self.onboarding.state())
            return
        if action == "done":
            self.window.close()
            return
        if action == "use_safari":
            self._start(lambda: self.onboarding.log_in(safari=True), close_when_connected=True)
            return
        if action == "log_in":
            self._start(self.onboarding.log_in, close_when_connected=True)
            return
        if action == "reconnect":
            self._start(self.onboarding.reconnect)
            return
        if action == "log_out":
            self._start(self.onboarding.log_out)
            return
        if action == "install_browser":
            self._start(self.onboarding.install_browser)

    def _start(self, work: Any, *, close_when_connected: bool = False) -> None:
        QtCore = self.QtCore

        class Worker(QtCore.QThread):
            finished_state = QtCore.Signal(dict)
            status = QtCore.Signal(str)

            def run(self) -> None:
                self.finished_state.emit(work())

        self.onboarding.set_status_sink(lambda text: worker.status.emit(text))
        worker = Worker(self.window)
        self.worker = worker
        worker.status.connect(
            lambda text: self._render(self.onboarding.state(), busy=True, status=text)
        )
        worker.finished_state.connect(
            lambda state: self._done(state, close_when_connected=close_when_connected)
        )
        self.window.setEnabled(False)
        worker.start()

    def _done(self, state: dict[str, Any], *, close_when_connected: bool) -> None:
        self.window.setEnabled(True)
        self._render(state)
        if close_when_connected and state.get("campus_state") == "connected":
            # The window and the isolated browser are gone when the login ends; nothing stays
            # open to look after a session that is already in the keychain.
            self.window.close()

    def _render(self, state: dict[str, Any], *, busy: bool = False, status: str = "") -> None:
        shown = dict(state)
        shown["busy"] = busy or bool(state.get("busy"))
        shown["status"] = status or state.get("status", "")
        self.window.render(shown)


def _is_dark(app: Any) -> bool:
    from PySide6 import QtCore

    scheme = getattr(app.styleHints(), "colorScheme", None)
    if scheme is None:
        return False
    try:
        return scheme() == QtCore.Qt.ColorScheme.Dark
    except Exception:  # noqa: BLE001 - older Qt without the enum
        return False


def _apply_palette(app: Any, dark: bool) -> None:
    """A palette for the two schemes, built from the same greys the platform uses."""

    from PySide6 import QtGui

    palette = QtGui.QPalette()
    if dark:
        window, base, text, muted = (30, 30, 30), (38, 38, 38), (240, 240, 240), (170, 170, 170)
    else:
        window, base, text, muted = (240, 240, 240), (255, 255, 255), (20, 20, 20), (110, 110, 110)
    button = QtGui.QColor(45, 45, 45) if dark else QtGui.QColor(250, 250, 250)
    palette.setColor(QtGui.QPalette.ColorRole.Window, QtGui.QColor(*window))
    palette.setColor(QtGui.QPalette.ColorRole.WindowText, QtGui.QColor(*text))
    palette.setColor(QtGui.QPalette.ColorRole.Base, QtGui.QColor(*base))
    palette.setColor(QtGui.QPalette.ColorRole.AlternateBase, QtGui.QColor(*base))
    palette.setColor(QtGui.QPalette.ColorRole.Text, QtGui.QColor(*text))
    palette.setColor(QtGui.QPalette.ColorRole.Button, button)
    palette.setColor(QtGui.QPalette.ColorRole.ButtonText, QtGui.QColor(*text))
    palette.setColor(QtGui.QPalette.ColorRole.PlaceholderText, QtGui.QColor(*muted))
    palette.setColor(QtGui.QPalette.ColorRole.Highlight, QtGui.QColor(29, 111, 216))
    palette.setColor(QtGui.QPalette.ColorRole.HighlightedText, QtGui.QColor(255, 255, 255))
    palette.setColor(QtGui.QPalette.ColorRole.ToolTipBase, QtGui.QColor(*base))
    palette.setColor(QtGui.QPalette.ColorRole.ToolTipText, QtGui.QColor(*text))
    app.setPalette(palette)


def _palette(app: Any) -> None:
    """Follow the platform: native theming where it exists, Fusion + palette on Linux.

    macOS and Windows already resolve light/dark, the system accent and the accessibility
    contrast settings in their native style; overriding them there would be worse, not better.
    Linux desktops differ too much (GNOME, KDE, Wayland, X11), so Fusion with the palette of
    the scheme in force is the closest thing to «looks native» that holds everywhere.
    """

    from PySide6 import QtWidgets

    if sys.platform.startswith("linux"):
        app.setStyle(QtWidgets.QStyleFactory.create("Fusion"))
        _apply_palette(app, _is_dark(app))


def _force_scheme(app: Any, dark: bool) -> None:
    """Ask Qt for a scheme, for the snapshots: a PNG has to show both without a desktop."""

    from PySide6 import QtCore

    setter = getattr(app.styleHints(), "setColorScheme", None)
    if setter is not None:
        setter(QtCore.Qt.ColorScheme.Dark if dark else QtCore.Qt.ColorScheme.Light)


def self_test() -> int:
    """Accessibility and keyboard contract, offscreen, with fictional data."""

    QtWidgets = _qt()
    assert QtWidgets is not None
    app = QtWidgets.QApplication([])
    _palette(app)
    failures: list[str] = []
    checked = 0
    for name in _STATES:
        window = build_window(_demo_state(name))
        report = window.accessibility_report()
        buttons = report["buttons"]
        groups = report["groups"]
        checked += len(buttons) + len(groups)
        if report["unnamed"]:
            failures.append(f"{name}: sin nombre accesible {sorted(set(report['unnamed']))}")
        if not groups:
            failures.append(f"{name}: faltan las dos conexiones")
        if len(groups) < 2:
            failures.append(f"{name}: menos de dos conexiones")
        defaults = [button for button in buttons if button["default"]]
        if name == "connecting":
            if defaults:
                failures.append(f"{name}: un intento en marcha no puede tener acción principal")
        elif len(defaults) != 1:
            failures.append(f"{name}: se esperaba una acción principal, hay {len(defaults)}")
        titles = [button["title"] for button in buttons]
        if len(set(titles)) != len(titles):
            failures.append(f"{name}: botones duplicados")
        if any(not button["label"] for button in buttons):
            failures.append(f"{name}: botón sin etiqueta")
        window.deleteLater()
    print(json.dumps({"checks": checked, "failures": failures, "states": _STATES}))
    return 0 if not failures else 1


def snapshot(folder: Path) -> int:
    """PNG of the real window, light and dark, from fictional data. No screen needed."""

    QtWidgets = _qt()
    assert QtWidgets is not None
    app = QtWidgets.QApplication([])
    folder.mkdir(parents=True, exist_ok=True)
    for name in _STATES:
        for dark, suffix in ((False, "claro"), (True, "oscuro")):
            _force_scheme(app, dark)
            _apply_palette(app, dark)
            window = build_window(_demo_state(name))
            window.adjustSize()
            window.resize(max(600, window.width()), window.sizeHint().height())
            window.show()
            app.processEvents()
            image = window.grab()
            image.save(str(folder / f"{name}-{suffix}.png"), "PNG")
            window.close()
            window.deleteLater()
            app.processEvents()
    print(folder)
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="campus-usc-acceso-qt",
        description="Ventana local del acceso al Campus: una sola implementación para macOS, "
        "Windows y Linux.",
    )
    parser.add_argument("--demo", choices=_STATES, help="Datos ficticios, sin motor")
    parser.add_argument("--self-test", action="store_true", help="Contrato de accesibilidad")
    parser.add_argument("--snapshot", metavar="CARPETA", help="PNG de cada estado")
    parser.add_argument("--exit-after", type=float, default=0.0, help="Solo para medir")
    parser.add_argument("--minutes", type=int, default=15, help="Minutos de la ventana oficial")
    args = parser.parse_args(argv)

    if _qt() is None:
        print(
            "Falta Qt en este equipo: la ventana del acceso se instala con el paquete de "
            "escritorio (PySide6). El servidor MCP y el CLI funcionan sin ella.",
            file=sys.stderr,
        )
        return 3
    if args.self_test:
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
        return self_test()
    if args.snapshot:
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
        return snapshot(Path(args.snapshot))
    if not display_available():
        print(
            "Esta instalación necesita una ventana para entrar en el Campus y aquí no hay "
            "ninguna disponible (¿una sesión por SSH?). El acceso gráfico no está disponible; "
            "no se abre ningún navegador.",
            file=sys.stderr,
        )
        return 3

    import time

    started = time.monotonic()
    if args.demo:
        QtWidgets = _qt()
        assert QtWidgets is not None
        app = QtWidgets.QApplication([])
        _palette(app)
        window = build_window(_demo_state(args.demo))
        window.show()
        print(
            json.dumps(
                {
                    "startup_ms": int((time.monotonic() - started) * 1000),
                    "children": _children(),
                    "demo": args.demo,
                }
            ),
            flush=True,
        )
        if args.exit_after:
            QtWidgets.QApplication.instance().processEvents()
            time.sleep(args.exit_after)
        return 0

    QtWidgets = _qt()
    assert QtWidgets is not None
    app = QtWidgets.QApplication([])
    _palette(app)
    application = Application(minutes=args.minutes)
    print(
        json.dumps(
            {"startup_ms": int((time.monotonic() - started) * 1000), "children": _children()},
        ),
        flush=True,
    )
    return application.run()


def _children() -> int | None:
    """Child processes of this one, without spawning any to find out."""

    if sys.platform.startswith("linux"):
        try:
            mine = Path(f"/proc/{os.getpid()}/task")
            count = 0
            for task in mine.iterdir():
                children = task / "children"
                if children.read_text().strip():
                    count += len(children.read_text().split())
            return count
        except OSError:
            return None
    if sys.platform == "darwin":
        try:
            import ctypes

            libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
            buffer = (ctypes.c_int * 64)()
            written = libproc.proc_listchildpids(
                os.getpid(), ctypes.byref(buffer), ctypes.sizeof(buffer)
            )
            return max(0, int(written) // ctypes.sizeof(ctypes.c_int))
        except Exception:  # noqa: BLE001 - the count is a nicety, not a guarantee
            return None
    return None


if __name__ == "__main__":  # pragma: no cover - exercised through main()
    raise SystemExit(main())
