"""El informe: el mismo resultado en JSON, en markdown y en una línea de consola.

Regla editorial: el veredicto y lo que **no** se midió van juntos. Un informe que dice
«100 % de paridad» en la primera línea y esconde veinte herramientas sin tocar en la
última no sirve para decidir nada, y este arnés existe para decidir.
"""

from __future__ import annotations

import json
import platform
import sys
from datetime import UTC, datetime
from pathlib import Path
from typing import Any


def ahora() -> str:
    return datetime.now(UTC).replace(microsecond=0).isoformat()


def entorno_actual() -> dict[str, Any]:
    return {
        "plataforma": platform.platform(),
        "maquina": platform.machine(),
        "python": sys.version.split()[0],
        "procesadores": _cpus(),
    }


def _cpus() -> int | None:
    import os

    return os.cpu_count()


def construir(
    *,
    oraculo: dict[str, Any],
    piloto: dict[str, Any],
    contrato: dict[str, Any],
    veredictos: list[dict[str, Any]],
    cobertura: dict[str, Any],
    global_: dict[str, Any],
    mediciones: dict[str, Any] | None = None,
    duracion_s: float | None = None,
) -> dict[str, Any]:
    return {
        "esquema": 1,
        "generado": ahora(),
        "entorno": entorno_actual(),
        "oraculo": oraculo,
        "piloto": piloto,
        "contrato": contrato,
        "casos": veredictos,
        "cobertura": cobertura,
        "global": global_,
        "mediciones": mediciones,
        "duracion_s": round(duracion_s, 1) if duracion_s is not None else None,
    }


def guardar(informe: dict[str, Any], carpeta: Path) -> tuple[Path, Path]:
    carpeta.mkdir(parents=True, exist_ok=True)
    marca = informe["generado"].replace(":", "").replace("-", "")
    ruta_json = carpeta / f"informe-{marca}.json"
    ruta_md = carpeta / f"informe-{marca}.md"
    texto_json = json.dumps(informe, ensure_ascii=False, indent=2) + "\n"
    ruta_json.write_text(texto_json, encoding="utf-8")
    ruta_md.write_text(markdown(informe), encoding="utf-8")
    (carpeta / "ultimo.json").write_text(texto_json, encoding="utf-8")
    (carpeta / "ultimo.md").write_text(markdown(informe), encoding="utf-8")
    return ruta_json, ruta_md


def _titulo_estado(veredicto: str) -> str:
    return {
        "igual": "Igual",
        "parcial": "Parcial (hay lados sin medir)",
        "no_medido": "No medido",
        "diferencias": "Con diferencias graves",
    }.get(veredicto, veredicto)


def markdown(informe: dict[str, Any]) -> str:
    global_ = informe["global"]
    contrato = informe["contrato"]
    cobertura = informe["cobertura"]
    pilot = informe["piloto"]
    lineas: list[str] = [
        "# Informe del arnés de paridad Rust",
        "",
        f"Generado: {informe['generado']}  ·  máquina: {informe['entorno']['plataforma']}",
        "",
        "## Veredicto",
        "",
        f"- **{_titulo_estado(global_['veredicto'])}**.",
        f"- Diferencias graves: {global_['diferencias_graves']}.",
        f"- Contrato: {contrato['estado']} "
        f"({len(contrato['diferencias'])} diferencias, "
        f"{contrato.get('graves', 0)} graves).",
        "- Piloto: "
        + ("medido" if pilot.get("disponible") else f"no disponible — {pilot.get('motivo', '')}"),
        "",
    ]
    contrato_piloto = contrato.get("piloto")
    if contrato_piloto:
        lineas += [
            f"- Contrato publicado por el piloto: {contrato_piloto['estado']} "
            f"({len(contrato_piloto['diferencias'])} diferencias, "
            f"{contrato_piloto['graves']} graves).",
            f"  - Publica {contrato_piloto['publicado']['herramientas']} herramientas, "
            f"{contrato_piloto['publicado']['recursos']} recursos y "
            f"{contrato_piloto['publicado']['prompts']} prompts.",
            "",
        ]
    if not pilot.get("disponible"):
        lineas += [
            "> Sin binario del piloto no hay paridad que declarar. Este informe sólo prueba",
            "> que el oráculo responde y que el contrato está congelado: es la mitad del arnés.",
            "",
        ]
    lineas += [
        "## Cobertura",
        "",
        f"- Herramientas en el inventario: {cobertura['herramientas_totales']}.",
        f"- Con resultado comparado: {cobertura['con_resultado']}.",
        f"- Sólo con errores y límites: {cobertura['solo_errores_y_limites']}.",
        f"- Sin tocar: {cobertura['sin_tocar']}.",
        "",
    ]
    if cobertura["sin_tocar_lista"]:
        lineas += [
            "Herramientas sin ningún caso (no se afirma nada sobre ellas):",
            "",
        ]
        lineas += [f"- `{nombre}`" for nombre in cobertura["sin_tocar_lista"]]
        lineas.append("")
    if cobertura["con_resultado_lista"]:
        lineas += ["Con resultado comparado:", ""]
        lineas += [f"- `{nombre}`" for nombre in cobertura["con_resultado_lista"]]
        lineas.append("")
    lineas += ["## Casos con algo que mirar", ""]
    interesantes = [
        caso
        for caso in informe["casos"]
        if caso["estado"] in {"con_diferencias", "expectativa_incumplida", "vacio_en_oraculo"}
    ]
    if not interesantes:
        lineas.append("Ninguno: todos los casos medidos coinciden o no se pudieron medir.")
        lineas.append("")
    for caso in interesantes:
        lineas.append(f"### `{caso['caso']}` — {caso['estado']}")
        lineas.append("")
        for diferencia in caso.get("diferencias") or []:
            lineas.append(
                f"- ({diferencia.get('severidad')}) `{diferencia.get('ruta')}`: "
                f"{_recorte(diferencia)}"
            )
        lineas.append("")
    lineas += ["## Estados", "", "| estado | casos |", "|---|---|"]
    for estado, cuenta in sorted(global_["estados"].items()):
        lineas.append(f"| {estado} | {cuenta} |")
    lineas.append("")
    if informe.get("mediciones"):
        lineas += _tabla_mediciones(informe["mediciones"])
    lineas += [
        "## Cómo se ejecutó",
        "",
        f"- Oráculo: `{' '.join(informe['oraculo'].get('comando') or [])}`",
        f"  - commit `{informe['oraculo'].get('revision', {}).get('commit', '')}`"
        f" ({informe['oraculo'].get('revision', {}).get('rama', '')})",
        "  - transporte: stdio JSON-RPC"
        + (
            " con redirección al Moodle sintético"
            if informe["oraculo"].get("transporte_redirigido")
            else ""
        ),
        f"- Piloto: {informe['piloto'].get('ruta') or informe['piloto'].get('motivo', '')}",
        f"- Duración: {informe.get('duracion_s')} s",
        "",
    ]
    return "\n".join(lineas)


