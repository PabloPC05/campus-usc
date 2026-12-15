"""Localiza el motor MCP del proyecto sin descargar nada y sin tocar credenciales.

Este paquete no reimplementa la superficie de `mcp-usc`: arranca la copia local que
el estudiante ya tiene instalada (la de `instalar.py`, la misma del build verificado)
y reenvía sus mensajes. Aquí solo se decide *qué intérprete* la tiene y *si importa*.

Orden de búsqueda, en este orden y sin adivinar más:

1. `CAMPUS_USC_MOTOR`: ruta a un intérprete que tenga el motor instalado. Si está
   puesta y no sirve, se informa el fallo; no se cae en silencio al siguiente.
2. `sys.executable`, el intérprete que ejecuta este arranque. Si el paquete se lanza
   con el Python del entorno donde vive `mcp-usc`, el motor se encuentra solo.

No se busca en el `PATH` ni se instala nada: dos formas de romper la reproducibilidad.
"""

from __future__ import annotations

import os
import subprocess
import sys
from dataclasses import dataclass

VARIABLE_MOTOR = "CAMPUS_USC_MOTOR"
SONDEO = "import campus_usc_core, mcp_usc; print(campus_usc_core.__version__)"
TIEMPO_SONDEO = 25
MODULO = ("-m", "mcp_usc", "serve")


@dataclass(frozen=True)
class Motor:
    """Dónde está el motor y en qué estado. Sin rutas de credenciales, sin secretos."""

    disponible: bool
    version: str | None
    comando: tuple[str, ...]
    motivo: str | None = None

    def estado(self) -> dict[str, object]:
        return {
            "disponible": self.disponible,
            "version": self.version,
            "motivo": self.motivo,
        }


def _candidatos() -> list[tuple[str, str | None]]:
    declarado = os.environ.get(VARIABLE_MOTOR, "").strip()
    if declarado:
        return [(declarado, "declarado_en_" + VARIABLE_MOTOR.lower())]
    return [(sys.executable, "interprete_del_arranque")]


def _sondear(interprete: str) -> tuple[str | None, str | None]:
    """Devuelve (versión, motivo). Nunca lanza: un motor roto es un estado, no un crash."""

    try:
        completado = subprocess.run(  # noqa: S603 - ruta explícita, sin shell
            [interprete, "-c", SONDEO],
            capture_output=True,
            text=True,
            timeout=TIEMPO_SONDEO,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return None, f"no_se_pudo_ejecutar_el_interprete: {exc}"
    if completado.returncode != 0:
        detalle = (completado.stderr or "").strip().splitlines()
        cola = detalle[-1] if detalle else "sin_salida"
        return None, f"el_motor_no_importa: {cola[:200]}"
    version = (completado.stdout or "").strip().splitlines()
    return (version[-1] if version else ""), None


def localizar() -> Motor:
    motivo: str | None = None
    for interprete, origen in _candidatos():
        version, fallo = _sondear(interprete)
        if fallo is None:
            return Motor(True, version or None, (interprete, *MODULO))
        motivo = f"{fallo} ({origen})"
    return Motor(False, None, (), motivo or "no_hay_candidatos")
