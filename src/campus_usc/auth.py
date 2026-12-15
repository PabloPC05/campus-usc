"""Getting into the Campus without having to think about it.

:func:`ensure` runs when the Campus says the session is over (or there never was one):

1. **silently**, with no window: the login browser remembers your Microsoft account, like
   any browser does, and gets a new Campus session in a few seconds;
2. with someone at the terminal and the safari-use exporter present, Microsoft's
   «keep me signed in» cookies are asked of Safari (it shows a «Permitir / Denegar» alert)
   and a throwaway headless browser signs in with them, in memory only; off with
   ``CAMPUS_SIN_SAFARI=1``;
3. if Microsoft still needs you (the first time, a new password, MFA) and someone is at the
   terminal, a window opens on the Campus's Microsoft sign-in and closes by itself.

The background refresher only tries step 1 (it never pops an alert). After a silent attempt
fails it is not retried for ten minutes, so an expired account never keeps a browser busy.
"""

from __future__ import annotations

import importlib.util
import sys
import time
from typing import Any

from . import store

SILENT_RETRY = 600  # seconds after a failed silent renewal before trying it again
_MARK = "login"  # machine state (this computer), not Campus data: no secrets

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


def has_screen() -> bool:
    """Whether a login window can open here (a Linux server over SSH has no display)."""

    import os

    if sys.platform.startswith("linux"):
        return bool(os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"))
    return True


def session_saved() -> bool:
    """Whether a Campus session is stored here (expired or not) or you never logged in."""

    try:
        from campus_usc_core.credentials import CredentialStore
        from campus_usc_core.session_auth import SESSION_CREDENTIAL_NAME

        return bool(CredentialStore().get(SESSION_CREDENTIAL_NAME))
    except Exception:  # noqa: BLE001 - only picks the wording of a message
        return False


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


def bundled_browser() -> bool:
    """Whether the bundled login browser (Playwright, the `navegador` extra) is installed."""

    return importlib.util.find_spec("playwright") is not None


def window_unavailable() -> str | None:
    """Why the sign-in window cannot open here (no screen, no browser), or None if it can."""

    if not has_screen():
        return NO_SCREEN_PASTE
    if not available():
        return NO_BROWSER_PASTE
    return None


def available() -> bool:
    """Whether a login window can be opened: your Chrome/Edge/Brave, or the bundled one."""

    from campus_usc_core.system_browser import find_browser

    return find_browser() is not None or bundled_browser()


def _settings() -> Any:
    from campus_usc_core.settings import Settings

    return Settings.from_env()


def _say(line: str) -> None:
    sys.stderr.write(line + "\n")
    sys.stderr.flush()


def remembers_someone(settings: Any | None = None) -> bool:
    """Whether the login window was ever used here: only then can it renew with no window.

    The first time (or after `campus salir`) there is no profile, so trying the silent way
    would only make the person wait some 20 s before the window opens.
    """

    from pathlib import Path

    try:
        folder = Path((settings or _settings()).browser_profile_dir)
        return folder.is_dir() and any(folder.iterdir())
    except (OSError, AttributeError, TypeError):
        return False


def _recently_failed() -> bool:
    # About this computer's login attempts (not about an account), so it lives outside the
    # per-account cache: it must work before anybody has been identified.
    state = store.read_state(_MARK)
    if not isinstance(state, dict):
        return False
    return time.time() - float(state.get("silent_failed_at") or 0) < SILENT_RETRY


def silent(settings: Any | None = None) -> bool:
    """A new Campus session with no window, when the login browser still remembers you."""

    import asyncio

    from campus_usc_core.campus import CampusError, renew_session_silently

    try:
        renewed = asyncio.run(renew_session_silently(settings or _settings()))
    except (CampusError, TimeoutError, OSError):
        renewed = False
    store.write_state(_MARK, {} if renewed else {"silent_failed_at": time.time()})
    return renewed


def safari_present() -> bool:
    """Whether Safari's Microsoft session can be asked for (exporter running, not disabled)."""

    try:
        from campus_usc_core import safari_cookies

        return safari_cookies.available()
    except Exception:  # noqa: BLE001 - only decides whether to try
        return False


def from_safari(settings: Any | None = None) -> bool:
    """A new Campus session from the Microsoft cookies of Safari, with no window.

    The exporter shows its own «Permitir / Denegar» alert; if it is denied, absent, or
    Microsoft still wants a person, this says why in one line and returns False so the
    sign-in window follows.
    """

    import asyncio

    if not safari_present():
        return False
    from campus_usc_core.campus import CampusError
    from campus_usc_core.safari_cookies import SafariCookiesError
    from campus_usc_core.safari_session import renew_session_from_safari

    _say("  Pidiendo tu sesión de Microsoft a Safari: pulsa Permitir en el aviso que ha salido…")
    try:
        asyncio.run(renew_session_from_safari(settings or _settings()))
    except SafariCookiesError as exc:
        _say(f"  {exc} (se puede desactivar con CAMPUS_SIN_SAFARI=1)")
        return False
    except (CampusError, TimeoutError, OSError) as exc:
        _say(f"  No pude entrar con la sesión de Safari: {exc}")
        return False
    store.write_state(_MARK, {})
    _say("  Sesión renovada con la de Safari.")
    return True


def window(settings: Any | None = None, minutes: int = 15) -> None:
    """The visible sign-in window; downloads its browser the first time if there is none."""

    import asyncio

    from campus_usc_core.campus import (
        LoginBrowserUnavailable,
        install_login_browser,
        interactive_login,
    )

    settings = settings or _settings()
    try:
        asyncio.run(interactive_login(settings, minutes * 60))
    except LoginBrowserUnavailable:
        if not bundled_browser():
            raise
        # Only with the `navegador` extra: its browser engine is fetched the first time.
        _say("  Preparando el navegador para entrar (solo la primera vez; tarda un minuto)…")
        install_login_browser()
        asyncio.run(interactive_login(settings, minutes * 60))
    store.write_state(_MARK, {})


def ensure(*, interactive: bool, minutes: int = 15) -> bool:
    """True once there is a working Campus session again."""

    can_window = available()
    if not can_window and not (interactive and safari_present()):
        return False
    from campus_usc_core.campus import CampusError

    from .sources import Spinner

    settings = _settings()
    if can_window and not _recently_failed() and remembers_someone(settings):
        spinner = Spinner("Renovando la sesión del Campus") if interactive else None
        if spinner:
            spinner.start()
        try:
            if silent(settings):
                return True
        finally:
            if spinner:
                spinner.stop()
    if not interactive:
        return False
    if from_safari(settings):  # asks Safari (and the person) before opening any window
        return True
    if not can_window:
        return False
    if not has_screen():
        _say("  " + NO_SCREEN)
        return False
    for line in INTRO:
        _say(line)
    try:
        window(settings, minutes)
    except (CampusError, TimeoutError) as exc:
        from .views import fail

        fail(str(exc))
        return False
    return True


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
    "from_safari",
    "run_with_session",
    "silent",
    "window",
    "window_unavailable",
]
