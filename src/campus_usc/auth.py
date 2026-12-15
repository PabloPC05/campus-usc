"""Getting into the Campus without having to think about it.

:func:`ensure` runs when the Campus says the session is over (or there never was one):

1. **silently**, with no window: the login browser remembers your Microsoft account, like
   any browser does, and gets a new Campus session in a few seconds;
2. with someone at the terminal and the safari-use exporter present *and asked for*
   (``campus entrar --safari`` or ``CAMPUS_SESION_SAFARI=1``), Microsoft's «keep me signed
   in» cookies are asked of Safari (it shows a «Permitir / Denegar» alert) and a throwaway
   headless browser signs in with them, in memory only; off with ``CAMPUS_SIN_SAFARI=1``;
3. if Microsoft still needs you (the first time, a new password, MFA) and someone is at the
   terminal, a window opens on the Campus's Microsoft sign-in and closes by itself.

The order itself lives in :mod:`campus_usc_core.auth_flow`, the same one ``mcp-usc login``
and the graphical installer use: this module only puts it in terminal words. The background
refresher only tries step 1 (it never pops an alert). After a silent attempt fails it is not
retried for ten minutes, so an expired account never keeps a browser busy.
"""

from __future__ import annotations

from typing import Any

SILENT_RETRY = 600  # seconds after a failed silent renewal before trying it again

INTRO = (
    "",
    "  Para ver tu Campus hay que entrar con tu cuenta de la USC.",
    "  Se abre una ventana: escribe tu correo y tu contraseña de la USC y acepta el aviso",
    "  del móvil, igual que en la web. Si pregunta «¿Mantener la sesión iniciada?», pulsa",
    "  «Sí»: así las próximas veces entrará solo. La ventana se cierra sola al acabar.",
    "",
)


NO_SCREEN = (
    "Este ordenador no tiene pantalla para la ventana de entrar (¿estás por SSH?). "
    "Escribe campus entrar: te dirá cómo entrar con el navegador de otro equipo."
)
# What `campus entrar` says before asking for the session by hand.
NO_SCREEN_PASTE = (
    "Este ordenador no tiene pantalla para abrir la ventana de entrar (¿estás por SSH?): "
    "entra con el navegador de otro equipo y pega aquí la sesión."
)
NO_BROWSER_PASTE = (
    "No encuentro Chrome, Edge, Brave ni Chromium para abrir la ventana de entrar: entra con "
    "tu navegador y pega aquí la sesión. (Para no tener que hacerlo, instala Chrome o Edge, o "
    "añade el navegador incluido con el instalador: campus modulos te dice cómo.)"
)


def _navegador_line() -> str:
    """The line that adds the bundled browser, with the version installed here, not a branch."""

    from . import __version__
    from . import artefactos as publicado

    return publicado.linea(publicado.argv("uv", __version__, ["navegador"]))


def no_browser() -> str:
    """Why there is no sign-in window, with the command that adds the bundled browser.

    Built when it is said, not when this module is imported: the command names the installed
    version and asks for the data folder, and a Tab (which imports every screen) has no reason
    to touch the filesystem to render a message nobody asked for.
    """

    return (
        "No encuentro Chrome, Edge, Brave ni Chromium para la ventana de entrar. Puedes instalar "
        "uno de ellos, entrar con tu navegador pegando la sesión (campus entrar pegar) o añadir "
        "el navegador incluido (unos 160 MB): " + _navegador_line()
    )


def has_screen() -> bool:
    """Whether a login window can open here (a Linux server over SSH has no display)."""

    from campus_usc_core.auth_flow import has_screen as engine_has_screen

    return engine_has_screen()


def session_saved() -> bool:
    """Whether a Campus session is stored here (expired or not) or you never logged in."""

    try:
        from campus_usc_core.credentials import CredentialStore
        from campus_usc_core.session_auth import SESSION_CREDENTIAL_NAME

        return bool(CredentialStore().get(SESSION_CREDENTIAL_NAME))
    except Exception:  # noqa: BLE001 - only picks the wording of a message
        return False


def bundled_browser() -> bool:
    """Whether the bundled login browser (Playwright, the `navegador` extra) is installed."""

    from campus_usc_core.auth_flow import bundled_browser as engine_has_one

    return engine_has_one()


def window_unavailable() -> str | None:
    """Why the sign-in window cannot open here (no screen, no browser), or None if it can."""

    if not has_screen():
        return NO_SCREEN_PASTE
    if not available():
        return NO_BROWSER_PASTE
    return None


