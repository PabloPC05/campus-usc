"""Mide las sondas de interfaz: compilación en frío, tamaño, memoria y arranque.

Se ejecuta a mano, en la máquina donde se quiere medir. No entra en CI: abre ventanas de verdad
y necesita un escritorio. Cada sonda imprime `listo <ms>` al primer fotograma y se queda en
reposo si se la llama sin argumentos, que es lo que este script mide.

    python3 rust/evaluacion/medir.py --compilar    # borra target/, compila y mide
    python3 rust/evaluacion/medir.py               # mide lo ya compilado
    python3 rust/evaluacion/medir.py --json        # solo el JSON

Qué se mide y por qué:

* **Compilación en frío**: `target/` borrado y `cargo build --release` cronometrado. Es el
  coste de construir desde cero, no un incremental favorable.
* **Binario**: el ejecutable de `--release`, sin empaquetar; el instalador y la firma son otro
  problema y no se miden aquí.
* **RSS en reposo y pico**: mediana de 30 muestras de `ps -o rss=` con la ventana abierta y sin
  tocar nada, más el máximo. Un pico alto sin reposo alto no es lo mismo que una fuga.
* **Arranque**: del `spawn` a la línea `listo`, que la sonda escribe al primer fotograma.
* **Hijos y cierre**: cuántos procesos hijos hay en reposo y si el proceso muere al pedírselo.
"""

from __future__ import annotations

import json
import os
import select
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

AQUI = Path(__file__).resolve().parent

SONDAS: dict[str, str] = {
    "egui": "egui-probe",
    "iced": "iced-probe",
    "slint": "slint-probe",
    "tauri": "tauri-probe",
}

MUESTRAS = 30
PAUSA = 0.05
ESPERA_ARRANQUE = 30.0


def ejecutable(nombre: str) -> Path:
    return AQUI / nombre / "target" / "release" / SONDAS[nombre]


def compilar(nombre: str) -> dict[str, object]:
    directorio = AQUI / nombre
    objetivo = directorio / "target"
    if objetivo.exists():
        shutil.rmtree(objetivo)
    inicio = time.monotonic()
    proceso = subprocess.run(
        ["cargo", "build", "--release"],
        cwd=directorio,
        capture_output=True,
        text=True,
        check=False,
        env={**os.environ, "CARGO_TERM_COLOR": "never"},
    )
    segundos = round(time.monotonic() - inicio, 1)
    if proceso.returncode != 0:
        return {
            "compilacion_s": segundos,
            "error": proceso.stderr.strip().splitlines()[-1:] or ["falló"],
        }
    return {"compilacion_s": segundos}


def _linea_listo(proceso: subprocess.Popen[str]) -> tuple[int | None, float]:
    """Espera el «listo <ms>» de la sonda y devuelve (ms declarados, segundos hasta leerlo)."""

    inicio = time.monotonic()
    assert proceso.stdout is not None
    while time.monotonic() - inicio < ESPERA_ARRANQUE:
        listo, _, _ = select.select([proceso.stdout], [], [], 0.1)
        if not listo:
            continue
        linea = proceso.stdout.readline()
        if not linea:
            break
        partes = linea.split()
        if len(partes) == 2 and partes[0] == "listo" and partes[1].isdigit():
            return int(partes[1]), round(time.monotonic() - inicio, 3)
    return None, round(time.monotonic() - inicio, 3)


