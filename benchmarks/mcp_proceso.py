#!/usr/bin/env python3
"""El proceso MCP entero, medido: arranque, reposo, consultas, descarga y cierre.

`benchmarks/rutas_calientes.py` mide una llamada dentro del proceso. Esto mide **el
proceso**: lo lanza como lo lanza un cliente real (stdio, JSON-RPC por líneas), habla
`initialize` y `tools/list` de verdad, y mira lo que el sistema operativo dice de él
—RSS, PSS donde exista, CPU acumulada, cambios de contexto— mientras está quieto y
mientras trabaja.

Qué responde:

* cuánto tarda un arranque en frío hasta contestar `initialize` y hasta tener
  `tools/list` (y cuántas herramientas hay, para que un recorte de inventario no pase
  inadvertido);
* cuánta memoria ocupa en reposo y cuánta CPU quema sin que nadie le hable (lo
  esperado es 0 %: el proceso debe estar bloqueado leyendo la entrada estándar);
* la latencia p50/p95 y la memoria pico al consultar, al descargar un archivo grande,
  al encontrarse un token revocado, al cancelar una petición y con dos clientes;
* qué procesos cuelgan del servidor (debe ser ninguno: ni Chromium, ni GUI) y si se
  abrió algún socket de verdad (no debe abrirse ninguno sin que se lo pidan).

La red no se toca: el hijo sustituye el transporte HTTP de `httpx` por el Campus
sintético de `mcp/tests/seguridad/moodle_sintetico.py` (dos alumnas ficticias, sin
credenciales reales). No se relaja ninguna validación: lo que se intercepta es el
transporte, así que `validate_usc_url` sigue exigiendo `https` y `*.usc.es` y cualquier
conexión real que ocurriera se registra como fallo.

Uso:

    python3 benchmarks/mcp_proceso.py                    # tabla legible, 60 s de reposo
    python3 benchmarks/mcp_proceso.py --json             # para el resumen de CI
    python3 benchmarks/mcp_proceso.py --check            # falla si se sale del límite
    python3 benchmarks/mcp_proceso.py --etiqueta antes --json > antes.json
    python3 benchmarks/mcp_proceso.py --comparar antes.json despues.json

Los límites son deliberadamente flojos: una máquina de CI es lenta y compartida, y esto
está para cazar una regresión de orden de magnitud, no un 5 %.
"""

from __future__ import annotations

import argparse
import atexit
import contextlib
import json
import os
import platform
import queue
import shlex
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent


def pico_rss_mb() -> float | None:
    """Pico de memoria residente de **este** proceso, en MB; `None` si no se puede medir.

    En POSIX sale de `resource` (máximo histórico del propio proceso, que es lo único que
    no se puede «comprimir» cuando la máquina está cargada). En Windows no hay `resource`:
    el módulo no existe, y por eso el banco fallaba allí. Se usa `PeakWorkingSetSize` de
    `Win32_Process`, que es la misma magnitud expresada en bytes; si la consulta falla, se
    devuelve `None` en vez de inventar un número.
    """

    if sys.platform == "win32":  # pragma: no cover - no hay Windows en este equipo
        guion = (
            'Get-CimInstance Win32_Process -Filter "ProcessId='
            f'{os.getpid()}" | Select-Object -ExpandProperty PeakWorkingSetSize'
        )
        try:
            salida = subprocess.run(
                ["powershell", "-NoProfile", "-NonInteractive", "-Command", guion],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                check=False,
                timeout=60,
            )
            return round(int(salida.stdout.strip()) / 1048576, 1)
        except (OSError, ValueError, subprocess.SubprocessError):
            return None
    import resource

    pico = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    return round(pico / 1048576 if sys.platform == "darwin" else pico / 1024, 1)


SERVIDOR_SINTETICO = ROOT / "mcp" / "tests" / "seguridad"

# Versión de protocolo que anuncia el cliente. El servidor responde con la suya y esa
# es la que se guarda en el informe.
PROTOCOLO_CLIENTE = "2025-11-25"

# Herramientas del inventario congelado (#33). Si un cambio deja menos, se avisa: este
# banco no decide recortar la superficie, solo mide.
HERRAMIENTAS_ESPERADAS = 100

# Las consultas que se ejercitan en la fase de consultas. Un piloto de fuera (el de Rust,
# por ejemplo) expone menos herramientas: el informe guarda cuántas **expone** y cuáles
# **se ejercitaron**, y `--comparar` se niega a enfrentar superficies distintas. Cuatro
# herramientas contra cien no se comparan ni se presentan como si fueran lo mismo.
PERFIL_POR_DEFECTO: tuple[tuple[str, dict[str, Any]], ...] = (
    ("auth_status", {}),
    ("list_courses", {}),
    ("list_course_contents", {"course_id": 101}),
    ("describe_mcp_usc", {}),
)


def _perfil(ruta: Path | None) -> tuple[tuple[str, dict[str, Any]], ...]:
    """Las consultas del perfil, o las de por defecto si no hay fichero."""

    if ruta is None:
        return PERFIL_POR_DEFECTO
    datos = json.loads(ruta.read_text(encoding="utf-8"))
    entradas = datos.get("herramientas") if isinstance(datos, dict) else None
    if not isinstance(entradas, list) or not entradas:
        raise SystemExit(f"el perfil {ruta} no trae una lista «herramientas»")
    perfil: list[tuple[str, dict[str, Any]]] = []
    for entrada in entradas:
        if isinstance(entrada, str):
            perfil.append((entrada, {}))
        elif isinstance(entrada, dict) and entrada.get("nombre"):
            perfil.append((str(entrada["nombre"]), dict(entrada.get("argumentos") or {})))
        else:
            raise SystemExit(f"entrada de perfil no válida: {entrada!r}")
    return tuple(perfil)


# Presupuestos para `--check`. Nombre -> (máximo, unidad, nota).
LIMITES = {
    "arranque_ms": (2500.0, "ms", "initialize + tools/list en frío"),
    "rss_reposo_mb": (140.0, "MB", "mediana del residente en reposo"),
    "cpu_reposo_pct": (2.0, "% de un núcleo", "CPU durante la ventana de reposo"),
    "memoria_pico_descarga_mb": (400.0, "MB", "pico del residente con una descarga de 20 MB"),
    "procesos_extra": (0, "procesos", "hijos del servidor (Chromium, GUI)"),
    "conexiones_reales": (0, "conexiones", "sockets abiertos durante arranque/listado"),
    "latencia_p95_ms": (250.0, "ms", "p95 de una consulta con el Campus sintético"),
}

# Cada sistema se mide con la métrica que el sistema tiene, y se calibra con su propio
# presupuesto: no se compara un arranque en un runner de Linux con el de un Mac. macOS
# salió de esta máquina; Linux y Windows son la primera calibración, holgada a propósito
# hasta que el CI de esos dos sistemas dé números propios (ver docs/recursos-mcp.md).
LIMITES_POR_SISTEMA: dict[str, dict[str, float]] = {
    "Darwin": {
        "arranque_ms": 2500.0,
        "rss_reposo_mb": 140.0,
        "cpu_reposo_pct": 2.0,
        "memoria_pico_descarga_mb": 400.0,
        "latencia_p95_ms": 250.0,
    },
    "Linux": {
        "arranque_ms": 4000.0,
        "rss_reposo_mb": 170.0,
        "cpu_reposo_pct": 3.0,
        "memoria_pico_descarga_mb": 500.0,
        "latencia_p95_ms": 400.0,
    },
    "Windows": {
        "arranque_ms": 6000.0,
        "rss_reposo_mb": 200.0,
        "cpu_reposo_pct": 3.0,
        "memoria_pico_descarga_mb": 550.0,
        "latencia_p95_ms": 600.0,
    },
}


