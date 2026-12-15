"""The smallest portable window that runs the onboarding, in Tk (standard library).

Tk is the only graphical toolkit that ships with Python on macOS and Windows, so it is the
one that costs nothing to the person installing this: no runtime to download, no web view to
keep updated. The window is deliberately plain — a title, one sentence, one main button, the
optional ones, a status line and a close button — because everything it does is done by
:mod:`campus_usc_core.auth_flow`, and a prettier window would not make the login safer.

Two things this window never does:

* **Open a browser on its own.** The browser only appears when the person presses «Entrar»;
  drawing the window, listing tools or reading a resource never starts anything.
* **Close the session when the window closes.** «Cerrar» only closes the window. Closing a
  session is its own button, because it is a different decision.

Tk is imported inside the functions: the library stays importable (and testable) on a machine
with no Tk, and the launcher can say so instead of failing with an ImportError.
"""

from __future__ import annotations

import os
import sys
import threading
from collections.abc import Callable
from typing import Any

from .controller import Onboarding

_CREDENTIAL_TEXT = {
    "keyring": "en el llavero del sistema",
    "private_file": "en un archivo privado",
    "environment": "en una variable de entorno",
    "request": "en esta petición",
    "none": "sin guardar",
}
_POLL_MS = 120
_EXPLICIT_ONLY = (
    "Esta ventana se abre solo cuando la pides. Ningún asistente la abre al leer el Campus."
)


def display_available() -> bool:
    """Whether a window can be opened here. Never opens one."""

    if sys.platform.startswith("linux") and not (
        os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")
    ):
        return False
    try:
        import tkinter  # noqa: F401
    except Exception:  # noqa: BLE001 - a Python without Tk is a launcher message, not a crash
        return False
    return True


def run(onboarding: Onboarding, *, parent: Any = None) -> int:
    """Open the window and block until it closes. Returns 2 if it closed mid-attempt."""

    import tkinter as tk
    from tkinter import ttk

    window = _Window(tk, ttk, onboarding, parent=parent)
    window.mainloop()
    return 2 if window.closed_while_busy else 0


