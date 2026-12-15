"""What happens when a button is pressed: one place, no widgets in the way.

:mod:`.presenter` decides what a screen says; this decides what a screen *does*. Keeping the
two apart is what lets the whole onboarding path be tested with fake capabilities, fake login
results and fake failures: no Tk, no browser, no keyring, no Campus.

The rules it enforces, because they are the ones that are easy to lose in a GUI:

* **Nothing opens by itself.** A browser window only appears after ``log_in`` is called, and
  the MCP server never calls it: the person is the one who asks.
* **Cancelling is cooperative.** ``cancel`` only sets the flag the login ladder already
  checks between steps; nothing is killed and nothing is stored.
* **A failure is a code and a sentence**, never a traceback on screen, and never a secret.
* **Academic writes stay off.** They are read from the contract (``writes_enabled``), never
  toggled here: enabling them needs its own review, not a click on the login screen.
* **Two connections, two owners.** The Campus state is this class's business; the USC mail is
  somebody else's (the mail assistant, see docs/ONBOARDING-ESCRITORIO.md). The mail state is
  read, never changed here, and a Campus success never touches it.
* **No timer anywhere.** ``check_session`` runs once, when the person opens the window; there
  is no renewal loop, no polling and no background process. The only thread is the one running
  an attempt the person asked for, and it ends with that attempt.
"""

from __future__ import annotations

import asyncio
import os
import threading
from collections.abc import Callable, Mapping
from typing import Any

from .. import auth_flow
from ..credentials import CredentialStoreError
from ..settings import Settings
from . import presenter

WINDOW_MINUTES = 15
KEYRING_ENV = "USC_CREDENTIALS_KEYRING"  # "required" in the desktop distribution
_BUSY_PREPARING = "Preparando el acceso…"
_BUSY_INSTALLING = "Descargando el navegador de acceso (unos 160 MB)…"
_LOGGED_OUT = "Sesión cerrada en este equipo."
_LOGGED_OUT_HERE = "Sesión olvidada en este equipo; en el Campus sigue abierta."


def keyring_required() -> bool:
    """Whether this run refuses the plaintext fallback (the desktop distribution does)."""

    return os.getenv(KEYRING_ENV, "").strip().casefold() in {"required", "obligatorio"}


