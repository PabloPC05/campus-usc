"""El oráculo: el servidor MCP de Python (#34) tal cual, con nombres y rutas explícitas."""

from __future__ import annotations

import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import proceso
from .transporte_stdio import ServidorStdio


@dataclass(frozen=True, slots=True)
class Oraculo:
    """Dónde está y cómo se arranca el servidor de referencia."""

    raiz_repo: Path
    python: str = sys.executable
    puerto_sintetico: int | None = None

    @property
    def comando(self) -> list[str]:
        if self.puerto_sintetico is None:
            return [self.python, "-m", "mcp_usc", "serve", "--transport", "stdio"]
        return [
            self.python,
            "-m",
            "arnes.lanzador",
            "--puerto",
            str(self.puerto_sintetico),
        ]

    @property
    def con_transporte_redirigido(self) -> bool:
        return self.puerto_sintetico is not None

    def abrir(
        self,
        caja: proceso.Caja,
        *,
        extra: dict[str, str] | None = None,
        protocolo: str = "2025-06-18",
    ) -> ServidorStdio:
        entorno = proceso.entorno_limpio(caja, extra)
        # El paquete `arnes` vive en benchmarks/rust_parity; con esto `-m arnes.lanzador`
        # se encuentra desde la raíz del repositorio.
        previo = entorno.get("PYTHONPATH", "")
        entorno["PYTHONPATH"] = str(Path(__file__).resolve().parent.parent)
        if previo:
            entorno["PYTHONPATH"] += f":{previo}"
        servidor = ServidorStdio(
            comando=self.comando,
            entorno=entorno,
            cwd=self.raiz_repo,
            protocolo=protocolo,
        )
        return servidor.arrancar()

    def identidad(self) -> dict[str, Any]:
        return {
            "tipo": "oraculo-python",
            "comando": self.comando,
            "transporte_redirigido": self.con_transporte_redirigido,
            "revision": revision(self.raiz_repo),
        }


def revision(raiz: Path) -> dict[str, str]:
    """El commit y la rama del oráculo: sin esto, «contra #34» no significa nada."""

    import subprocess

    def _git(*argumentos: str) -> str:
        try:
            salida = subprocess.run(  # noqa: S603 - git, argumentos fijos, sin shell
                ["git", *argumentos],
                cwd=str(raiz),
                capture_output=True,
                text=True,
                timeout=20,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            return ""
        return salida.stdout.strip()

    return {
        "commit": _git("rev-parse", "HEAD"),
        "rama": _git("rev-parse", "--abbrev-ref", "HEAD"),
        "sujeto": _git("log", "-1", "--pretty=%s"),
    }
