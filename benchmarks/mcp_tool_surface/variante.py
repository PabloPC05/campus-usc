#!/usr/bin/env python3
"""Prototipo de la variante modular: un adaptador, no un segundo motor.

No registra nada en `server.py`. Traduce `(módulo, operación, argumentos)` a la herramienta
explícita que ya existe y devuelve qué se llamaría. Sirve para dos cosas concretas:

- medir en serio la superficie que vería un cliente (esquemas, enums, bytes), y
- comprobar que la variante no se salta la confirmación de las escrituras.

Dos decisiones que el diseño deja a la vista y no esconde:

1. Los esquemas de argumentos no se copian en el JSON de la variante: se derivan del esquema
   real de la herramienta de destino. Si se copiaran, un día dirían otra cosa que el servidor.
   Cuando dos herramientas del mismo módulo declaran el mismo parámetro con tipos distintos, la
   unión no puede elegir: se publica un `anyOf` y se dice cuántas veces pasa.
2. Una operación es una intención, no una herramienta. `trabajo.entregar` cubre diez
   herramientas, y el nombre de la herramienta concreta se elige con un enum cerrado
   (`herramienta`), no con texto libre. Elegir entre nueve módulos y luego entre las
   operaciones del módulo no elimina la elección fina: la mueve a un enum, y eso se mide.
"""

from __future__ import annotations

import json
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path
from typing import Any

import superficie

AQUI = Path(__file__).resolve().parent
VARIANTE = AQUI / "variante_modular.json"

LECTURA = superficie.LECTURA
VISTA_PREVIA = superficie.VISTA_PREVIA
LECTURA_CON_EFECTO = superficie.LECTURA_CON_EFECTO
ESCRITURA = superficie.ESCRITURA

# Efectos que el servidor no deja ejecutar sin una confirmación nueva del usuario.
EXIGEN_CONFIRMACION = (ESCRITURA, LECTURA_CON_EFECTO)


class ErrorDeVariante(ValueError):
    """Una llamada que la variante rechaza antes de tocar el Campus."""


@dataclass(frozen=True)
class Operacion:
    modulo: str
    id: str
    resumen: str
    efecto: str
    herramientas: tuple[str, ...]

    @property
    def ruta(self) -> str:
        return f"{self.modulo}.{self.id}"


@dataclass(frozen=True)
class Despacho:
    """La llamada explícita a la que se traduce una operación, con sus razones."""

    herramienta: str
    argumentos: dict[str, Any]
    efecto: str
    exige_confirmacion: bool
    notas: tuple[str, ...] = field(default=())


def especificacion() -> dict[str, Any]:
    return json.loads(VARIANTE.read_text(encoding="utf-8"))


def operaciones(espec: dict[str, Any] | None = None) -> list[Operacion]:
    datos = espec if espec is not None else especificacion()
    lista = []
    for modulo in datos["modulos"]:
        for operacion in modulo["operaciones"]:
            lista.append(
                Operacion(
                    modulo=modulo["id"],
                    id=operacion["id"],
                    resumen=operacion["resumen"],
                    efecto=operacion["efecto"],
                    herramientas=tuple(operacion["herramientas"]),
                )
            )
    return lista


def modulos(espec: dict[str, Any] | None = None) -> dict[str, dict[str, Any]]:
    datos = espec if espec is not None else especificacion()
    return {modulo["id"]: modulo for modulo in datos["modulos"]}


@lru_cache(maxsize=2)
def _esquemas(con_18: bool = True) -> dict[str, dict[str, Any]]:
    """El esquema real de cada herramienta, por nombre. La única verdad de la obligatoriedad."""

    import asyncio

    from mcp_usc.manifest import build_manifest

    vivas = list(asyncio.run(build_manifest())["tools"])
    nombres = {h["name"] for h in vivas}
    proyectadas = [h for h in superficie.proyeccion_18() if h["name"] not in nombres]
    esquemas = {h["name"]: h for h in (vivas + proyectadas if con_18 else vivas)}
    return esquemas


