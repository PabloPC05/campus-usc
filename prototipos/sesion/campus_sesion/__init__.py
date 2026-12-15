"""Lado gráfico del login de la fase 2: qué enseñar, qué decir y qué ofrecer.

No importa el motor ni abre nada: traduce el contrato de `campus_usc_core.auth_flow` a pantalla
para que cualquier interfaz (extensión de escritorio, app nativa o CLI) diga lo mismo.
"""

from __future__ import annotations

from .mensajes import fallo, opciones, resumen, texto_de_evento
from .presentador import FALLOS, METODOS, pantalla

__all__ = [
    "FALLOS",
    "METODOS",
    "fallo",
    "opciones",
    "pantalla",
    "resumen",
    "texto_de_evento",
]

__version__ = "0.1.0"
