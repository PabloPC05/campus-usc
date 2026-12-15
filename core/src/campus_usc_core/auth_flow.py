"""One way into the Campus, for every front end.

``campus entrar`` (the CLI), ``mcp-usc login`` (the MCP server) and the graphical installer
all call :func:`log_in`; none of them keeps its own order of attempts. A front end owns the
wording, not the order: it passes :class:`LoginOptions` and receives :class:`LoginResult`.

The order, and why:

1. **No window**, when the login browser still remembers the account. This is also the only
   step the background refresher may try: an alert or a window nobody asked for is worse
   than an expired session.
2. **The personal browser's session**, and only when the caller asks for it
   (``options.safari``). Reading cookies out of somebody's everyday browser is their
   decision, never a default; ``CAMPUS_SIN_SAFARI=1`` still turns it off entirely.
3. **The official sign-in page in an isolated window**, which is where Microsoft's password
   and the MFA prompt happen. It uses its own profile folder, so the browser somebody uses
   every day is untouched, and no password ever reaches this library.

Nothing is stored unless Moodle accepts the session. Every log in moves the session
generation (:mod:`campus_usc_core.session_state`), so answers still in flight from the
previous session are discarded instead of reviving it.

Headless is an explicitly requested fallback (``options.headless``), never implicit: with no
window there is nobody to type a password or accept the MFA prompt, so it only works while
the login browser remembers everything Microsoft wants.

:func:`capabilities` answers what this computer can do **without opening anything and
without a request**: it is what a graphical front end reads to decide which button to show.
Nothing here returns, logs or stores a password; the only secret is the Campus session
cookie, which goes straight to the OS credential store.
"""

from __future__ import annotations

import contextlib
import importlib.util
import json
import os
import shutil
import sys
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from enum import StrEnum
from pathlib import Path
from typing import Any

from . import session_state
from .credentials import (
    ENVIRONMENT,
    KEYRING,
    NONE,
    PRIVATE_FILE,
    REQUEST,
    CredentialStore,
    CredentialStoreError,
)
from .settings import Settings

# A failed silent attempt is not retried for ten minutes: an expired account must not keep a
# browser busy on every screen.
SILENT_RETRY_SECONDS = 600
# The silent attempt is not given the window's whole life: it either works in seconds or
# hands over to a person.
SILENT_TIMEOUT = 45
MIN_MINUTES = 1
MAX_MINUTES = 120

# How the session was obtained, in the result and in `status`.
WINDOW_METHOD = "browser_window"
SILENT_METHOD = "silent_renewal"
SAFARI_METHOD = "safari_session"
COOKIE_METHOD = "moodle_http_session"
TOKEN_METHOD = "moodle_webservice"

_MARK_FILE = "auth-flow.json"  # when the silent way last failed; no secret
_SESSION_NAME = "moodle-session"

# Opt-in for the personal browser's session, for people who do not want to pass a flag every
# time. It is a *yes*, never a default: reading another program's cookies is the person's
# decision. ``CAMPUS_SIN_SAFARI=1`` still wins over it.
SAFARI_ENV = "CAMPUS_SESION_SAFARI"
_TRUTHY = frozenset({"1", "true", "yes", "si", "sí"})


class LoginEvent(StrEnum):
    """What a front end may want to say while :func:`log_in` runs. No secret is passed."""

    RENEWING = "renewing"  # 1: trying the remembered account, with no window
    SAFARI = "safari"  # 2: asking the personal browser (only if the caller opted in)
    SAFARI_FAILED = "safari_failed"  # 2 said no; the window follows, with the reason
    WINDOW = "window"  # 3: the official sign-in page is opening


class LoginUnavailable(RuntimeError):
    """This computer cannot get in that way right now. Nothing was stored or changed.

    ``code`` is stable and secret-free, so a front end words it itself: ``no_browser`` (no
    Chrome/Edge/Brave/Chromium and no bundled one), ``no_screen`` (a server reached over
    SSH), ``needs_person`` (only the silent way was allowed and it was not enough),
    ``timed_out`` (nobody finished the sign-in in time), ``window_failed`` (the browser
    closed or could not be driven), ``safari_<reason>`` (see
    :class:`campus_usc_core.safari_cookies.SafariCookiesError`).
    """

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code

    def as_dict(self) -> dict[str, str]:
        return {"code": self.code, "message": str(self)}


