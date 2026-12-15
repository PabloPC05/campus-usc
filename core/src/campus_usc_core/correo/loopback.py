"""La vuelta del navegador del sistema: un servidor de una sola vez, en 127.0.0.1.

El flujo delegado oficial deja al navegador volver a ``http://localhost:<puerto>`` con un ``code``
y un ``state``. Aquí se escucha una única petición, en la interfaz de bucle local, con un límite de
tiempo, y se cierra. Lo que no se hace, a propósito: no se abre un navegador embebido, no se pide
la contraseña, no se leen cookies de otro programa y no se registra ni la ruta ni el código.

La vuelta se pide con ``response_mode=form_post`` (lo recomienda MSAL y la RFC 9700): el código
llega en el cuerpo de un ``POST``, así que no queda en la barra del navegador ni en su historial.
Se sigue aceptando el ``GET`` de toda la vida, porque es lo que hacen muchos proveedores.

Se aceptan solo ``localhost`` y ``127.0.0.1`` en claro, que es lo que Microsoft admite para una
aplicación nativa; una URL https o un host remoto se rechazan antes de escuchar nada.
"""

from __future__ import annotations

import queue
import threading
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse

_MAXIMO_LINEA = 4_096
_MAXIMO_CUERPO = 4_096


class VueltaInvalida(ValueError):
    """La vuelta del navegador no es la que se esperaba."""


@dataclass(frozen=True, slots=True)
class RespuestaVuelta:
    code: str
    state: str
    error: str | None = None
    error_description: str | None = None


class _Manejador(BaseHTTPRequestHandler):
    # BaseHTTPRequestHandler escribe la petición en stderr; aquí no se escribe nada, porque la
    # línea de la petición lleva el código de autorización.
    def log_message(self, format: str, *args: object) -> None:  # noqa: A002 - firma heredada
        return

    def do_GET(self) -> None:  # noqa: N802 - firma heredada
        self._atiende(self._parametros_de_la_url())

    def do_POST(self) -> None:  # noqa: N802 - firma heredada
        self._atiende(self._parametros_del_cuerpo())

    def _atiende(self, parametros: dict[str, list[str]] | None) -> None:
        if parametros is None:
            self._responder(400, "No se entiende la respuesta del acceso.")
            return
        self.server.resultado.put(  # type: ignore[attr-defined]
            RespuestaVuelta(
                code=(parametros.get("code") or [""])[0],
                state=(parametros.get("state") or [""])[0],
                error=(parametros.get("error") or [None])[0],
                error_description=(parametros.get("error_description") or [None])[0],
            )
        )
        self._responder(200, "Ya puedes volver a la aplicación. Esta ventana puede cerrarse.")

    def _parametros_de_la_url(self) -> dict[str, list[str]] | None:
        if len(self.path) > _MAXIMO_LINEA:
            self._responder(414, "La petición es demasiado larga.")
            return None
        partes = urlparse(self.path)
        if partes.path not in ("/", ""):
            self._responder(404, "No es la dirección de vuelta del acceso.")
            return None
        return parse_qs(partes.query, keep_blank_values=True)

    def _parametros_del_cuerpo(self) -> dict[str, list[str]] | None:
        if self._parametros_de_la_url() is None:
            return None
        tipo = (self.headers.get("Content-Type") or "").split(";")[0].strip().casefold()
        if tipo != "application/x-www-form-urlencoded":
            self._responder(415, "La respuesta del acceso no tiene la forma esperada.")
            return None
        try:
            longitud = int(self.headers.get("Content-Length") or "0")
        except ValueError:
            longitud = -1
        if not 0 < longitud <= _MAXIMO_CUERPO:
            self._responder(413, "La respuesta del acceso es demasiado larga.")
            return None
        cuerpo = self.rfile.read(longitud).decode("utf-8", errors="replace")
        return parse_qs(cuerpo, keep_blank_values=True)

    def _responder(self, codigo: int, texto: str) -> None:
        cuerpo = (
            '<!doctype html><html lang="es"><meta charset="utf-8">'
            f"<title>Acceso al correo</title><p>{texto}</p>"
        ).encode()
        self.send_response(codigo)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(cuerpo)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(cuerpo)


class _Servidor(HTTPServer):
    resultado: queue.Queue[RespuestaVuelta]

    def __init__(self, direccion: tuple[str, int], resultado: queue.Queue[RespuestaVuelta]):
        self.resultado = resultado
        super().__init__(direccion, _Manejador)

    def handle_error(self, request, client_address) -> None:  # noqa: ANN001 - firma heredada
        # Un cliente que corta la conexión no puede tumbar el acceso ni escribir una traza con
        # datos de la petición.
        return


class EscuchaDeVuelta:
    """Escucha una sola vuelta del navegador en un puerto libre de la interfaz local."""

    def __init__(self, host: str = "localhost") -> None:
        if host not in ("localhost", "127.0.0.1"):
            raise VueltaInvalida("La vuelta del navegador solo puede escuchar en local")
        self.host = host
        self._servidor: _Servidor | None = None
        self._hilo: threading.Thread | None = None

    def __enter__(self) -> EscuchaDeVuelta:
        direccion = "127.0.0.1"
        self._servidor = _Servidor((direccion, 0), queue.Queue(maxsize=1))
        self._hilo = threading.Thread(
            target=self._servidor.serve_forever, name="correo-vuelta", daemon=True
        )
        self._hilo.start()
        return self

    def __exit__(self, *excepcion: object) -> None:
        self.cerrar()

    @property
    def redirect_uri(self) -> str:
        if self._servidor is None:
            raise VueltaInvalida("La escucha no está abierta")
        puerto = self._servidor.server_address[1]
        return f"http://{self.host}:{puerto}"

    def esperar(self, timeout: float) -> RespuestaVuelta:
        """La respuesta del navegador, o ``VueltaInvalida`` si no llega a tiempo."""

        if self._servidor is None:
            raise VueltaInvalida("La escucha no está abierta")
        try:
            return self._servidor.resultado.get(timeout=timeout)
        except queue.Empty:
            raise VueltaInvalida(
                "El navegador no volvió a tiempo. No se ha guardado ningún permiso."
            ) from None

    def cerrar(self) -> None:
        if self._servidor is not None:
            self._servidor.shutdown()
            self._servidor.server_close()
            self._servidor = None
        if self._hilo is not None:
            self._hilo.join(timeout=5)
            self._hilo = None
