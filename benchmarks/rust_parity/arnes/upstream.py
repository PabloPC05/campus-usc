"""Un Moodle sintético en 127.0.0.1, dirigido por un fichero JSON.

El arnés no puede hablar con cv.usc.es: ni hay sesión, ni debe haberla. En su lugar
levanta un servidor HTTP local que responde lo que un Moodle respondería, con dos
propiedades que lo hacen útil para comparar:

* **Es genérico.** No hay código por herramienta: el fixture declara qué devuelve cada
  función del webservice (`core_webservice_get_site_info`,
  `core_course_get_enrolled_courses_by_timeline_classification`, …). Añadir cobertura es
  añadir JSON, no tocar el arnés.
* **Se acuerda de todo.** Cada petición queda en el registro con la función pedida y una
  huella del token, nunca el token. Eso permite comparar *efectos*: si el piloto pide
  tres funciones donde el oráculo pedía dos, o las pide en otro orden, sale en el informe
  aunque el texto de la respuesta sea idéntico.

Sin llaveros, sin navegador, sin red: el servidor escucha sólo en 127.0.0.1 y en un
puerto efímero que se cierra al terminar el caso.
"""

from __future__ import annotations

import hashlib
import json
import threading
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlsplit

REST = "/webservice/rest/server.php"
SUBIDA = "/webservice/upload.php"
FICHERO = "/pluginfile.php"

ERROR_TOKEN = {
    "exception": "moodle_exception",
    "errorcode": "invalidtoken",
    "message": "Invalid token - token not found",
}
ERROR_FUNCION = {
    "exception": "webservice_access_exception",
    "errorcode": "accessexception",
    "message": "Access control exception",
}


def _huella(valor: str) -> str:
    return hashlib.sha256(valor.encode("utf-8")).hexdigest()[:12]


@dataclass
class Fixture:
    """Lo que el servidor sintético sabe: tokens, respuestas y ficheros."""

    documento: dict[str, Any]
    _usadas: dict[str, int] = field(default_factory=dict, repr=False)

    @classmethod
    def cargar(cls, ruta: Path) -> Fixture:
        return cls(documento=json.loads(ruta.read_text(encoding="utf-8")))

    @property
    def tokens(self) -> dict[str, Any]:
        return dict(self.documento.get("tokens") or {})

    def respuesta(self, funcion: str) -> Any:
        """La respuesta de esa función; si el fixture da una lista, se consume en orden."""

        respuestas = self.documento.get("funciones") or {}
        if funcion not in respuestas:
            return None
        valor = respuestas[funcion]
        if isinstance(valor, list):
            indice = self._usadas.get(funcion, 0)
            self._usadas[funcion] = indice + 1
            return valor[min(indice, len(valor) - 1)]
        return valor

    def archivo(self, ruta: str) -> tuple[bytes, str] | None:
        archivos = self.documento.get("archivos") or {}
        entrada = archivos.get(ruta)
        if not isinstance(entrada, dict):
            return None
        tipo = str(entrada.get("tipo") or "application/octet-stream")
        if "texto" in entrada:
            return str(entrada["texto"]).encode("utf-8"), tipo
        return bytes.fromhex(str(entrada.get("hex") or "")), tipo

    @property
    def funcion_esperada(self) -> list[str]:
        return sorted(self.documento.get("funciones") or {})


@dataclass(frozen=True, slots=True)
class Peticion:
    metodo: str
    ruta: str
    funcion: str | None
    token: str | None

    def como_dict(self) -> dict[str, Any]:
        return {
            "metodo": self.metodo,
            "ruta": self.ruta,
            "funcion": self.funcion,
            "token": self.token,
        }