class LoginCancelled(Exception):
    """Someone pressed «Cancelar». Not an error: no session was stored.

    Cooperative: :func:`log_in` stops between steps and inside the sign-in loops; the caller
    closes the window it opened.
    """

    code = "cancelled"

    def as_dict(self) -> dict[str, str]:
        return {"code": self.code, "message": str(self)}


@dataclass(frozen=True, slots=True)
class LoginOptions:
    """What the front end allows. Everything that opens something is off unless asked for."""

    interactive: bool = True  # a person is at the terminal right now
    minutes: int = 15  # how long that person has in the sign-in window
    headless: bool = False  # advanced: no window at all (no MFA possible)
    safari: bool = False  # ask the personal browser's session (opt-in, never a default)
    cancel: Callable[[], bool] | None = None  # e.g. ``event.is_set``
    on_event: Callable[[LoginEvent, str], None] | None = None  # wording belongs to the UI


@dataclass(frozen=True, slots=True)
class LoginResult:
    """What :func:`log_in` got, secret-free and ready for ``json.dumps``."""

    method: str
    user_id: int = 0
    user_name: str = ""
    site_name: str = ""
    identity_known: bool = False
    credential: str = NONE
    generation: dict[str, object] = field(default_factory=dict)
    renewed: bool = False
    headless: bool = False

    @property
    def authenticated(self) -> bool:
        return True

    def as_dict(self) -> dict[str, object]:
        return {
            "authenticated": True,
            "method": self.method,
            "user_id": self.user_id,
            "user_name": self.user_name,
            "site_name": self.site_name,
            "identity_known": self.identity_known,
            "credential": self.credential,
            "generation": dict(self.generation),
            "renewed": self.renewed,
            "headless": self.headless,
        }


# --- what this computer can do --------------------------------------------------------------


def has_screen() -> bool:
    """Whether a sign-in window can open here (a Linux server over SSH has no display)."""

    if sys.platform.startswith("linux"):
        return bool(os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"))
    return True


def safari_requested(explicit: bool | None = None) -> bool:
    """Whether the personal browser may be asked: an explicit yes, or :data:`SAFARI_ENV`.

    ``explicit=None`` leaves it to the environment. ``CAMPUS_SIN_SAFARI=1`` still wins over
    both, because :func:`capabilities` reports the option as unavailable and the ladder
    never takes it.
    """

    if explicit is not None:
        return explicit
    return os.environ.get(SAFARI_ENV, "").strip().casefold() in _TRUTHY


def bundled_browser() -> bool:
    """Whether the bundled login browser (Playwright, the `navegador` extra) is installed."""

    return importlib.util.find_spec("playwright") is not None


def system_browser_name() -> str | None:
    """The name of the installed browser used for the sign-in («chrome», «msedge»…)."""

    from .system_browser import find_browser

    found = find_browser()
    return found[0] if found else None


def remembers_someone(settings: Settings | None = None) -> bool:
    """Whether the login window was ever used here: only then can it renew with no window.

    The first time (or after `campus salir`) there is no profile, so trying the silent way
    would only make the person wait some 20 s before the window opens.
    """

    try:
        folder = Path((settings or _settings()).browser_profile_dir)
        return folder.is_dir() and any(folder.iterdir())
    except (OSError, AttributeError, TypeError):
        return False


def capabilities(settings: Settings | None = None) -> dict[str, Any]:
    """What this computer can do, with no request and no side effect.

    A graphical front end reads this to decide which button to show and what to explain;
    the CLI reads it to word the same decisions. It never opens a window, never asks the
    personal browser for anything and never contacts the Campus.
    """

    settings = settings or _settings()
    system = system_browser_name()
    bundled = bundled_browser()
    screen = has_screen()
    window = bool(system or bundled)
    exporter, blocked = _safari_presence()
    session = _session_snapshot()

    if not window:
        window_reason = "no_browser"
    elif not screen:
        window_reason = "no_screen"
    else:
        window_reason = ""

    methods = [COOKIE_METHOD]  # pasting a session always works, on any computer
    if window:
        methods += [WINDOW_METHOD, SILENT_METHOD]
    if exporter and not blocked:
        methods.append(SAFARI_METHOD)

    return {
        "window": window,  # a Chrome/Edge/Brave/Chromium or the bundled one can be opened
        "system_browser": system,
        "bundled_browser": bundled,
        "screen": screen,
        "headless": window,  # no window at all: only works while the account is remembered
        "safari_exporter": exporter,
        "safari_allowed": exporter and not blocked,
        "profile_remembers": remembers_someone(settings),
        "silent_retry_pending": recently_failed(),
        "window_unavailable": window_reason,
        "methods": methods,
        "session": session,
    }


def _safari_presence() -> tuple[bool, bool]:
    """``(exporter answering, turned off by the environment)``; never raises."""

    try:
        from . import safari_cookies

        return safari_cookies.available(), safari_cookies.disabled()
    except Exception:  # noqa: BLE001 - only decides whether to offer the option
        return False, True


def _session_snapshot() -> dict[str, Any]:
    """Whether a Campus session is stored, where, and the generation in force."""

    credential = NONE
    stored = False
    try:
        store = CredentialStore()
        credential = store.where(_SESSION_NAME)
        stored = credential != NONE
    except CredentialStoreError:
        pass
    return {
        "present": stored,
        "credential": credential,
        "generation": session_state.generation().as_dict(),
    }


# --- when the silent way last failed --------------------------------------------------------


def _mark_path() -> Path:
    """Beside the session generation: machine state, not Campus data, and no secret."""

    return session_state.state_path().with_name(_MARK_FILE)


def recently_failed(now: float | None = None) -> bool:
    """Whether a silent attempt failed so recently that it is not worth trying again."""

    try:
        document = json.loads(_mark_path().read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return False
    if not isinstance(document, dict):
        return False
    failed_at = document.get("silent_failed_at")
    if isinstance(failed_at, bool) or not isinstance(failed_at, (int, float)):
        return False
    return (now if now is not None else time.time()) - float(failed_at) < SILENT_RETRY_SECONDS


def _note_silent(*, ok: bool) -> None:
    path = _mark_path()
    with contextlib.suppress(OSError):
        if ok:
            path.unlink(missing_ok=True)
            return
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"silent_failed_at": time.time()}), encoding="utf-8")


