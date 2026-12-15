"""Utilidades de las pruebas: hablar con el arranque real como hablaría ChatGPT.

Nada de mocks del protocolo: se lanza `runtime/arranque.py` en un proceso, se le escriben
mensajes JSON por stdin y se leen los que salen por stdout. Lo único falso es el motor,
que es un paquete de juguete en `fixtures/motor`.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

PRUEBAS = Path(__file__).resolve().parent
RAIZ = PRUEBAS.parent
REPO = RAIZ.parent.parent
ARRANQUE = RAIZ / "runtime" / "arranque.py"
FIXTURES = PRUEBAS / "fixtures" / "motor"

# Para poder importar `validar` y `empaquetar` desde cualquier directorio de trabajo: las
# pruebas se lanzan igual desde la raíz del repositorio que desde `packaging/chatgpt`.
for _ruta in (RAIZ, RAIZ / "runtime"):
    if str(_ruta) not in sys.path:
        sys.path.insert(0, str(_ruta))


def _base() -> dict[str, str]:
    entorno = {k: v for k, v in os.environ.items() if k not in {"CAMPUS_USC_MOTOR", "PYTHONPATH"}}
    entorno["PYTHONIOENCODING"] = "utf-8"
    return entorno


def entorno_sin_motor() -> dict[str, str]:
    """Sin motor: `mcp_usc` no está en el camino de importación de ningún intérprete."""

    return _base()


def entorno_con_motor(registro: Path | None = None) -> dict[str, str]:
    """Con el motor falso delante y el sondeo apuntando a este mismo intérprete."""

    entorno = _base()
    entorno["PYTHONPATH"] = str(FIXTURES)
    entorno["CAMPUS_USC_MOTOR"] = sys.executable
    if registro is not None:
        entorno["FALSO_REGISTRO"] = str(registro)
    return entorno


def hablar(
    mensajes: list[dict], entorno: dict[str, str], tiempo: int = 180
) -> tuple[list[dict], subprocess.CompletedProcess]:
    """Devuelve las respuestas ya parseadas y el proceso, para mirar stderr y código."""

    entrada = "".join(json.dumps(mensaje, ensure_ascii=False) + "\n" for mensaje in mensajes)
    completado = subprocess.run(  # noqa: S603 - ruta explícita, sin shell
        [sys.executable, str(ARRANQUE)],
        input=entrada,
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=tiempo,
        env=entorno,
        check=False,
    )
    lineas = [linea for linea in completado.stdout.splitlines() if linea.strip()]
    respuestas = [json.loads(linea) for linea in lineas]
    return respuestas, completado


def inicializar(ident: int = 1) -> dict:
    return {
        "jsonrpc": "2.0",
        "id": ident,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "prueba-sintetica", "version": "0"},
        },
    }


def listar(ident: int = 2) -> dict:
    return {"jsonrpc": "2.0", "id": ident, "method": "tools/list", "params": {}}


def llamar(nombre: str, ident: int = 3, argumentos: dict | None = None) -> dict:
    return {
        "jsonrpc": "2.0",
        "id": ident,
        "method": "tools/call",
        "params": {"name": nombre, "arguments": argumentos or {}},
    }


def por_id(respuestas: list[dict], ident: int) -> dict:
    for respuesta in respuestas:
        if respuesta.get("id") == ident:
            return respuesta
    raise AssertionError(f"no hubo respuesta para id={ident} en {respuestas}")


def nombres(respuesta: dict) -> list[str]:
    return [herramienta["name"] for herramienta in respuesta["result"]["tools"]]


def texto(respuesta: dict) -> str:
    return "\n".join(bloque["text"] for bloque in respuesta["result"]["content"])


def registro(ruta: Path) -> list[dict]:
    if not ruta.is_file():
        return []
    return [
        json.loads(linea)
        for linea in ruta.read_text(encoding="utf-8").splitlines()
        if linea.strip()
    ]
