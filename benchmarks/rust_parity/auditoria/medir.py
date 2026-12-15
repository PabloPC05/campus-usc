"""Mediciones con el mismo perfil en los dos lados, y la carga completa aparte.

Dos reglas, porque sin ellas el número no significa nada:

* **Mismo perfil.** El oráculo, con cien herramientas y un intérprete de Python, no se
  compara con un binario de cuatro herramientas midiendo cosas distintas. Aquí los dos
  arrancan igual, reciben las mismas cuatro llamadas con los mismos argumentos y se miden
  con el mismo reloj y el mismo `ps`.
* **Carga completa aparte.** El arranque en frío y el camino caliente son dos preguntas
  distintas. Se mide una sesión de veinte llamadas por separado —tiempo total, RSS pico— y
  no se mezcla con la mediana por llamada.

Lo que **no** se mide: el coste de instalación. Un `pip install` del oráculo y un binario
suelto no son comparables sin decidir antes qué se cuenta como instalación, y ese número
está en #42, no aquí.
"""

from __future__ import annotations

import shutil
import statistics
import subprocess
import threading
import time
from pathlib import Path
from typing import Any

from arnes import proceso

from . import adaptador
from . import campus as campus_mod

#: Las cuatro herramientas del piloto y una llamada representativa de cada una.
PERFIL = (
    ("list_courses", {}),
    ("get_my_grades", {}),
    ("get_my_grades", {"course_id": 201}),
    ("list_pending_work", {"days": 30}),
    ("simulate_grade", {"parts": [{"grade": 7.5, "weight": 40}, {"grade": 5, "weight": 60}]}),
)

TOKEN = {"USC_MOODLE_TOKEN": "fixture-token-piloto-0001"}

#: El reposo que define #43 antes de leer RSS: por debajo, se mide el arranque.
REPOSO_S = 3.0


def _rss_kb(pid: int) -> int | None:
    """RSS del proceso, con `ps` donde exista. En otros sistemas, no se inventa."""

    if shutil.which("ps") is None:
        return None
    completado = subprocess.run(  # noqa: S603 - `ps` del sistema, sin argumentos del usuario
        ["ps", "-o", "rss=", "-p", str(pid)],
        capture_output=True,
        text=True,
        check=False,
        timeout=10,
    )
    try:
        return int(completado.stdout.strip() or 0) or None
    except ValueError:
        return None


def _hijos(pid: int) -> int:
    if shutil.which("ps") is None:
        return 0
    completado = subprocess.run(  # noqa: S603
        ["ps", "-o", "ppid=", "-ax"],
        capture_output=True,
        text=True,
        check=False,
        timeout=10,
    )
    return sum(1 for linea in completado.stdout.splitlines() if linea.strip() == str(pid))


def _mediana(valores: list[float]) -> float:
    return round(statistics.median(valores), 2) if valores else 0.0


def _percentil(valores: list[float], fraccion: float) -> float:
    if not valores:
        return 0.0
    ordenados = sorted(valores)
    return round(ordenados[max(0, int(len(ordenados) * fraccion) - 1)], 2)


def _medir_lista(servidor: Any) -> float:
    """Latencia de un `tools/list`, en milisegundos."""

    inicio = time.perf_counter()
    servidor.listar_herramientas()
    return (time.perf_counter() - inicio) * 1000.0


def medir_lado(
    *,
    nombre: str,
    abrir: Any,
    raiz_fixtures: Path,
    repeticiones: int = 5,
    tamano: int | None = None,
) -> dict[str, Any]:
    """Arranque, memoria y latencia con el mismo perfil; y la carga completa aparte."""

    arranques: list[float] = []
    reposos: list[int | None] = []
    tras_saludo: list[int | None] = []
    latencias_lista: list[float] = []
    latencias: list[float] = []
    hijos: list[int] = []
    for _ in range(repeticiones):
        caja = proceso.caja_temporal()
        sintetico = campus_mod.CampusSintetico(raiz_fixtures).arrancar()
        inicio = time.perf_counter()
        servidor = abrir(caja, TOKEN, sintetico.puerto)
        servidor.inicializar()
        arranques.append((time.perf_counter() - inicio) * 1000.0)
        pid = servidor.proceso.pid if servidor.proceso is not None else 0
        tras_saludo.append(_rss_kb(pid) if pid else None)
        hijos.append(_hijos(pid) if pid else 0)
        # Reposo de verdad: por debajo de tres segundos se mide el arranque. Es la misma
        # definición que publica #43, para que el número se pueda comparar con el suyo.
        time.sleep(REPOSO_S)
        reposos.append(_rss_kb(pid) if pid else None)
        # La latencia de `tools/list` es la métrica que publica #43: puro cálculo, sin red.
        for _ in range(30):
            latencias_lista.append(
                servidor.listar_herramientas().__len__() * 0.0 + _medir_lista(servidor)
            )
        for herramienta, argumentos in PERFIL:
            sintetico.limpiar()
            medida = servidor.llamar(herramienta, argumentos).milisegundos
            latencias.append(medida)
        servidor.matar()
        sintetico.detener()
        caja.limpiar()

    return {
        "lado": nombre,
        "arranque_ms": _mediana(arranques),
        "rss_tras_saludo_kb": _mediana([valor for valor in tras_saludo if valor]),
        "latencia_lista_mediana_ms": _mediana(latencias_lista),
        "latencia_lista_p95_ms": _percentil(latencias_lista, 0.95),
        "arranques_ms": [round(valor, 2) for valor in arranques],
        "rss_reposo_kb": _mediana([valor for valor in reposos if valor]),
        "rss_muestras_kb": reposos,
        "latencia_mediana_ms": _mediana(latencias),
        "latencia_p95_ms": _percentil(latencias, 0.95),
        "llamadas_medidas": len(latencias),
        "hijos_en_reposo": max(hijos) if hijos else 0,
        "bytes_binario": tamano,
        "carga_completa": _carga_completa(
            abrir=abrir, raiz_fixtures=raiz_fixtures, rondas=4, repeticiones=repeticiones
        ),
    }