# --- the ladder -----------------------------------------------------------------------------


async def log_in(
    settings: Settings | None = None, options: LoginOptions | None = None
) -> LoginResult:
    """Get in, in the order of the module docstring. Raises when this computer cannot.

    Returns a :class:`LoginResult`; raises :class:`LoginCancelled` when the caller's
    ``cancel`` became true, and :class:`LoginUnavailable` (``code`` says why) when nothing
    was possible. Nothing is stored in either case.
    """

    settings = settings or _settings()
    options = options or LoginOptions()
    _validate(options)
    _raise_if_cancelled(options)

    local = capabilities(settings)
    window_possible = bool(local["window"])
    safari_possible = bool(options.safari and local["safari_allowed"])
    if not window_possible and not safari_possible:
        raise LoginUnavailable(
            local["window_unavailable"] or "no_browser", _no_way_in(local, options)
        )

    # 1. The remembered account, with no window.
    if window_possible and local["profile_remembers"] and not recently_failed():
        _emit(options, LoginEvent.RENEWING)
        if await _renew_silently(settings, options):
            _note_silent(ok=True)
            return _result(settings, method=SILENT_METHOD, renewed=True)
        _note_silent(ok=False)

    if not options.interactive:
        raise LoginUnavailable(
            "needs_person",
            "Entrar ahora necesita a alguien delante: la ventana y el aviso del móvil.",
        )

    # 2. The personal browser, only for a caller that asked for it.
    if safari_possible:
        _emit(options, LoginEvent.SAFARI)
        try:
            renewed = await _renew_from_personal_browser(settings, options)
        except LoginUnavailable as exc:
            _emit(options, LoginEvent.SAFARI_FAILED, str(exc))
        else:
            if renewed:
                _note_silent(ok=True)
                return await _result_with_identity(settings, method=SAFARI_METHOD, renewed=True)

    # 3. The official sign-in page, in its own profile.
    if not window_possible:  # the personal browser said no and there is no window to open
        raise LoginUnavailable("no_browser", _no_way_in(local, options))
    if not local["screen"] and not options.headless:
        raise LoginUnavailable("no_screen", _no_way_in(local, options))
    _emit(options, LoginEvent.WINDOW)
    await _sign_in_window(settings, options)
    _note_silent(ok=True)
    return await _result_with_identity(
        settings, method=WINDOW_METHOD, renewed=False, headless=options.headless
    )


