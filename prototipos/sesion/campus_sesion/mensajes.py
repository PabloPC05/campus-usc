"""Lo que se dice mientras el login ocurre y lo que queda cuando acaba."""

from __future__ import annotations

from collections.abc import Mapping
from typing import Any

from .presentador import CREDENCIALES, FALLO_DESCONOCIDO, FALLOS, METODOS

EVENTOS = {
    "renewing": "Probando la cuenta que este equipo recuerda, sin abrir ventana…",
    "safari": "Pidiendo la sesión al navegador que usas a diario…",
    "safari_failed": "El navegador personal no dio la sesión: se abre la ventana oficial.",
    "window": "Abriendo la web oficial de la USC: escribe ahí la contraseña y acepta el aviso.",
}

MIN_MINUTOS = 1
MAX_MINUTOS = 120


def texto_de_evento(evento: str, detalle: str = "") -> str:
    """Frase para pintar junto al botón «Cancelar». Un evento nuevo se dice tal cual."""

    frase = EVENTOS.get(evento, f"Paso: {evento}")
    detalle = " ".join(str(detalle or "").split())[:200]
    return f"{frase} ({detalle})" if detalle else frase


def opciones(
    *,
    minutos: int = 15,
    hay_persona: bool = True,
    safari: bool = False,
) -> dict[str, Any]:
    """Argumentos para `LoginOptions`, con lo que la interfaz nunca activa por su cuenta.

    `headless` no se ofrece: sin ventana no hay MFA. `safari` solo si la persona lo pidió en la
    pantalla, que es lo que llega aquí.
    """

    if isinstance(minutos, bool) or not isinstance(minutos, int):
        raise ValueError("los minutos tienen que ser un número entero")
    if not MIN_MINUTOS <= minutos <= MAX_MINUTOS:
        raise ValueError(f"los minutos van de {MIN_MINUTOS} a {MAX_MINUTOS}")
    return {
        "interactive": bool(hay_persona),
        "minutes": minutos,
        "headless": False,
        "safari": bool(safari),
    }


def resumen(resultado: Mapping[str, Any]) -> dict[str, Any]:
    """`LoginResult.as_dict()`, dicho para una persona. No copia nada fuera de la lista."""

    metodo = str(resultado.get("method") or "")
    credencial = resultado.get("credential")
    identidad = bool(resultado.get("identity_known"))
    nombre = str(resultado.get("user_name") or "").strip()
    generacion = resultado.get("generation")
    return {
        "titulo": "Sesión iniciada" + (f": {nombre}" if identidad and nombre else ""),
        "detalle": (
            f"Se entró con {METODOS.get(metodo, metodo)}. "
            + (
                f"Cuenta: {nombre}."
                if identidad and nombre
                else "Todavía no se sabe de quién es la sesión; se puede consultar el estado."
            )
        ),
        "metodo": metodo,
        "credencial": credencial if credencial in CREDENCIALES else "none",
        "identidad_conocida": identidad,
        "renovada": bool(resultado.get("renewed")),
        "generacion": dict(generacion) if isinstance(generacion, Mapping) else {},
    }


def fallo(codigo: str) -> dict[str, Any]:
    """Título, explicación y qué hacer. Solo `no_browser` propone descargar algo."""

    codigo = str(codigo or "")
    if codigo.startswith("safari"):
        titulo = "El navegador personal no dio la sesión"
        explicacion = (
            "Safari no respondió o no tenía una sesión válida. No se ha guardado nada; la "
            "ventana oficial sigue disponible."
        )
        return {
            "codigo": codigo,
            "titulo": titulo,
            "explicacion": explicacion,
            "arreglo": "abrir_ventana",
        }
    titulo, explicacion, arreglo = FALLOS.get(codigo, FALLO_DESCONOCIDO)
    return {"codigo": codigo, "titulo": titulo, "explicacion": explicacion, "arreglo": arreglo}
