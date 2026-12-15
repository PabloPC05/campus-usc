"""Dónde está el motor MCP del proyecto. Sin arrancarlo y sin sondearlo al empezar.

El paquete no reimplementa la superficie de `mcp-usc`: arranca la copia local que el estudiante
ya tiene instalada y reenvía sus mensajes. Aquí solo se decide **qué intérprete** la tiene.

Lo que este módulo ya **no** hace, porque costaba un proceso por sesión:

- no lanza `python -c "import mcp_usc"` al arrancar (el sondeo era un tercer proceso, ~200 ms y
  batería, solo para saber si el motor existía);
- no arranca el motor hasta que llega un mensaje que de verdad lo necesita.

El arranque es la comprobación: si el intérprete no tiene el motor, el hijo termina sin contestar
y el proxy lo convierte en `motor_no_disponible` con el código de salida. Una versión, cuando
alguien la pregunta (`campus_plugin_estado`), se consulta en ese momento y se recuerda.

Orden de búsqueda, sin adivinar más:

1. `CAMPUS_USC_MOTOR`: ruta a un intérprete que tenga el motor instalado. Si está puesta y no
   sirve, se informa el fallo; no se cae en silencio al siguiente.
2. `sys.executable`, el intérprete que ejecuta este arranque. Si el paquete se lanza con el
   Python del entorno donde vive `mcp-usc`, el motor se encuentra solo.

No se busca en el `PATH` ni se instala nada: dos formas de romper la reproducibilidad.
"""

from __future__ import annotations

import os
import subprocess
import sys
from dataclasses import dataclass, field

VARIABLE_MOTOR = "CAMPUS_USC_MOTOR"
SONDEO = "import campus_usc_core, mcp_usc; print(campus_usc_core.__version__)"
TIEMPO_SONDEO = 25
MODULO = ("-m", "mcp_usc", "serve")


@dataclass
class Motor:
    """El plan de arranque y lo que se ha averiguado de él. Ningún secreto dentro."""

    comando: tuple[str, ...]
    origen: str
    disponible: bool | None = None
    version: str | None = None
    motivo: str | None = None
    _version_pedida: bool = field(default=False, repr=False)

    def estado(self, *, arrancado: bool) -> dict[str, object]:
        """Lo que se le enseña al cliente. Sin rutas de credenciales y sin inventar estado."""

        return {
            "arrancado": arrancado,
            "disponible": self.disponible,
            "version": self.version,
            "motivo": self.motivo,
        }

    def marcar_disponible(self) -> None:
        self.disponible = True
        self.motivo = None

    def marcar_fallo(self, motivo: str) -> None:
        self.disponible = False
        self.motivo = motivo

    def version_real(self) -> str | None:
        """Consulta la versión **solo si alguien la pregunta**, y no la repite."""

        if self._version_pedida:
            return self.version
        self._version_pedida = True
        if self.disponible is not True:
            return None
        interprete = self.comando[0]
        try:
            completado = subprocess.run(  # noqa: S603 - ruta explícita, sin shell
                [interprete, "-c", SONDEO],
                capture_output=True,
                text=True,
                timeout=TIEMPO_SONDEO,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            return None
        if completado.returncode != 0:
            return None
        lineas = (completado.stdout or "").strip().splitlines()
        self.version = lineas[-1] if lineas else None
        return self.version


def plan() -> Motor:
    """El plan de arranque, sin ejecutar nada."""

    declarado = os.environ.get(VARIABLE_MOTOR, "").strip()
    if declarado:
        return Motor((declarado, *MODULO), VARIABLE_MOTOR.lower())
    return Motor((sys.executable, *MODULO), "interprete_del_arranque")
