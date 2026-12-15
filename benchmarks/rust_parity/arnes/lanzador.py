"""Arranca el oráculo Python apuntando al Moodle sintético, sin tocar una línea del producto.

El motor valida sus destinos: sólo `https`, sólo hosts de la USC, sólo el puerto 443. Es
una defensa real y no se toca. Para poder ejercitar las herramientas con datos
inventados, el arnés arranca el oráculo con este lanzador, que sustituye el transporte
HTTP de `httpx` por otro que reescribe `https://cv.usc.es/...` a
`http://127.0.0.1:<puerto>/...` y lo manda al servidor sintético.

Lo que **no** hace: no cambia la política de seguridad del motor (la URL que ve el motor
sigue siendo la de la USC y su validación se ejecuta igual), no toca `campus_usc_core`,
no lee credenciales y no abre ningún socket que no sea el del fixture. El desvío se
declara en cada informe: el oráculo corre con transporte redirigido, y eso está dicho.
"""

from __future__ import annotations

import argparse
import sys
from typing import Any

# Hosts cuyo tráfico se redirige al servidor sintético. Son exactamente los que el motor
# acepta; si aparece otro, no se redirige y la petición falla como fallaría sin red.
HOSTS = frozenset({"cv.usc.es", "www.usc.es", "usc.es", "usc.gal", "www.usc.gal"})


def instalar(puerto: int) -> None:
    """Parchea `httpx` para que el campus viva en 127.0.0.1:<puerto>."""

    import httpx

    clase_async = httpx.AsyncHTTPTransport
    clase_sync = httpx.HTTPTransport

    def _destino(url: Any) -> Any:
        if url.host in HOSTS:
            return url.copy_with(scheme="http", host="127.0.0.1", port=puerto)
        return url

    class RedirigidoAsync(httpx.AsyncBaseTransport):
        def __init__(self) -> None:
            self._base = clase_async()

        async def handle_async_request(self, request: Any) -> Any:
            cuerpo = await request.aread()
            nueva = httpx.Request(
                method=request.method,
                url=_destino(request.url),
                headers=request.headers,
                content=cuerpo,
            )
            return await self._base.handle_async_request(nueva)

        async def aclose(self) -> None:
            await self._base.aclose()

    class RedirigidoSync(httpx.BaseTransport):
        def __init__(self) -> None:
            self._base = clase_sync()

        def handle_request(self, request: Any) -> Any:
            cuerpo = request.read()
            nueva = httpx.Request(
                method=request.method,
                url=_destino(request.url),
                headers=request.headers,
                content=cuerpo,
            )
            return self._base.handle_request(nueva)

        def close(self) -> None:
            self._base.close()

    transporte_async = RedirigidoAsync()
    transporte_sync = RedirigidoSync()
    original_async = httpx.AsyncClient.__init__
    original_sync = httpx.Client.__init__

    def _init_async(self: Any, *args: Any, **kwargs: Any) -> None:
        kwargs.pop("transport", None)
        kwargs["transport"] = transporte_async
        original_async(self, *args, **kwargs)

    def _init_sync(self: Any, *args: Any, **kwargs: Any) -> None:
        kwargs.pop("transport", None)
        kwargs["transport"] = transporte_sync
        original_sync(self, *args, **kwargs)

    httpx.AsyncClient.__init__ = _init_async  # type: ignore[method-assign]
    httpx.Client.__init__ = _init_sync  # type: ignore[method-assign]


def main() -> None:
    parser = argparse.ArgumentParser(description="Oráculo Python con Moodle sintético")
    parser.add_argument("--puerto", type=int, required=True, help="puerto del servidor sintético")
    argumentos = parser.parse_args()
    instalar(argumentos.puerto)

    from mcp_usc.cli import main as cli_main

    sys.argv = ["mcp-usc", "serve", "--transport", "stdio"]
    cli_main()


if __name__ == "__main__":
    main()