def available() -> bool:
    """Whether a login window can be opened: your Chrome/Edge/Brave, or the bundled one."""

    from campus_usc_core.auth_flow import capabilities

    return bool(capabilities()["window"])


def _settings() -> Any:
    from campus_usc_core.settings import Settings

    return Settings.from_env()


def _say(line: str) -> None:
    import sys

    sys.stderr.write(line + "\n")
    sys.stderr.flush()


def remembers_someone(settings: Any | None = None) -> bool:
    """Whether the login window was ever used here: only then can it renew with no window."""

    from campus_usc_core import auth_flow

    return auth_flow.remembers_someone(settings)


def safari_present() -> bool:
    """Whether Safari's Microsoft session can be asked for (exporter running, not disabled)."""

    try:
        from campus_usc_core import safari_cookies

        return safari_cookies.available() and not safari_cookies.disabled()
    except Exception:  # noqa: BLE001 - only decides whether to offer it
        return False


class _Terminal:
    """The terminal's wording for the events the shared ladder emits."""

    def __init__(self, interactive: bool) -> None:
        self.interactive = interactive
        self._spinner: Any = None

    def __call__(self, event: Any, detail: str) -> None:
        from campus_usc_core.auth_flow import LoginEvent

        if event is LoginEvent.RENEWING:
            if self.interactive and self._spinner is None:
                from .sources import Spinner

                self._spinner = Spinner("Renovando la sesión del Campus")
                self._spinner.start()
            return
        self.stop()
        if event is LoginEvent.WINDOW:
            for line in INTRO:
                _say(line)
        elif event is LoginEvent.SAFARI:
            _say(
                "  Pidiendo tu sesión de Microsoft a Safari: pulsa Permitir en el aviso "
                "que ha salido…"
            )
        elif event is LoginEvent.SAFARI_FAILED:
            _say(f"  {detail} (se puede desactivar con CAMPUS_SIN_SAFARI=1)")

    def stop(self) -> None:
        if self._spinner is not None:
            self._spinner.stop()
            self._spinner = None


def ensure(*, interactive: bool, minutes: int = 15, safari: bool | None = None) -> bool:
    """True once there is a working Campus session again.

    ``safari`` says whether the personal browser may be asked; ``None`` leaves it to
    ``CAMPUS_SESION_SAFARI``. It is never asked without one of the two.
    """

    import asyncio
    import os

    from campus_usc_core import auth_flow

    # `asyncio` is imported here and not at the top: on Windows it drags `_overlapped`, and a
    # Tab (which imports every screen, and every screen imports this module) must stay light.
    if os.environ.get("CAMPUS_NO_LOGIN"):
        return False  # CAMPUS_NO_LOGIN=1: nothing may open a browser (tests, scripts)
    terminal = _Terminal(interactive)
    options = auth_flow.LoginOptions(
        interactive=interactive,
        minutes=minutes,
        safari=auth_flow.safari_requested(safari),
        on_event=terminal,
    )
    try:
        result = asyncio.run(auth_flow.log_in(_settings(), options))
    except auth_flow.LoginCancelled:
        return False
    except auth_flow.LoginUnavailable as exc:
        _explain(exc, interactive=interactive)
        return False
    finally:
        terminal.stop()
    if result.method == auth_flow.SAFARI_METHOD:
        _say("  Sesión renovada con la de Safari.")
    return True


def _explain(exc: Any, *, interactive: bool) -> None:
    """Say what happened, in the words of this command, or stay quiet in the background."""

    if not interactive or exc.code == "needs_person":
        return
    if exc.code == "no_screen":
        _say("  " + NO_SCREEN)
        return
    if exc.code in {"timed_out", "window_failed"}:
        from .views import fail

        fail(str(exc))


class SessionExpired(Exception):
    """The Campus asked for a login before anything was changed: safe to run again."""


def run_with_session(attempt: Any, *, interactive: bool) -> int:
    """``attempt()``; if it raises :class:`SessionExpired`, get in and try once more."""

    from .views import fail

    for tries in range(2):
        try:
            return attempt()
        except SessionExpired:
            if tries or not ensure(interactive=interactive):
                break
    return fail("La sesión del Campus caducó y no se pudo renovar: prueba `campus entrar`.")


__all__ = [
    "SessionExpired",
    "available",
    "ensure",
    "has_screen",
    "run_with_session",
    "window_unavailable",
]