def _rss_kb(pid: int) -> int | None:
    salida = subprocess.run(
        ["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True, check=False
    ).stdout.strip()
    return int(salida) if salida.isdigit() else None


def _hijos(pid: int) -> int:
    salida = subprocess.run(
        ["pgrep", "-P", str(pid)], capture_output=True, text=True, check=False
    ).stdout.split()
    return len([linea for linea in salida if linea.strip()])


def medir(nombre: str) -> dict[str, object]:
    binario = ejecutable(nombre)
    if not binario.exists():
        return {"error": "no compilado"}
    resultado: dict[str, object] = {"binario_mb": round(binario.stat().st_size / 1e6, 1)}

    # Arranque: una ventana que se cierra sola al primer fotograma.
    proceso = subprocess.Popen(
        [str(binario), "--listo"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True
    )
    declarado, transcurrido = _linea_listo(proceso)
    resultado["arranque_ms"] = declarado
    resultado["arranque_pared_s"] = transcurrido
    try:
        proceso.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proceso.kill()
        proceso.wait()
    resultado["cierra_al_pedirlo"] = proceso.returncode is not None

    # Reposo: la ventana se queda abierta y se muestrea la memoria.
    proceso = subprocess.Popen(
        [str(binario)], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True
    )
    _linea_listo(proceso)
    muestras: list[int] = []
    for _ in range(MUESTRAS):
        valor = _rss_kb(proceso.pid)
        if valor is not None:
            muestras.append(valor)
        time.sleep(PAUSA)
    resultado["hijos_en_reposo"] = _hijos(proceso.pid)
    resultado["rss_reposo_mb"] = (
        round(sorted(muestras)[len(muestras) // 2] / 1024, 1) if muestras else None
    )
    resultado["rss_pico_mb"] = round(max(muestras) / 1024, 1) if muestras else None

    # Cierre: SIGTERM y cuánto tarda en morir. Una ventana que deja el proceso vivo es un
    # cierre que el usuario no pidió.
    proceso.send_signal(signal.SIGTERM)
    inicio = time.monotonic()
    try:
        proceso.wait(timeout=5)
        resultado["cierre_s"] = round(time.monotonic() - inicio, 3)
    except subprocess.TimeoutExpired:
        proceso.kill()
        proceso.wait()
        resultado["cierre_s"] = None
    resultado["hijos_despues_de_cerrar"] = _hijos(proceso.pid)
    return resultado


PRODUCTO = AQUI.parent / "target" / "release" / "campus-usc-ui"


def medir_producto() -> dict[str, object]:
    """Mide el binario del producto: tamaño, arranque sin ventana y con ventana.

    `--resumen` no abre nada: sirve para medir el arranque del proceso y del modelo sin GPU.
    Después se abre la ventana de verdad durante dos segundos para muestrear la memoria y
    comprobar que se cierra cuando se le pide, sin dejar hijos.
    """

    if not PRODUCTO.exists():
        return {"error": "no compilado (cargo build --release -p campus-ui-desktop)"}
    resultado: dict[str, object] = {"binario_mb": round(PRODUCTO.stat().st_size / 1e6, 1)}

    inicio = time.monotonic()
    resumen = subprocess.run(
        [str(PRODUCTO), "--resumen"], capture_output=True, text=True, check=False
    )
    resultado["resumen_s"] = round(time.monotonic() - inicio, 3)
    resultado["resumen_lineas"] = len(resumen.stdout.strip().splitlines())
    resultado["resumen_codigo"] = resumen.returncode

    proceso = subprocess.Popen(
        [str(PRODUCTO), "--demostracion"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    muestras: list[int] = []
    for _ in range(30):
        valor = _rss_kb(proceso.pid)
        if valor is not None:
            muestras.append(valor)
        time.sleep(PAUSA)
    resultado["hijos_en_reposo"] = _hijos(proceso.pid)
    resultado["rss_reposo_mb"] = (
        round(sorted(muestras)[len(muestras) // 2] / 1024, 1) if muestras else None
    )
    resultado["rss_pico_mb"] = round(max(muestras) / 1024, 1) if muestras else None
    proceso.send_signal(signal.SIGTERM)
    inicio = time.monotonic()
    try:
        proceso.wait(timeout=5)
        resultado["cierre_s"] = round(time.monotonic() - inicio, 3)
    except subprocess.TimeoutExpired:
        proceso.kill()
        proceso.wait()
        resultado["cierre_s"] = None
    resultado["hijos_despues_de_cerrar"] = _hijos(proceso.pid)
    return resultado


def tabla(mediciones: dict[str, dict[str, object]]) -> str:
    cabecera = (
        "| Sonda | Compilación en frío | Binario | RSS en reposo | RSS pico | "
        "Arranque al primer fotograma | Hijos en reposo |"
    )
    lineas = [
        cabecera,
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    for nombre, datos in mediciones.items():
        if "error" in datos:
            lineas.append(f"| {nombre} | — | — | — | — | — | — |")
            continue
        compilacion = datos.get("compilacion_s")
        lineas.append(
            "| {nombre} | {compilacion} | {binario} MB | {reposo} MB | {pico} MB | "
            "{arranque} ms | {hijos} |".format(
                nombre=nombre,
                compilacion=f"{compilacion} s" if compilacion is not None else "—",
                binario=datos.get("binario_mb", "—"),
                reposo=datos.get("rss_reposo_mb", "—"),
                pico=datos.get("rss_pico_mb", "—"),
                arranque=datos.get("arranque_ms", "—"),
                hijos=datos.get("hijos_en_reposo", "—"),
            )
        )
    return "\n".join(lineas)


def main() -> int:
    compilar_todo = "--compilar" in sys.argv
    solo_json = "--json" in sys.argv
    mediciones: dict[str, dict[str, object]] = {}
    for nombre in SONDAS:
        datos: dict[str, object] = {}
        if compilar_todo:
            datos.update(compilar(nombre))
            if "error" in datos:
                mediciones[nombre] = datos
                continue
        try:
            datos.update(medir(nombre))
        except Exception as error:  # noqa: BLE001 - una sonda rota no invalida las demás
            datos["error"] = f"{type(error).__name__}: {error}"
        mediciones[nombre] = datos
        print(f"{nombre}: {json.dumps(datos, sort_keys=True)}", file=sys.stderr)

    if "--producto" in sys.argv:
        producto = medir_producto()
        mediciones["producto"] = producto
        print(f"producto: {json.dumps(producto, sort_keys=True)}", file=sys.stderr)

    destino = AQUI / "mediciones.json"
    destino.write_text(json.dumps(mediciones, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    if not solo_json:
        print(tabla(mediciones))
    print(json.dumps(mediciones, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
