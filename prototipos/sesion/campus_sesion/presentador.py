"""El lado gráfico del login: qué enseñar antes, durante y después de intentarlo.

La fase 2 decide el orden de los intentos (`campus_usc_core.auth_flow`). Aquí solo se traduce
su contrato a pantalla: qué botón se puede ofrecer, qué se explica mientras se espera y qué
mensaje queda si falla. Sin dependencias del motor a propósito, para poder probarlo entero sin
navegador, sin llavero y sin Campus.

Nada de esta capa pide correo ni contraseña: la ventana oficial es la única que los ve.
"""

from __future__ import annotations

from collections.abc import Mapping
from typing import Any

# Los nombres de método del contrato, dichos para una persona.
METODOS = {
    "browser_window": "ventana del navegador",
    "silent_renewal": "la cuenta recordada, sin ventana",
    "safari_session": "la sesión de Safari",
    "moodle_http_session": "una sesión pegada a mano",
    "moodle_webservice": "un token de servicio web",
}

CREDENCIALES = {"keyring", "private_file", "environment", "request", "none"}

# Un fallo del contrato, con lo que se puede hacer al respecto. Solo `no_browser` se arregla
# descargando algo; el resto se arregla con otra cosa (o no se arregla).
FALLOS: dict[str, tuple[str, str, str | None]] = {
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
}

FALLO_DESCONOCIDO = (
    "No se pudo entrar",
    "El acceso falló por un motivo que esta versión no sabe explicar. El código está abajo.",
    "reintentar",
)

_SIN_NAVEGADOR = (
    "No hay ningún navegador instalado, así que la ventana de acceso no puede abrir. El "
    "navegador de acceso ocupa unos 160 MB y se usa solo para entrar."
)
_SIN_PANTALLA = "Este equipo no tiene pantalla: no hay dónde escribir la contraseña ni el MFA."
_RECUERDA = "Este equipo ya entró antes: primero se prueba sin abrir ventana."
_SIN_RECORDAR = "La primera vez siempre abre la ventana oficial."
_REINTENTO_RECIENTE = (
    "El último intento sin ventana falló hace poco, así que se abre la ventana directamente."
)
_YA_DENTRO = "Ya hay una sesión guardada en este equipo."


def _sesion(capacidades: Mapping[str, Any]) -> dict[str, Any]:
    sesion = capacidades.get("session")
    if not isinstance(sesion, Mapping):
        return {"present": False, "credential": "none", "generation": {}}
    credencial = sesion.get("credential")
    return {
        "present": bool(sesion.get("present")),
        "credential": credencial if credencial in CREDENCIALES else "none",
        "generation": dict(sesion.get("generation") or {}),
    }


def pantalla(
    capacidades: Mapping[str, Any], *, permitir_pegar_sesion: bool = False
) -> dict[str, Any]:
    """Qué enseñar antes de intentar nada, a partir de `capabilities()`.

    `permitir_pegar_sesion` existe para el CLI, no para la extensión: pegar una cookie en la
    configuración de texto es justo lo que esta fase prohíbe, así que por defecto no se ofrece.
    """

    ventana = bool(capacidades.get("window"))
    pantalla_ok = bool(capacidades.get("screen"))
    motivo = capacidades.get("window_unavailable") or ""
    sesion = _sesion(capacidades)
    metodos = [m for m in (capacidades.get("methods") or []) if m in METODOS]
    botones: list[dict[str, str]] = []
    avisos: list[str] = []
    principal: dict[str, str] | None = None

    if ventana and pantalla_ok:
        estado = "listo"
        principal = {"accion": "entrar", "texto": "Entrar en el Campus"}
        avisos.append(_RECUERDA if capacidades.get("profile_remembers") else _SIN_RECORDAR)
        if capacidades.get("silent_retry_pending"):
            avisos.append(_REINTENTO_RECIENTE)
    elif not pantalla_ok:
        estado = "sin_pantalla"
        avisos.append(_SIN_PANTALLA)
    elif not ventana or motivo == "no_browser":
        estado = "sin_navegador"
        principal = {"accion": "descargar_navegador", "texto": "Descargar el navegador de acceso"}
        avisos.append(_SIN_NAVEGADOR)
    else:
        estado = "sin_pantalla"
        avisos.append(_SIN_PANTALLA)

    if capacidades.get("safari_allowed") and capacidades.get("safari_exporter"):
        botones.append({"accion": "usar_safari", "texto": "Usar la sesión de Safari (opcional)"})
    if permitir_pegar_sesion and "moodle_http_session" in metodos:
        botones.append({"accion": "pegar_sesion", "texto": "Pegar una sesión"})
    if sesion["present"]:
        avisos.append(_YA_DENTRO)

    return {
        "titulo": "Entrar en el Campus",
        "estado": estado,
        "explicacion": (
            "La contraseña y el aviso del móvil se escriben en la web oficial de la USC, "
            "nunca aquí. Al terminar, la sesión queda en el llavero de este equipo."
        ),
        "boton_principal": principal,
        "botones_secundarios": botones,
        "avisos": avisos,
        "metodos": metodos,
        "sesion": sesion,
    }
