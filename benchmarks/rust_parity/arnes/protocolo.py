"""Sondas del protocolo: lo que un caso normal no ve (cancelación, basura, desconexión).

Un arnés que sólo compara respuestas de herramientas se pierde la mitad de lo que puede
romperse al portar un servidor. Estas sondas hablan JSON-RPC a pelo y observan cuatro
cosas, sin interpretar:

* si el servidor contestó y con qué código de error;
* si siguió vivo después (que es lo que de verdad importa);
* cómo terminó el proceso cuando se le cierra la entrada a media petición;
* si lo que escribió por la salida era JSON completo o una línea a medias.

Lo que se compara entre oráculo y piloto es el diccionario de observación. Una sonda no
«pasa» ni «falla» por su cuenta: pasa a formar parte del mismo veredicto que los casos.
"""

from __future__ import annotations

import json
from collections.abc import Callable
from typing import Any

from . import proceso
from .transporte_stdio import ErrorDeTransporte, ServidorStdio

Abridor = Callable[[proceso.Caja, dict[str, str] | None, int | None], ServidorStdio]

_CARGA_GRANDE = "x" * (1024 * 1024)


def _observacion(**campos: Any) -> dict[str, Any]:
    base: dict[str, Any] = {
        "respondio": False,
        "codigo": None,
        "vivo_despues": None,
        "codigo_salida": None,
        "salida_completa": None,
    }
    base.update(campos)
    return base


def sin_saludo(abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None) -> dict[str, Any]:
    """`tools/list` antes de `initialize`: la vida antes del saludo no está garantizada."""

    servidor = abrir(caja, extra, None)
    try:
        respuesta = servidor.peticion("tools/list", {}, timeout=15.0)
        vivo = servidor.vivo()
        return _observacion(
            respondio=True,
            codigo=(respuesta.error or {}).get("code"),
            vivo_despues=vivo,
        )
    except ErrorDeTransporte as exc:
        return _observacion(respondio=False, detalle=str(exc), vivo_despues=servidor.vivo())
    finally:
        servidor.matar()


