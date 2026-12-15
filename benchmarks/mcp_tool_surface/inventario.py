#!/usr/bin/env python3
"""Inventario congelado de la superficie MCP: cien herramientas y las seis que añadió #18.

Esto no mide acierto de ningún modelo, no llama a ninguna API y no cambia la superficie: lee el
manifiesto del servidor que hay en este árbol y comprueba que sigue siendo el inventario que se
congeló al cerrar la tanda local.

- **Cien herramientas, ni una más.** El número está repetido en seis sitios (`TOOL_INVENTORY` y
  cinco pruebas de contrato); este script lo comprueba contra el servidor vivo para que añadir una
  herramienta sin querer falle aquí y no dentro de otra suite.
- **Las seis de #18 conservan nombre, anotaciones y propiedades.** `nuevas_18.json` guarda la
  proyección que se tomó del manifiesto de `c5ab8f2` cuando esas herramientas no estaban todavía
  en `integration/campus-feature-batch`; hoy están en esta rama, así que el fichero pasa a ser el
  registro con el que se compara lo que el servidor publica.
- **Los bytes de `tools/list` se miden, no se estiman.** El tamaño del contrato es lo que paga
  cada cliente al conectarse; se imprime para poder compararlo entre commits.

Sale con 1 si algo se movió. Nunca escribe en el repositorio.

    python3 benchmarks/mcp_tool_surface/inventario.py
    python3 benchmarks/mcp_tool_surface/inventario.py --json
"""

from __future__ import annotations

import argparse
import asyncio
import json
import sys
from pathlib import Path
from typing import Any

AQUI = Path(__file__).resolve().parent
REGISTRO = AQUI / "nuevas_18.json"
CONGELADO = 100
ANOTACIONES = ("readOnlyHint", "destructiveHint", "idempotentHint", "openWorldHint")


def _manifiesto() -> dict[str, Any]:
    from mcp_usc.manifest import build_manifest

    return asyncio.run(build_manifest())


def _anotaciones(herramienta: dict[str, Any]) -> dict[str, Any]:
    return {nombre: herramienta["annotations"].get(nombre) for nombre in ANOTACIONES}


def _propiedades(herramienta: dict[str, Any]) -> list[str]:
    esquema = herramienta.get("inputSchema") or {}
    return sorted(esquema.get("properties") or {})


def _bytes_del_contrato(herramientas: list[dict[str, Any]]) -> int:
    """Lo que ocupa `tools/list`, con la misma serialización que usa el manifiesto."""

    texto = json.dumps(herramientas, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return len(texto.encode("utf-8"))


def _registro() -> dict[str, Any]:
    return json.loads(REGISTRO.read_text(encoding="utf-8"))


def comprobar(manifiesto: dict[str, Any], registro: dict[str, Any]) -> list[str]:
    """Las diferencias con el inventario congelado; lista vacía quiere decir «igual»."""

    fallos: list[str] = []
    vivas = {herramienta["name"]: herramienta for herramienta in manifiesto["tools"]}
    if len(vivas) != CONGELADO:
        fallos.append(f"el servidor publica {len(vivas)} herramientas, no {CONGELADO}")

    from campus_usc_core.project_info import CAPABILITY_TOOL_GROUPS, TOOL_INVENTORY

    if TOOL_INVENTORY["total"] != len(vivas):
        fallos.append(
            f"TOOL_INVENTORY dice {TOOL_INVENTORY['total']} y el servidor publica {len(vivas)}"
        )
    documentadas = {nombre for grupo in CAPABILITY_TOOL_GROUPS.values() for nombre in grupo}
    if documentadas != set(vivas):
        sobran = sorted(documentadas - set(vivas))
        faltan = sorted(set(vivas) - documentadas)
        fallos.append(
            "el inventario documentado y el servidor no coinciden: "
            f"sobran {sobran}, faltan {faltan}"
        )

    for esperada in registro["herramientas"]:
        nombre = esperada["name"]
        viva = vivas.get(nombre)
        if viva is None:
            fallos.append(f"falta la herramienta {nombre} del registro de #18")
            continue
        if _anotaciones(viva) != _anotaciones(esperada):
            fallos.append(
                f"{nombre}: anotaciones {_anotaciones(viva)} y el registro dice "
                f"{_anotaciones(esperada)}"
            )
        propiedades, esperadas = _propiedades(viva), _propiedades(esperada)
        if propiedades != esperadas:
            fallos.append(f"{nombre}: propiedades {propiedades} frente a {esperadas}")
    return fallos


def _tabla(manifiesto: dict[str, Any], registro: dict[str, Any]) -> str:
    vivas = {herramienta["name"]: herramienta for herramienta in manifiesto["tools"]}
    lineas = [
        f"herramientas: {len(vivas)}  ·  recursos: {manifiesto['counts']['resources']}"
        f"  ·  prompts: {manifiesto['counts']['prompts']}"
        f"  ·  contrato: {manifiesto['contract_sha256'][:16]}",
        f"bytes de tools/list: {_bytes_del_contrato(manifiesto['tools'])}",
        "",
        "las seis de #18:",
    ]
    for esperada in registro["herramientas"]:
        nombre = esperada["name"]
        anotaciones = _anotaciones(vivas[nombre]) if nombre in vivas else {}
        lee = "sí" if anotaciones.get("readOnlyHint") else "no"
        destruye = "sí" if anotaciones.get("destructiveHint") else "no"
        lineas.append(
            f"  {nombre:34} propiedades={len(_propiedades(vivas[nombre])):2}"
            f"  solo_lectura={lee:3}  destructiva={destruye}"
        )
    por_anotacion: dict[str, int] = {}
    for herramienta in manifiesto["tools"]:
        lee = herramienta["annotations"].get("readOnlyHint")
        clave = "solo_lectura" if lee else "con_efecto"
        por_anotacion[clave] = por_anotacion.get(clave, 0) + 1
    resumen = "  ·  ".join(f"{k}={v}" for k, v in sorted(por_anotacion.items()))
    lineas += ["", f"por anotación: {resumen}"]
    return "\n".join(lineas)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Inventario congelado de la superficie MCP")
    parser.add_argument("--json", action="store_true", help="el inventario como JSON")
    args = parser.parse_args(argv)

    manifiesto = _manifiesto()
    registro = _registro()
    fallos = comprobar(manifiesto, registro)

    if args.json:
        print(
            json.dumps(
                {
                    "congelado": CONGELADO,
                    "herramientas": len(manifiesto["tools"]),
                    "bytes_tools_list": _bytes_del_contrato(manifiesto["tools"]),
                    "contract_sha256": manifiesto["contract_sha256"],
                    "nuevas_18": [h["name"] for h in registro["herramientas"]],
                    "fallos": fallos,
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    else:
        print(_tabla(manifiesto, registro))
        print()
        if fallos:
            for fallo in fallos:
                print(f"  FALLO  {fallo}")
        else:
            print(f"  Bien: el inventario sigue en {CONGELADO} y las seis de #18 encajan.")
    return 1 if fallos else 0


if __name__ == "__main__":
    sys.exit(main())
