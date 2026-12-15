"""Servidor MCP de stdio del paquete: reenvía al motor local y añade dos herramientas.

Qué hace y qué no:

- Habla MCP por stdio con una línea JSON por mensaje, sin cabeceras. Solo biblioteca
  estándar: ni SDK, ni Node, ni ruedas que descargar.
- Si el motor local (`mcp-usc`) está disponible, **reenvía** `initialize`, `tools/list`,
  `tools/call` y todo lo demás tal cual, y le añade al listado sus dos herramientas
  propias. La superficie de cien herramientas no se reimplementa ni se copia aquí.
- Si el motor no está, el paquete sigue cargando: `initialize` responde, `tools/list`
  devuelve solo las dos herramientas propias y cualquier llamada al motor devuelve un
  error estructurado que dice qué falta. Nunca revienta y nunca calla el motivo.
- No lee credenciales, no abre sockets y no contacta con la red. El acceso al Campus
  es el flujo oficial del motor, en el navegador del estudiante.

stdout es solo protocolo. Los diagnósticos van a stderr y solo si `CAMPUS_USC_MCP_LOG=1`.
"""

from __future__ import annotations

import contextlib
import json
import os
import queue
import subprocess
import sys
import threading
from pathlib import Path

import motor as motor_local

RAIZ = Path(__file__).resolve().parent.parent
INSTRUCCIONES = RAIZ / "assets" / "INSTALACION.md"
MANIFIESTO = RAIZ / "plugin.json"

PROTOCOLO_POR_DEFECTO = "2025-06-18"
ESPERA_MOTOR = 120.0
NOMBRE_SERVIDOR = "campus-usc"

CODIGO_ERROR_SERVIDOR = -32000
CODIGO_METODO_DESCONOCIDO = -32601
CODIGO_PETICION_INVALIDA = -32600
CODIGO_JSON_INVALIDO = -32700

SIN_MOTOR = "motor_no_disponible"
SIN_RESPUESTA = "sin_respuesta_del_motor"

HERRAMIENTAS_LOCALES: tuple[dict[str, object], ...] = (
    {
        "name": "campus_plugin_estado",
        "title": "Estado del paquete Campus USC",
        "description": (
            "Dice si el motor local de Campus USC (mcp-usc) está disponible, qué versión "
            "tiene y, si no lo está, qué falta. No lee credenciales, no abre sesión y no "
            "contacta con la red."
        ),
        "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False},
        "annotations": {
            "readOnlyHint": True,
            "destructiveHint": False,
            "idempotentHint": True,
            "openWorldHint": False,
        },
    },
    {
        "name": "campus_plugin_instrucciones",
        "title": "Instalación y acceso, paso a paso",
        "description": (
            "Devuelve la lista de pasos, con los nombres exactos de los botones, para "
            "instalar este paquete en ChatGPT Desktop y abrir la sesión del Campus por el "
            "flujo oficial. No contiene secretos ni credenciales."
        ),
        "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False},
        "annotations": {
            "readOnlyHint": True,
            "destructiveHint": False,
            "idempotentHint": True,
            "openWorldHint": False,
        },
    },
)

NOMBRES_LOCALES = frozenset(str(herramienta["name"]) for herramienta in HERRAMIENTAS_LOCALES)


def version_del_paquete() -> str:
    """La versión del manifiesto, no una copia: un número, un sitio."""

    try:
        with MANIFIESTO.open(encoding="utf-8") as fichero:
            return str(json.load(fichero)["version"])
    except (OSError, ValueError, KeyError):
        return "desconocida"


def _traza(mensaje: str) -> None:
    if os.environ.get("CAMPUS_USC_MCP_LOG") == "1":
        print(f"[campus-usc] {mensaje}", file=sys.stderr, flush=True)


def _error(ident: object, codigo: int, mensaje: str, datos: dict | None = None) -> dict:
    error: dict[str, object] = {"code": codigo, "message": mensaje}
    if datos:
        error["data"] = datos
    return {"jsonrpc": "2.0", "id": ident, "error": error}


def _texto(ident: object, texto: str) -> dict:
    return {
        "jsonrpc": "2.0",
        "id": ident,
        "result": {"content": [{"type": "text", "text": texto}], "isError": False},
    }


