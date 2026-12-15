"""Cliente JSON-RPC 2.0 por stdio: el mismo transporte que usa cualquier cliente MCP local.

MCP sobre stdio es un objeto JSON por línea, sin cabeceras y sin longitud delante. El
cliente de este módulo es deliberadamente simple y no depende de la librería `mcp`: el
arnés tiene que poder hablar con el oráculo Python y con un binario Rust que solo comparte
el protocolo, no el SDK. Un hilo lee líneas y las deja en una cola, para que un servidor
colgado no cuelgue la prueba: cada petición tiene su `timeout`.

Lo que se guarda de cada intercambio es lo que se compara después: `resultado` o `error`
JSON-RPC tal cual llegaron, más la latencia. Nada se interpreta aquí.
"""

from __future__ import annotations

import json
import queue
import subprocess
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

PROTOCOLO = "2025-06-18"
_FIN = object()


class ErrorDeTransporte(RuntimeError):
    """El servidor no contestó a tiempo, murió, o la línea no era JSON-RPC."""


@dataclass(frozen=True, slots=True)
class Respuesta:
    """Una respuesta JSON-RPC, tal cual, con lo que costó."""

    id: int | str | None
    resultado: dict[str, Any] | None
    error: dict[str, Any] | None
    crudo: str
    milisegundos: float

    @property
    def es_error(self) -> bool:
        return self.error is not None


