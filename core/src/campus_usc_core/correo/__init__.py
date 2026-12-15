"""Correo universitario: la interfaz de acceso, separada del motor y del Campus.

Un paquete pequeño y con un límite explícito: **no lee ni envía correo**. Consigue el permiso
delegado con una aplicación registrada por el alumno, lo guarda en el llavero del sistema y lo
retira cuando se pide. El motor de correo no se copia aquí; el informe
``docs/CORREO-REUTILIZACION.md`` cuenta dónde está el que ya funciona y por qué no se puede
redistribuir tal cual.

El Campus y el correo son dos mundos que comparten repositorio y nada más: ni llavero de sesión
Moodle, ni cookies, ni tokens, ni desconexión. ``desconectar`` aquí no toca la sesión del Campus.
"""

from __future__ import annotations

import importlib.util

from .ajustes import (
    ALCANCE_ENVIO,
    ALCANCE_ESCRITURA,
    ALCANCE_LECTURA,
    ALCANCES,
    VIA_GRAPH,
    VIA_IMAP,
    VIAS,
    AjustesCorreo,
    AjustesInvalidos,
    ambitos,
    correo_habilitado,
)
from .boveda import (
    BovedaError,
    BovedaTokens,
    CacheDemasiadoGrande,
    SinLlavero,
    leer_json,
)
from .sesion import AccesoRechazado, CuentaNoCoincide, SesionCorreo, SinMotor, sesion_desde_entorno

__all__ = [
    "ACCESO",
    "ALCANCE_ENVIO",
    "ALCANCE_ESCRITURA",
    "ALCANCE_LECTURA",
    "ALCANCES",
    "AjustesCorreo",
    "AjustesInvalidos",
    "AccesoRechazado",
    "BovedaError",
    "BovedaTokens",
    "CacheDemasiadoGrande",
    "CuentaNoCoincide",
    "SesionCorreo",
    "SinLlavero",
    "SinMotor",
    "VIA_GRAPH",
    "VIA_IMAP",
    "VIAS",
    "ambitos",
    "correo_habilitado",
    "dependencias_faltantes",
    "leer_json",
    "sesion_desde_entorno",
]

# Lo único que este paquete entrega y lo que no, para que ninguna herramienta lo suponga.
ACCESO = {
    "entrega": "permiso delegado de la cuenta universitaria, guardado en el llavero del sistema",
    "no_entrega": "mensajes, adjuntos, borradores ni envíos: no hay motor de correo aquí",
    "permisos_de_aplicacion": False,
    "buzones_compartidos": False,
    "servidor_propio": False,
}


def dependencias_faltantes() -> list[str]:
    """Qué falta para poder conectar el correo, con el nombre del paquete que hay que instalar."""

    faltan = []
    if importlib.util.find_spec("msal") is None:
        faltan.append("msal")
    if importlib.util.find_spec("keyring") is None:
        faltan.append("keyring")
    return faltan