class Proxy:
    """Un cliente MCP entra por stdin; el motor local sale por un proceso hijo."""

    def __init__(
        self,
        motor: motor_local.Motor,
        entrada,
        salida,
        version: str | None = None,
    ) -> None:
        self.motor = motor
        self.entrada = entrada
        self.salida = salida
        self.version = version or version_del_paquete()
        self._proceso: subprocess.Popen | None = None
        self._cola: queue.Queue[str | None] = queue.Queue()
        self._hilo: threading.Thread | None = None
        self._degradado: str | None = None
        self._cerrado = False
        self._respuestas_ok = 0

    # ---- Entrada y salida -------------------------------------------------

    def _escribir(self, mensaje: object) -> None:
        self.salida.write(json.dumps(mensaje, ensure_ascii=False) + "\n")
        self.salida.flush()

    def _leer_motor(self, proceso: subprocess.Popen) -> None:
        assert proceso.stdout is not None
        for linea in proceso.stdout:
            self._cola.put(linea)
        self._cola.put(None)

    # ---- Ciclo de vida del motor -----------------------------------------

    def _arrancar_motor(self) -> bool:
        if self._proceso is not None:
            if self._proceso.poll() is None:
                return True
            # Murió: no se reintenta en cada mensaje. Un motor roto no se arregla reintentando,
            # y reintentar sería un proceso por llamada.
            self._proceso = None
        if self.motor.disponible is False:
            return False
        try:
            self._proceso = subprocess.Popen(  # noqa: S603 - comando explícito, sin shell
                list(self.motor.comando),
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=None,
                text=True,
                encoding="utf-8",
                bufsize=1,
            )
        except OSError as exc:
            self._degradar(f"{SIN_MOTOR}: no se pudo arrancar el motor ({exc})")
            return False
        self._hilo = threading.Thread(target=self._leer_motor, args=(self._proceso,), daemon=True)
        self._hilo.start()
        _traza("motor arrancado")
        return True

    def _degradar(self, motivo: str) -> None:
        """El **primer** motivo es el diagnóstico; los siguientes son síntomas.

        En Windows el hijo puede tardar en salir: `poll()` todavía lo ve vivo cuando su tubería ya
        no acepta escrituras, y esa escritura fallida llegaba después y sustituía «no llegó a
        responder» por «cerró la entrada». Se conserva el primero.
        """

        if self._degradado is None:
            self._degradado = motivo
        self.motor.marcar_fallo(self._degradado)
        _traza(motivo)

    def _enviar_al_motor(self, mensaje: object) -> bool:
        if self._proceso is None or self._proceso.stdin is None:
            return False
        try:
            self._proceso.stdin.write(json.dumps(mensaje, ensure_ascii=False) + "\n")
            self._proceso.stdin.flush()
        except (BrokenPipeError, ValueError, OSError) as exc:
            self._degradar(self._motivo_de_escritura(exc))
            return False
        return True

    def _esperar(self, ident: object) -> dict | None:
        while True:
            try:
                linea = self._cola.get(timeout=ESPERA_MOTOR)
            except queue.Empty:
                self._degradar(f"{SIN_RESPUESTA}: el motor no contestó a tiempo")
                return None
            if linea is None:
                self._degradar(self._motivo_de_cierre())
                return None
            try:
                mensaje = json.loads(linea)
            except ValueError:
                _traza(f"el motor escribió una línea que no es JSON: {linea.strip()[:120]}")
                continue
            if (
                isinstance(mensaje, dict)
                and mensaje.get("id") == ident
                and ("result" in mensaje or "error" in mensaje)
            ):
                self._respuestas_ok += 1
                self.motor.marcar_disponible()
                return mensaje
            self._escribir(mensaje)

    def _motivo_de_escritura(self, exc: BaseException) -> str:
        """Sin ninguna respuesta buena, el motor no estaba; con alguna, se cayó a mitad."""

        if self._respuestas_ok == 0:
            return f"{SIN_MOTOR}: el motor no llegó a responder ({exc})"
        return f"{SIN_RESPUESTA}: el motor cerró la entrada ({exc})"

    def _motivo_de_cierre(self) -> str:
        """Sin ninguna respuesta buena, el motor no estaba; con alguna, se cayó a mitad."""

        codigo = None
        if self._proceso is not None:
            codigo = self._proceso.poll()
        if self._respuestas_ok == 0:
            detalle = f" (código {codigo})" if codigo is not None else ""
            return f"{SIN_MOTOR}: el motor no llegó a responder{detalle}"
        return f"{SIN_RESPUESTA}: el motor cerró la salida"

    def _delegar(self, mensaje: dict) -> dict | None:
        """Reenvía y devuelve la respuesta. `None` = no hay motor o no contestó."""

        if not self._arrancar_motor():
            return None
        if not self._enviar_al_motor(mensaje):
            return None
        return self._esperar(mensaje.get("id"))

    # ---- Herramientas propias --------------------------------------------

    def esta_arrancado(self) -> bool:
        """Motor en marcha de verdad: alguna respuesta buena y el proceso vivo.

        `poll()` a secas no vale: en Windows un hijo que ya no puede escribir sigue apareciendo
        vivo un instante, y decir «arrancado» ahí es mentir al que pregunta.
        """

        return (
            self._respuestas_ok > 0 and self._proceso is not None and self._proceso.poll() is None
        )

    def _estado_del_paquete(self, ident: object) -> dict:
        arrancado = self.esta_arrancado()
        if arrancado:
            # Preguntar la versión arranca un intérprete: se hace solo aquí, cuando se pregunta.
            self.motor.version_real()
        motor = self.motor.estado(arrancado=arrancado)
        if arrancado:
            siguiente = (
                "El motor está en marcha: si una herramienta pide sesión, ejecuta "
                "`campus login` en una terminal o pide instrucciones para abrir el acceso "
                "oficial en el navegador."
            )
        elif self.motor.disponible is False:
            siguiente = (
                "No se pudo arrancar el motor local. Instálalo con el instalador del proyecto "
                "y vuelve a abrir ChatGPT Desktop; este paquete no descarga ni instala nada."
            )
        else:
            siguiente = (
                "El motor todavía no se ha usado en esta sesión, así que no se ha arrancado: "
                "pide una lectura del Campus y arrancará. Si no lo tienes instalado, hazlo con "
                "el instalador del proyecto."
            )
        datos = {
            "paquete": {"nombre": NOMBRE_SERVIDOR, "version": self.version},
            "motor": motor,
            "siguiente_paso": siguiente,
        }
        return _texto(ident, json.dumps(datos, ensure_ascii=False, indent=2))

    def _instrucciones(self, ident: object) -> dict:
        try:
            texto = INSTRUCCIONES.read_text(encoding="utf-8")
        except OSError:
            return _error(
                ident,
                CODIGO_ERROR_SERVIDOR,
                "Las instrucciones no están en el paquete.",
                {"motivo": "instrucciones_ausentes", "ruta_esperada": str(INSTRUCCIONES.name)},
            )
        return _texto(ident, texto)

    # ---- Mensajes --------------------------------------------------------

    def _initialize(self, mensaje: dict) -> dict:
        respuesta = self._delegar(mensaje)
        if respuesta is not None and "result" in respuesta:
            return respuesta
        if respuesta is not None:
            self._degradar(f"{SIN_MOTOR}: el motor rechazó initialize")
        parametros = mensaje.get("params") or {}
        return {
            "jsonrpc": "2.0",
            "id": mensaje.get("id"),
            "result": {
                "protocolVersion": parametros.get("protocolVersion") or PROTOCOLO_POR_DEFECTO,
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": NOMBRE_SERVIDOR, "version": self.version},
            },
        }

    def _tools_list(self, mensaje: dict) -> dict:
        respuesta = self._delegar(mensaje)
        heredadas: list[object] = []
        if respuesta is not None and "result" in respuesta:
            heredadas = list((respuesta.get("result") or {}).get("tools") or [])
        elif respuesta is not None:
            self._degradar(f"{SIN_MOTOR}: el motor rechazó tools/list")
        ya_publicadas = {
            herramienta.get("name") for herramienta in heredadas if isinstance(herramienta, dict)
        }
        propias = [
            herramienta
            for herramienta in HERRAMIENTAS_LOCALES
            if herramienta["name"] not in ya_publicadas
        ]
        return {
            "jsonrpc": "2.0",
            "id": mensaje.get("id"),
            "result": {"tools": [*heredadas, *propias]},
        }

    def _tools_call(self, mensaje: dict) -> dict:
        parametros = mensaje.get("params") or {}
        nombre = parametros.get("name")
        if nombre == "campus_plugin_estado":
            return self._estado_del_paquete(mensaje.get("id"))
        if nombre == "campus_plugin_instrucciones":
            return self._instrucciones(mensaje.get("id"))
        respuesta = self._delegar(mensaje)
        if respuesta is not None:
            return respuesta
        return _error(
            mensaje.get("id"),
            CODIGO_ERROR_SERVIDOR,
            "El motor local de Campus USC no está disponible; no se ejecutó la herramienta.",
            {
                "motivo": self._degradado or SIN_MOTOR,
                "herramienta": nombre,
                "datos_del_motor": self.motor.estado(arrancado=self.esta_arrancado()),
            },
        )

    def atender(self, mensaje: dict) -> dict | None:
        metodo = mensaje.get("method")
        ident = mensaje.get("id")
        if metodo is None:
            # Respuesta del cliente a una petición nuestra: el paquete no pregunta nada.
            return None
        if ident is None:
            self._delegar_notificacion(mensaje)
            return None
        if metodo == "initialize":
            return self._initialize(mensaje)
        if metodo == "tools/list":
            return self._tools_list(mensaje)
        if metodo == "tools/call":
            return self._tools_call(mensaje)
        if metodo == "ping":
            return {"jsonrpc": "2.0", "id": ident, "result": {}}
        respuesta = self._delegar(mensaje)
        if respuesta is not None:
            return respuesta
        return _error(
            ident,
            CODIGO_METODO_DESCONOCIDO,
            f"Sin motor local, el paquete no puede atender `{metodo}`.",
            {"motivo": self._degradado or SIN_MOTOR, "metodo": metodo},
        )

    def _delegar_notificacion(self, mensaje: dict) -> None:
        if not self._arrancar_motor():
            return
        self._enviar_al_motor(mensaje)

    # ---- Bucle -----------------------------------------------------------

    def servir(self) -> int:
        _traza(f"arranque; motor={self.motor.origen}; sin arrancarlo todavía")
        for linea in self.entrada:
            linea = linea.strip()
            if not linea:
                continue
            try:
                mensaje = json.loads(linea)
            except ValueError:
                self._escribir(_error(None, CODIGO_JSON_INVALIDO, "Línea JSON inválida."))
                continue
            if isinstance(mensaje, list):
                respuestas = [
                    respuesta
                    for elemento in mensaje
                    if isinstance(elemento, dict)
                    for respuesta in [self.atender(elemento)]
                    if respuesta is not None
                ]
                if respuestas:
                    self._escribir(respuestas)
                continue
            if not isinstance(mensaje, dict):
                self._escribir(_error(None, CODIGO_PETICION_INVALIDA, "Mensaje no es un objeto."))
                continue
            respuesta = self.atender(mensaje)
            if respuesta is not None:
                self._escribir(respuesta)
        self.cerrar()
        return 0

    def cerrar(self) -> None:
        if self._cerrado:
            return
        self._cerrado = True
        if self._proceso is None:
            return
        try:
            if self._proceso.stdin is not None:
                self._proceso.stdin.close()
        except OSError:
            pass
        # El cierre de stdin es la señal de fin para el motor: se le da tiempo a terminar
        # (y a vaciar lo que tenga escrito) antes de matarlo.
        try:
            self._proceso.wait(timeout=10)
            return
        except (OSError, subprocess.SubprocessError):
            pass
        try:
            self._proceso.terminate()
            self._proceso.wait(timeout=5)
        except (OSError, subprocess.SubprocessError):
            self._proceso.kill()


def _configurar_flux(entrada, salida) -> None:
    """UTF-8 explícito: en Windows la consola no es UTF-8 y el protocolo sí."""

    for flujo in (entrada, salida):
        reconfigurar = getattr(flujo, "reconfigure", None)
        if reconfigurar is None:
            continue
        with contextlib.suppress(ValueError, OSError):
            reconfigurar(encoding="utf-8", newline="\n")


def main() -> int:
    _configurar_flux(sys.stdin, sys.stdout)
    proxy = Proxy(motor_local.plan(), sys.stdin, sys.stdout)
    try:
        return proxy.servir()
    except KeyboardInterrupt:
        proxy.cerrar()
        return 130
