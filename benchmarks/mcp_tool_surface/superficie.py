#!/usr/bin/env python3
"""La superficie del MCP, inventariada desde el propio servidor y no a mano.

Nueve herramientas de lectura y veinticuatro escrituras no se cuentan mirando el fichero: se
preguntan. Este módulo llama a `build_manifest()`, que es lo que ya usa el servidor para
publicar su contrato, y de ahí saca nombre, esquema, anotaciones y efecto de cada herramienta.
La ventaja no es ahorrar teclas: es que el inventario no puede mentir por olvido, y la
comprobación de paridad falla sola el día que alguien añada una herramienta sin decidir en qué
módulo vive.

El efecto no se adivina por el nombre (`preview_*`) sino por las anotaciones, que es lo que un
cliente lee de verdad. Hay cuatro combinaciones en este servidor y las cuatro significan algo
distinto:

    lectura            readOnly, idempotente      no cambia nada, repetirla da lo mismo
    vista_previa       readOnly, no idempotente   no cambia nada, pero se pide una vez y se confirma
    lectura_con_efecto no readOnly, no destructiva deja rastro (vista/completion) sin borrar nada
    escritura          destructive, no idempotente cambia el Campus

`vista_previa` es la que se cuela: es `readOnlyHint=True`, así que un cliente que solo mire esa
pista la deja correr sin preguntar. Y no es inofensiva: es el paso que el servidor exige antes
de una escritura.

Uso:

    python3 benchmarks/mcp_tool_surface/superficie.py            # tabla para leer
    python3 benchmarks/mcp_tool_surface/superficie.py --json     # inventario completo
    python3 benchmarks/mcp_tool_surface/superficie.py --md       # markdown para el PR
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import sys
from pathlib import Path
from typing import Any

AQUI = Path(__file__).resolve().parent
VARIANTE = AQUI / "variante_modular.json"
NUEVAS_18 = AQUI / "nuevas_18.json"

LECTURA = "lectura"
VISTA_PREVIA = "vista_previa"
LECTURA_CON_EFECTO = "lectura_con_efecto"
ESCRITURA = "escritura"


def serializar(payload: Any) -> str:
    """El mismo JSON canónico que usa el manifiesto, para que los bytes sean comparables."""

    return json.dumps(payload, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def efecto_de(annotations: dict[str, Any] | None) -> str:
    """Traduce anotaciones MCP a los cuatro efectos que este servidor declara de verdad."""

    anotaciones = annotations or {}
    solo_lectura = bool(anotaciones.get("readOnlyHint"))
    destructiva = bool(anotaciones.get("destructiveHint"))
    idempotente = bool(anotaciones.get("idempotentHint"))
    if solo_lectura and idempotente:
        return LECTURA
    if solo_lectura:
        return VISTA_PREVIA
    if destructiva:
        return ESCRITURA
    return LECTURA_CON_EFECTO


def tipo_de(esquema: dict[str, Any]) -> str:
    """Una etiqueta corta para el tipo declarado, sin volcar el esquema entero en la tabla."""

    if "type" in esquema:
        tipo = str(esquema["type"])
        if tipo == "array":
            return f"array[{tipo_de(esquema.get('items') or {})}]"
        return tipo
    if "anyOf" in esquema:
        tipos = [tipo_de(rama) for rama in esquema["anyOf"] if rama.get("type") != "null"]
        opcional = any(rama.get("type") == "null" for rama in esquema["anyOf"])
        etiqueta = "|".join(dict.fromkeys(tipos)) or "null"
        return f"{etiqueta}?" if opcional else etiqueta
    return "object"


def parametros_de(herramienta: dict[str, Any]) -> list[dict[str, Any]]:
    """Los parámetros de entrada, en el orden del esquema y con su obligatoriedad real."""

    esquema = herramienta.get("inputSchema") or {}
    obligatorios = set(esquema.get("required") or [])
    parametros = []
    for nombre, definicion in (esquema.get("properties") or {}).items():
        parametros.append(
            {
                "nombre": nombre,
                "tipo": tipo_de(definicion or {}),
                "obligatorio": nombre in obligatorios,
                "defecto": (definicion or {}).get("default"),
            }
        )
    return parametros


def especificacion() -> dict[str, Any]:
    return json.loads(VARIANTE.read_text(encoding="utf-8"))


def proyeccion_18() -> list[dict[str, Any]]:
    """Las herramientas del PR #18, para medir la superficie de 100 antes de fusionarlo."""

    if not NUEVAS_18.exists():
        return []
    return list(json.loads(NUEVAS_18.read_text(encoding="utf-8"))["herramientas"])


