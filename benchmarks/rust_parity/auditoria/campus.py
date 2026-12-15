"""Un Campus sintético que contesta lo mismo a los dos lados, mirando los argumentos.

El arnés de #44 ya trae un Moodle falso, y no sirve para esta comparación por dos motivos
concretos:

* **No mira los argumentos.** Devuelve una respuesta por función, así que
  `core_course_get_enrolled_courses_by_timeline_classification` daría lo mismo para
  `inprogress`, `all` y `hidden`. Los dos servidores piden clasificaciones distintas con el
  mismo nombre de función, y comparar eso no mediría nada.
* **Su fixture es otro Campus.** `fixtures/sesion_ada.json` es un corpus escrito a mano para
  el oráculo; el piloto lleva compilados `rust/fixtures/synthetic/*.json`. Si cada lado ve
  datos distintos, cualquier diferencia de salida es del dato y no del código.

Este servidor cierra las dos grietas: carga **los payloads que el piloto lleva dentro del
binario** y despacha por función *y* argumentos, con la misma semántica de paginación que
usan los dos lados (`timesortfrom`, `timesortto`, `aftereventid`, `limitnum` de 50 en 50).
Se escucha sólo en 127.0.0.1, en un puerto efímero, y se apaga al terminar el caso.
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

#: Los tokens inventados que el campus acepta. Nunca uno real.
TOKENS = frozenset({"fixture-token-ada-0001", "fixture-token-piloto-0001"})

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


@dataclass(frozen=True, slots=True)
class Payloads:
    """Los payloads del piloto, leídos de `rust/fixtures/synthetic/`."""

    raiz: Path

    def _leer(self, nombre: str) -> Any:
        return json.loads((self.raiz / nombre).read_text(encoding="utf-8"))

    @property
    def cursos(self) -> dict[str, Any]:
        return {
            "inprogress": self._leer("courses.json"),
            "all": self._leer("courses_all.json"),
            "hidden": self._leer("courses_hidden.json"),
        }

    @property
    def eventos(self) -> list[dict[str, Any]]:
        return list(self._leer("events.json").get("events") or [])

    @property
    def notas_globales(self) -> Any:
        return self._leer("grades_overview.json")

    @property
    def notas_curso(self) -> Any:
        return self._leer("grades_course.json")

    @property
    def sitio(self) -> Any:
        return self._leer("site_info.json")


@dataclass
class _Estado:
    payloads: Payloads
    peticiones: list[dict[str, Any]] = field(default_factory=list)
    estado_forzado: int | None = None
    tokens: frozenset[str] = TOKENS
    _cursos: dict[str, Any] | None = None
    _eventos: list[dict[str, Any]] | None = None

    @property
    def cursos(self) -> dict[str, Any]:
        if self._cursos is None:
            self._cursos = self.payloads.cursos
        return self._cursos

    @property
    def eventos(self) -> list[dict[str, Any]]:
        """Los eventos **en el orden del fichero**, que es como los devuelve el transporte.

        Ordenar aquí por `timesort` sería más fiel a Moodle, pero dejaría de ser el mismo
        dato que ve el piloto: su transporte sintético recorre la lista tal cual. Comparar
        implementaciones exige el mismo campus; la fidelidad del fixture se revisa aparte,
        en `fixtures.py`, y ahí se dice que `events.json` no está ordenado por `timesort`.
        """

        if self._eventos is None:
            self._eventos = self.payloads.eventos
        return self._eventos


def _entero(campos: dict[str, str], nombre: str, por_defecto: int) -> int:
    try:
        return int(str(campos.get(nombre, por_defecto)).strip())
    except (TypeError, ValueError):
        return por_defecto


class _Manejador(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, formato: str, *args: Any) -> None:  # noqa: A003 - API de la base
        """Silencio: el registro útil es el del arnés, no la consola."""

    @property
    def _estado(self) -> _Estado:
        return self.server.estado  # type: ignore[attr-defined,no-any-return]

    def _responder_json(self, carga: Any, codigo: int = 200) -> None:
        cuerpo = json.dumps(carga, ensure_ascii=False).encode("utf-8")
        self.send_response(codigo)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(cuerpo)))
        self.end_headers()
        self.wfile.write(cuerpo)

    def do_GET(self) -> None:  # noqa: N802 - API de la base
        self._estado.peticiones.append(
            {"metodo": "GET", "funcion": None, "token": None, "ruta": urlsplit(self.path).path}
        )
        cuerpo = b"not found"
        self.send_response(404)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(cuerpo)))
        self.end_headers()
        self.wfile.write(cuerpo)

    def do_POST(self) -> None:  # noqa: N802 - API de la base
        largo = int(self.headers.get("Content-Length") or 0)
        crudo = self.rfile.read(largo) if largo else b""
        campos = {
            clave: valores[0]
            for clave, valores in parse_qs(crudo.decode("utf-8", "replace")).items()
            if valores
        }
        funcion = campos.get("wsfunction")
        token = campos.get("wstoken") or campos.get("token")
        self._estado.peticiones.append(
            {
                "metodo": "POST",
                "ruta": urlsplit(self.path).path,
                "funcion": funcion,
                "token": _huella(token) if token else None,
                "detalle": {
                    clave: campos[clave]
                    for clave in ("classification", "timesortfrom", "timesortto", "limitnum")
                    if clave in campos
                },
            }
        )
        if self._estado.estado_forzado is not None:
            cuerpo = b"error forzado"
            self.send_response(self._estado.estado_forzado)
            self.send_header("Content-Length", str(len(cuerpo)))
            self.end_headers()
            self.wfile.write(cuerpo)
            return
        if urlsplit(self.path).path != REST:
            self._responder_json({"errorcode": "notfound"}, 404)
            return
        self._responder_json(self._campus(funcion, token, campos))

    def _campus(self, funcion: str | None, token: str | None, campos: dict[str, str]) -> Any:
        estado = self._estado
        if token not in estado.tokens:
            return ERROR_TOKEN
        if not funcion:
            return ERROR_FUNCION
        if funcion == "core_webservice_get_site_info":
            return estado.payloads.sitio
        if funcion == "core_course_get_enrolled_courses_by_timeline_classification":
            clasificacion = str(campos.get("classification") or "inprogress")
            return estado.cursos.get(clasificacion, estado.cursos["inprogress"])
        if funcion == "core_calendar_get_action_events_by_timesort":
            desde = _entero(campos, "timesortfrom", 0)
            hasta = _entero(campos, "timesortto", 2**62)
            despues = _entero(campos, "aftereventid", 0)
            limite = max(0, _entero(campos, "limitnum", 50))
            salida: list[dict[str, Any]] = []
            for evento in estado.eventos:
                orden = int(evento.get("timesort") or 0)
                identificador = int(evento.get("id") or 0)
                if orden < desde or orden > hasta or identificador <= despues:
                    continue
                salida.append(evento)
                if len(salida) >= limite:
                    break
            return {"events": salida}
        if funcion == "core_calendar_get_calendar_event_by_id":
            buscado = _entero(campos, "eventid", 0)
            for evento in estado.eventos:
                if int(evento.get("id") or 0) == buscado:
                    return {"event": evento}
            return ERROR_FUNCION
        if funcion == "gradereport_overview_get_course_grades":
            return estado.payloads.notas_globales
        if funcion == "gradereport_user_get_grade_items":
            return estado.payloads.notas_curso
        return ERROR_FUNCION


class CampusSintetico:
    """El Campus de mentira: arranca, contesta, se acuerda y se para."""

    def __init__(self, raiz_fixtures: Path) -> None:
        self._estado = _Estado(payloads=Payloads(raiz_fixtures))
        self._http = ThreadingHTTPServer(("127.0.0.1", 0), _Manejador)
        self._http.daemon_threads = True
        self._http.estado = self._estado  # type: ignore[attr-defined]
        self._hilo = threading.Thread(target=self._http.serve_forever, daemon=True)

    def arrancar(self) -> CampusSintetico:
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

    def funciones(self) -> list[str]:
        """Las funciones pedidas, en orden, sin el `get_site_info` de cortesía."""

        return [str(item["funcion"]) for item in self._estado.peticiones if item.get("funcion")]

    def limpiar(self) -> None:
        self._estado.peticiones.clear()
        self._estado.estado_forzado = None

    def forzar_estado(self, codigo: int | None) -> None:
        self._estado.estado_forzado = codigo

    def detener(self) -> None:
        self._http.shutdown()
        self._http.server_close()

    def __enter__(self) -> CampusSintetico:
        return self.arrancar()

    def __exit__(self, *_excepcion: object) -> None:
        self.detener()