@dataclass
class ServidorStdio:
    """Un proceso servidor MCP hablando por stdin/stdout."""

    comando: list[str]
    entorno: dict[str, str]
    cwd: Path | None = None
    protocolo: str = PROTOCOLO
    proceso: subprocess.Popen[str] | None = None
    _lineas: queue.Queue[Any] = field(default_factory=queue.Queue, repr=False)
    _hilo: threading.Thread | None = field(default=None, repr=False)
    _siguiente_id: int = field(default=0, repr=False)
    _errante: list[str] = field(default_factory=list, repr=False)
    _stderr: list[str] = field(default_factory=list, repr=False)
    _cerrado: bool = False

    # --- ciclo de vida -------------------------------------------------------------

    def arrancar(self) -> ServidorStdio:
        if self.proceso is not None:
            return self
        self.proceso = subprocess.Popen(  # noqa: S603 - comando construido por el arnés
            self.comando,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
            env=self.entorno,
            cwd=str(self.cwd) if self.cwd else None,
        )
        self._hilo = threading.Thread(target=_bombear, args=(self,), daemon=True)
        self._hilo.start()
        threading.Thread(target=_bombear_error, args=(self,), daemon=True).start()
        return self

    def cerrar(self, timeout: float = 10.0) -> int:
        """Cierra stdin, espera al proceso y devuelve su código de salida (-1 si hubo que matar)."""

        if self.proceso is None or self._cerrado:
            return -1
        self._cerrado = True
        try:
            if self.proceso.stdin and not self.proceso.stdin.closed:
                self.proceso.stdin.close()
        except (BrokenPipeError, ValueError):
            pass
        try:
            return self.proceso.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.proceso.kill()
            self.proceso.wait(timeout=timeout)
            return -1
        finally:
            self._lineas.put(_FIN)

    def matar(self) -> None:
        if self.proceso is not None and self.proceso.poll() is None:
            self.proceso.kill()
            self.proceso.wait(timeout=10)

    # --- envío --------------------------------------------------------------------

    def _enviar(self, carga: dict[str, Any]) -> None:
        if self.proceso is None or self.proceso.stdin is None:
            raise ErrorDeTransporte("el servidor no está arrancado")
        try:
            self.proceso.stdin.write(json.dumps(carga, ensure_ascii=False) + "\n")
            self.proceso.stdin.flush()
        except (BrokenPipeError, ValueError) as exc:
            raise ErrorDeTransporte(f"el servidor cerró la entrada: {exc}") from exc

    def enviar_crudo(self, linea: str) -> None:
        """Una línea escrita tal cual: sirve para probar entradas mal formadas."""

        if self.proceso is None or self.proceso.stdin is None:
            raise ErrorDeTransporte("el servidor no está arrancado")
        try:
            self.proceso.stdin.write(linea + "\n")
            self.proceso.stdin.flush()
        except (BrokenPipeError, ValueError) as exc:
            raise ErrorDeTransporte(f"el servidor cerró la entrada: {exc}") from exc

    def notificar(self, metodo: str, params: dict[str, Any] | None = None) -> None:
        carga: dict[str, Any] = {"jsonrpc": "2.0", "method": metodo}
        if params is not None:
            carga["params"] = params
        self._enviar(carga)

    def peticion(
        self,
        metodo: str,
        params: dict[str, Any] | None = None,
        *,
        timeout: float = 30.0,
    ) -> Respuesta:
        """Una petición con su id, esperando sólo esa id (las notificaciones se descartan)."""

        self._siguiente_id += 1
        identificador = self._siguiente_id
        carga: dict[str, Any] = {"jsonrpc": "2.0", "id": identificador, "method": metodo}
        if params is not None:
            carga["params"] = params
        inicio = time.perf_counter()
        self._enviar(carga)
        limite = inicio + timeout
        while True:
            restante = limite - time.perf_counter()
            if restante <= 0:
                raise ErrorDeTransporte(f"sin respuesta a {metodo!r} en {timeout:.1f}s")
            try:
                item = self._lineas.get(timeout=restante)
            except queue.Empty as exc:
                raise ErrorDeTransporte(f"sin respuesta a {metodo!r} en {timeout:.1f}s") from exc
            if item is _FIN:
                raise ErrorDeTransporte(f"el servidor cerró la salida durante {metodo!r}")
            documento = item
            if not isinstance(documento, dict):
                continue
            if documento.get("id") != identificador:
                # Notificación del servidor o respuesta ajena: no se descarta en silencio,
                # se guarda para el informe.
                self._errante.append(json.dumps(documento, ensure_ascii=False)[:2000])
                continue
            return Respuesta(
                id=identificador,
                resultado=documento.get("result"),
                error=documento.get("error"),
                crudo=json.dumps(documento, ensure_ascii=False, sort_keys=True),
                milisegundos=(time.perf_counter() - inicio) * 1000.0,
            )

    def enviar_sin_esperar(self, metodo: str, params: dict[str, Any] | None = None) -> int:
        """Manda una petición y no espera: así se puede cerrar la entrada a media faena."""

        self._siguiente_id += 1
        identificador = self._siguiente_id
        carga: dict[str, Any] = {"jsonrpc": "2.0", "id": identificador, "method": metodo}
        if params is not None:
            carga["params"] = params
        self._enviar(carga)
        return identificador

    def siguiente_salida(self, timeout: float = 5.0) -> Any:
        """La próxima línea del servidor sin emparejarla con nada (o None si no llegó)."""

        try:
            item = self._lineas.get(timeout=timeout)
        except queue.Empty:
            return None
        return None if item is _FIN else item

    # --- conversación estándar ----------------------------------------------------

    def inicializar(self, *, timeout: float = 60.0) -> dict[str, Any]:
        """El saludo MCP: `initialize`, la notificación `initialized` y lo que contestó."""

        respuesta = self.peticion(
            "initialize",
            {
                "protocolVersion": self.protocolo,
                "capabilities": {},
                "clientInfo": {"name": "arnes-paridad-rust", "version": "0.1.0"},
            },
            timeout=timeout,
        )
        if respuesta.es_error:
            raise ErrorDeTransporte(f"initialize falló: {respuesta.crudo}")
        self.notificar("notifications/initialized")
        return respuesta.resultado or {}

    def listar_herramientas(self, *, timeout: float = 60.0) -> list[dict[str, Any]]:
        respuesta = self.peticion("tools/list", {}, timeout=timeout)
        if respuesta.es_error or not respuesta.resultado:
            raise ErrorDeTransporte(f"tools/list falló: {respuesta.crudo}")
        return list(respuesta.resultado.get("tools") or [])

    def listar_recursos(self, *, timeout: float = 60.0) -> list[dict[str, Any]]:
        respuesta = self.peticion("resources/list", {}, timeout=timeout)
        return list((respuesta.resultado or {}).get("resources") or [])

    def listar_prompts(self, *, timeout: float = 60.0) -> list[dict[str, Any]]:
        respuesta = self.peticion("prompts/list", {}, timeout=timeout)
        return list((respuesta.resultado or {}).get("prompts") or [])

    def llamar(
        self,
        herramienta: str,
        argumentos: dict[str, Any] | None = None,
        *,
        timeout: float = 60.0,
    ) -> Respuesta:
        return self.peticion(
            "tools/call",
            {"name": herramienta, "arguments": argumentos or {}},
            timeout=timeout,
        )

    # --- diagnóstico --------------------------------------------------------------

    @property
    def lineas_errante(self) -> list[str]:
        return list(self._errante)

    @property
    def stderr(self) -> list[str]:
        return list(self._stderr)

    def vivo(self) -> bool:
        return self.proceso is not None and self.proceso.poll() is None


def _bombear(servidor: ServidorStdio) -> None:
    assert servidor.proceso is not None
    assert servidor.proceso.stdout is not None
    for linea in servidor.proceso.stdout:
        texto = linea.strip()
        if not texto:
            continue
        try:
            servidor._lineas.put(json.loads(texto))
        except json.JSONDecodeError:
            servidor._lineas.put({"jsonrpc": "2.0", "id": None, "_linea_no_json": texto[:2000]})
    servidor._lineas.put(_FIN)


def _bombear_error(servidor: ServidorStdio) -> None:
    assert servidor.proceso is not None
    assert servidor.proceso.stderr is not None
    for linea in servidor.proceso.stderr:
        servidor._stderr.append(linea.rstrip("\n"))
        if len(servidor._stderr) > 500:
            del servidor._stderr[:250]