class _Manejador(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, formato: str, *args: Any) -> None:  # noqa: A003 - API de la base
        """Silencio: el registro útil es el del arnés, no el de la consola."""

    # --- utilidades ---------------------------------------------------------------

    @property
    def _estado(self) -> _Estado:
        return self.server.estado  # type: ignore[attr-defined,no-any-return]

    def _responder(self, codigo: int, cuerpo: bytes, tipo: str) -> None:
        self.send_response(codigo)
        self.send_header("Content-Type", tipo)
        self.send_header("Content-Length", str(len(cuerpo)))
        self.end_headers()
        self.wfile.write(cuerpo)

    def _responder_json(self, carga: Any, codigo: int = 200) -> None:
        cuerpo = json.dumps(carga, ensure_ascii=False).encode("utf-8")
        self._responder(codigo, cuerpo, "application/json; charset=utf-8")

    def _anotar(self, funcion: str | None, token: str | None) -> None:
        self._estado.peticiones.append(
            Peticion(
                metodo=self.command,
                ruta=urlsplit(self.path).path,
                funcion=funcion,
                token=_huella(token) if token else None,
            ).como_dict()
        )

    # --- verbos -------------------------------------------------------------------

    def do_GET(self) -> None:  # noqa: N802 - API de la base
        partes = urlsplit(self.path)
        if partes.path.startswith(FICHERO):
            self._anotar(None, None)
            encontrado = self._estado.fixture.archivo(partes.path)
            if encontrado is None:
                self._responder(404, b"no such file", "text/plain")
                return
            cuerpo, tipo = encontrado
            self._responder(200, cuerpo, tipo)
            return
        self._anotar(None, None)
        self._responder(404, b"not found", "text/plain")

    def do_POST(self) -> None:  # noqa: N802 - API de la base
        partes = urlsplit(self.path)
        largo = int(self.headers.get("Content-Length") or 0)
        crudo = self.rfile.read(largo) if largo else b""
        campos = _campos(self.headers.get("Content-Type") or "", crudo)
        funcion = campos.get("wsfunction")
        token = campos.get("wstoken") or campos.get("token")

        if self._estado.estado_forzado is not None:
            self._anotar(funcion, token)
            self._responder(self._estado.estado_forzado, b"error forzado", "text/plain")
            return

        if partes.path == REST:
            self._anotar(funcion, token)
            self._responder_json(self._campus(funcion, token))
            return
        if partes.path == SUBIDA:
            self._anotar(funcion, token)
            subida = self._estado.fixture.documento.get("subida")
            self._responder_json(subida if subida is not None else [{"itemid": 7}])
            return
        self._anotar(funcion, token)
        self._responder(404, b"not found", "text/plain")

    # --- campus -------------------------------------------------------------------

    def _campus(self, funcion: str | None, token: str | None) -> Any:
        if not token or token not in self._estado.fixture.tokens:
            return ERROR_TOKEN
        if not funcion:
            return ERROR_FUNCION
        respuesta = self._estado.fixture.respuesta(funcion)
        if respuesta is None:
            return ERROR_FUNCION
        return respuesta


def _campos(tipo: str, crudo: bytes) -> dict[str, str]:
    """Los parámetros de un POST de Moodle: formulario normal o multipart de subida."""

    if tipo.startswith("multipart/form-data"):
        campos: dict[str, str] = {}
        for trozo in crudo.split(b"--")[1:]:
            cabeza, _, cuerpo = trozo.partition(b"\r\n\r\n")
            if not cuerpo:
                continue
            nombre = b'name="'
            posicion = cabeza.find(nombre)
            if posicion < 0:
                continue
            resto = cabeza[posicion + len(nombre) :]
            clave = resto.split(b'"', 1)[0].decode("utf-8", "replace")
            campos.setdefault(clave, cuerpo.rstrip(b"\r\n").decode("utf-8", "replace"))
        return campos
    texto = crudo.decode("utf-8", "replace")
    return {clave: valores[0] for clave, valores in parse_qs(texto).items() if valores}


@dataclass
class _Estado:
    fixture: Fixture
    peticiones: list[dict[str, Any]] = field(default_factory=list)
    estado_forzado: int | None = None


class ServidorSintetico:
    """El Moodle de mentira: se arranca, se consulta su registro y se para."""

    def __init__(self, fixture: Fixture) -> None:
        self._estado = _Estado(fixture=fixture)
        self._http = ThreadingHTTPServer(("127.0.0.1", 0), _Manejador)
        self._http.daemon_threads = True
        self._http.estado = self._estado  # type: ignore[attr-defined]
        self._hilo = threading.Thread(target=self._http.serve_forever, daemon=True)

    def arrancar(self) -> ServidorSintetico:
        self._hilo.start()
        return self

    @property
    def puerto(self) -> int:
        return int(self._http.server_address[1])

    @property
    def base(self) -> str:
        return f"http://127.0.0.1:{self.puerto}"

    @property
    def peticiones(self) -> list[dict[str, Any]]:
        return list(self._estado.peticiones)

    def limpiar(self) -> None:
        self._estado.peticiones.clear()
        self._estado.estado_forzado = None

    def forzar_estado(self, codigo: int | None) -> None:
        self._estado.estado_forzado = codigo

    def detener(self) -> None:
        self._http.shutdown()
        self._http.server_close()

    def __enter__(self) -> ServidorSintetico:
        return self.arrancar()

    def __exit__(self, *_excepcion: object) -> None:
        self.detener()