async def renew(
    settings: Settings | None = None, options: LoginOptions | None = None
) -> LoginResult | None:
    """The silent step alone: ``None`` when Microsoft wants a person (nothing is stored).

    This is what a background refresh may call: it never opens a window and never asks the
    personal browser for anything.
    """

    settings = settings or _settings()
    options = options or LoginOptions(interactive=False)
    _raise_if_cancelled(options)
    if not await _renew_silently(settings, options):
        _note_silent(ok=False)
        return None
    _note_silent(ok=True)
    return _result(settings, method=SILENT_METHOD, renewed=True)


async def import_cookie(settings: Settings | None, cookie: str) -> LoginResult:
    """Store a Campus session the person pasted, validating it first. Same result shape."""

    from .session_auth import import_session_cookie

    imported = await import_session_cookie(settings or _settings(), cookie)
    return LoginResult(
        method=COOKIE_METHOD,
        user_id=int(imported.get("user_id") or 0),
        user_name=str(imported.get("user_name") or ""),
        site_name=str(imported.get("site_name") or ""),
        identity_known=bool(imported.get("user_id")),
        credential=_credential_location(),
        generation=session_state.generation().as_dict(),
    )


async def log_out(
    settings: Settings | None = None,
    *,
    remote: bool = True,
    forget_browser_profile: bool = True,
) -> dict[str, object]:
    """Close the session, here and (``remote``) on the Campus, and forget the account.

    ``remote=False`` is `campus salir --solo-aqui`: the session keeps working elsewhere.
    ``forget_browser_profile`` deletes the isolated profile, so Microsoft's «keep me signed
    in» is gone with it and the next login asks for everything again.
    """

    from .session_auth import end_campus_session, forget_session_cookie

    settings = settings or _settings()
    result: dict[str, object] = (
        await end_campus_session(settings) if remote else forget_session_cookie()
    )
    forgotten = False
    profile = Path(settings.browser_profile_dir)
    if forget_browser_profile and profile.exists():
        shutil.rmtree(profile, ignore_errors=True)
        forgotten = not profile.exists()
    return {**result, "browser_profile_forgotten": forgotten}


# --- the steps ------------------------------------------------------------------------------


async def _renew_silently(settings: Settings, options: LoginOptions) -> bool:
    """Step 1: a new session with no window, when the profile still remembers the account."""

    from .campus import CampusError, renew_session_silently

    try:
        return await renew_session_silently(settings, cancel=options.cancel)
    except (CampusError, TimeoutError, OSError):
        return False


async def _renew_from_personal_browser(settings: Settings, options: LoginOptions) -> bool:
    """Step 2: the Microsoft cookies of the personal browser, in a throwaway context.

    Opt-in twice over: the caller asked for it *and* the person answers the exporter's own
    «Permitir / Denegar» alert. Anything but a stored session becomes a
    :class:`LoginUnavailable` whose ``code`` says why, so the window can follow with a reason.
    """

    from .campus import CampusError
    from .safari_cookies import SafariCookiesError
    from .safari_session import renew_session_from_safari

    _raise_if_cancelled(options)
    try:
        return await renew_session_from_safari(settings)
    except SafariCookiesError as exc:
        raise LoginUnavailable(f"safari_{exc.code}", str(exc)) from None
    except (CampusError, TimeoutError, OSError) as exc:
        raise LoginUnavailable("safari_failed", str(exc)) from None


async def _sign_in_window(settings: Settings, options: LoginOptions) -> None:
    """Step 3: the official sign-in page, where the password and MFA happen."""

    from .campus import CampusError, LoginBrowserUnavailable, interactive_login

    try:
        await interactive_login(
            settings,
            timeout=options.minutes * 60,
            cancel=options.cancel,
            headless=options.headless,
        )
    except TimeoutError as exc:
        _raise_if_cancelled(options)
        raise LoginUnavailable("timed_out", str(exc).strip()) from None
    except LoginBrowserUnavailable as exc:
        raise LoginUnavailable("no_browser", str(exc)) from None
    except CampusError as exc:
        _raise_if_cancelled(options)
        raise LoginUnavailable("window_failed", str(exc)) from None