def _union_de_argumentos(
    herramientas: tuple[str, ...], esquemas: dict[str, dict[str, Any]]
) -> tuple[dict[str, Any], list[str]]:
    """La unión de parámetros del módulo, con los choques de tipo resueltos como `anyOf`."""

    propiedades: dict[str, Any] = {}
    variantes: dict[str, list[dict[str, Any]]] = {}
    choques: list[str] = []
    for nombre in herramientas:
        esquema = esquemas.get(nombre) or {}
        for parametro, definicion in (
            (esquema.get("inputSchema") or {}).get("properties", {}).items()
        ):
            definicion = dict(definicion or {})
            if parametro not in propiedades:
                propiedades[parametro] = definicion
                variantes[parametro] = [definicion]
                continue
            ya = variantes[parametro]
            if all(superficie.serializar(ya_) != superficie.serializar(definicion) for ya_ in ya):
                ya.append(definicion)
                choques.append(parametro)
                propiedades[parametro] = {"anyOf": list(ya)}
    return propiedades, sorted(set(choques))


def herramienta_de_modulo(
    modulo: dict[str, Any], esquemas: dict[str, dict[str, Any]]
) -> tuple[dict[str, Any], list[str]]:
    """El `tools/list` de un módulo: una herramienta con `operacion` y `herramienta` cerradas."""

    rutas = [operacion["id"] for operacion in modulo["operaciones"]]
    herramientas = tuple(
        herramienta
        for operacion in modulo["operaciones"]
        for herramienta in operacion["herramientas"]
    )
    propiedades, choques = _union_de_argumentos(herramientas, esquemas)

    catalogo = "\n".join(
        f"- {operacion['id']} ({operacion['efecto']}): {operacion['resumen']}"
        for operacion in modulo["operaciones"]
    )
    aviso = (
        "Las operaciones de efecto `escritura` o `lectura_con_efecto` exigen antes su vista "
        "previa y el `confirmation_token` que devuelve; sin él, la variante rechaza la llamada."
    )
    descripcion = f"{modulo['resumen']}\n\nOperaciones:\n{catalogo}\n\n{aviso}"

    esquema: dict[str, Any] = {
        "type": "object",
        "properties": {
            "operacion": {
                "type": "string",
                "enum": rutas,
                "description": "Qué quiero hacer. Los valores son estables y no cambian de nombre.",
            },
            **propiedades,
        },
        "required": ["operacion"],
    }
    if any(len(operacion["herramientas"]) > 1 for operacion in modulo["operaciones"]):
        esquema["properties"]["herramienta"] = {
            "type": "string",
            "enum": sorted(
                {h for operacion in modulo["operaciones"] for h in operacion["herramientas"]}
            ),
            "description": "Solo cuando la operación agrupa varias herramientas: cuál se llama.",
        }
    return {
        "name": f"campus_{modulo['id']}",
        "description": descripcion,
        "inputSchema": esquema,
    }, choques


def herramientas_de_modulos(con_18: bool = True) -> list[dict[str, Any]]:
    """La superficie completa de la variante: nueve herramientas, no ciento cuatro."""

    esquemas = _esquemas(con_18=con_18)
    publicadas = []
    for modulo in especificacion()["modulos"]:
        herramienta, _ = herramienta_de_modulo(modulo, esquemas)
        publicadas.append(herramienta)
    return publicadas


def herramienta_de_descubrimiento() -> list[dict[str, Any]]:
    """Dos herramientas: el catálogo se pide solo cuando hace falta."""

    modulo_ids = [modulo["id"] for modulo in especificacion()["modulos"]]
    return [
        {
            "name": "campus_catalogo",
            "description": (
                "El catálogo de operaciones del Campus. Sin `modulo`, devuelve los módulos; con "
                "`modulo`, sus operaciones, sus efectos y sus parámetros. Es una lectura: no pide "
                "sesión ni toca el Campus."
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "modulo": {
                        "type": ["string", "null"],
                        "enum": [*modulo_ids, None],
                        "default": None,
                    }
                },
            },
        },
        {
            "name": "campus_operacion",
            "description": (
                "Ejecuta una operación del catálogo. `operacion` es `modulo.operacion`, tal cual "
                "aparece en campus_catalogo. Las escrituras exigen su vista previa y el "
                "`confirmation_token` en `argumentos`."
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "operacion": {"type": "string"},
                    "herramienta": {"type": ["string", "null"], "default": None},
                    "argumentos": {"type": "object", "additionalProperties": True, "default": {}},
                },
                "required": ["operacion"],
            },
        },
    ]


