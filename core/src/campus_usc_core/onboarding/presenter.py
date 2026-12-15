"""The graphical side of the login: what to show before, during and after trying.

The order of attempts is decided in :mod:`campus_usc_core.auth_flow`. This module only
translates its contract into a screen: which button may be offered, what is explained while
waiting, and what is left when it fails. It has no dependency on the engine on purpose, so
all of it is testable without a browser, without a keyring and without the Campus.

Recovered from the ``prototipos/sesion`` screen of #17, keeping its four decisions:

* **Nothing here asks for an email or a password.** They are typed on the official USC page
  and nowhere else; the session ends up in the OS keychain, not in a settings file.
* **Pasting a session is not offered.** ``auth_flow`` has that method and the CLI uses it,
  but a cookie in the text configuration of a desktop app is exactly what this distribution
  forbids, so it stays out unless a caller asks for it explicitly.
* **Only ``no_browser`` proposes downloading something.** Everything else is fixed another
  way, or not fixed at all, and saying so is better than offering a download that will not
  help.
* **A new event or failure code is said out loud** instead of being swallowed.

Academic writes are shown as off, and there is no switch here: turning them on is a separate
decision that needs its own review, not a checkbox on the login screen.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Any

# The method names of the contract, said for a person.
METHODS = {
    "browser_window": "la ventana del navegador",
    "silent_renewal": "la cuenta recordada, sin ventana",
    "safari_session": "la sesión de Safari",
    "moodle_http_session": "una sesión pegada a mano",
    "moodle_webservice": "un token de servicio web",
}

CREDENTIAL_STORES = frozenset({"keyring", "private_file", "environment", "request", "none"})

# A failure of the contract, with what can be done about it. Only `no_browser` is fixed by
# downloading something; the rest is fixed with something else (or not fixed).
FAILURES: dict[str, tuple[str, str, str | None]] = {
    "no_browser": (
        "No hay navegador para abrir la ventana de acceso",
        "Este equipo no tiene Chrome, Edge, Brave ni el navegador incluido. Puedes descargar "
        "el navegador de acceso (unos 160 MB, solo para entrar) o entrar desde otro equipo.",
        "descargar_navegador",
    ),
    "no_screen": (
        "Aquí no hay pantalla donde abrir la ventana",
        "El acceso con ventana necesita una pantalla. En un servidor solo funciona mientras la "
        "cuenta siga recordada, y para eso hay que entrar antes desde un equipo con pantalla.",
        None,
    ),
    "needs_person": (
        "Hace falta una persona delante",
        "Se intentó la cuenta recordada y no bastó. Abre la ventana de acceso para escribir la "
        "contraseña y aceptar el aviso del móvil en la web oficial.",
        "abrir_ventana",
    ),
    "timed_out": (
        "Se acabó el tiempo de la ventana de acceso",
        "Nadie terminó el acceso a tiempo. Vuelve a intentarlo y ten a mano el móvil para el "
        "aviso de dos pasos.",
        "reintentar",
    ),
    "window_failed": (
        "La ventana de acceso se cerró o no se pudo manejar",
        "No se guardó nada. Vuelve a intentarlo; si se repite, cierra las demás ventanas del "
        "navegador de acceso y prueba otra vez.",
        "reintentar",
    ),
    "cancelled": (
        "Acceso cancelado",
        "No se guardó ninguna sesión. Puedes volver a entrar cuando quieras.",
        "reintentar",
    ),
    "keyring_unavailable": (
        "No hay un llavero del sistema donde guardar la sesión",
        "Esta instalación no guarda la sesión en un archivo de texto. Abre o desbloquea el "
        "llavero del sistema (Llavero de macOS, Administrador de credenciales de Windows) y "
        "vuelve a intentarlo: no se ha guardado nada.",
        None,
    ),
    "browser_install_failed": (
        "No se pudo descargar el navegador de acceso",
        "La descarga no terminó. Comprueba la conexión y vuelve a intentarlo; también puedes "
        "entrar desde un equipo que ya tenga Chrome, Edge o Brave.",
        "reintentar",
    ),
}

UNKNOWN_FAILURE = (
    "No se pudo entrar",
    "El acceso falló por un motivo que esta versión no sabe explicar. El código está abajo.",
    "reintentar",
)

_NO_BROWSER = (
    "No hay ningún navegador instalado, así que la ventana de acceso no puede abrirse. El "
    "navegador de acceso ocupa unos 160 MB y se usa solo para entrar."
)
_NO_SCREEN = "Este equipo no tiene pantalla: no hay dónde escribir la contraseña ni el MFA."
_REMEMBERS = "Este equipo ya entró antes: primero se prueba sin abrir ventana."
_FIRST_TIME = "La primera vez siempre abre la ventana oficial."
_RECENT_RETRY = (
    "El último intento sin ventana falló hace poco, así que se abre la ventana directamente."
)
_ALREADY_INSIDE = "Ya hay una sesión guardada en este equipo."
_EXPLANATION = (
    "La contraseña y el aviso del móvil se escriben en la web oficial de la USC, nunca aquí. "
    "Al terminar, la sesión queda en el llavero de este equipo."
)
# --- two independent connections --------------------------------------------------------------
#
# The Campus and the USC mail are different accounts with different owners: the Campus session
# is this application's business, and the mail is the mail assistant's (see
# docs/ONBOARDING-ESCRITORIO.md, «Correo USC»). They are drawn as two rows so nobody has to
# guess that connecting one connected the other, and the mail row never has a button here that
# pretends to do the work: it points at the assistant that owns it.

CAMPUS_STATES = frozenset(
    {"disconnected", "connecting", "connected", "expired", "reconnecting", "error"}
)
EMAIL_STATES = frozenset({"unavailable", "connected", "expired", "error"})

_CAMPUS_TEXT = {
    "disconnected": ("Sin conexión", "Todavía no hay ninguna sesión guardada en este equipo."),
    "connecting": (
        "Conectando…",
        "Se está abriendo el acceso oficial. La contraseña se escribe en la web de la USC.",
    ),
    "connected": ("Conectado", "La sesión está guardada en el llavero de este equipo."),
    "expired": (
        "Sesión caducada",
        "La sesión guardada ya no vale. Vuelve a entrar para renovarla.",
    ),
    "reconnecting": (
        "Reconectando…",
        "Se está probando la cuenta recordada, sin abrir ventana.",
    ),
    "error": ("No se pudo conectar", "El último intento no terminó. Vuelve a intentarlo."),
}

_EMAIL_TEXT = {
    "unavailable": (
        "No configurado (opcional)",
        "El correo de la USC se conecta desde tu asistente de correo, con su propio "
        "consentimiento. Esta ventana nunca pide ni guarda esa contraseña.",
    ),
    "connected": (
        "Conectado desde tu asistente de correo",
        "Esta ventana no guarda ninguna credencial del correo.",
    ),
    "expired": (
        "Sesión de correo caducada",
        "Vuelve a conectarlo desde tu asistente de correo; el Campus sigue funcionando igual.",
    ),
    "error": (
        "El correo no responde",
        "Es independiente del Campus: lo que falle ahí no afecta a tu sesión del Campus.",
    ),
}


def connection_rows(
    *,
    campus_state: str = "disconnected",
    identity: str = "",
    email_state: str = "unavailable",
) -> list[dict[str, Any]]:
    """The two connections, as two rows with their own state. Never one merged status."""

    campus_state = campus_state if campus_state in CAMPUS_STATES else "disconnected"
    email_state = email_state if email_state in EMAIL_STATES else "unavailable"
    value, detail = _CAMPUS_TEXT[campus_state]
    account = f" · {identity}" if identity and campus_state == "connected" else ""
    email_value, email_detail = _EMAIL_TEXT[email_state]
    return [
        {
            "id": "campus",
            "title": "Campus Virtual",
            "state": campus_state,
            "value": value + account,
            "detail": detail,
            "external": False,
        },
        {
            "id": "email",
            "title": "Correo de la USC",
            "state": email_state,
            "value": email_value,
            "detail": email_detail,
            "external": True,
        },
    ]


def _campus_state(capabilities: Mapping[str, Any], session: Mapping[str, Any]) -> str:
    """What the state is before trying anything, from what the session already knows."""

    if session.get("present"):
        return "connected"
    if capabilities.get("window") and capabilities.get("screen"):
        return "disconnected"
    return "error"


_PLAINTEXT_ALERT = (
    "Hay una sesión guardada en un archivo privado, y esta instalación no la usa: entra de "
    "nuevo para que quede en el llavero del sistema."
)

MIN_MINUTES = 1
MAX_MINUTES = 120


def _session(capabilities: Mapping[str, Any]) -> dict[str, Any]:
    session = capabilities.get("session")
    if not isinstance(session, Mapping):
        return {"present": False, "credential": "none", "generation": {}}
    credential = session.get("credential")
    return {
        "present": bool(session.get("present")),
        "credential": credential if credential in CREDENTIAL_STORES else "none",
        "generation": dict(session.get("generation") or {}),
    }


def screen(
    capabilities: Mapping[str, Any],
    *,
    allow_paste: bool = False,
    writes_enabled: bool = False,
    alerts: Sequence[str] = (),
    campus_state: str | None = None,
    identity: str = "",
    email_state: str = "unavailable",
) -> dict[str, Any]:
    """What to show before trying anything, from ``auth_flow.capabilities()``.

    ``allow_paste`` exists for the CLI, not for this distribution: pasting a cookie into the
    text configuration of a desktop app is what this phase forbids, so it is off by default.
    ``writes_enabled`` is off by default too, and this screen never turns it on.
    """

    window = bool(capabilities.get("window"))
    has_screen = bool(capabilities.get("screen"))
    reason = str(capabilities.get("window_unavailable") or "")
    session = _session(capabilities)
    methods = [name for name in (capabilities.get("methods") or []) if name in METHODS]
    buttons: list[dict[str, str]] = []
    notices: list[str] = list(alerts)
    primary: dict[str, str] | None = None
    campus_state = (
        campus_state if campus_state in CAMPUS_STATES else _campus_state(capabilities, session)
    )

    if campus_state in {"connecting", "reconnecting"}:
        # A busy state: the primary button is the one thing you cannot press, and saying
        # nothing while a window is open is how people press it twice.
        state = "busy"
        notices.append("Espera un momento; hay un intento en marcha.")
    elif campus_state == "connected":
        state = "ready"
        primary = {"action": "done", "text": "Hecho"}
        buttons.append({"action": "log_out", "text": "Cerrar la sesión de este equipo"})
    elif window and has_screen:
        state = "ready"
        primary = {"action": "log_in", "text": "Entrar en el Campus"}
        notices.append(_REMEMBERS if capabilities.get("profile_remembers") else _FIRST_TIME)
        if capabilities.get("silent_retry_pending"):
            notices.append(_RECENT_RETRY)
    elif not has_screen:
        state = "no_screen"
        notices.append(_NO_SCREEN)
    elif not window or reason == "no_browser":
        state = "no_browser"
        primary = {"action": "install_browser", "text": "Descargar el navegador de acceso"}
        notices.append(_NO_BROWSER)
    else:
        state = "no_screen"
        notices.append(_NO_SCREEN)

    if campus_state in {"disconnected", "expired", "error"}:
        if capabilities.get("safari_allowed") and capabilities.get("safari_exporter"):
            buttons.append({"action": "use_safari", "text": "Usar la sesión de Safari (opcional)"})
        if allow_paste and "moodle_http_session" in methods:
            buttons.append({"action": "paste_session", "text": "Pegar una sesión"})
        if campus_state == "expired":
            buttons.append({"action": "reconnect", "text": "Probar la cuenta recordada"})
    if session["present"] and campus_state != "connected":
        notices.append(_ALREADY_INSIDE)

    return {
        "title": "Entrar en el Campus",
        "state": state,
        "explanation": _EXPLANATION,
        "primary": primary,
        "secondary": buttons,
        "notices": notices,
        "methods": methods,
        "session": session,
        "writes": writes_state(enabled=writes_enabled),
        "campus_state": campus_state,
        "connections": connection_rows(
            campus_state=campus_state, identity=identity, email_state=email_state
        ),
    }


def writes_state(*, enabled: bool = False) -> dict[str, Any]:
    """The academic-writes switch, said as it is. Off unless somebody reviewed otherwise."""

    if enabled:
        return {
            "enabled": True,
            "title": "Escrituras académicas activadas",
            "detail": (
                "Cada escritura sigue pidiendo su vista previa y una confirmación nueva para "
                "esos parámetros exactos."
            ),
        }
    return {
        "enabled": False,
        "title": "Escrituras académicas desactivadas",
        "detail": (
            "Esta instalación solo lee. Mensajes, entregas y cuestionarios no se tocan, y "
            "activarlo es una decisión aparte que no se toma desde esta pantalla."
        ),
    }


def event_text(event: str, detail: str = "") -> str:
    """The line shown next to «Cancelar» while logging in. A new event is said as it is."""

    phrase = {
        "renewing": "Probando la cuenta que este equipo recuerda, sin abrir ventana…",
        "safari": "Pidiendo la sesión al navegador que usas a diario…",
        "safari_failed": "El navegador personal no dio la sesión: se abre la ventana oficial.",
        "window": "Abriendo la web oficial de la USC: escribe ahí la contraseña y acepta el aviso.",
    }.get(event, f"Paso: {event}")
    detail = " ".join(str(detail or "").split())[:200]
    return f"{phrase} ({detail})" if detail else phrase


def login_options(*, minutes: int = 15, has_person: bool = True, safari: bool = False) -> dict:
    """Arguments for ``LoginOptions``, with what the screen never turns on by itself.

    ``headless`` is not offered: with no window there is nobody to answer the MFA prompt.
    ``safari`` only arrives here when the person ticked it, which is an explicit yes.
    """

    if isinstance(minutes, bool) or not isinstance(minutes, int):
        raise ValueError("los minutos tienen que ser un número entero")
    if not MIN_MINUTES <= minutes <= MAX_MINUTES:
        raise ValueError(f"los minutos van de {MIN_MINUTES} a {MAX_MINUTES}")
    return {
        "interactive": bool(has_person),
        "minutes": minutes,
        "headless": False,
        "safari": bool(safari),
    }


def result_summary(result: Mapping[str, Any]) -> dict[str, Any]:
    """``LoginResult.as_dict()`` said for a person. Copies nothing outside this list."""

    method = str(result.get("method") or "")
    credential = result.get("credential")
    identity_known = bool(result.get("identity_known"))
    name = str(result.get("user_name") or "").strip()
    generation = result.get("generation")
    return {
        "title": "Sesión iniciada" + (f": {name}" if identity_known and name else ""),
        "detail": (
            f"Se entró con {METHODS.get(method, method)}. "
            + (
                f"Cuenta: {name}."
                if identity_known and name
                else "Todavía no se sabe de quién es la sesión; se puede consultar el estado."
            )
        ),
        "method": method,
        "credential": credential if credential in CREDENTIAL_STORES else "none",
        "identity_known": identity_known,
        "renewed": bool(result.get("renewed")),
        "generation": dict(generation) if isinstance(generation, Mapping) else {},
    }


def failure(code: str) -> dict[str, Any]:
    """Title, explanation and what to do. Only ``no_browser`` proposes a download."""

    code = str(code or "")
    if code.startswith("safari"):
        return {
            "code": code,
            "title": "El navegador personal no dio la sesión",
            "explanation": (
                "Safari no respondió o no tenía una sesión válida. No se ha guardado nada; la "
                "ventana oficial sigue disponible."
            ),
            "fix": "open_window",
        }
    title, explanation, fix = FAILURES.get(code, UNKNOWN_FAILURE)
    return {"code": code, "title": title, "explanation": explanation, "fix": fix}


def plaintext_alert(session: Mapping[str, Any], *, require_keyring: bool) -> list[str]:
    """A warning when a session sits in a plaintext file this distribution refuses to use."""

    credential = _session({"session": session})["credential"]
    if require_keyring and credential == "private_file":
        return [_PLAINTEXT_ALERT]
    return []


__all__ = [
    "CAMPUS_STATES",
    "CREDENTIAL_STORES",
    "EMAIL_STATES",
    "FAILURES",
    "MAX_MINUTES",
    "METHODS",
    "MIN_MINUTES",
    "connection_rows",
    "event_text",
    "failure",
    "login_options",
    "plaintext_alert",
    "result_summary",
    "screen",
    "writes_state",
]