def _recorte(diferencia: dict[str, Any], limite: int = 220) -> str:
    partes = []
    for clave in ("esperado", "obtenido", "detalle"):
        if clave in diferencia:
            texto = json.dumps(diferencia[clave], ensure_ascii=False)
            partes.append(f"{clave}={texto[:limite]}")
    return " ".join(partes) or diferencia.get("tipo", "")


def _tabla_mediciones(mediciones: dict[str, Any]) -> list[str]:
    filas = mediciones.get("filas") or []
    if not filas:
        return ["## Mediciones", "", "Sin filas: no se midió ningún lado.", ""]
    cabecera = list(filas[0].keys())
    lineas = ["## Mediciones", ""]
    lineas.append("| " + " | ".join(cabecera) + " |")
    lineas.append("|" + "---|" * len(cabecera))
    for fila in filas:
        lineas.append("| " + " | ".join(str(valor) for valor in fila.values()) + " |")
    lineas.append("")
    if mediciones.get("notas"):
        lineas += [str(nota) for nota in mediciones["notas"]]
        lineas.append("")
    return lineas


def _estados(estados: dict[str, int]) -> str:
    partes = [f"{estado}={cuenta}" for estado, cuenta in sorted(estados.items())]
    return ", ".join(partes)


def consola(informe: dict[str, Any]) -> str:
    global_ = informe["global"]
    contrato = informe["contrato"]
    cobertura = informe["cobertura"]
    pilot = informe["piloto"]
    lineas = [
        f"veredicto: {global_['veredicto']}"
        f"  ·  diferencias graves: {global_['diferencias_graves']}",
        f"contrato: {contrato['estado']}  ·  herramientas: {cobertura['herramientas_totales']}"
        f"  ·  con resultado: {cobertura['con_resultado']}"
        f"  ·  sin tocar: {cobertura['sin_tocar']}",
        "piloto: "
        + ("medido" if pilot.get("disponible") else f"no disponible ({pilot.get('motivo', '')})"),
        f"estados: {_estados(global_['estados'])}",
    ]
    publicado = contrato.get("piloto")
    if publicado:
        lineas.insert(
            2,
            f"contrato del piloto: {publicado['estado']}  ·  publica "
            f"{publicado['publicado']['herramientas']} herramientas"
            f"  ·  graves: {publicado['graves']}",
        )
    for caso in informe["casos"]:
        if caso["estado"] in {"con_diferencias", "expectativa_incumplida", "vacio_en_oraculo"}:
            primera = (caso.get("diferencias") or [{}])[0]
            lineas.append(
                f"  {caso['estado']}: {caso['caso']} -> {primera.get('ruta')} "
                f"{_recorte(primera, 120)}"
            )
    return "\n".join(lineas)