def resolver(modulo: str, operacion: str) -> Operacion:
    """De `(módulo, operación)` a la operación declarada. Los ids no se renombran."""

    for candidata in operaciones():
        if candidata.modulo == modulo and candidata.id == operacion:
            return candidata
    disponibles = sorted(f"{o.modulo}.{o.id}" for o in operaciones() if o.modulo == modulo)
    raise ErrorDeVariante(
        f"{modulo}.{operacion} no existe. En {modulo}: {', '.join(disponibles) or 'ninguna'}"
    )


def despachar(
    modulo: str,
    operacion: str,
    argumentos: dict[str, Any] | None = None,
    herramienta: str | None = None,
) -> Despacho:
    """Traduce una operación a su herramienta explícita y comprueba lo que la hace segura.

    No llama a nada: devuelve la llamada. La ejecución sigue siendo la del servidor, con sus
    mismos tokens de confirmación, y por eso una variante modular no puede saltarse el paso que
    el servidor considera obligatorio.
    """

    elegida = resolver(modulo, operacion)
    argumentos = dict(argumentos or {})
    notas: list[str] = []

    if herramienta is None:
        if len(elegida.herramientas) != 1:
            raise ErrorDeVariante(
                f"{elegida.ruta} agrupa {len(elegida.herramientas)} herramientas; "
                f"di cuál: {', '.join(elegida.herramientas)}"
            )
        herramienta = elegida.herramientas[0]

    if herramienta not in elegida.herramientas:
        raise ErrorDeVariante(f"{herramienta} no pertenece a {elegida.ruta}")

    esquemas = _esquemas()
    esquema = esquemas.get(herramienta)
    if esquema is None:
        raise ErrorDeVariante(f"la superficie no tiene {herramienta}")
    propiedades = (esquema.get("inputSchema") or {}).get("properties") or {}
    obligatorios = (esquema.get("inputSchema") or {}).get("required") or []

    efecto = superficie.efecto_de(esquema.get("annotations"))
    exige_confirmacion = efecto in EXIGEN_CONFIRMACION
    if exige_confirmacion and not str(argumentos.get("confirmation_token") or "").strip():
        previa = f"preview_{herramienta}"
        if previa not in elegida.herramientas:
            previa = next((h for h in elegida.herramientas if h.startswith("preview_")), None)
        pista = f" Pide antes {previa}." if previa else ""
        raise ErrorDeVariante(
            f"{herramienta} tiene efecto {efecto}: necesita el `confirmation_token` de su vista "
            f"previa, en un mensaje nuevo del usuario.{pista}"
        )

    faltan = [nombre for nombre in obligatorios if argumentos.get(nombre) in (None, "")]
    if faltan:
        raise ErrorDeVariante(f"{herramienta} necesita: {', '.join(faltan)}")

    sobran = [nombre for nombre in argumentos if nombre not in propiedades]
    if sobran:
        raise ErrorDeVariante(f"{herramienta} no acepta: {', '.join(sorted(sobran))}")

    if efecto == ESCRITURA:
        notas.append("escritura: muestra el preview y espera una confirmación nueva del usuario")
    return Despacho(
        herramienta=herramienta,
        argumentos=argumentos,
        efecto=efecto,
        exige_confirmacion=exige_confirmacion,
        notas=tuple(notas),
    )


def choques_de_tipo(con_18: bool = True) -> dict[str, list[str]]:
    """Dónde la unión de parámetros no puede ser exacta, por módulo."""

    esquemas = _esquemas(con_18=con_18)
    choques = {}
    for modulo in especificacion()["modulos"]:
        _, encontrados = herramienta_de_modulo(modulo, esquemas)
        if encontrados:
            choques[modulo["id"]] = encontrados
    return choques
