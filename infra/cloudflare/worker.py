"""Worker de ejemplo: el mismo ASGI app del contenedor, servido por Workers Python.

No está desplegado y no se ha podido probar en el runtime real desde este repositorio (haría
falta una cuenta de Cloudflare y `pywrangler dev`). Lo que sí se ha probado, y está en
`infra/sondas/sonda_pyodide.mjs`, es que el motor y `mcp_usc.http_app` importan y responden
dentro de Pyodide: `tools/list`, 401 sin token y 200 en `/healthz`. Lo que **no** funciona en
WASM sin ayuda de la plataforma es la salida a internet (`httpx`), porque no hay sockets.

Requisitos para que esto funcione en Workers:

- `compatibility_flags: ["python_workers"]` y `pywrangler` para empaquetar dependencias;
- `tzdata` disponible (el motor usa `zoneinfo` con `Europe/Madrid`);
- `mcp>=1.29,<2` (la 2.x renombró `FastMCP`);
- un transporte de `httpx` sobre `fetch`: sin él, cada lectura pública falla.

El token se lee del entorno del Worker. Si en el runtime real la variable no está disponible
en el momento de importar el módulo, hay que construir la app por petición en vez de aquí: eso
está sin verificar y por eso el módulo expone `crear_app()` en lugar de ocultarlo.
"""

from __future__ import annotations

from workers import asgi  # type: ignore[import-not-found]  # solo existe en Workers


def crear_app():  # noqa: ANN201 - el tipo real es el de `http_app.create_app`
    """Construye el ASGI app con las mismas garantías que el contenedor."""

    from mcp_usc.http_app import create_app

    return create_app()


Default = asgi.entrypoint(crear_app())