def _presupuestos(sistema: str, ruta: Path | None = None) -> dict[str, float]:
    """Los topes de este sistema, del fichero si lo hay y del valor por defecto si no."""

    valores = {clave: datos[0] for clave, datos in LIMITES.items() if clave != "procesos_extra"}
    valores.update(LIMITES_POR_SISTEMA.get(sistema, {}))
    if ruta is not None:
        cargados = json.loads(ruta.read_text(encoding="utf-8"))
        for clave, valor in cargados.items():
            if clave in LIMITES:
                valores[clave] = float(valor)
    return valores


def _metricas(sistema: str) -> dict[str, Any]:
    """Qué se puede medir aquí y con qué nombre. Comparar entre sistemas es un error."""

    if sistema == "Windows":
        memoria = "working set (bytes privados residentes, Win32_Process)"
        pss = "no disponible: Windows no expone PSS; se informa working set"
        cambios = "no disponible: no hay contador de cambios de contexto por proceso"
    elif sistema == "Darwin":
        memoria = "RSS (residente, ps)"
        pss = "no disponible: macOS necesita task_for_pid con privilegios para el footprint"
        cambios = "no disponible sin `powermetrics` (requiere root)"
    else:
        memoria = "RSS (residente, /proc)"
        pss = "disponible: /proc/<pid>/smaps_rollup (Pss)"
        cambios = "disponible: /proc/<pid>/status (voluntary + nonvoluntary)"
    return {
        "memoria": memoria,
        "pss": pss,
        "cambios_contexto": cambios,
        "comparacion_entre_sistemas": (
            "no permitida: RSS, working set y PSS no son la misma magnitud"
        ),
    }


# --------------------------------------------------------------------------------------
# Cliente MCP por stdio (JSON-RPC 2.0, un mensaje por línea)
# --------------------------------------------------------------------------------------


class ErrorProtocolo(RuntimeError):
    """El servidor contestó `error` o no contestó a tiempo."""


class Cliente:
    """Habla con un servidor MCP stdio como lo haría un cliente de escritorio."""

    def __init__(self, proceso: subprocess.Popen[bytes]) -> None:
        self.proceso = proceso
        self._buzones: dict[int, queue.Queue[dict[str, Any]]] = {}
        self._siguiente = 0
        self._candado = threading.Lock()
        self.stderr: list[str] = []
        threading.Thread(target=self._leer_salida, daemon=True).start()
        threading.Thread(target=self._leer_errores, daemon=True).start()

    def _leer_salida(self) -> None:
        assert self.proceso.stdout is not None
        for crudo in self.proceso.stdout:
            linea = crudo.decode("utf-8", "replace").strip()
            if not linea:
                continue
            try:
                mensaje = json.loads(linea)
            except json.JSONDecodeError:
                continue
            ident = mensaje.get("id")
            if ident is None:
                continue
            with self._candado:
                buzon = self._buzones.get(ident)
            if buzon is not None:
                buzon.put(mensaje)

    def _leer_errores(self) -> None:
        assert self.proceso.stderr is not None
        for crudo in self.proceso.stderr:
            self.stderr.append(crudo.decode("utf-8", "replace").rstrip())

    def _enviar(self, mensaje: dict[str, Any]) -> None:
        assert self.proceso.stdin is not None
        datos = json.dumps(mensaje).encode("utf-8") + b"\n"
        self.proceso.stdin.write(datos)
        self.proceso.stdin.flush()

    def notificar(self, metodo: str, params: dict[str, Any] | None = None) -> None:
        mensaje: dict[str, Any] = {"jsonrpc": "2.0", "method": metodo}
        if params is not None:
            mensaje["params"] = params
        self._enviar(mensaje)

    def peticion(
        self, metodo: str, params: dict[str, Any] | None = None, *, timeout: float = 60.0
    ) -> dict[str, Any]:
        self._siguiente += 1
        ident = self._siguiente
        buzon: queue.Queue[dict[str, Any]] = queue.Queue()
        with self._candado:
            self._buzones[ident] = buzon
        mensaje: dict[str, Any] = {"jsonrpc": "2.0", "id": ident, "method": metodo}
        if params is not None:
            mensaje["params"] = params
        try:
            self._enviar(mensaje)
            try:
                respuesta = buzon.get(timeout=timeout)
            except queue.Empty:
                raise ErrorProtocolo(f"sin respuesta a {metodo} en {timeout:.0f} s") from None
        finally:
            with self._candado:
                self._buzones.pop(ident, None)
        if "error" in respuesta:
            raise ErrorProtocolo(f"{metodo}: {respuesta['error']}")
        return respuesta.get("result") or {}

    def llamar(
        self, herramienta: str, argumentos: dict[str, Any] | None = None, **kw: Any
    ) -> dict[str, Any]:
        return self.peticion(
            "tools/call",
            {"name": herramienta, "arguments": argumentos or {}},
            **kw,
        )

    def enviar_sin_esperar(self, metodo: str, params: dict[str, Any] | None = None) -> int:
        """Manda una petición y devuelve su id sin esperar la respuesta.

        Es lo que hace falta para cancelar: el id tiene que ser único, porque el
        servidor asocia la cancelación a ese número y reutilizarlo cancelaría la
        petición siguiente.
        """

        self._siguiente += 1
        ident = self._siguiente
        buzon: queue.Queue[dict[str, Any]] = queue.Queue()
        with self._candado:
            self._buzones[ident] = buzon
        mensaje: dict[str, Any] = {"jsonrpc": "2.0", "id": ident, "method": metodo}
        if params is not None:
            mensaje["params"] = params
        self._enviar(mensaje)
        return ident

    def cerrar_entrada(self) -> None:
        if self.proceso.stdin is not None:
            with contextlib.suppress(OSError):
                self.proceso.stdin.close()


def _texto(resultado: dict[str, Any]) -> Any:
    """El JSON que el servidor devolvió dentro del contenido de la herramienta."""

    for bloque in resultado.get("content") or []:
        if isinstance(bloque, dict) and bloque.get("type") == "text":
            try:
                return json.loads(bloque.get("text") or "null")
            except json.JSONDecodeError:
                return bloque.get("text")
    if "structuredContent" in resultado:
        return resultado["structuredContent"]
    return resultado


# --------------------------------------------------------------------------------------
# Lo que el sistema operativo dice del proceso
# --------------------------------------------------------------------------------------


#: Direcciones que no son «salir a la red»: el propio equipo y el autotubo de `asyncio`.
LOOPBACK = frozenset({"127.0.0.1", "::1", "localhost"})


def conexion_externa(direccion: Any) -> str | None:
    """La dirección, si es una conexión **fuera** de loopback; `None` si es local.

    El banco quiere demostrar que el servidor no abre red. Contar cualquier socket no vale:
    en Windows, `asyncio` implementa su autotubo con un `socketpair` que por debajo es una
    conexión TCP a 127.0.0.1, y sin este filtro el informe diría «una conexión real» en cada
    arranque de Windows. Es el mismo falso positivo que #34 documentó para `asyncio` en las
    pruebas del prototipo modular.
    """

    if not isinstance(direccion, tuple) or not direccion:
        return None
    host = str(direccion[0])
    if host in LOOPBACK:
        return None
    puerto = direccion[1] if len(direccion) > 1 else ""
    return f"{host}:{puerto}"