class _Window:
    """The widgets, and the thread that keeps a blocking login out of the event loop."""

    def __init__(self, tk: Any, ttk: Any, onboarding: Onboarding, *, parent: Any = None) -> None:
        self.tk = tk
        self.ttk = ttk
        self.onboarding = onboarding
        self.closed_while_busy = False
        self._thread: threading.Thread | None = None
        self._working = False
        self.root = tk.Toplevel(parent) if parent is not None else tk.Tk()
        self.root.title("Campus USC · acceso")
        self.root.minsize(520, 380)
        self.body = ttk.Frame(self.root, padding=18)
        self.body.pack(fill="both", expand=True)
        self.root.protocol("WM_DELETE_WINDOW", self._on_close)
        self._render()

    def mainloop(self) -> None:
        self.root.mainloop()

    # --- drawing -----------------------------------------------------------------------

    def _render(self) -> None:
        state = self.onboarding.state()
        screen = state["screen"]
        for child in self.body.winfo_children():
            child.destroy()
        heading = self.ttk.Label(
            self.body, text=screen["title"], font=("TkDefaultFont", 16, "bold")
        )
        heading.pack(anchor="w")
        self._paragraph(screen["explanation"])
        for notice in screen["notices"]:
            self._paragraph(f"· {notice}", small=True)
        self._paragraph(_session_line(screen["session"]), small=True)
        self._paragraph(f"{screen['writes']['title']}. {screen['writes']['detail']}", small=True)
        self._paragraph(_EXPLICIT_ONLY, small=True)

        if state["failure"] is not None:
            self._failure_block(state["failure"])
        if state["result"] is not None:
            self._paragraph(state["result"]["title"], bold=True)
            self._paragraph(state["result"]["detail"], small=True)
        if state["status"]:
            self._paragraph(state["status"], bold=True)

        row = self.ttk.Frame(self.body)
        row.pack(anchor="w", pady=(14, 0))
        if state["busy"]:
            self.ttk.Button(row, text="Cancelar", command=self._cancel).pack(side="left")
        else:
            self._buttons(row, screen)
        self.ttk.Button(row, text="Cerrar", command=self._on_close).pack(side="left", padx=(8, 0))
        self._paragraph(
            "La sesión se guarda en el llavero del sistema; ninguna contraseña se escribe aquí.",
            small=True,
        )

    def _buttons(self, row: Any, screen: dict[str, Any]) -> None:
        primary = screen.get("primary")
        if primary:
            self.ttk.Button(
                row,
                text=primary["text"],
                command=self._action(primary["action"], screen),
            ).pack(side="left")
        for button in screen.get("secondary") or ():
            self.ttk.Button(
                row,
                text=button["text"],
                command=self._action(button["action"], screen),
            ).pack(side="left", padx=(8, 0))

    def _action(self, action: str, screen: dict[str, Any]) -> Callable[[], None]:
        if action == "log_in":
            return lambda: self._start(lambda: self.onboarding.log_in())
        if action == "use_safari":
            return lambda: self._start(lambda: self.onboarding.log_in(safari=True))
        if action == "install_browser":
            return lambda: self._start(self.onboarding.install_browser)
        if action == "log_out":
            return lambda: self._start(lambda: self.onboarding.log_out())
        # A paste-a-session screen is not part of this distribution; say so instead of
        # drawing a button that does nothing.
        return lambda: None

    def _failure_block(self, failure: dict[str, Any]) -> None:
        self._paragraph(failure["title"], bold=True)
        self._paragraph(failure["explanation"], small=True)
        self._paragraph(f"Código: {failure['code'] or 'desconocido'}", small=True)
        fix = failure.get("fix")
        if fix == "descargar_navegador":
            self.ttk.Button(
                self.body,
                text="Descargar el navegador de acceso",
                command=self._action("install_browser", {}),
            ).pack(anchor="w", pady=(8, 0))
        elif fix in {"reintentar", "abrir_ventana"}:
            self.ttk.Button(
                self.body,
                text="Volver a intentarlo",
                command=self._action("log_in", {}),
            ).pack(anchor="w", pady=(8, 0))

    def _paragraph(self, text: str, *, small: bool = False, bold: bool = False) -> None:
        font = ("TkDefaultFont", 9) if small else None
        if bold:
            font = ("TkDefaultFont", 11, "bold")
        options = {"wraplength": 470, "justify": "left", "anchor": "w"}
        if font is not None:
            options["font"] = font
        label = self.ttk.Label(self.body, text=text, **options)
        label.pack(anchor="w", pady=(6, 0))

    # --- actions -----------------------------------------------------------------------

    def _start(self, work: Callable[[], Any]) -> None:
        if self._working:
            return
        self._working = True
        self._thread = threading.Thread(target=self._work, args=(work,), daemon=True)
        self._thread.start()
        self._poll()

    def _work(self, work: Callable[[], Any]) -> None:
        try:
            work()
        finally:
            self._working = False

    def _poll(self) -> None:
        try:
            self._render()
        except self.tk.TclError:  # the window went away while a job was running
            return
        if self._working:
            self.root.after(_POLL_MS, self._poll)

    def _cancel(self) -> None:
        self.onboarding.cancel()
        self._render()

    def _on_close(self) -> None:
        if self._working:
            self.closed_while_busy = True
            self.onboarding.cancel()
        self.root.destroy()


def _session_line(session: dict[str, Any]) -> str:
    if not session.get("present"):
        return "Sesión: sin guardar en este equipo."
    where = _CREDENTIAL_TEXT.get(str(session.get("credential")), "sin guardar")
    return f"Sesión guardada {where}."


__all__ = ["display_available", "run"]
