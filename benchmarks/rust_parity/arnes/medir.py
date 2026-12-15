"""Mediciones apples-to-apples: lo mismo, medido igual, en el mismo sitio.

Comparar «Rust es más rápido» sin decir qué se midió ni cómo no es una medición. Aquí
cada número tiene una definición y una forma de obtenerlo que se puede repetir en las
dos plataformas de escritorio que importan:

| métrica | cómo |
|---|---|
| arranque frío | del `exec` a la primera respuesta de `initialize`, primer proceso de la tanda |
| arranque caliente | lo mismo, en los procesos siguientes (la caché de disco ya está tibia) |
| RSS en reposo | muestreo de la memoria residente tras el saludo y 3 s sin hacer nada |
| CPU en reposo | tiempo de CPU del proceso dividido por el tiempo de pared durante esos 3 s |
| latencia | mediana y p95 de N `tools/list` seguidos, por el mismo transporte |
| memoria pico | el máximo de los muestreos durante la carga de latencia |
| tamaño en disco | el binario del piloto; para Python, su `site-packages` más el intérprete |
| procesos | procesos vivos del árbol del servidor tras el saludo |

Dos cosas que este módulo **no** promete: bajar la caché del sistema (haría falta root,
y no se pide) y que el tamaño en disco de un binario y el de un entorno de Python sean
la misma clase de número. Se publican juntos porque es lo que ocupa cada instalación,
pero el informe lo dice.
"""

from __future__ import annotations

import platform
import shutil
import statistics
import subprocess
import sys
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

_MUESTREO_S = 0.1
_REPOSO_S = 3.0
_LATENCIA_N = 30


@dataclass
class Medicion:
    """Lo medido en un lado, con su método y sus notas."""

    lado: str
    valores: dict[str, Any] = field(default_factory=dict)
    notas: list[str] = field(default_factory=list)

    def como_fila(self, referencia: Medicion | None = None) -> dict[str, Any]:
        """Una fila de la tabla, con la diferencia relativa si hay contra qué comparar."""

        fila: dict[str, Any] = {"lado": self.lado}
        for clave, valor in self.valores.items():
            fila[_etiqueta(clave)] = _formato(valor)
            if referencia is not None and referencia.valores.get(clave) is not None and valor:
                fila[f"{_etiqueta(clave)} vs."] = _comparacion(valor, referencia.valores[clave])
        return fila


_ETIQUETAS = {
    "arranque_frio_ms": "arranque frío (ms)",
    "arranque_caliente_ms": "arranque caliente (ms)",
    "rss_reposo_mb": "RSS reposo (MB)",
    "cpu_reposo_pct": "CPU reposo (%)",
    "latencia_mediana_ms": "latencia mediana (ms)",
    "latencia_p95_ms": "latencia p95 (ms)",
    "memoria_pico_mb": "memoria pico (MB)",
    "tamano_mb": "tamaño en disco (MB)",
    "procesos": "procesos",
}


def _etiqueta(clave: str) -> str:
    return _ETIQUETAS.get(clave, clave)


def _formato(valor: Any) -> Any:
    if isinstance(valor, float):
        return f"{valor:.1f}"
    return valor


def _comparacion(valor: float, referencia: float) -> str:
    if not referencia:
        return "n/d"
    if valor >= referencia:
        return f"+{100 * (valor - referencia) / referencia:.0f} %"
    return f"-{100 * (referencia - valor) / referencia:.0f} %"


# --- sistema ---------------------------------------------------------------------