def _tabla_procesos() -> dict[int, tuple[int, int, float]]:
    """pid -> (ppid, RSS en kB, CPU acumulada en segundos). POSIX vía `ps`."""

    if os.name == "nt":  # pragma: no cover - la matriz de CI lo cubre en Windows
        return _tabla_windows()
    salida = subprocess.run(
        ["ps", "-eo", "pid=,ppid=,rss=,time="],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    ).stdout
    tabla: dict[int, tuple[int, int, float]] = {}
    for linea in salida.splitlines():
        partes = linea.split()
        if len(partes) < 4:
            continue
        try:
            pid, ppid, rss = int(partes[0]), int(partes[1]), int(partes[2])
        except ValueError:
            continue
        tabla[pid] = (ppid, rss, _segundos_cpu(partes[3]))
    return tabla


def _segundos_cpu(valor: str) -> float:
    """`ps -o time` en segundos: `1:02.34`, `01:02:03` o `12.3`."""

    trozos = valor.split(":")
    try:
        numeros = [float(trozo) for trozo in trozos]
    except ValueError:
        return 0.0
    segundos = 0.0
    for numero in numeros:
        segundos = segundos * 60 + numero
    return segundos


def _tabla_windows() -> dict[int, tuple[int, int, float]]:  # pragma: no cover
    """Windows: una consulta a `Win32_Process`, que ya trae memoria y tiempo de CPU.

    Se evita `ctypes` a propósito: el working set, el tiempo de núcleo y el de usuario
    están en la misma clase WMI, así que una sola consulta da el árbol entero sin
    `OpenProcess`/`GetProcessMemoryInfo` y sin depender de la firma de una estructura.
    """

    guion = (
        "Get-CimInstance Win32_Process | ForEach-Object { "
        "'{0} {1} {2} {3} {4}' -f $_.ProcessId, $_.ParentProcessId, "
        "$_.WorkingSetSize, $_.KernelModeTime, $_.UserModeTime }"
    )
    salida = subprocess.run(
        ["powershell", "-NoProfile", "-NonInteractive", "-Command", guion],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    ).stdout
    tabla: dict[int, tuple[int, int, float]] = {}
    for linea in salida.splitlines():
        partes = linea.split()
        if len(partes) != 5:
            continue
        try:
            pid, ppid = int(partes[0]), int(partes[1])
            working_set = int(partes[2])
            kernel = int(partes[3])
            usuario = int(partes[4])
        except ValueError:
            continue
        # Win32_Process da el working set en bytes y los tiempos en unidades de 100 ns.
        tabla[pid] = (ppid, working_set // 1024, (kernel + usuario) / 10_000_000)
    return tabla


def _arbol(pid: int, tabla: dict[int, tuple[int, int, float]]) -> list[int]:
    """El proceso y todos sus descendientes."""

    hijos: dict[int, list[int]] = {}
    for otro, (padre, _rss, _cpu) in tabla.items():
        hijos.setdefault(padre, []).append(otro)
    vistos = [pid]
    pendientes = list(hijos.get(pid, []))
    while pendientes:
        actual = pendientes.pop()
        if actual in vistos:
            continue
        vistos.append(actual)
        pendientes.extend(hijos.get(actual, []))
    return vistos


def _rss_kb(pid: int, tabla: dict[int, tuple[int, int, float]]) -> int:
    entrada = tabla.get(pid)
    return entrada[1] if entrada else 0


def _cpu_segundos(pid: int, tabla: dict[int, tuple[int, int, float]]) -> float:
    entrada = tabla.get(pid)
    return entrada[2] if entrada else 0.0


def _pss_kb(pid: int) -> int | None:
    """PSS cuando el sistema lo ofrece (Linux). En macOS y Windows, `None`."""

    try:
        with open(f"/proc/{pid}/smaps_rollup", encoding="utf-8") as archivo:
            for linea in archivo:
                if linea.startswith("Pss:"):
                    return int(linea.split()[1])
    except (OSError, ValueError):
        return None
    return None


def _cambios_contexto(pid: int) -> int | None:
    """Cambios de contexto voluntarios + involuntarios (Linux); en otro sitio, `None`."""

    voluntarios = involuntarios = None
    try:
        with open(f"/proc/{pid}/status", encoding="utf-8") as archivo:
            for linea in archivo:
                if linea.startswith("voluntary_ctxt_switches:"):
                    voluntarios = int(linea.split()[1])
                elif linea.startswith("nonvoluntary_ctxt_switches:"):
                    involuntarios = int(linea.split()[1])
    except (OSError, ValueError, IndexError):
        return None
    if voluntarios is None and involuntarios is None:
        return None
    return (voluntarios or 0) + (involuntarios or 0)


def _nombres_procesos(pids: list[int]) -> dict[int, str]:
    if os.name == "nt":  # pragma: no cover
        return {}
    nombres: dict[int, str] = {}
    for pid in pids:
        salida = subprocess.run(
            ["ps", "-o", "comm=", "-p", str(pid)],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        ).stdout.strip()
        if salida:
            nombres[pid] = salida
    return nombres


COSAS_DE_GUI = ("chromium", "chrome", "playwright", "electron", "Chrome", "firefox", "webkit")


class Muestreador:
    """Muestrea RSS/CPU del árbol del servidor en un hilo, para ver el pico."""

    def __init__(self, pid: int, intervalo: float = 0.05) -> None:
        self.pid = pid
        self.intervalo = intervalo
        self.muestras: list[int] = []
        self._parar = threading.Event()
        self._hilo = threading.Thread(target=self._correr, daemon=True)

    def _correr(self) -> None:
        while not self._parar.is_set():
            tabla = _tabla_procesos()
            self.muestras.append(sum(_rss_kb(pid, tabla) for pid in _arbol(self.pid, tabla)))
            self._parar.wait(self.intervalo)

    def __enter__(self) -> Muestreador:
        self._hilo.start()
        return self

    def __exit__(self, *_excepcion: object) -> None:
        self._parar.set()
        self._hilo.join(timeout=2.0)

    @property
    def pico_mb(self) -> float:
        return max(self.muestras) / 1024 if self.muestras else 0.0

    @property
    def base_mb(self) -> float:
        return self.muestras[0] / 1024 if self.muestras else 0.0


def _entorno_sintetico(carpeta: Path) -> dict[str, str]:
    """Un entorno limpio: sin credenciales, sin caché previa, sin tocar el host."""

    entorno = {
        clave: valor
        for clave, valor in os.environ.items()
        if not clave.upper().startswith(("USC_", "MCP_USC_", "LOG_"))
    }
    for nombre in ("HOME", "USERPROFILE", "TMPDIR", "TEMP", "TMP"):
        if nombre in entorno:
            entorno.pop(nombre, None)
    entorno.update(
        {
            "HOME": str(carpeta),
            "USERPROFILE": str(carpeta),
            "TMPDIR": str(carpeta),
            "XDG_CONFIG_HOME": str(carpeta / "config"),
            "XDG_DATA_HOME": str(carpeta / "data"),
            "XDG_CACHE_HOME": str(carpeta / "cache"),
            # Una credencial ficticia: el Campus sintético la acepta y ninguna real existe.
            "USC_MOODLE_TOKEN": "tok-ada-0000000000000000000000000000",
            "USC_DOWNLOAD_ROOT": str(carpeta / "descargas"),
            "USC_BROWSER_PROFILE": str(carpeta / "perfil"),
            "PYTHONHASHSEED": "0",
            "PYTHONDONTWRITEBYTECODE": "1",
        }
    )
    return entorno


def _lanzar(
    carpeta: Path,
    tamano_descarga: int,
    retraso: float,
    revocar: bool = False,
    comando: list[str] | None = None,
) -> tuple[subprocess.Popen[bytes], Path]:
    """Lanza el servidor a medir: el de este repositorio o uno de fuera (`--comando`)."""

    diagnostico = carpeta / "diagnostico-servidor.json"
    entorno = _entorno_sintetico(carpeta)
    entorno["MCP_BENCH_DIAG"] = str(diagnostico)
    entorno["MCP_BENCH_GRANDE"] = str(tamano_descarga)
    entorno["MCP_BENCH_RETRASO"] = str(retraso)
    if revocar:
        entorno["MCP_BENCH_REVOCAR"] = "1"
    orden = comando or [sys.executable, str(Path(__file__).resolve()), "--servidor"]
    proceso = subprocess.Popen(
        orden,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        cwd=str(ROOT),
        env=entorno,
    )
    return proceso, diagnostico


# --------------------------------------------------------------------------------------
# Modo servidor: el proceso medido
# --------------------------------------------------------------------------------------


def _servidor() -> int:  # pragma: no cover - se ejecuta en el proceso hijo
    """Arranca `mcp-usc` con el Campus sintético delante y deja su diagnóstico al salir."""

    sys.path.insert(0, str(SERVIDOR_SINTETICO))

    import httpx
    import moodle_sintetico

    tamano_grande = int(os.getenv("MCP_BENCH_GRANDE", "20000000"))
    retraso = float(os.getenv("MCP_BENCH_RETRASO", "0"))
    moodle = moodle_sintetico.MoodleSintetico()
    if os.getenv("MCP_BENCH_REVOCAR") == "1":
        # El Campus sintético deja de aceptar el token: es el camino de error real de
        # `auth_status`, con la misma validación que un token caducado de verdad.
        moodle.revocar(moodle.ada)

    # Cualquier conexión real queda registrada: con el transporte sustituido no debería
    # haber ninguna, y si la hay es que algo se salta httpx.
    conexiones: list[str] = []
    conectar_original = None
    try:
        import socket

        conectar_original = socket.socket.connect

        def conectar_registrando(socket_: Any, direccion: Any) -> Any:
            if socket_.family in (socket.AF_INET, socket.AF_INET6):
                externa = conexion_externa(direccion)
                if externa is not None:
                    conexiones.append(externa)
            return conectar_original(socket_, direccion)

        socket.socket.connect = conectar_registrando  # type: ignore[method-assign]
    except Exception:  # noqa: BLE001 - el registro es un extra, no debe impedir medir
        pass

    async def enrutar(request: httpx.Request) -> httpx.Response:
        if retraso:
            import asyncio

            await asyncio.sleep(retraso)
        if "apuntes-grande.txt" in str(request.url):
            return httpx.Response(
                200,
                content=b"relleno " * (tamano_grande // 8),
                headers={"content-type": "text/plain"},
            )
        return moodle.handler(request)

    def manejar_sync(self: httpx.HTTPTransport, request: httpx.Request) -> httpx.Response:
        import asyncio

        return asyncio.run(enrutar(request))

    async def manejar_async(
        self: httpx.AsyncHTTPTransport, request: httpx.Request
    ) -> httpx.Response:
        return await enrutar(request)

    httpx.AsyncHTTPTransport.handle_async_request = manejar_async  # type: ignore[method-assign]
    httpx.HTTPTransport.handle_request = manejar_sync  # type: ignore[method-assign]

    def escribir_diagnostico() -> None:
        ruta = os.getenv("MCP_BENCH_DIAG")
        if not ruta:
            return
        datos = {
            "pico_rss_mb": pico_rss_mb(),
            "modulos": len(sys.modules),
            "conexiones_reales": conexiones,
            "playwright": "playwright" in sys.modules,
            "bs4": "bs4" in sys.modules,
            "pypdf": "pypdf" in sys.modules,
            "peticiones_sinteticas": len(moodle.peticiones),
            "archivos_pedidos": len(moodle.archivos_pedidos),
        }
        Path(ruta).write_text(json.dumps(datos, indent=2), encoding="utf-8")

    atexit.register(escribir_diagnostico)

    from mcp_usc.server import run

    run()
    return 0


# --------------------------------------------------------------------------------------
# Orquestador
# --------------------------------------------------------------------------------------


def _maquina() -> dict[str, Any]:
    datos: dict[str, Any] = {
        "sistema": platform.system(),
        "version": platform.release(),
        "arquitectura": platform.machine(),
        "python": platform.python_version(),
        "procesadores": os.cpu_count(),
    }
    if platform.system() == "Darwin":
        for clave, comando in (
            ("modelo", ["sysctl", "-n", "machdep.cpu.brand_string"]),
            ("memoria_gb", ["sysctl", "-n", "hw.memsize"]),
        ):
            salida = subprocess.run(
                comando, capture_output=True, text=True, check=False
            ).stdout.strip()
            if salida:
                datos[clave] = round(int(salida) / 1024**3, 1) if clave == "memoria_gb" else salida
    elif Path("/proc/cpuinfo").exists():
        for linea in (
            Path("/proc/cpuinfo").read_text(encoding="utf-8", errors="replace").splitlines()
        ):
            if linea.startswith("model name"):
                datos["modelo"] = linea.split(":", 1)[1].strip()
                break
        memoria = Path("/proc/meminfo")
        if memoria.exists():
            for linea in memoria.read_text(encoding="utf-8").splitlines():
                if linea.startswith("MemTotal:"):
                    datos["memoria_gb"] = round(int(linea.split()[1]) / 1024**2, 1)
                    break
    return datos


def _entorno_medicion() -> dict[str, Any]:
    """Cómo estaba la máquina. Un número de memoria sin esto no dice nada.

    En macOS y Linux, un proceso quieto con la máquina cargada ve sus páginas
    comprimidas o reclamadas: su RSS baja aunque no haya liberado nada. Medido en un Mac
    con carga 6, el mismo servidor dio 14,7 MB de mediana y 80,5 MB de máximo. Por eso la
    carga viaja en el informe y `fiable` dice si el número se puede citar.
    """

    datos: dict[str, Any] = {}
    try:
        carga = os.getloadavg()
        datos["carga_media"] = [round(valor, 2) for valor in carga]
    except (OSError, AttributeError):
        datos["carga_media"] = None
    nucleos = os.cpu_count() or 1
    carga_uno = (datos["carga_media"] or [0.0])[0]
    datos["nucleos"] = nucleos
    # Media docena de núcleos ocupados ya desordena las latencias y la memoria en reposo.
    datos["fiable"] = carga_uno < max(2.0, nucleos * 0.5)
    if not datos["fiable"]:
        datos["advertencia"] = (
            "máquina cargada: la memoria en reposo y las latencias de este informe son "
            "una cota floja, no una medida limpia"
        )
    return datos


def _rendimiento(valores: list[float]) -> dict[str, float]:
    if not valores:
        return {"p50_ms": 0.0, "p95_ms": 0.0, "max_ms": 0.0, "n": 0}
    ordenados = sorted(valores)
    indice = min(len(ordenados) - 1, int(round(0.95 * (len(ordenados) - 1))))
    return {
        "p50_ms": round(statistics.median(ordenados), 1),
        "p95_ms": round(ordenados[indice], 1),
        "max_ms": round(ordenados[-1], 1),
        "n": len(ordenados),
    }


class Medidor:
    """Lanza servidores reales y mide lo que hacen."""

    def __init__(
        self,
        carpeta: Path,
        tamano_descarga: int,
        comando: list[str] | None = None,
        perfil: list[tuple[str, dict[str, Any]]] | None = None,
    ) -> None:
        self.carpeta = carpeta
        self.tamano_descarga = tamano_descarga
        # Sin `--comando` se mide el servidor de este repositorio, que intercepta el HTTP
        # del Campus sintético dentro del proceso. Un binario de fuera no se puede
        # interceptar desde aquí: con él sólo se hace el nivel A (sin red).
        self.comando = comando
        self.perfil = perfil

    def _arrancar(
        self, nombre: str, *, retraso: float = 0.0, revocar: bool = False
    ) -> tuple[Cliente, dict[str, Any], Path]:
        subcarpeta = self.carpeta / nombre
        subcarpeta.mkdir(parents=True, exist_ok=True)
        proceso, diagnostico = _lanzar(
            subcarpeta, self.tamano_descarga, retraso, revocar, self.comando
        )
        cliente = Cliente(proceso)
        inicio = time.perf_counter()
        resultado = cliente.peticion(
            "initialize",
            {
                "protocolVersion": PROTOCOLO_CLIENTE,
                "capabilities": {},
                "clientInfo": {"name": "banco-mcp-proceso", "version": "1"},
            },
            timeout=60,
        )
        t_initialize = (time.perf_counter() - inicio) * 1000
        cliente.notificar("notifications/initialized")
        listado = cliente.peticion("tools/list", timeout=60)
        t_listado = (time.perf_counter() - inicio) * 1000
        return (
            cliente,
            {
                "initialize_ms": round(t_initialize, 1),
                "tools_list_ms": round(t_listado, 1),
                "herramientas": len(listado.get("tools") or []),
                "protocolo": resultado.get("protocolVersion"),
                "servidor": (resultado.get("serverInfo") or {}).get("name"),
            },
            diagnostico,
        )

    def arranque(self) -> dict[str, Any]:
        cliente, datos, diagnostico = self._arrancar("arranque")
        try:
            recursos = cliente.peticion("resources/list", timeout=30)
            prompts = cliente.peticion("prompts/list", timeout=30)
            datos["recursos"] = len(recursos.get("resources") or [])
            datos["prompts"] = len(prompts.get("prompts") or [])
            tabla = _tabla_procesos()
            datos["procesos"] = [
                nombre for nombre in _nombres_procesos(_arbol(cliente.proceso.pid, tabla)).values()
            ]
            datos["rss_arranque_mb"] = round(
                sum(_rss_kb(pid, tabla) for pid in _arbol(cliente.proceso.pid, tabla)) / 1024, 1
            )
        finally:
            cliente.cerrar_entrada()
            cliente.proceso.wait(timeout=30)
        return datos

    def reposo(self, segundos: int) -> dict[str, Any]:
        cliente, datos, diagnostico = self._arrancar("reposo")
        tabla = _tabla_procesos()
        pids = _arbol(cliente.proceso.pid, tabla)
        cpu_inicio = sum(_cpu_segundos(pid, tabla) for pid in pids)
        cambios_inicio = _cambios_contexto(cliente.proceso.pid)
        muestras: list[int] = []
        pss: list[int] = []
        inicio = time.perf_counter()
        while time.perf_counter() - inicio < segundos:
            tabla = _tabla_procesos()
            arbol = _arbol(cliente.proceso.pid, tabla)
            muestras.append(sum(_rss_kb(pid, tabla) for pid in arbol))
            valor_pss = _pss_kb(cliente.proceso.pid)
            if valor_pss is not None:
                pss.append(valor_pss)
            time.sleep(1.0)
        transcurrido = time.perf_counter() - inicio
        tabla = _tabla_procesos()
        cpu_fin = sum(_cpu_segundos(pid, tabla) for pid in _arbol(cliente.proceso.pid, tabla))
        cpu = max(0.0, cpu_fin - cpu_inicio)
        cambios_fin = _cambios_contexto(cliente.proceso.pid)
        # Una petición después del reposo: el proceso seguía atendiendo, no colgado.
        sigue_vivo = bool(cliente.peticion("tools/list", timeout=30).get("tools"))
        cliente.cerrar_entrada()
        cliente.proceso.wait(timeout=30)
        return {
            "segundos": round(transcurrido, 1),
            "rss_mediana_mb": round(statistics.median(muestras) / 1024, 1) if muestras else 0.0,
            "rss_max_mb": round(max(muestras) / 1024, 1) if muestras else 0.0,
            "rss_min_mb": round(min(muestras) / 1024, 1) if muestras else 0.0,
            "pss_mediana_mb": round(statistics.median(pss) / 1024, 1) if pss else None,
            "cpu_segundos": round(cpu, 3),
            "cpu_pct": round(cpu / transcurrido * 100, 2) if transcurrido else 0.0,
            "cambios_contexto": (
                None
                if cambios_inicio is None or cambios_fin is None
                else cambios_fin - cambios_inicio
            ),
            "atendio_despues": sigue_vivo,
            **{k: v for k, v in datos.items() if k in ("protocolo", "herramientas")},
        }

    def consultas(self, repeticiones: int) -> dict[str, Any]:
        cliente, datos, diagnostico = self._arrancar("consultas")
        fases: dict[str, Any] = {}
        try:
            for herramienta, argumentos in self.perfil or PERFIL_POR_DEFECTO:
                latencias: list[float] = []
                with Muestreador(cliente.proceso.pid) as muestreador:
                    for _ in range(repeticiones):
                        inicio = time.perf_counter()
                        resultado = cliente.llamar(herramienta, argumentos, timeout=120)
                        latencias.append((time.perf_counter() - inicio) * 1000)
                        if resultado.get("isError"):
                            detalle = str(_texto(resultado))[:300]
                            raise ErrorProtocolo(f"{herramienta} devolvió error: {detalle}")
                fases[herramienta] = {
                    **_rendimiento(latencias),
                    "pico_mb": round(muestreador.pico_mb, 1),
                    "base_mb": round(muestreador.base_mb, 1),
                }
        finally:
            cliente.cerrar_entrada()
            cliente.proceso.wait(timeout=30)
        return {"fases": fases, "herramientas": datos["herramientas"]}

    def descarga(self) -> dict[str, Any]:
        cliente, datos, _ = self._arrancar("descarga")
        try:
            listado = _texto(
                cliente.llamar("list_course_resources", {"course_id": 101}, timeout=60)
            )
            ficheros = [
                item
                for item in (listado.get("ficheros") or listado.get("items") or [])
                if isinstance(item, dict)
            ]
            grande = next(
                (
                    item
                    for item in ficheros
                    if "grande" in str(item.get("file_name") or item.get("name") or "")
                ),
                None,
            )
            if grande is None:
                raise ErrorProtocolo(
                    f"la lista sintética no trajo el archivo grande: {json.dumps(listado)[:400]}"
                )
            token = grande.get("resource_token") or grande.get("token")
            if not token:
                raise ErrorProtocolo(f"sin resource_token: {json.dumps(grande)[:400]}")
            with Muestreador(cliente.proceso.pid) as muestreador:
                inicio = time.perf_counter()
                leido = _texto(
                    cliente.llamar("read_course_resource", {"resource_token": token}, timeout=300)
                )
                latencia = (time.perf_counter() - inicio) * 1000
            return {
                "bytes_pedidos": self.tamano_descarga,
                "bytes_leidos": leido.get("downloaded_bytes") if isinstance(leido, dict) else None,
                "ms": round(latencia, 1),
                "pico_mb": round(muestreador.pico_mb, 1),
                "base_mb": round(muestreador.base_mb, 1),
            }
        finally:
            cliente.cerrar_entrada()
            cliente.proceso.wait(timeout=30)

    def auth_revocado(self) -> dict[str, Any]:
        cliente, datos, _ = self._arrancar("auth", revocar=True)
        try:
            inicio = time.perf_counter()
            resultado = cliente.llamar("auth_status", {}, timeout=60)
            latencia = (time.perf_counter() - inicio) * 1000
            texto = _texto(resultado)
            return {
                "ms": round(latencia, 1),
                "es_error": bool(resultado.get("isError")),
                "detalle": str(texto)[:200],
            }
        finally:
            cliente.cerrar_entrada()
            cliente.proceso.wait(timeout=30)

    def cancelacion(self) -> dict[str, Any]:
        cliente, datos, _ = self._arrancar("cancelacion", retraso=0.15)
        try:
            inicio = time.perf_counter()
            ident = cliente.enviar_sin_esperar(
                "tools/call", {"name": "list_courses", "arguments": {}}
            )
            time.sleep(0.05)
            cliente.notificar("notifications/cancelled", {"requestId": ident, "reason": "banco"})
            t_cancelar = (time.perf_counter() - inicio) * 1000
            # Tras cancelar, el servidor tiene que seguir contestando.
            vivo = cliente.peticion("tools/list", timeout=30)
            return {
                "ms_hasta_cancelar": round(t_cancelar, 1),
                "sigue_contestando": bool(vivo.get("tools")),
                "herramientas": len(vivo.get("tools") or []),
            }
        finally:
            cliente.cerrar_entrada()
            cliente.proceso.wait(timeout=30)

    def cierre(self) -> dict[str, Any]:
        cliente, datos, diagnostico = self._arrancar("cierre")
        tabla = _tabla_procesos()
        antes = len(_arbol(cliente.proceso.pid, tabla))
        inicio = time.perf_counter()
        cliente.cerrar_entrada()
        try:
            codigo = cliente.proceso.wait(timeout=30)
        except subprocess.TimeoutExpired:
            cliente.proceso.kill()
            codigo = -9
        t_cierre = (time.perf_counter() - inicio) * 1000
        time.sleep(0.2)
        tabla = _tabla_procesos()
        quedan = [pid for pid in _arbol(cliente.proceso.pid, tabla) if pid != cliente.proceso.pid]
        datos_salida = _leer_diagnostico(diagnostico)
        # El diagnóstico lo escribe el servidor de este repositorio. Con un binario de
        # fuera no hay diagnóstico, y hay que decir qué no se pudo comprobar en vez de
        # dar por bueno lo que nadie miró.
        no_aplicables = (
            []
            if datos_salida
            else [
                "conexiones reales (el servidor de fuera no reporta sockets)",
                "playwright cargado (sin diagnóstico del proceso)",
                "pico de RSS del propio proceso (sin diagnóstico del proceso)",
            ]
        )
        return {
            "ms": round(t_cierre, 1),
            "codigo": codigo,
            "procesos_antes": antes,
            "procesos_huerfanos": quedan,
            "stderr": cliente.stderr[-5:],
            "verificaciones_no_aplicables": no_aplicables,
            **{
                k: datos_salida.get(k)
                for k in (
                    "pico_rss_mb",
                    "modulos",
                    "conexiones_reales",
                    "playwright",
                    "bs4",
                    "pypdf",
                )
            },
        }

    def dos_clientes(self, segundos: int = 10) -> dict[str, Any]:
        clientes = []
        try:
            for nombre in ("cliente-a", "cliente-b"):
                cliente, datos, _ = self._arrancar(nombre)
                clientes.append(cliente)
            time.sleep(segundos)
            tabla = _tabla_procesos()
            rss = [
                sum(_rss_kb(pid, tabla) for pid in _arbol(cliente.proceso.pid, tabla))
                for cliente in clientes
            ]
            # Los dos contestan a la vez: es lo que hace un escritorio con dos clientes.
            respuestas = [cliente.peticion("tools/list", timeout=30) for cliente in clientes]
            return {
                "segundos": segundos,
                "rss_por_cliente_mb": [round(valor / 1024, 1) for valor in rss],
                "rss_total_mb": round(sum(rss) / 1024, 1),
                "ambos_contestan": all(bool(r.get("tools")) for r in respuestas),
            }
        finally:
            for cliente in clientes:
                cliente.cerrar_entrada()
                try:
                    cliente.proceso.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    cliente.proceso.kill()


def _leer_diagnostico(ruta: Path) -> dict[str, Any]:
    try:
        return json.loads(ruta.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}


def _importaciones() -> dict[str, Any]:
    """Coste de importar el servidor, en un intérprete limpio."""

    # El hijo mide el pico con `resource` donde existe y con `PeakWorkingSetSize` en
    # Windows: `resource` no existe allí, y por eso este paso fallaba en la matriz.
    codigo = """
import json, os, subprocess, sys, time

t = time.perf_counter()
import mcp_usc.server
ms = (time.perf_counter() - t) * 1000
pico = None
try:
    import resource
    valor = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    pico = valor / 1048576 if sys.platform == 'darwin' else valor / 1024
except ImportError:
    guion = (
        "Get-CimInstance Win32_Process -Filter 'ProcessId=" + sys.argv[1] + "' | "
        "Select-Object -ExpandProperty PeakWorkingSetSize"
    )
    salida = subprocess.run(
        ['powershell', '-NoProfile', '-NonInteractive', '-Command', guion],
        capture_output=True, text=True, encoding='utf-8', errors='replace', check=False,
    )
    try:
        pico = int(salida.stdout.strip()) / 1048576
    except ValueError:
        pico = None
print(json.dumps({'ms': round(ms, 1), 'pico_mb': None if pico is None else round(pico, 1),
                  'modulos': len(sys.modules)}))
"""
    salida = subprocess.run(
        [sys.executable, "-c", codigo, str(os.getpid())],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
        cwd=str(ROOT),
    )
    if salida.returncode != 0:
        return {"error": salida.stderr.strip()[-400:]}
    return json.loads(salida.stdout.strip().splitlines()[-1])


def _tabla(informe: dict[str, Any]) -> str:
    lineas: list[str] = []
    maquina = informe["maquina"]
    lineas.append(
        f"  máquina: {maquina.get('sistema')} {maquina.get('version')} "
        f"{maquina.get('arquitectura')} · {maquina.get('modelo', '?')} · "
        f"{maquina.get('memoria_gb', '?')} GB · Python {maquina.get('python')}"
    )
    lineas.append("")
    if "importaciones" in informe:
        datos = informe["importaciones"]
        lineas.append(
            f"  import mcp_usc.server        {datos.get('ms')} ms   "
            f"pico {datos.get('pico_mb')} MB   {datos.get('modulos')} módulos"
        )
        lineas.append("")
    arranque = informe.get("arranque", {})
    lineas.append(
        f"  arranque                     initialize {arranque.get('initialize_ms')} ms · "
        f"tools/list {arranque.get('tools_list_ms')} ms · "
        f"{arranque.get('herramientas')} herramientas · "
        f"{arranque.get('recursos')} recursos · {arranque.get('prompts')} prompts"
    )
    lineas.append(f"  protocolo                    {arranque.get('protocolo')}")
    lineas.append(
        f"  procesos del árbol           {len(arranque.get('procesos') or [])} "
        f"(RSS {arranque.get('rss_arranque_mb')} MB)"
    )
    metricas = informe.get("metricas", {})
    reposo = informe.get("reposo", {})
    if reposo:
        lineas.append("")
        lineas.append(
            f"  memoria en reposo ({reposo.get('segundos')} s)  "
            f"{reposo.get('rss_mediana_mb')} MB mediana "
            f"(máx {reposo.get('rss_max_mb')} · mín {reposo.get('rss_min_mb')})"
        )
        lineas.append(f"  métrica de memoria           {metricas.get('memoria')}")
        pss = reposo.get("pss_mediana_mb")
        lineas.append(
            f"  PSS                          "
            f"{'no disponible en este sistema' if pss is None else f'{pss} MB'}"
        )
        cambios = reposo.get("cambios_contexto")
        lineas.append(
            f"  CPU en reposo                {reposo.get('cpu_segundos')} s "
            f"({reposo.get('cpu_pct')} % de un núcleo) · "
            f"cambios de contexto {'no disponibles' if cambios is None else cambios}"
        )
    consultas = informe.get("consultas", {}).get("fases", {})
    if consultas:
        lineas.append("")
        lineas.append(f"  {'consulta':<28} {'p50':>8} {'p95':>8} {'pico':>9}")
        for nombre, datos in consultas.items():
            lineas.append(
                f"  {nombre:<28} {datos['p50_ms']:>6.1f} ms {datos['p95_ms']:>6.1f} ms "
                f"{datos['pico_mb']:>6.1f} MB"
            )
    descarga = informe.get("descarga", {})
    if descarga:
        lineas.append("")
        lineas.append(
            f"  descarga de {descarga.get('bytes_pedidos', 0) // 1_000_000} MB      "
            f"{descarga.get('ms')} ms · pico {descarga.get('pico_mb')} MB "
            f"(leídos {descarga.get('bytes_leidos')} B)"
        )
    auth = informe.get("auth_revocado", {})
    if auth:
        lineas.append(
            f"  auth con token revocado      {auth.get('ms')} ms · error {auth.get('es_error')}"
        )
    cancelacion = informe.get("cancelacion", {})
    if cancelacion:
        lineas.append(
            f"  cancelación                  {cancelacion.get('ms_hasta_cancelar')} ms · "
            f"sigue contestando {cancelacion.get('sigue_contestando')}"
        )
    cierre = informe.get("cierre", {})
    if cierre:
        lineas.append(
            f"  cierre                       {cierre.get('ms')} ms · "
            f"código {cierre.get('codigo')} · "
            f"huérfanos {len(cierre.get('procesos_huerfanos') or [])} · "
            f"conexiones reales {len(cierre.get('conexiones_reales') or [])} · "
            f"Chromium {bool(cierre.get('playwright'))}"
        )
        if cierre.get("pico_rss_mb"):
            lineas.append(f"  pico de RSS del proceso      {cierre.get('pico_rss_mb')} MB")
    dos = informe.get("dos_clientes", {})
    if dos:
        lineas.append(
            f"  dos clientes                 {dos.get('rss_total_mb')} MB en total "
            f"({dos.get('rss_por_cliente_mb')}) · ambos contestan {dos.get('ambos_contestan')}"
        )
    return "\n".join(lineas)


def _comprobar(informe: dict[str, Any], topes: dict[str, float]) -> list[str]:
    """Los incumplimientos de este sistema, con los topes de este sistema."""

    fallos: list[str] = []
    arranque = informe.get("arranque", {})
    total = float(arranque.get("tools_list_ms") or 0)
    if total > topes["arranque_ms"]:
        fallos.append(f"arranque: {total:.0f} ms > {topes['arranque_ms']:.0f} ms")
    # El inventario de 100 es el de este servidor. Un piloto de fuera expone lo que
    # exponga: ahí no se comprueba, se informa (ver `superficie` en el informe).
    if (
        informe.get("superficie", {}).get("nivel", "B") == "B"
        and (arranque.get("herramientas") or 0) != HERRAMIENTAS_ESPERADAS
    ):
        fallos.append(
            f"inventario: {arranque.get('herramientas')} herramientas != {HERRAMIENTAS_ESPERADAS}"
        )
    reposo = informe.get("reposo", {})
    if (reposo.get("rss_mediana_mb") or 0) > topes["rss_reposo_mb"]:
        fallos.append(
            f"memoria en reposo: {reposo.get('rss_mediana_mb')} MB > "
            f"{topes['rss_reposo_mb']:.0f} MB"
        )
    if (reposo.get("cpu_pct") or 0) > topes["cpu_reposo_pct"]:
        fallos.append(f"CPU en reposo: {reposo.get('cpu_pct')} % > {topes['cpu_reposo_pct']} %")
    descarga = informe.get("descarga", {})
    if (descarga.get("pico_mb") or 0) > topes["memoria_pico_descarga_mb"]:
        fallos.append(
            f"pico en descarga: {descarga.get('pico_mb')} MB > "
            f"{topes['memoria_pico_descarga_mb']:.0f} MB"
        )
    cierre = informe.get("cierre", {})
    if len(cierre.get("procesos_huerfanos") or []) > LIMITES["procesos_extra"][0]:
        fallos.append(f"procesos huérfanos: {cierre.get('procesos_huerfanos')}")
    if cierre.get("playwright"):
        fallos.append("playwright cargado: hay navegador en un servidor que no lo necesita")
    if len(cierre.get("conexiones_reales") or []) > LIMITES["conexiones_reales"][0]:
        fallos.append(f"conexiones reales: {cierre.get('conexiones_reales')}")
    if cierre.get("codigo") not in (0, None):
        fallos.append(f"el servidor salió con código {cierre.get('codigo')}")
    fases = informe.get("consultas", {}).get("fases", {})
    peor = max((datos["p95_ms"] for datos in fases.values()), default=0.0)
    if peor > topes["latencia_p95_ms"]:
        fallos.append(f"p95 de consulta: {peor:.0f} ms > {topes['latencia_p95_ms']:.0f} ms")
    return fallos


def _comparar(antes: Path, despues: Path) -> int:
    """Compara dos informes del **mismo** sistema. Entre sistemas no se compara nada."""

    previo = json.loads(antes.read_text(encoding="utf-8"))
    nuevo = json.loads(despues.read_text(encoding="utf-8"))
    sistema_previo = previo.get("maquina", {}).get("sistema")
    sistema_nuevo = nuevo.get("maquina", {}).get("sistema")
    if sistema_previo != sistema_nuevo:
        print(
            f"  No se comparan {sistema_previo} con {sistema_nuevo}: RSS, working set y "
            "PSS no son la misma magnitud.",
            file=sys.stderr,
        )
        return 2

    superficie_prev = previo.get("superficie", {})
    superficie_nueva = nuevo.get("superficie", {})
    if superficie_prev.get("nivel") != superficie_nueva.get("nivel"):
        print(
            f"  No se comparan niveles distintos ({superficie_prev.get('nivel')} y "
            f"{superficie_nueva.get('nivel')}): el nivel A no tiene fases de red y el B sí.",
            file=sys.stderr,
        )
        return 2
    if superficie_prev.get("expuestas") != superficie_nueva.get("expuestas"):
        print(
            f"  No se comparan superficies distintas: una expone "
            f"{superficie_prev.get('expuestas')} herramientas y la otra "
            f"{superficie_nueva.get('expuestas')}. Un piloto de cuatro herramientas no se "
            "enfrenta a las cien del servidor completo.",
            file=sys.stderr,
        )
        return 2
    if superficie_prev.get("ejercitadas") != superficie_nueva.get("ejercitadas"):
        print(
            "  No se comparan perfiles distintos: se ejercitaron "
            f"{superficie_prev.get('ejercitadas')} y {superficie_nueva.get('ejercitadas')}.",
            file=sys.stderr,
        )
        return 2

    etiqueta_memoria = nuevo.get("metricas", {}).get("memoria", "memoria")

    def valor(informe: dict[str, Any], ruta: str) -> Any:
        actual: Any = informe
        for trozo in ruta.split("."):
            if not isinstance(actual, dict):
                return None
            actual = actual.get(trozo)
        return actual

    filas = [
        ("arranque hasta tools/list (ms)", "arranque.tools_list_ms"),
        ("initialize (ms)", "arranque.initialize_ms"),
        ("import del servidor (ms)", "importaciones.ms"),
        (f"memoria en reposo (MB) [{etiqueta_memoria}]", "reposo.rss_mediana_mb"),
        ("CPU en reposo (% núcleo)", "reposo.cpu_pct"),
        ("p95 consulta (ms)", "consultas.fases.auth_status.p95_ms"),
        ("pico en descarga (MB)", "descarga.pico_mb"),
        ("pico del proceso (MB)", "cierre.pico_rss_mb"),
        ("dos clientes (MB)", "dos_clientes.rss_total_mb"),
    ]
    print(f"  medida                              {'antes':>10} {'después':>10} {'cambio':>10}")
    for etiqueta, camino in filas:
        anterior = valor(previo, camino)
        actual = valor(nuevo, camino)
        if anterior is None or actual is None or float(anterior or 0) == 0:
            cambio = "—"
        else:
            cambio = f"{(float(actual) - float(anterior)) / float(anterior) * 100:+.1f} %"
        print(f"  {etiqueta:<34} {str(anterior):>10} {str(actual):>10} {cambio:>10}")
    return 0


def _salida_utf8() -> None:
    """La salida de este programa es UTF-8, también en Windows.

    El runner de Windows habla cp1252. El informe se escribía en esa codificación mientras
    `ci/resumen_recursos.py` lo leía como UTF-8, así que en la primera `Í` el resumen reventaba
    (`UnicodeDecodeError: byte 0xe1`) y la tabla de recursos no se publicaba en Windows. Los
    mensajes del propio banco salían además como `FUERA DE L\\xcdMITE` en el registro de CI.
    Forzar UTF-8 aquí arregla las dos cosas sin tocar lo que se mide.
    """

    for flujo in (sys.stdout, sys.stderr):
        with contextlib.suppress(AttributeError, ValueError, OSError):
            flujo.reconfigure(encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    _salida_utf8()
    argumentos = sys.argv[1:] if argv is None else argv
    if "--servidor" in argumentos:
        return _servidor()

    parser = argparse.ArgumentParser(description="Mide el proceso MCP completo por stdio")
    parser.add_argument("--json", action="store_true", help="salida JSON para CI")
    parser.add_argument("--check", action="store_true", help="falla si se pasa de los límites")
    parser.add_argument("--etiqueta", default="", help="nombre del informe (antes/después)")
    parser.add_argument(
        "--reposo", type=int, default=60, help="segundos de reposo medido (10-300, por defecto 60)"
    )
    parser.add_argument("--repeticiones", type=int, default=20, help="llamadas por consulta")
    parser.add_argument(
        "--descarga-mb", type=int, default=20, help="tamaño del archivo grande simulado (MB)"
    )
    parser.add_argument("--sin-importaciones", action="store_true", help="salta el import aislado")
    parser.add_argument(
        "--presupuestos",
        type=Path,
        default=None,
        help="JSON con los topes de este sistema (por defecto, los del banco)",
    )
    parser.add_argument(
        "--comando",
        default=None,
        help="lanza este servidor en vez del del repositorio (un binario de fuera: nivel A)",
    )
    parser.add_argument(
        "--perfil",
        type=Path,
        default=None,
        help="JSON con las herramientas a ejercitar (para comparar superficies equivalentes)",
    )
    parser.add_argument(
        "--solo-importaciones",
        type=int,
        default=0,
        metavar="N",
        help=(
            "mide N veces el coste de importar el servidor en un intérprete limpio y sale; "
            "es la medida que no se deja engañar por una máquina cargada (pico monotónico)"
        ),
    )
    parser.add_argument(
        "--comparar", nargs=2, metavar=("ANTES", "DESPUES"), help="compara dos informes JSON"
    )
    opciones = parser.parse_args(argumentos)

    if opciones.comparar:
        return _comparar(Path(opciones.comparar[0]), Path(opciones.comparar[1]))

    if opciones.solo_importaciones:
        muestras = [_importaciones() for _ in range(max(1, opciones.solo_importaciones))]
        buenas = [muestra for muestra in muestras if "error" not in muestra]
        if not buenas:
            print(json.dumps(muestras, ensure_ascii=False), file=sys.stderr)
            return 1
        resumen = {
            "etiqueta": opciones.etiqueta,
            "repeticiones": len(buenas),
            "ms_mediana": round(statistics.median([m["ms"] for m in buenas]), 1),
            "pico_mb_mediana": round(statistics.median([m["pico_mb"] for m in buenas]), 1),
            "modulos": buenas[-1].get("modulos"),
            "maquina": _maquina(),
            "entorno": _entorno_medicion(),
        }
        if opciones.json:
            print(json.dumps(resumen, indent=2, ensure_ascii=False))
        else:
            print(
                f"  import mcp_usc.server  {resumen['ms_mediana']} ms · "
                f"pico {resumen['pico_mb_mediana']} MB · "
                f"{resumen['modulos']} módulos · {resumen['repeticiones']} repeticiones"
            )
        return 0

    reposo = max(10, min(300, opciones.reposo))
    tamano = max(1, opciones.descarga_mb) * 1_000_000
    maquina = _maquina()
    topes = _presupuestos(str(maquina["sistema"]), opciones.presupuestos)
    perfil = _perfil(opciones.perfil)
    comando = shlex.split(opciones.comando) if opciones.comando else None
    # Nivel B: servidor de este repositorio, con el Campus sintético interceptado dentro
    # del proceso. Nivel A: un binario de fuera, que no se puede interceptar desde aquí,
    # así que sólo se miden las fases que no necesitan red. No se mezclan entre niveles.
    nivel = "A" if comando else "B"

    with tempfile.TemporaryDirectory(prefix="mcp-proceso-") as temporal:
        carpeta = Path(temporal)
        medidor = Medidor(carpeta, tamano, comando, perfil)
        informe: dict[str, Any] = {
            "etiqueta": opciones.etiqueta,
            "fecha": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "maquina": maquina,
            "metricas": _metricas(str(maquina["sistema"])),
            "entorno": _entorno_medicion(),
            "presupuestos": topes,
        }
        if comando is None and not opciones.sin_importaciones:
            informe["importaciones"] = _importaciones()
        informe["arranque"] = medidor.arranque()
        informe["reposo"] = medidor.reposo(reposo)
        informe["consultas"] = medidor.consultas(max(1, opciones.repeticiones))
        if comando is None:
            informe["descarga"] = medidor.descarga()
            informe["cancelacion"] = medidor.cancelacion()
            informe["auth_revocado"] = medidor.auth_revocado()
        informe["cierre"] = medidor.cierre()
        informe["dos_clientes"] = medidor.dos_clientes()

    informe["superficie"] = {
        "nivel": nivel,
        "expuestas": informe["arranque"].get("herramientas"),
        "ejercitadas": [nombre for nombre, _ in perfil],
        "comando": opciones.comando or "mcp-usc (stdio, en proceso)",
        "nota": (
            "nivel A: sin red, porque un binario de fuera no se puede interceptar desde "
            "este banco; nivel B: Campus sintético interceptado dentro del proceso"
        ),
    }

    fallos = _comprobar(informe, topes)

    if opciones.json:
        print(json.dumps({**informe, "fallos": fallos}, indent=2, ensure_ascii=False))
    else:
        print()
        print(_tabla(informe))
        print()
    if fallos:
        print("  FUERA DE LÍMITE:", file=sys.stderr)
        for linea in fallos:
            print(f"    {linea}", file=sys.stderr)
    elif not opciones.json:
        print("  Dentro de los límites de este banco.")
    return 1 if (fallos and opciones.check) else 0


if __name__ == "__main__":
    raise SystemExit(main())
