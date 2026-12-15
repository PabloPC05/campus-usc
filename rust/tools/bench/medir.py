"""Mide el piloto y lo compara con el oráculo: RAM, CPU, latencia y tamaño.

Sin dependencias, sin red y sin tocar la USC. Arranca los dos servidores por stdio, les habla
JSON-RPC y toma medidas con el reloj del sistema y con `ps`. Escribe un JSON con los números
crudos y, si se le pide, la tabla de `docs/BENCHMARKS.md`.

Uso:

    python3 rust/tools/bench/medir.py                 # escribe docs/BENCHMARKS.md
    python3 rust/tools/bench/medir.py --json salida.json

Para el lado Python necesita el entorno del oráculo:

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/bench/medir.py --python /ruta/al/python
"""

from __future__ import annotations

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
BINARIO = RAIZ / "target" / "release" / "campus-mcp-rs"
AHORA = "1765000000"

SIMULACION = {
    "parts": [
        {"name": "Prácticas", "weight": 30, "grade": 7.5, "minimum": 4},
        {"name": "Examen", "weight": 70},
    ]
}


def rss_kb(pid: int) -> int | None:
    """Memoria residente del proceso, en KiB."""
    try:
        salida = subprocess.check_output(
            ["ps", "-o", "rss=", "-p", str(pid)], text=True, timeout=10
        ).strip()
        return int(salida)
    except (subprocess.SubprocessError, ValueError):
        return None


def cpu_segundos(pid: int) -> float | None:
    """Tiempo de CPU consumido por el proceso, en segundos."""
    try:
        salida = subprocess.check_output(
            ["ps", "-o", "cputime=", "-p", str(pid)], text=True, timeout=10
        ).strip()
    except subprocess.SubprocessError:
        return None
    partes = salida.split(":")
    try:
        if len(partes) == 3:
            return int(partes[0]) * 3600 + int(partes[1]) * 60 + float(partes[2])
        if len(partes) == 2:
            return int(partes[0]) * 60 + float(partes[1])
    except ValueError:
        return None
    return None


class Servidor:
    """Un servidor MCP por stdio, del lenguaje que sea."""

    def __init__(self, comando: list[str], entorno: dict[str, str]) -> None:
        self.proceso = subprocess.Popen(
            comando,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=entorno,
            cwd=str(REPOSITORIO),
        )
        assert self.proceso.stdin and self.proceso.stdout
        self.arranque: float | None = None
        self._id = 0

    def enviar(self, mensaje: dict) -> None:
        assert self.proceso.stdin
        self.proceso.stdin.write(json.dumps(mensaje, ensure_ascii=False).encode() + b"\n")
        self.proceso.stdin.flush()

    def leer(self) -> dict:
        assert self.proceso.stdout
        linea = self.proceso.stdout.readline()
        if not linea:
            raise RuntimeError("el servidor cerró stdout")
        return json.loads(linea)

    def peticion(self, metodo: str, params: dict | None = None) -> dict:
        self._id += 1
        mensaje = {"jsonrpc": "2.0", "id": self._id, "method": metodo}
        if params is not None:
            mensaje["params"] = params
        self.enviar(mensaje)
        return self.leer()

    def saludo(self) -> float:
        """Manda `initialize` y devuelve lo que tarda en llegar la respuesta."""
        inicio = time.perf_counter()
        self.peticion(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "medir", "version": "0"},
            },
        )
        self.arranque = time.perf_counter() - inicio
        self.enviar({"jsonrpc": "2.0", "method": "notifications/initialized"})
        return self.arranque

    def cerrar(self) -> None:
        if self.proceso.stdin:
            self.proceso.stdin.close()
        try:
            self.proceso.wait(timeout=20)
        except subprocess.TimeoutExpired:
            self.proceso.kill()
            self.proceso.wait()


def entorno_rust() -> dict[str, str]:
    entorno = dict(os.environ)
    entorno["CAMPUS_USC_RS_AHORA"] = AHORA
    return entorno


def entorno_python(python: str) -> dict[str, str]:
    entorno = dict(os.environ)
    entorno["PYTHONPATH"] = os.pathsep.join(
        [
            str(REPOSITORIO / "core" / "src"),
            str(REPOSITORIO / "src"),
            str(REPOSITORIO / "mcp" / "src"),
        ]
    )
    entorno["PYTHONIOENCODING"] = "utf-8"
    return entorno


def medir(cmd: list[str], entorno: dict[str, str], herramientas: list[str]) -> dict:
    arranques: list[float] = []
    latencias: dict[str, list[float]] = {nombre: [] for nombre in herramientas}
    memoria: list[int] = []

    for _ in range(5):
        servidor = Servidor(cmd, entorno)
        arranques.append(servidor.saludo())
        servidor.cerrar()

    servidor = Servidor(cmd, entorno)
    servidor.saludo()
    for nombre in herramientas:
        argumentos = SIMULACION if nombre == "simulate_grade" else {}
        for _ in range(30):
            inicio = time.perf_counter()
            servidor.peticion("tools/call", {"name": nombre, "arguments": argumentos})
            latencias[nombre].append(time.perf_counter() - inicio)

    time.sleep(1.5)
    pid = servidor.proceso.pid
    residente = rss_kb(pid)
    if residente is not None:
        memoria.append(residente)
    cpu_antes = cpu_segundos(pid)
    time.sleep(3.0)
    cpu_despues = cpu_segundos(pid)
    servidor.cerrar()

    return {
        "arranque_mediana_ms": round(statistics.median(arranques) * 1000, 2),
        "arranque_min_ms": round(min(arranques) * 1000, 2),
        "latencias_ms": {
            nombre: {
                "mediana": round(statistics.median(valores) * 1000, 3),
                "p95": round(sorted(valores)[int(len(valores) * 0.95)] * 1000, 3),
            }
            for nombre, valores in latencias.items()
        },
        "rss_kb": memoria[0] if memoria else None,
        "cpu_reposo_s": (
            round(cpu_despues - cpu_antes, 3)
            if cpu_antes is not None and cpu_despues is not None
            else None
        ),
    }


def tamano(ruta: Path) -> int | None:
    return ruta.stat().st_size if ruta.exists() else None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--python", default=sys.executable, help="intérprete del oráculo")
    parser.add_argument("--json", help="escribe aquí los números crudos")
    parser.add_argument("--sin-python", action="store_true", help="mide solo el lado Rust")
    argumentos = parser.parse_args()

    if not BINARIO.exists():
        print("falta el binario release: cargo build --release", file=sys.stderr)
        return 2

    herramientas = ["simulate_grade", "list_courses", "list_pending_work", "get_my_grades"]
    resultados: dict = {
        "fecha": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "plataforma": f"{sys.platform} / {os.uname().machine if hasattr(os, 'uname') else '?'}",
        "rust": {
            "medidas": medir([str(BINARIO)], entorno_rust(), herramientas),
            "tamano_release_bytes": tamano(BINARIO),
        },
    }

    if not argumentos.sin_python:
        resultados["python"] = {
            "medidas": medir(
                [argumentos.python, "-m", "mcp_usc"],
                entorno_python(argumentos.python),
                herramientas,
            ),
            "interprete": subprocess.check_output(
                [argumentos.python, "--version"], text=True
            ).strip(),
        }

    if argumentos.json:
        Path(argumentos.json).write_text(
            json.dumps(resultados, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        print(f"números crudos en {argumentos.json}")

    print(json.dumps(resultados, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
