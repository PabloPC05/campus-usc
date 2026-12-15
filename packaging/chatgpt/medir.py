#!/usr/bin/env python3
"""Mide el coste del paquete en el ordenador: bytes, procesos, memoria, CPU y red en reposo.

Lo que esta rama promete es barato y comprobable, así que se comprueba:

| qué | cómo |
|---|---|
| tamaño del paquete | bytes que viajan en el ZIP y bytes del árbol |
| procesos | tras `initialize`, cuántos hijos tiene el proxy (debe ser uno: el motor) |
| memoria | RSS del proxy y del motor |
| CPU en reposo | tiempo de CPU consumido en una ventana sin peticiones (debe ser ~0) |
| red en reposo | sockets abiertos por el proxy y el motor (debe ser ninguno) |
| latencia | tiempo hasta la respuesta a `initialize` |

Los datos de proceso se leen con `ps` en macOS y Linux y con PowerShell en Windows. Donde no se
pueda medir, se dice `null`: no se inventa un cero. `--verificar` sale con 1 si algo se pasa de
los umbrales; el umbral de CPU es ancho a propósito, porque el reloj de una máquina compartida no
es una medida fina.

    python3 packaging/chatgpt/medir.py
    python3 packaging/chatgpt/medir.py --json
    python3 packaging/chatgpt/medir.py --verificar
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import queue
import shutil
import subprocess
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path

AQUI = Path(__file__).resolve().parent
ARRANQUE = AQUI / "runtime" / "arranque.py"
VENTANA_REPOSO = 3.0
LIMITE_CPU_REPOSO = 0.05
LIMITE_ZIP = 64 * 1024
LIMITE_LATENCIA = 5.0
LIMITE_PROCESOS = 1

TIENE_PS = shutil.which("ps") is not None
TIENE_LSOF = shutil.which("lsof") is not None
TIENE_POWERSHELL = shutil.which("powershell") is not None or shutil.which("pwsh") is not None


@dataclass(frozen=True)
class Proceso:
    pid: int
    ppid: int
    rss_kb: int | None
    cpu_segundos: float | None


def _ps() -> list[Proceso]:
    if not TIENE_PS:
        return []
    try:
        salida = subprocess.run(  # noqa: S603 - `ps` del sistema, sin shell
            ["ps", "-Ao", "pid=,ppid=,rss=,time="],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        return []
    procesos: list[Proceso] = []
    for linea in salida.splitlines():
        partes = linea.split()
        if len(partes) < 4:
            continue
        try:
            pid, ppid, rss = int(partes[0]), int(partes[1]), int(partes[2])
        except ValueError:
            continue
        procesos.append(Proceso(pid, ppid, rss, _segundos(partes[3])))
    return procesos


def _segundos(texto: str) -> float | None:
    trozos = texto.split(":")
    try:
        numeros = [float(trozo) for trozo in trozos]
    except ValueError:
        return None
    total = 0.0
    for numero in numeros:
        total = total * 60 + numero
    return total


def _powershell() -> list[Proceso]:
    if not TIENE_POWERSHELL:
        return []
    orden = [
        "powershell",
        "-NoProfile",
        "-Command",
        "Get-CimInstance Win32_Process | "
        "Select-Object ProcessId,ParentProcessId,WorkingSetSize,KernelModeTime,"
        "UserModeTime | ConvertTo-Json -Compress",
    ]
    try:
        salida = subprocess.run(  # noqa: S603 - PowerShell del sistema, sin shell
            orden, capture_output=True, text=True, timeout=60, check=False
        ).stdout
    except (OSError, subprocess.SubprocessError):
        return []
    if not salida.strip():
        return []
    try:
        crudo = json.loads(salida)
    except ValueError:
        return []
    if isinstance(crudo, dict):
        crudo = [crudo]
    procesos: list[Proceso] = []
    for entrada in crudo:
        try:
            pid = int(entrada["ProcessId"])
            ppid = int(entrada["ParentProcessId"])
        except (KeyError, TypeError, ValueError):
            continue
        rss = entrada.get("WorkingSetSize")
        cpu = entrada.get("KernelModeTime"), entrada.get("UserModeTime")
        cpu_segundos = None
        if all(isinstance(valor, int) for valor in cpu):
            cpu_segundos = (cpu[0] + cpu[1]) / 10_000_000
        procesos.append(
            Proceso(pid, ppid, int(rss) // 1024 if isinstance(rss, int) else None, cpu_segundos)
        )
    return procesos


def procesos() -> list[Proceso]:
    return _ps() or _powershell()


def _hay_medidor_de_procesos() -> bool:
    """`ps` no existe en Windows y `lsof` tampoco: sin ellos se dice `null`, no un cero."""

    return TIENE_PS or TIENE_POWERSHELL


def _arbol(raiz: int) -> list[Proceso]:
    todos = {proceso.pid: proceso for proceso in procesos()}
    encontrados: list[Proceso] = []
    pendientes = [raiz]
    while pendientes:
        actual = pendientes.pop()
        for proceso in todos.values():
            if proceso.ppid == actual and proceso.pid not in {p.pid for p in encontrados}:
                encontrados.append(proceso)
                pendientes.append(proceso.pid)
    return encontrados


def _sockets(pid: int) -> list[str] | None:
    if not TIENE_LSOF:
        return None
    try:
        salida = subprocess.run(  # noqa: S603 - `lsof` del sistema, sin shell
            # `-a` es la diferencia entre «este proceso Y con socket» y «este proceso O sockets
            # de todo el sistema»: sin él, lsof lista los sockets de toda la máquina (292 aquí).
            ["lsof", "-nP", "-a", "-p", str(pid), "-i"],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        return None
    return [linea for linea in salida.splitlines()[1:] if linea.strip()]


class Sesion:
    """Un proxy vivo, hablando MCP por tuberías, para poder mirarlo por dentro."""

    def __init__(self, entorno: dict[str, str]) -> None:
        self.proceso = subprocess.Popen(  # noqa: S603 - ruta explícita, sin shell
            [sys.executable, str(ARRANQUE)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",
            bufsize=1,
            env=entorno,
        )
        assert self.proceso.stdout is not None
        self._cola: queue.Queue[str] = queue.Queue()
        threading.Thread(target=self._leer, args=(self.proceso,), daemon=True).start()

    def _leer(self, proceso: subprocess.Popen) -> None:
        assert proceso.stdout is not None
        for linea in proceso.stdout:
            self._cola.put(linea)

    def pedir(self, mensaje: dict, espera: float = 60.0) -> dict | None:
        assert self.proceso.stdin is not None
        self.proceso.stdin.write(json.dumps(mensaje) + "\n")
        self.proceso.stdin.flush()
        limite = time.monotonic() + espera
        while time.monotonic() < limite:
            try:
                linea = self._cola.get(timeout=espera)
            except queue.Empty:
                return None
            try:
                respuesta = json.loads(linea)
            except ValueError:
                continue
            if respuesta.get("id") == mensaje.get("id"):
                return respuesta
        return None

    def cerrar(self) -> None:
        try:
            if self.proceso.stdin is not None:
                self.proceso.stdin.close()
            self.proceso.wait(timeout=30)
        except (OSError, subprocess.SubprocessError):
            self.proceso.kill()


def _entorno(con_motor: bool) -> dict[str, str]:
    entorno = {k: v for k, v in os.environ.items() if k not in {"CAMPUS_USC_MOTOR", "PYTHONPATH"}}
    if con_motor:
        fixture = AQUI / "pruebas" / "fixtures" / "motor"
        if fixture.is_dir():
            entorno["PYTHONPATH"] = str(fixture)
            entorno["CAMPUS_USC_MOTOR"] = sys.executable
    return entorno


def _inicializar(ident: int = 1) -> dict:
    return {
        "jsonrpc": "2.0",
        "id": ident,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "medidor", "version": "0"},
        },
    }


def _latencia(entorno: dict[str, str]) -> float | None:
    inicio = time.monotonic()
    sesion = Sesion(entorno)
    try:
        if sesion.pedir(_inicializar()) is None:
            return None
        return time.monotonic() - inicio
    finally:
        sesion.cerrar()


def _en_reposo(entorno: dict[str, str]) -> dict[str, object]:
    sesion = Sesion(entorno)
    try:
        if sesion.pedir(_inicializar()) is None:
            return {"error": "el proxy no contestó a initialize"}
        pid = sesion.proceso.pid
        if not _hay_medidor_de_procesos():
            return {
                "procesos_hijos": None,
                "rss_kb": {"proxy": None, "motor": None},
                "cpu_reposo_segundos": None,
                "ventana_reposo_segundos": VENTANA_REPOSO,
                "sockets_en_reposo": None,
                "medido": "no: esta plataforma no tiene ps ni PowerShell",
            }
        arbol = _arbol(pid)
        cpu_antes = {p.pid: p.cpu_segundos for p in [*arbol, *_propio(pid)]}
        time.sleep(VENTANA_REPOSO)
        arbol = _arbol(pid)
        propios = _propio(pid)
        cpu_despues = {p.pid: p.cpu_segundos for p in [*arbol, *propios]}
        consumido = {
            pid_: (cpu_despues[pid_] - cpu_antes[pid_])
            for pid_ in cpu_despues
            if cpu_antes.get(pid_) is not None and cpu_despues[pid_] is not None
        }
        sockets: list[str] | None = _sockets(pid)
        for hijo in arbol:
            del_hijo = _sockets(hijo.pid)
            if del_hijo is None:
                sockets = None
            elif sockets is not None:
                sockets.extend(del_hijo)
        return {
            "procesos_hijos": len(arbol),
            "rss_kb": {
                "proxy": next((p.rss_kb for p in propios), None),
                "motor": arbol[0].rss_kb if arbol else None,
            },
            "cpu_reposo_segundos": sum(consumido.values()) if consumido else None,
            "ventana_reposo_segundos": VENTANA_REPOSO,
            "sockets_en_reposo": None if sockets is None else len(sockets),
        }
    finally:
        sesion.cerrar()


def _propio(pid: int) -> list[Proceso]:
    return [proceso for proceso in procesos() if proceso.pid == pid]


def _bundle(paquete: Path) -> dict[str, object]:
    import empaquetar  # noqa: PLC0415 - se importa aquí para no arrastrar zipfile si no se usa

    entradas = empaquetar._entradas(paquete)  # noqa: SLF001 - misma carpeta, mismo criterio
    total = sum(ruta.stat().st_size for _, ruta in entradas)
    zip_ruta, sha = empaquetar.construir(paquete, paquete / "dist")
    return {
        "ficheros": len(entradas),
        "bytes_arbol": total,
        "bytes_zip": zip_ruta.stat().st_size,
        "sha256_zip": sha,
    }


def _entorno_real() -> dict[str, str]:
    """El entorno tal cual: si `CAMPUS_USC_MOTOR` apunta a un motor instalado, se usa ese."""

    return dict(os.environ)


def medir(paquete: Path, *, motor_real: bool = False) -> dict[str, object]:
    medidas: dict[str, object] = {
        "plataforma": f"{platform.system()} {platform.release()}",
        "python": platform.python_version(),
        "bundle": _bundle(paquete),
        "latencia_initialize_sin_motor": _latencia(_entorno(con_motor=False)),
        "latencia_initialize_con_motor": _latencia(_entorno(con_motor=True)),
        "reposo_con_motor": _en_reposo(_entorno(con_motor=True)),
    }
    if motor_real:
        medidas["reposo_motor_real"] = _en_reposo(_entorno_real())
        medidas["latencia_initialize_motor_real"] = _latencia(_entorno_real())
    return medidas


def problemas(medidas: dict[str, object]) -> list[str]:
    fallos: list[str] = []
    bundle = medidas["bundle"]
    assert isinstance(bundle, dict)
    if bundle["bytes_zip"] > LIMITE_ZIP:
        fallos.append(f"el ZIP pasa de {LIMITE_ZIP} bytes: {bundle['bytes_zip']}")
    for clave in ("latencia_initialize_sin_motor", "latencia_initialize_con_motor"):
        valor = medidas[clave]
        if isinstance(valor, float) and valor > LIMITE_LATENCIA:
            fallos.append(f"{clave} = {valor:.2f}s, por encima de {LIMITE_LATENCIA}s")
    for clave in ("reposo_con_motor", "reposo_motor_real"):
        reposo = medidas.get(clave)
        if isinstance(reposo, dict) and "error" in reposo:
            fallos.append(f"{clave}: {reposo['error']}")
    reposo = medidas["reposo_con_motor"]
    assert isinstance(reposo, dict)
    hijos = reposo.get("procesos_hijos")
    if isinstance(hijos, int) and hijos > LIMITE_PROCESOS:
        fallos.append(f"{hijos} procesos hijos en reposo; el máximo es {LIMITE_PROCESOS}")
    cpu = reposo.get("cpu_reposo_segundos")
    if isinstance(cpu, float) and cpu > LIMITE_CPU_REPOSO:
        fallos.append(f"CPU en reposo {cpu:.3f}s > {LIMITE_CPU_REPOSO}s en {VENTANA_REPOSO}s")
    sockets = reposo.get("sockets_en_reposo")
    if isinstance(sockets, int) and sockets > 0:
        fallos.append(f"{sockets} sockets abiertos en reposo")
    return fallos


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Mide el coste del paquete en el ordenador.")
    parser.add_argument("--paquete", type=Path, default=AQUI)
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--verificar", action="store_true")
    parser.add_argument(
        "--motor-real",
        action="store_true",
        help="mide tambien el motor instalado (CAMPUS_USC_MOTOR o el del interprete)",
    )
    argumentos = parser.parse_args(argv)

    medidas = medir(argumentos.paquete.resolve(), motor_real=argumentos.motor_real)
    fallos = problemas(medidas) if argumentos.verificar else []
    salida = {**medidas, "fallos": fallos}

    if argumentos.json:
        print(json.dumps(salida, ensure_ascii=False, indent=2))
    else:
        bundle = medidas["bundle"]
        reposo = medidas["reposo_con_motor"]
        assert isinstance(bundle, dict) and isinstance(reposo, dict)
        print(f"plataforma            {medidas['plataforma']} / Python {medidas['python']}")
        print(
            f"paquete              {bundle['ficheros']} ficheros, "
            f"{bundle['bytes_arbol']} bytes en el árbol, {bundle['bytes_zip']} en el ZIP"
        )
        print(
            f"latencia initialize  {_fmt(medidas['latencia_initialize_sin_motor'])} sin motor, "
            f"{_fmt(medidas['latencia_initialize_con_motor'])} con motor"
        )
        print(f"procesos hijos       {reposo.get('procesos_hijos')} en reposo")
        rss = reposo.get("rss_kb") or {}
        print(
            f"memoria (RSS)        proxy {_fmt_kb(rss.get('proxy'))}, "
            f"motor {_fmt_kb(rss.get('motor'))}"
        )
        if reposo.get("medido"):
            print(f"medido               {reposo['medido']}")
        consumo = reposo.get("cpu_reposo_segundos")
        print(f"CPU en reposo        {_fmt(consumo)} en {VENTANA_REPOSO:.0f}s")
        print(f"sockets en reposo    {reposo.get('sockets_en_reposo')}")
        for clave, etiqueta in (("reposo_motor_real", "con motor real"),):
            real = medidas.get(clave)
            if not isinstance(real, dict):
                continue
            rss_real = real.get("rss_kb") or {}
            print(
                f"reposo {etiqueta:<13} {real.get('procesos_hijos')} hijos, "
                f"proxy {_fmt_kb(rss_real.get('proxy'))}, motor {_fmt_kb(rss_real.get('motor'))}, "
                f"CPU {_fmt(real.get('cpu_reposo_segundos'))}, "
                f"sockets {real.get('sockets_en_reposo')}"
            )
        if argumentos.verificar:
            print()
            print("todo dentro de los umbrales" if not fallos else "fuera de umbrales:")
            for fallo in fallos:
                print(f"  - {fallo}")
    return 1 if fallos else 0


def _fmt(valor: object) -> str:
    return f"{valor:.3f}s" if isinstance(valor, float) else "no medido"


def _fmt_kb(valor: object) -> str:
    if not isinstance(valor, int):
        return "no medido"
    return f"{valor / 1024:.1f} MiB"


if __name__ == "__main__":
    raise SystemExit(main())
