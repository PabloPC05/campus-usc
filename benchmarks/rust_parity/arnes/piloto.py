"""El piloto Rust: se busca, se comprueba que es un binario de verdad y se declara si falta.

La regla que evita el engaño más tonto: un «piloto» que en realidad es un envoltorio de
Python produciría una paridad perfecta y falsa. Antes de arrancarlo se leen sus primeros
bytes y se exige formato ejecutable (Mach-O, ELF o PE). Si no lo es, el arnés se niega.

Cuando no hay piloto, el arnés **no** aprueba nada: dice «no medido» y lo cuenta como
pendiente en el informe. La paridad no se declara por ausencia de pruebas.
"""

from __future__ import annotations

import os
import shutil
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import proceso
from .transporte_stdio import ServidorStdio

RUTAS_CANDIDATAS = (
    "rust/pilot-core/target/release/pilot-core",
    "rust/pilot-core/target/release/pilot-core.exe",
    "rust/pilot-core/target/debug/pilot-core",
    "rust/pilot-core/target/debug/pilot-core.exe",
    "benchmarks/rust_parity/bin/pilot-core",
)
VARIABLE = "PARIDAD_RUST_PILOTO"
_MAGICOS = (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\x7fELF", b"MZ")


@dataclass(frozen=True, slots=True)
class Piloto:
    """El binario Rust que se compara, o el motivo por el que no hay ninguno."""

    ruta: Path | None
    motivo: str = ""

    @property
    def disponible(self) -> bool:
        return self.ruta is not None

    @classmethod
    def buscar(cls, raiz_repo: Path) -> Piloto:
        declarado = os.environ.get(VARIABLE, "").strip()
        if declarado:
            ruta = Path(declarado).expanduser()
            if not ruta.is_file():
                return cls(None, f"{VARIABLE} apunta a algo que no es un fichero: {ruta}")
            problema = _comprobar_ejecutable(ruta)
            return cls(None, problema) if problema else cls(ruta)
        for candidata in RUTAS_CANDIDATAS:
            ruta = raiz_repo / candidata
            if ruta.is_file():
                problema = _comprobar_ejecutable(ruta)
                return cls(None, problema) if problema else cls(ruta)
        encontrado = shutil.which("pilot-core")
        if encontrado:
            ruta = Path(encontrado)
            problema = _comprobar_ejecutable(ruta)
            return cls(None, problema) if problema else cls(ruta)
        return cls(
            None,
            "no hay binario del piloto: se buscó "
            + ", ".join(RUTAS_CANDIDATAS)
            + f" y la variable {VARIABLE}",
        )

    def abrir(
        self,
        caja: proceso.Caja,
        *,
        puerto_sintetico: int | None = None,
        extra: dict[str, str] | None = None,
        protocolo: str = "2025-06-18",
    ) -> ServidorStdio:
        if self.ruta is None:
            raise FileNotFoundError(self.motivo)
        entorno = proceso.entorno_limpio(caja, extra)
        servidor = ServidorStdio(
            comando=self.comando(puerto_sintetico=puerto_sintetico),
            entorno=entorno,
            cwd=self.ruta.parent,
            protocolo=protocolo,
        )
        return servidor.arrancar()

    def comando(self, *, puerto_sintetico: int | None = None) -> list[str]:
        if self.ruta is None:
            raise FileNotFoundError(self.motivo)
        comando = [str(self.ruta), "--transport", "stdio"]
        if puerto_sintetico is not None:
            # Doble llave: `--parity-mock` sin destino no hace nada y el destino sin la
            # llave no se acepta. Así el modo de prueba no se puede encender por accidente
            # en una instalación de verdad.
            comando += [
                "--parity-mock",
                "--parity-upstream",
                f"http://127.0.0.1:{puerto_sintetico}",
            ]
        return comando

    def identidad(self) -> dict[str, Any]:
        if self.ruta is None:
            return {"tipo": "piloto-rust", "disponible": False, "motivo": self.motivo}
        return {
            "tipo": "piloto-rust",
            "disponible": True,
            "ruta": str(self.ruta),
            "bytes": self.ruta.stat().st_size,
            "comando": self.comando(),
        }


def _comprobar_ejecutable(ruta: Path) -> str | None:
    """Devuelve el problema, o None si el fichero parece un ejecutable nativo."""

    try:
        cabecera = ruta.open("rb").read(4)
    except OSError as exc:
        return f"no se pudo leer {ruta}: {exc}"
    if not cabecera.startswith(_MAGICOS):
        return (
            f"{ruta} no es un ejecutable nativo (cabecera {cabecera!r}): "
            "un piloto en Python daría una paridad falsa"
        )
    return None
