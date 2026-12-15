#!/usr/bin/env python3
"""El informe de `benchmarks/mcp_proceso.py`, en el resumen de un trabajo de CI.

Existe para que el número quede delante de quien revisa, y para que se vea lo que **no**
se pudo medir. Un resumen que sólo enseña las cifras buenas es propaganda: si PSS no está
disponible en ese sistema, si la máquina estaba cargada o si el servidor dejó procesos
detrás, aquí se dice.

Uso:

    python ci/resumen_recursos.py recursos/recursos-linux-x64.json
    python ci/resumen_recursos.py informe.json --salida resumen.md
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path


def _resumen(datos: dict[str, object]) -> str:
    maquina = datos.get("maquina") or {}
    metricas = datos.get("metricas") or {}
    entorno = datos.get("entorno") or {}
    arranque = datos.get("arranque") or {}
    reposo = datos.get("reposo") or {}
    consultas = ((datos.get("consultas") or {}).get("fases")) or {}
    descarga = datos.get("descarga") or {}
    auth = datos.get("auth_revocado") or {}
    cancelacion = datos.get("cancelacion") or {}
    cierre = datos.get("cierre") or {}
    dos = datos.get("dos_clientes") or {}
    superficie = datos.get("superficie") or {}

    lineas = [
        f"### {datos.get('etiqueta') or 'informe'} · {maquina.get('sistema')} "
        f"{maquina.get('arquitectura')} · Python {maquina.get('python')}",
        "",
    ]
    if maquina.get("modelo"):
        lineas.append(f"Máquina: {maquina.get('modelo')}, {maquina.get('memoria_gb')} GB.")
        lineas.append("")

    lineas += [
        "| medida | valor |",
        "| --- | --- |",
        f"| arranque hasta `initialize` | {arranque.get('initialize_ms')} ms |",
        f"| arranque hasta `tools/list` | {arranque.get('tools_list_ms')} ms |",
        f"| herramientas expuestas | {arranque.get('herramientas')} |",
        f"| protocolo negociado | {arranque.get('protocolo')} |",
        f"| memoria en reposo | {reposo.get('rss_mediana_mb')} MB ({metricas.get('memoria')}) |",
        f"| memoria en reposo, máximo | {reposo.get('rss_max_mb')} MB |",
        f"| PSS | {reposo.get('pss_mediana_mb') or 'no disponible en este sistema'} |",
        f"| CPU en reposo | {reposo.get('cpu_pct')} % de un núcleo |",
        f"| cambios de contexto en reposo | {reposo.get('cambios_contexto') or 'no disponibles'} |",
        f"| procesos del árbol | {len(arranque.get('procesos') or [])} |",
        f"| procesos huérfanos al cerrar | {len(cierre.get('procesos_huerfanos') or [])} |",
        f"| código de salida | {cierre.get('codigo')} |",
        f"| pico con descarga | {descarga.get('pico_mb')} MB |",
        f"| pico del proceso | {cierre.get('pico_rss_mb') or 'no disponible'} MB |",
        f"| dos clientes | {dos.get('rss_total_mb') or 'no medido'} MB |",
        "",
    ]

    if consultas:
        lineas += [
            "| consulta | p50 | p95 |",
            "| --- | --- | --- |",
        ]
        for nombre, valores in consultas.items():
            lineas.append(
                f"| `{nombre}` | {valores.get('p50_ms')} ms | {valores.get('p95_ms')} ms |"
            )
        lineas.append("")

    if auth:
        lineas.append(
            f"Token revocado: {auth.get('ms')} ms, error esperado {auth.get('es_error')}."
        )
    if cancelacion:
        lineas.append(
            f"Cancelación: {cancelacion.get('ms_hasta_cancelar')} ms, sigue contestando "
            f"{cancelacion.get('sigue_contestando')}."
        )
    if auth or cancelacion:
        lineas.append("")

    if superficie:
        lineas += [
            f"Superficie: nivel {superficie.get('nivel')}, "
            f"{superficie.get('expuestas')} expuestas, "
            f"{len(superficie.get('ejercitadas') or [])} ejercitadas.",
            "",
        ]

    no_aplicables = cierre.get("verificaciones_no_aplicables") or []
    if no_aplicables:
        lineas.append("**No comprobado en este sistema:**")
        lineas += [f"- {punto}" for punto in no_aplicables]
        lineas.append("")

    if entorno.get("fiable") is False:
        carga = entorno.get("carga_media") or []
        lineas += [
            f"**Máquina cargada** (carga media {carga[0] if carga else '?'}): la memoria "
            "en reposo y las latencias son una cota floja, no una medida limpia.",
            "",
        ]

    fallos = datos.get("fallos") or []
    if fallos:
        lineas.append("**Fuera de límite:**")
        lineas += [f"- {fallo}" for fallo in fallos]
    else:
        lineas.append("Dentro de los límites de este banco para su plataforma.")
    return "\n".join(lineas) + "\n"


def main(argv: list[str] | None = None) -> int:
    argumentos = sys.argv[1:] if argv is None else argv
    if not argumentos:
        print(__doc__, file=sys.stderr)
        return 2
    origen = Path(argumentos[0])
    if not origen.exists():
        texto = f"Sin informe en {origen}: el banco no llegó a ejecutarse.\n"
        destino = next(
            (
                argumentos[index + 1]
                for index, valor in enumerate(argumentos)
                if valor == "--salida"
            ),
            None,
        )
        if destino:
            Path(destino).write_text(texto, encoding="utf-8")
        else:
            print(texto, file=sys.stderr)
        return 1

    datos = json.loads(origen.read_text(encoding="utf-8"))
    texto = _resumen(datos)
    if "--salida" in argumentos:
        Path(argumentos[argumentos.index("--salida") + 1]).write_text(texto, encoding="utf-8")
    elif os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as resumen:
            resumen.write(texto)
    else:
        print(texto)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