class Onboarding:
    """The state and the actions behind one onboarding window."""

    def __init__(
        self,
        *,
        settings: Settings | None = None,
        capabilities: Callable[[], Mapping[str, Any]] | None = None,
        log_in: Callable[..., Any] | None = None,
        log_out: Callable[..., Any] | None = None,
        install_browser: Callable[[], str] | None = None,
        probe: Callable[[Any], Any] | None = None,
        renew: Callable[[Any], Any] | None = None,
        email_state: str = "unavailable",
        require_keyring: bool | None = None,
        writes_enabled: bool = False,
        minutes: int = WINDOW_MINUTES,
        runner: Callable[[Any], Any] | None = None,
        on_status: Callable[[str], None] | None = None,
    ) -> None:
        self._settings = settings
        self._capabilities = capabilities
        self._log_in = log_in
        self._log_out = log_out
        self._install_browser = install_browser
        self._probe = probe
        self._renew = renew
        self._email_state = email_state
        self._require_keyring = require_keyring
        self._writes_enabled = writes_enabled
        self._minutes = minutes
        self._runner = runner or asyncio.run
        self._on_status = on_status
        self._busy = False
        self._cancel: threading.Event | None = None
        self._status = ""
        self._result: dict[str, Any] | None = None
        self._failure: dict[str, Any] | None = None
        self._campus_state: str | None = None
        self._identity = ""

    def set_status_sink(self, sink: Callable[[str], None] | None) -> None:
        """Where the waiting line goes (a native shell writes it as a JSON line)."""

        self._on_status = sink

    def _progress(self, text: str) -> None:
        """Set the waiting line and tell whoever is watching (a native shell, a test)."""

        self._status = text
        if self._on_status is not None:
            self._on_status(text)

    # --- what a screen reads -----------------------------------------------------------

    @property
    def require_keyring(self) -> bool:
        return keyring_required() if self._require_keyring is None else self._require_keyring

    @property
    def settings(self) -> Settings:
        return self._settings or Settings.from_env()

    def capabilities(self) -> dict[str, Any]:
        """``auth_flow.capabilities()``: no network, no window, no request."""

        source = self._capabilities or (lambda: auth_flow.capabilities(self.settings))
        return dict(source())

    def screen(self) -> dict[str, Any]:
        """What to paint right now, including the alerts this distribution adds."""

        capabilities = self.capabilities()
        session = capabilities.get("session")
        alerts = presenter.plaintext_alert(
            session if isinstance(session, Mapping) else {},
            require_keyring=self.require_keyring,
        )
        return presenter.screen(
            capabilities,
            writes_enabled=self._writes_enabled,
            alerts=alerts,
            campus_state=self._campus_state,
            identity=self._identity,
            email_state=self._email_state,
        )

    def state(self) -> dict[str, Any]:
        screen = self.screen()
        return {
            "screen": screen,
            "writes": screen["writes"],
            "session": screen["session"],
            "busy": self._busy,
            "status": self._status,
            "result": self._result,
            "failure": self._failure,
            "require_keyring": self.require_keyring,
            "campus_state": screen["campus_state"],
            "connections": screen["connections"],
        }

    # --- what a button does ------------------------------------------------------------

    def log_in(self, *, safari: bool = False) -> dict[str, Any]:
        """Run the official ladder once. Blocking: a window calls this in a worker thread."""

        if self._busy:
            return self.state()
        self._busy = True
        self._result = None
        self._failure = None
        self._cancel = threading.Event()
        self._progress(_BUSY_PREPARING)
        previous = self._campus_state
        self._campus_state = "connecting"
        options = auth_flow.LoginOptions(
            cancel=self._cancel.is_set,
            on_event=self._on_event,
            **presenter.login_options(minutes=self._minutes, safari=safari),
        )
        login = self._log_in or auth_flow.log_in
        try:
            result = self._runner(login(self.settings, options))
        except auth_flow.LoginCancelled:
            self._failure = presenter.failure("cancelled")
            self._campus_state = previous or "disconnected"
        except auth_flow.LoginUnavailable as exc:
            self._failure = presenter.failure(exc.code)
            self._campus_state = "error"
        except CredentialStoreError as exc:
            # Never a traceback: the code the contract gives is what a person can act on.
            self._failure = presenter.failure(str(getattr(exc, "code", "") or ""))
            self._campus_state = "error"
        except Exception:  # noqa: BLE001 - a GUI that dies on an unexpected error is worse
            self._failure = presenter.failure("")
            self._campus_state = "error"
        else:
            summary = presenter.result_summary(result.as_dict())
            self._result = summary
            self._campus_state = "connected"
            if summary["identity_known"]:
                self._identity = str(summary["title"]).removeprefix("Sesión iniciada: ")
        finally:
            self._busy = False
            self._cancel = None
            self._status = ""
        return self.state()

    def log_out(self, *, remote: bool = True) -> dict[str, Any]:
        """Close the session here and, unless asked otherwise, on the Campus as well."""

        if self._busy:
            return self.state()
        self._busy = True
        self._result = None
        self._failure = None
        self._progress("Cerrando la sesión…")
        logout = self._log_out or auth_flow.log_out
        try:
            self._runner(logout(self.settings, remote=remote, forget_browser_profile=True))
        except CredentialStoreError as exc:
            self._failure = presenter.failure(str(getattr(exc, "code", "") or ""))
        except Exception:  # noqa: BLE001 - same rule as above
            self._failure = presenter.failure("")
        else:
            self._progress(_LOGGED_OUT if remote else _LOGGED_OUT_HERE)
            self._campus_state = "disconnected"
            self._identity = ""
        finally:
            self._busy = False
        return self.state()

    def install_browser(self) -> dict[str, Any]:
        """The explicit dependency install: only when the person pressed the button."""

        if self._busy:
            return self.state()
        self._busy = True
        self._result = None
        self._failure = None
        self._progress(_BUSY_INSTALLING)
        install = self._install_browser
        if install is None:
            from ..campus import install_login_browser

            install = install_login_browser
        try:
            engine = install()
        except Exception:  # noqa: BLE001 - a failed download is a sentence, not a crash
            self._failure = presenter.failure("browser_install_failed")
        else:
            self._progress(f"Navegador de acceso instalado ({engine}). Ya puedes entrar.")
        finally:
            self._busy = False
        return self.state()

    def reconnect(self) -> dict[str, Any]:
        """The remembered account, with no window: the only retry this window offers."""

        if self._busy:
            return self.state()
        self._busy = True
        self._result = None
        self._failure = None
        self._campus_state = "reconnecting"
        self._progress("Probando la cuenta recordada, sin abrir ventana…")
        renew = self._renew or auth_flow.renew
        try:
            result = self._runner(renew(self.settings))
        except CredentialStoreError as exc:
            self._failure = presenter.failure(str(getattr(exc, "code", "") or ""))
            self._campus_state = "error"
        except Exception:  # noqa: BLE001 - a failed silent attempt is a state, not a crash
            self._failure = presenter.failure("needs_person")
            self._campus_state = "expired"
        else:
            if result is None:
                self._failure = presenter.failure("needs_person")
                self._campus_state = "expired"
            else:
                summary = presenter.result_summary(result.as_dict())
                self._result = summary
                self._campus_state = "connected"
                if summary["identity_known"]:
                    self._identity = str(summary["title"]).removeprefix("Sesión iniciada: ")
        finally:
            self._busy = False
            self._status = ""
        return self.state()

    def check_session(self) -> dict[str, Any]:
        """Ask once — when the window opens — whether the stored session still works.

        One request, no timer: if there is no stored session there is nothing to ask, and if
        the Campus cannot answer the state stays "connected" with a note, because an offline
        laptop must not look like a closed session.
        """

        capabilities = self.capabilities()
        session = capabilities.get("session")
        if not isinstance(session, Mapping) or not session.get("present"):
            self._campus_state = "disconnected"
            return self.state()
        probe = self._probe or _probe_session
        try:
            answer = self._runner(probe(self.settings))
        except Exception as exc:  # noqa: BLE001 - the code decides, not the exception type
            code = str(getattr(exc, "code", "") or "")
            if code in {"authentication_required", "session_expired", "forbidden"}:
                self._campus_state = "expired"
                self._progress("La sesión guardada ya no vale: vuelve a entrar.")
            else:
                self._campus_state = "connected"
                self._progress("No se pudo comprobar la sesión ahora mismo.")
            return self.state()
        if not isinstance(answer, Mapping):
            self._campus_state = "connected"
            self._progress("No se pudo comprobar la sesión ahora mismo.")
            return self.state()
        self._campus_state = str(answer.get("state") or "connected")
        self._identity = str(answer.get("identity") or "")
        if self._campus_state == "expired":
            self._progress("La sesión guardada ya no vale: vuelve a entrar.")
        return self.state()

    def set_email_state(self, state: str) -> dict[str, Any]:
        """The mail assistant owns this state; this window only shows it."""

        self._email_state = state if state in presenter.EMAIL_STATES else "unavailable"
        return self.state()

    def command(self, name: str, **kwargs: Any) -> dict[str, Any]:
        """One named action, for a shell that speaks JSON instead of Python."""

        actions = {
            "state": lambda: self.state(),
            "check_session": self.check_session,
            "log_in": lambda: self.log_in(safari=bool(kwargs.get("safari"))),
            "reconnect": self.reconnect,
            "log_out": lambda: self.log_out(remote=bool(kwargs.get("remote", True))),
            "install_browser": self.install_browser,
            "cancel": self.cancel,
        }
        action = actions.get(str(name))
        if action is None:
            raise ValueError(f"orden desconocida: {name}")
        return action()

    def cancel(self) -> dict[str, Any]:
        """Ask the running login to stop between steps. Nothing is stored either way."""

        if self._cancel is not None:
            self._cancel.set()
            self._progress("Cancelando…")
        return self.state()

    # --- inside the ladder -------------------------------------------------------------

    def _on_event(self, event: str, detail: str = "") -> None:
        self._progress(presenter.event_text(str(event), detail))


async def _probe_session(settings: Settings) -> dict[str, str]:
    """What the Campus says about the stored session: one request, no retries."""

    from ..service import UscService

    status = await UscService(settings).auth_status()
    return {"state": "connected", "identity": str(status.get("user_name") or "")}


__all__ = ["KEYRING_ENV", "Onboarding", "WINDOW_MINUTES", "keyring_required"]