def herramientas_vivas() -> list[dict[str, Any]]:
    """El contrato que el servidor publica ahora mismo. No toca la red."""

    from mcp_usc.manifest import build_manifest

    manifiesto = asyncio.run(build_manifest())
    return list(manifiesto["tools"])


def _mapa_de_operaciones(espec: dict[str, Any]) -> dict[str, str]:
    """herramienta -> `modulo.operacion`, con la seguridad de que no hay duplicados."""

    mapa: dict[str, str] = {}
    for modulo in espec["modulos"]:
        for operacion in modulo["operaciones"]:
            ruta = f"{modulo['id']}.{operacion['id']}"
            for herramienta in operacion["herramientas"]:
                if herramienta in mapa:
                    raise ValueError(f"{herramienta} está en {mapa[herramienta]} y en {ruta}")
                mapa[herramienta] = ruta
    return mapa


def registros_completos(con_18: bool = True) -> list[dict[str, Any]]:
    """Las herramientas tal cual las publica el servidor, sin recortar: lo que viaja al cliente."""

    vivas = herramientas_vivas()
    if not con_18:
        return vivas
    nombres = {h["name"] for h in vivas}
    return vivas + [h for h in proyeccion_18() if h["name"] not in nombres]


def inventariar(con_18: bool = True) -> dict[str, Any]:
    """Une superficie viva, proyección del PR #18 y variante modular en un solo inventario."""

    espec = especificacion()
    rutas = _mapa_de_operaciones(espec)
    vivas = herramientas_vivas()
    vivas_nombres = {h["name"] for h in vivas}
    proyectadas = [h for h in proyeccion_18() if h["name"] not in vivas_nombres] if con_18 else []
    todas = vivas + proyectadas

    registros = []
    for herramienta in todas:
        nombre = herramienta["name"]
        registros.append(
            {
                "nombre": nombre,
                "efecto": efecto_de(herramienta.get("annotations")),
                "anotaciones": herramienta.get("annotations") or {},
                "modulo": rutas.get(nombre),
                "presente": nombre in vivas_nombres,
                "parametros": parametros_de(herramienta),
                "descripcion": herramienta.get("description") or "",
            }
        )
    registros.sort(key=lambda r: (r["modulo"] or "zz-sin-modulo", r["nombre"]))

    return {
        "schema_version": 1,
        "conteos": {
            "registros": len(registros),
            "vivas": len(vivas),
            "proyectadas_18": len(proyectadas),
            "sin_modulo": sum(1 for r in registros if r["modulo"] is None),
            "por_efecto": _conteo_por(registros, "efecto"),
        },
        "bytes_contrato": len(serializar(todas)),
        "sha256_registros": hashlib.sha256(serializar(registros).encode("utf-8")).hexdigest(),
        "registros": registros,
    }


def _conteo_por(registros: list[dict[str, Any]], clave: str) -> dict[str, int]:
    conteo: dict[str, int] = {}
    for registro in registros:
        valor = str(registro[clave])
        conteo[valor] = conteo.get(valor, 0) + 1
    return dict(sorted(conteo.items()))


def validar_paridad(con_18: bool = True) -> list[str]:
    """Los fallos de paridad, como lista: vacía quiere decir que la variante no pierde nada."""

    espec = especificacion()
    inventario = inventariar(con_18=con_18)
    nombres = {r["nombre"] for r in inventario["registros"]}
    declaradas = _mapa_de_operaciones(espec)
    fallos = []

    for nombre in sorted(nombres - set(declaradas)):
        fallos.append(f"la herramienta {nombre} no tiene módulo")
    if con_18:
        for nombre in sorted(set(declaradas) - nombres):
            fallos.append(f"la variante declara {nombre}, que no existe en la superficie")
    for registro in inventario["registros"]:
        ruta = declaradas.get(registro["nombre"])
        if ruta is None:
            continue
        modulo, operacion = ruta.split(".", 1)
        efectos = _efectos_de_operacion(espec, modulo, operacion)
        if registro["efecto"] == ESCRITURA and ESCRITURA not in efectos:
            fallos.append(
                f"{registro['nombre']} escribe dentro de {ruta}, que no se declara escritura"
            )
        if registro["efecto"] == LECTURA_CON_EFECTO and not efectos & {
            LECTURA_CON_EFECTO,
            ESCRITURA,
        }:
            fallos.append(
                f"{registro['nombre']} deja rastro dentro de {ruta}, que se declara solo lectura"
            )
        if registro["efecto"] in {ESCRITURA, LECTURA_CON_EFECTO} and not _tiene_vista_previa(
            espec, modulo, operacion
        ):
            fallos.append(
                f"{registro['nombre']} escribe en {ruta} sin vista previa en la operación"
            )

    # Y al revés: una operación no puede declararse más peligrosa de lo que es. Una escritura
    # declarada de más asusta sin motivo; una de menos, no avisa.
    for modulo in espec["modulos"]:
        for operacion in modulo["operaciones"]:
            ruta = f"{modulo['id']}.{operacion['id']}"
            efectos = {
                _efecto_por_nombre(nombre, inventario) for nombre in operacion["herramientas"]
            }
            if operacion["efecto"] == ESCRITURA and ESCRITURA not in efectos:
                fallos.append(f"{ruta} declara escritura y ninguna de sus herramientas escribe")
            if operacion["efecto"] == LECTURA_CON_EFECTO and not efectos & {
                LECTURA_CON_EFECTO,
                ESCRITURA,
            }:
                fallos.append(f"{ruta} declara dejar rastro y sus herramientas no lo dejan")
    return fallos


