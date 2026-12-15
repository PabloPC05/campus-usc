"""Núcleo de la exportación explícita del Campus en iPhone e iPad.

El usuario elige un documento en el Campus (Safari), lo comparte con la hoja de
compartir del sistema y la app lo convierte en una carga limpia para su asistente.
No hay sesión, ni cookies, ni peticiones de red: solo el archivo que la persona
decidió compartir.
"""

from __future__ import annotations

from .carga import ArchivoCompartido, CargaInvalida, construir_carga, resumen_para_pegar
from .limpieza import SecretoEnLaCarga, detectar_secretos, texto_plano

__all__ = [
    "ArchivoCompartido",
    "CargaInvalida",
    "SecretoEnLaCarga",
    "construir_carga",
    "detectar_secretos",
    "resumen_para_pegar",
    "texto_plano",
]

__version__ = "0.1.0"