def _rss_mb(pid: int) -> float | None:
    if platform.system() == "Windows":
        try:
            salida = subprocess.run(  # noqa: S603, S607 - PowerShell, argumentos fijos
                [
                    "powershell",
                    "-NoProfile",
                    "-Command",
                    f"(Get-Process -Id {pid}).WorkingSet64",
                ],
                capture_output=True,
                text=True,
                timeout=20,
                check=False,
            )
            return float(salida.stdout.strip()) / (1024 * 1024)
        except (OSError, ValueError, subprocess.SubprocessError):
            return None
    try:
        salida = subprocess.run(  # noqa: S603, S607 - ps del sistema, argumentos fijos
            ["ps", "-o", "rss=", "-p", str(pid)],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
        return float(salida.stdout.strip()) / 1024
    except (OSError, ValueError, subprocess.SubprocessError):
        return None


def _cpu_segundos(pid: int) -> float | None:
    if platform.system() == "Windows":
        return None
    try:
        salida = subprocess.run(  # noqa: S603, S607 - ps del sistema, argumentos fijos
            ["ps", "-o", "time=", "-p", str(pid)],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
        return _segundos_de_ps(salida.stdout.strip())
    except (OSError, subprocess.SubprocessError):
        return None


def _segundos_de_ps(texto: str) -> float | None:
    """`ps` imprime `MM:SS`, `HH:MM:SS` o `D-HH:MM:SS`; se acepta cualquiera."""

    if not texto:
        return None
    dias = 0
    if "-" in texto:
        parte_dias, _, texto = texto.partition("-")
        dias = int(parte_dias)
    trozos = texto.split(":")
    try:
        numeros = [float(trozo) for trozo in trozos]
    except ValueError:
        return None
    if len(numeros) == 2:
        return dias * 86400 + numeros[0] * 60 + numeros[1]
    if len(numeros) == 3:
        return dias * 86400 + numeros[0] * 3600 + numeros[1] * 60 + numeros[2]
    return None


def _procesos(pid: int) -> int | None:
    if platform.system() == "Windows":
        return None
    try:
        salida = subprocess.run(  # noqa: S603, S607 - ps del sistema, argumentos fijos
            ["ps", "-o", "pid=", "--ppid", str(pid)],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    hijos = [linea for linea in salida.stdout.split() if linea.strip()]
    return 1 + len(hijos)


def _tamano_mb(ruta: Path) -> float | None:
    if not ruta.exists():
        return None
    if ruta.is_file():
        return ruta.stat().st_size / (1024 * 1024)
    total = 0
    for fichero in ruta.rglob("*"):
        if fichero.is_file():
            try:
                total += fichero.stat().st_size
            except OSError:
                continue
    return total / (1024 * 1024)


def _entorno_python() -> tuple[Path | None, list[str]]:
    """Lo que ocupa una instalación de Python: sus paquetes y el intérprete."""

    notas: list[str] = []
    candidatos = sorted(Path(sys.prefix).glob("lib/python*/site-packages"))
    if not candidatos:
        notas.append("no se encontró site-packages: el tamaño de Python no se midió")
        return None, notas
    return candidatos[0], notas


# --- medición de un lado ---------------------------------------------------------


Abridor = Callable[[Any, dict[str, str] | None, int | None], Any]


def medir_lado(
    *,
    lado: str,
    abrir: Abridor,
    caja_factory: Callable[[], Any],
    binario: Path | None = None,
    repeticiones: int = 5,
) -> Medicion:
    """Mide un lado arrancando procesos de verdad, sin simulaciones."""

    medicion = Medicion(lado=lado)
    frio: list[float] = []
    caliente: list[float] = []
    for indice in range(repeticiones):
        caja = caja_factory()
        servidor = abrir(caja, None, None)
        inicio = time.perf_counter()
        try:
            servidor.inicializar(timeout=120.0)
        finally:
            transcurrido = (time.perf_counter() - inicio) * 1000.0
            (frio if indice == 0 else caliente).append(transcurrido)
            servidor.cerrar()
            caja.limpiar() if hasattr(caja, "limpiar") else None
    if frio:
        medicion.valores["arranque_frio_ms"] = round(frio[0], 1)
    if caliente:
        medicion.valores["arranque_caliente_ms"] = round(statistics.median(caliente), 1)

    caja = caja_factory()
    servidor = abrir(caja, None, None)
    try:
        servidor.inicializar(timeout=120.0)
        pid = servidor.proceso.pid if servidor.proceso else 0
        cpu_inicio = _cpu_segundos(pid)
        pared_inicio = time.perf_counter()
        time.sleep(_REPOSO_S)
        cpu_fin = _cpu_segundos(pid)
        pared = time.perf_counter() - pared_inicio
        rss = _rss_mb(pid)
        if rss is not None:
            medicion.valores["rss_reposo_mb"] = round(rss, 1)
        if cpu_inicio is not None and cpu_fin is not None and pared > 0:
            medicion.valores["cpu_reposo_pct"] = round(
                100.0 * max(0.0, cpu_fin - cpu_inicio) / pared, 2
            )
        procesos = _procesos(pid)
        if procesos is not None:
            medicion.valores["procesos"] = procesos

        latencias: list[float] = []
        pico = 0.0
        for _ in range(_LATENCIA_N):
            respuesta = servidor.peticion("tools/list", {}, timeout=60.0)
            latencias.append(respuesta.milisegundos)
            muestra = _rss_mb(pid) if pid else None
            if muestra:
                pico = max(pico, muestra)
        if latencias:
            medicion.valores["latencia_mediana_ms"] = round(statistics.median(latencias), 2)
            ordenadas = sorted(latencias)
            indice = max(0, min(len(ordenadas) - 1, int(round(0.95 * (len(ordenadas) - 1)))))
            medicion.valores["latencia_p95_ms"] = round(ordenadas[indice], 2)
        if pico:
            medicion.valores["memoria_pico_mb"] = round(pico, 1)
    finally:
        servidor.cerrar()
        caja.limpiar() if hasattr(caja, "limpiar") else None

    if binario is not None:
        tamano = _tamano_mb(binario)
        if tamano is not None:
            medicion.valores["tamano_mb"] = round(tamano, 1)
        medicion.notas.append("tamaño del piloto: el binario, tal cual se distribuye")
    else:
        paquetes, notas = _entorno_python()
        medicion.notas += notas
        tamano_paquetes = _tamano_mb(paquetes) if paquetes else None
        tamano_interprete = _tamano_mb(Path(sys.executable))
        if tamano_paquetes is not None and tamano_interprete is not None:
            medicion.valores["tamano_mb"] = round(tamano_paquetes + tamano_interprete, 1)
        medicion.notas.append(
            "tamaño del oráculo: site-packages más el intérprete; no es el mismo tipo de "
            "número que el de un binario, y por eso va anotado"
        )
    medicion.notas.append(
        "el arranque frío no baja la caché del sistema (haría falta root): es el primer "
        "proceso de la tanda, no un disco recién arrancado"
    )
    if platform.system() == "Windows":
        medicion.notas.append("en Windows, CPU en reposo y procesos no se miden: quedan vacíos")
    return medicion


def tabla(oraculo: Medicion, piloto: Medicion | None) -> dict[str, Any]:
    filas = [oraculo.como_fila()]
    if piloto is not None:
        filas.append(piloto.como_fila(referencia=oraculo))
    return {
        "filas": filas,
        "notas": sorted(
            {
                nota
                for medicion in [oraculo, *([piloto] if piloto else [])]
                for nota in medicion.notas
            }
        ),
        "plataforma": platform.platform(),
        "reposo_s": _REPOSO_S,
        "latencia_n": _LATENCIA_N,
        "repeticiones": 5,
    }


def resumen_legible(mediciones: dict[str, Any]) -> str:
    """Una tabla de texto para la consola, sin depender de nada externo."""

    filas = mediciones.get("filas") or []
    if not filas:
        return "sin mediciones"
    cabeceras = list(filas[0].keys())
    anchos = [
        max(
            len(str(fila.get(cabecera, "")))
            for fila in filas + [dict.fromkeys(cabeceras, cabecera)]
        )
        for cabecera in cabeceras
    ]
    lineas = ["  ".join(str(c).ljust(ancho) for c, ancho in zip(cabeceras, anchos, strict=True))]
    for fila in filas:
        lineas.append(
            "  ".join(
                str(fila.get(c, "")).ljust(ancho)
                for c, ancho in zip(cabeceras, anchos, strict=True)
            )
        )
    return "\n".join(lineas)


__all__ = ["Medicion", "medir_lado", "resumen_legible", "tabla", "shutil"]