def _carga_completa(
    *, abrir: Any, raiz_fixtures: Path, rondas: int, repeticiones: int
) -> dict[str, Any]:
    """Una sesión de veinte llamadas: tiempo total y RSS pico, medidos aparte."""

    caja = proceso.caja_temporal()
    sintetico = campus_mod.CampusSintetico(raiz_fixtures).arrancar()
    pico = {"kb": 0}
    parar = threading.Event()

    def muestrear(pid: int) -> None:
        while not parar.is_set():
            valor = _rss_kb(pid)
            if valor:
                pico["kb"] = max(pico["kb"], valor)
            parar.wait(0.02)

    servidor = None
    try:
        servidor = abrir(caja, TOKEN, sintetico.puerto)
        servidor.inicializar()
        pid = servidor.proceso.pid if servidor.proceso is not None else 0
        hilo = threading.Thread(target=muestrear, args=(pid,), daemon=True)
        hilo.start()
        inicio = time.perf_counter()
        llamadas = 0
        for _ in range(rondas):
            for herramienta, argumentos in PERFIL:
                sintetico.limpiar()
                servidor.llamar(herramienta, argumentos)
                llamadas += 1
        total = (time.perf_counter() - inicio) * 1000.0
        parar.set()
        hilo.join(timeout=2)
        return {
            "llamadas": llamadas,
            "total_ms": round(total, 2),
            "por_llamada_ms": round(total / llamadas, 2) if llamadas else 0.0,
            "rss_pico_kb": pico["kb"] or None,
        }
    finally:
        parar.set()
        if servidor is not None:
            servidor.matar()
        sintetico.detener()
        caja.limpiar()


def ejecutar_mediciones(raiz_repo: Path, repeticiones: int = 5) -> dict[str, Any]:
    """Los dos lados, el mismo perfil, y el tamaño instalado como nota aparte."""

    binario = adaptador.Binario.descubrir(raiz_repo)
    raiz_fixtures = raiz_repo / "rust" / "fixtures" / "synthetic"
    from arnes import oraculo as oraculo_mod

    def abrir_oraculo(caja: proceso.Caja, extra: dict[str, str] | None, puerto: int | None):
        return oraculo_mod.Oraculo(raiz_repo=raiz_repo, puerto_sintetico=puerto).abrir(
            caja, extra=extra
        )

    oraculo = medir_lado(
        nombre="oráculo Python (#34)",
        abrir=abrir_oraculo,
        raiz_fixtures=raiz_fixtures,
        repeticiones=repeticiones,
    )
    piloto = None
    if binario.disponible:

        def abrir_piloto(caja: proceso.Caja, extra: dict[str, str] | None, puerto: int | None):
            return binario.abrir(caja, extra, puerto)

        piloto = medir_lado(
            nombre="piloto Rust (#43)",
            abrir=abrir_piloto,
            raiz_fixtures=raiz_fixtures,
            repeticiones=repeticiones,
            tamano=binario.identidad().get("bytes"),
        )
    return {
        "esquema": 1,
        "perfil": {
            "herramientas": [nombre for nombre, _ in PERFIL],
            "llamadas_por_repeticion": len(PERFIL),
            "repeticiones": repeticiones,
            "nota": "mismo perfil, mismo Campus sintético, mismo reloj y mismo `ps`",
        },
        "piloto": binario.identidad(),
        "oraculo": oraculo,
        "piloto_medido": piloto,
        "notas": [
            "el tamaño instalado del oráculo (intérprete + ruedas) no es comparable con un "
            "binario suelto; ese número vive en #42 y no se mezcla aquí",
            "RSS con `ps`: en un sistema sin `ps` queda vacío en vez de estimarse",
        ],
    }


def resumen_legible(documento: dict[str, Any]) -> str:
    filas = [documento["oraculo"]]
    if documento.get("piloto_medido"):
        filas.append(documento["piloto_medido"])

    def _mb(valor: float | None) -> str:
        # Sin `ps` no hay memoria que citar: «—» no es 0,0 MB, y confundirlos sería peor.
        return f"{valor / 1024:6.1f} MB" if valor else f"{'—':>6s}"

    cabecera = (
        f"{'lado':24s} {'arranque':>9s} {'RSS':>9s} {'lista':>8s} "
        f"{'herram.':>8s} {'20 llam.':>9s} {'pico':>9s}"
    )
    lineas = [cabecera]
    for fila in filas:
        carga = fila["carga_completa"]
        lineas.append(
            f"{fila['lado']:24s} "
            f"{fila['arranque_ms']:>7.0f} ms "
            f"{_mb(fila['rss_reposo_kb']):>9s} "
            f"{fila['latencia_lista_mediana_ms']:>6.2f} ms "
            f"{fila['latencia_mediana_ms']:>6.2f} ms "
            f"{carga['total_ms']:>7.0f} ms "
            f"{_mb(carga['rss_pico_kb']):>9s}"
        )
    return "\n".join(lineas)


__all__ = ["PERFIL", "ejecutar_mediciones", "medir_lado", "resumen_legible"]