def _efecto_por_nombre(nombre: str, inventario: dict[str, Any]) -> str | None:
    for registro in inventario["registros"]:
        if registro["nombre"] == nombre:
            return str(registro["efecto"])
    return None


def _operacion(espec: dict[str, Any], modulo: str, operacion: str) -> dict[str, Any]:
    for candidato in espec["modulos"]:
        if candidato["id"] != modulo:
            continue
        for item in candidato["operaciones"]:
            if item["id"] == operacion:
                return item
    raise KeyError(f"{modulo}.{operacion}")


def _efectos_de_operacion(espec: dict[str, Any], modulo: str, operacion: str) -> set[str]:
    return {_operacion(espec, modulo, operacion)["efecto"]}


def _tiene_vista_previa(espec: dict[str, Any], modulo: str, operacion: str) -> bool:
    herramientas = _operacion(espec, modulo, operacion)["herramientas"]
    return any(h.startswith("preview_") for h in herramientas)


def tabla(inventario: dict[str, Any]) -> str:
    """Una línea por registro: módulo, efecto, parámetros obligatorios y nombre."""

    lineas = [f"{'módulo.operación':28} {'efecto':18} {'par':>4}  herramienta"]
    for registro in inventario["registros"]:
        obligatorios = sum(1 for p in registro["parametros"] if p["obligatorio"])
        ruta = registro["modulo"] or "(sin módulo)"
        marca = "" if registro["presente"] else "  [#18]"
        lineas.append(
            f"{ruta:28} {registro['efecto']:18} {obligatorios:4}  {registro['nombre']}{marca}"
        )
    conteos = inventario["conteos"]
    lineas.append("")
    lineas.append(
        f"{conteos['registros']} registros "
        f"({conteos['vivas']} vivas + {conteos['proyectadas_18']} de #18); "
        f"{inventario['bytes_contrato']} bytes de contrato; "
        f"sin módulo: {conteos['sin_modulo']}"
    )
    for efecto, cantidad in conteos["por_efecto"].items():
        lineas.append(f"  {efecto:18} {cantidad}")
    return "\n".join(lineas)


def markdown(inventario: dict[str, Any]) -> str:
    """La tabla del inventario en markdown, agrupada por módulo."""

    lineas = [
        "| módulo.operación | efecto | parámetros | herramienta |",
        "| --- | --- | --- | --- |",
    ]
    for registro in inventario["registros"]:
        obligatorios = [p["nombre"] for p in registro["parametros"] if p["obligatorio"]]
        opcionales = [p["nombre"] for p in registro["parametros"] if not p["obligatorio"]]
        parrafos = []
        if obligatorios:
            parrafos.append("obligatorios: " + ", ".join(f"`{p}`" for p in obligatorios))
        if opcionales:
            parrafos.append("opcionales: " + ", ".join(f"`{p}`" for p in opcionales))
        ruta = registro["modulo"] or "(sin módulo)"
        nombre = registro["nombre"] if registro["presente"] else f"{registro['nombre']} (#18)"
        lineas.append(
            f"| `{ruta}` | {registro['efecto']} | {'; '.join(parrafos) or '—'} | `{nombre}` |"
        )
    return "\n".join(lineas)


def main(argv: list[str] | None = None) -> int:
    argumentos = list(sys.argv[1:] if argv is None else argv)
    inventario = inventariar(con_18=True)
    if "--json" in argumentos:
        print(json.dumps(inventario, ensure_ascii=False, indent=2, sort_keys=True))
    elif "--md" in argumentos:
        print(markdown(inventario))
    else:
        print(tabla(inventario))
    fallos = validar_paridad(con_18=True)
    if fallos:
        print("\nParidad rota:", file=sys.stderr)
        for fallo in fallos:
            print(f"  - {fallo}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
