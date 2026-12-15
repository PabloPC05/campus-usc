"""Adaptador de Cloudflare Workers: configuración **no validada**, no una compatibilidad.

Este archivo **no afirma** que el gateway funcione en Workers. La compatibilidad no está
demostrada y en este repositorio no se puede demostrar: haría falta el runtime real
(`pywrangler dev`, `workerd`) y una cuenta de Cloudflare, y no hay ninguna de las dos cosas.
Lo que hay es una forma de configuración para reproducir en local *si* algún día se valida.

Lo que la sonda de Pyodide midió (`infra/sondas/sonda_pyodide.mjs`, resultado en
`infra/sondas/pyodide-314.json`) es **otro servidor**: `mcp_usc.http_app`, el del PR #27, que
en este árbol ya no es el que se sirve. No dice nada de `campus_usc_remote`, que es el gateway
único del PR #35 y trae piezas que la sonda no tocó (el middleware OAuth del SDK `mcp`,
`sqlite3` para el estado, `pydantic`). Y Pyodide no es Workers, aunque se parezcan.

Lo que habría que resolver antes de llamar a esto «compatible», sin orden de dificultad:

- empaquetar `campus_usc_remote` con `pywrangler` y comprobar que importa;
- un almacén de estado que no sea un fichero local (`sqlite3` en WASM no persiste entre
  invocaciones): KV o Durable Object, con la semántica transaccional que `state.py` promete;
- decidir qué pasa con el flujo OAuth (redirecciones, cookies de la superficie humana) sin
  sockets ni cabeceras cómodas;
- la salida a internet, que en WASM ya se midió como rota (`httpx` sin sockets).

Por eso el módulo expone `crear_app()` y **no** construye nada al importarse: no hay un
`Default = ...` que finja que esto está montado.
"""

from __future__ import annotations


def crear_app():  # noqa: ANN201 - el tipo real es el `create_app` de campus_usc_remote
    """Construye el app ASGI del gateway. Sin runtime de Workers esto no se ejecuta aquí."""

    from campus_usc_remote.app import create_app

    return create_app()


# Pendiente, y a propósito sin escribir: el `entrypoint` de `workers` envolviendo este app.
# Dejarlo escrito daría a entender que está probado. No lo está.