# --- results --------------------------------------------------------------------------------


def _result(
    settings: Settings, *, method: str, renewed: bool, headless: bool = False
) -> LoginResult:
    return LoginResult(
        method=method,
        credential=_credential_location(),
        generation=session_state.generation().as_dict(),
        renewed=renewed,
        headless=headless,
    )


async def _result_with_identity(
    settings: Settings, *, method: str, renewed: bool, headless: bool = False
) -> LoginResult:
    """The same, plus who is in — asked once, and never a reason to call the login failed."""

    result = _result(settings, method=method, renewed=renewed, headless=headless)
    status = await _status(settings)
    if not status:
        return result
    return LoginResult(
        method=method,
        user_id=int(status.get("user_id") or 0),
        user_name=str(status.get("user_name") or ""),
        site_name=str(status.get("site_name") or ""),
        identity_known=bool(status.get("user_id")),
        credential=result.credential,
        generation=result.generation,
        renewed=renewed,
        headless=headless,
    )


async def _status(settings: Settings) -> dict[str, Any] | None:
    """Who is in, best effort: one request, and its failure is not a failed login."""

    from .service import UscService

    try:
        return await UscService(settings).auth_status()
    except Exception:  # noqa: BLE001 - the session is stored; the name is a nicety
        return None


def _credential_location() -> str:
    try:
        return CredentialStore().where(_SESSION_NAME)
    except CredentialStoreError:
        return NONE


# --- small helpers --------------------------------------------------------------------------


def _settings() -> Settings:
    return Settings.from_env()


def _validate(options: LoginOptions) -> None:
    if isinstance(options.minutes, bool) or not isinstance(options.minutes, int):
        raise ValueError("minutes debe ser un entero")
    if not MIN_MINUTES <= options.minutes <= MAX_MINUTES:
        raise ValueError(f"minutes debe estar entre {MIN_MINUTES} y {MAX_MINUTES}")


def _cancelled(options: LoginOptions) -> bool:
    return bool(options.cancel is not None and options.cancel())


def _raise_if_cancelled(options: LoginOptions) -> None:
    if _cancelled(options):
        raise LoginCancelled("Se canceló el acceso: no se guardó ninguna sesión.")


def _emit(options: LoginOptions, event: LoginEvent, detail: str = "") -> None:
    if options.on_event is not None:
        options.on_event(event, detail)


def _no_way_in(local: dict[str, Any], options: LoginOptions) -> str:
    """One sentence saying why this computer cannot get in now (never a secret)."""

    reason = local["window_unavailable"]
    if reason == "no_browser":
        if options.safari and local["safari_exporter"]:
            return "No hay navegador para la ventana y tu navegador personal no pudo ayudar."
        return (
            "No encuentro Chrome, Edge, Brave ni Chromium para la ventana de entrar, "
            "ni el navegador incluido: entra con tu navegador y pega la sesión."
        )
    if reason == "no_screen":
        return (
            "Este ordenador no tiene pantalla para abrir la ventana de entrar (¿estás por "
            "SSH?): entra con el navegador de otro equipo y pega aquí la sesión."
        )
    return "No hay forma de entrar al Campus Virtual en este ordenador ahora mismo."


__all__ = [
    "COOKIE_METHOD",
    "ENVIRONMENT",
    "KEYRING",
    "MAX_MINUTES",
    "MIN_MINUTES",
    "NONE",
    "PRIVATE_FILE",
    "REQUEST",
    "SAFARI_ENV",
    "SAFARI_METHOD",
    "SILENT_METHOD",
    "SILENT_RETRY_SECONDS",
    "TOKEN_METHOD",
    "WINDOW_METHOD",
    "LoginCancelled",
    "LoginEvent",
    "LoginOptions",
    "LoginResult",
    "LoginUnavailable",
    "bundled_browser",
    "capabilities",
    "has_screen",
    "import_cookie",
    "log_in",
    "log_out",
    "recently_failed",
    "remembers_someone",
    "renew",
    "safari_requested",
    "system_browser_name",
]