def linea_no_json(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Basura en la entrada: se espera que no tumbe al servidor."""

    servidor = abrir(caja, extra, None)
    try:
        servidor.inicializar()
        servidor.enviar_crudo("esto no es json")
        salida = servidor.siguiente_salida(timeout=3.0)
        vivo = servidor.vivo()
        if vivo:
            respuesta = servidor.peticion("tools/list", {}, timeout=15.0)
            vivo = not respuesta.es_error
        return _observacion(
            respondio=salida is not None,
            codigo=(salida or {}).get("error", {}).get("code") if salida else None,
            vivo_despues=vivo,
        )
    except ErrorDeTransporte as exc:
        return _observacion(respondio=False, detalle=str(exc), vivo_despues=servidor.vivo())
    finally:
        servidor.matar()


def metodo_desconocido(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Un método que no existe debe dar -32601 y dejar el servidor en pie."""

    servidor = abrir(caja, extra, None)
    try:
        servidor.inicializar()
        respuesta = servidor.peticion("no/existe", {}, timeout=15.0)
        return _observacion(
            respondio=True,
            codigo=(respuesta.error or {}).get("code"),
            vivo_despues=servidor.vivo(),
        )
    except ErrorDeTransporte as exc:
        return _observacion(respondio=False, detalle=str(exc), vivo_despues=servidor.vivo())
    finally:
        servidor.matar()


def cancelacion_ignorada(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Una cancelación de una petición que no existe no puede romper la conversación."""

    servidor = abrir(caja, extra, None)
    try:
        servidor.inicializar()
        servidor.notificar("notifications/cancelled", {"requestId": 999, "reason": "arnés"})
        respuesta = servidor.peticion("tools/list", {}, timeout=20.0)
        herramientas = len((respuesta.resultado or {}).get("tools") or [])
        return _observacion(
            respondio=not respuesta.es_error,
            codigo=(respuesta.error or {}).get("code"),
            vivo_despues=servidor.vivo(),
            detalle={"herramientas": herramientas},
        )
    except ErrorDeTransporte as exc:
        return _observacion(respondio=False, detalle=str(exc), vivo_despues=servidor.vivo())
    finally:
        servidor.matar()


def cancelacion_real(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Se cancela una petición en vuelo: el servidor debe seguir contestando después."""

    servidor = abrir(caja, extra, None)
    try:
        servidor.inicializar()
        identificador = servidor.enviar_sin_esperar(
            "tools/call", {"name": "list_courses", "arguments": {}}
        )
        servidor.notificar(
            "notifications/cancelled", {"requestId": identificador, "reason": "arnés"}
        )
        respuesta = servidor.peticion("tools/list", {}, timeout=30.0)
        return _observacion(
            respondio=not respuesta.es_error,
            codigo=(respuesta.error or {}).get("code"),
            vivo_despues=servidor.vivo(),
            detalle={"herramientas": len((respuesta.resultado or {}).get("tools") or [])},
        )
    except ErrorDeTransporte as exc:
        return _observacion(respondio=False, detalle=str(exc), vivo_despues=servidor.vivo())
    finally:
        servidor.matar()


def cierre_con_peticion_pendiente(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Se cierra stdin a media petición: ni se cuelga, ni deja una línea a medias."""

    servidor = abrir(caja, extra, None)
    servidor.inicializar()
    servidor.enviar_sin_esperar("tools/call", {"name": "list_courses", "arguments": {}})
    codigo = servidor.cerrar(timeout=20.0)
    completa = True
    while True:
        linea = servidor.siguiente_salida(timeout=0.2)
        if linea is None:
            break
        if isinstance(linea, dict) and "_linea_no_json" in linea:
            completa = False
    return _observacion(
        respondio=True,
        codigo_salida=codigo,
        salida_completa=completa,
        vivo_despues=False,
    )


def peticion_grande(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Un argumento de un mebibyte: el servidor tiene que contestar algo y seguir vivo."""

    servidor = abrir(caja, extra, None)
    try:
        servidor.inicializar()
        respuesta = servidor.peticion(
            "tools/call",
            {"name": "list_courses", "arguments": {"course_ids": [_CARGA_GRANDE]}},
            timeout=30.0,
        )
        return _observacion(
            respondio=True,
            codigo=(respuesta.error or {}).get("code"),
            vivo_despues=servidor.vivo(),
            detalle={"bytes": len(json.dumps(respuesta.crudo))},
        )
    except ErrorDeTransporte as exc:
        return _observacion(respondio=False, detalle=str(exc), vivo_despues=servidor.vivo())
    finally:
        servidor.matar()


def dos_en_vuelo(
    abrir: Abridor, caja: proceso.Caja, extra: dict[str, str] | None
) -> dict[str, Any]:
    """Dos peticiones seguidas sin esperar: se contestan las dos y con su id."""

    servidor = abrir(caja, extra, None)
    try:
        servidor.inicializar()
        primera = servidor.enviar_sin_esperar("tools/list", {})
        segunda = servidor.enviar_sin_esperar("prompts/list", {})
        vistas = set()
        for _ in range(4):
            salida = servidor.siguiente_salida(timeout=20.0)
            if salida is None:
                break
            if isinstance(salida, dict) and salida.get("id") in {primera, segunda}:
                vistas.add(salida["id"])
        return _observacion(
            respondio=len(vistas) == 2,
            vivo_despues=servidor.vivo(),
            detalle={"contestadas": sorted(vistas)},
        )
    finally:
        servidor.matar()


SONDAS: dict[str, Callable[[Abridor, proceso.Caja, dict[str, str] | None], dict[str, Any]]] = {
    "sin_saludo": sin_saludo,
    "linea_no_json": linea_no_json,
    "metodo_desconocido": metodo_desconocido,
    "cancelacion_ignorada": cancelacion_ignorada,
    "cancelacion_real": cancelacion_real,
    "cierre_con_peticion_pendiente": cierre_con_peticion_pendiente,
    "peticion_grande": peticion_grande,
    "dos_en_vuelo": dos_en_vuelo,
}


def ejecutar(nombre: str, abrir: Abridor, *, extra: dict[str, str] | None = None) -> dict[str, Any]:
    """Corre una sonda con su propio proceso y su propio directorio temporal."""

    sonda = SONDAS.get(nombre)
    if sonda is None:
        return {"error": f"sonda desconocida: {nombre}"}
    caja = proceso.caja_temporal()
    try:
        return sonda(abrir, caja, extra)
    except Exception as exc:  # noqa: BLE001 - una sonda rota es un dato, no un fallo del arnés
        return _observacion(respondio=False, detalle=f"{type(exc).__name__}: {exc}")
    finally:
        caja.limpiar()
