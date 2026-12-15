#!/usr/bin/env python3
"""Genera los dorados del histórico («campus cambios») desde el oráculo Python.

Mismo trato que `make_p1_goldens.py`: se ejecuta el código Python de este repositorio con un Campus
de mentira y se guarda, para cada caso, el texto exacto que el servidor pone en `content[0].text`,
más las piezas puras (la instantánea construida, el diff ordenado, los adaptadores y los
`--desde`) para que las pruebas de Rust comparen valores y no impresiones.

Lo que hace distinto a `make_p1_goldens.py`:

- el Campus de mentira no se llega a usar: las herramientas del histórico reciben las
  instantáneas ya leídas (`_campus_snapshot` se sustituye por una respuesta fija), y las respuestas
  de Moodle que las alimentan —entregas, contenidos, notas y avisos— se guardan en
  `fixtures/moodle/historial_*.json` para que las dos partes lean los mismos bytes;
- el archivo por cuenta se escribe de verdad, pero en un directorio temporal
  (`change_history.disk_cache_root` apunta a `tempfile.mkdtemp()`), nunca en la caché de nadie;
- el reloj se fija y el huso se fuerza a `Europe/Madrid`, porque el oráculo formatea las marcas
  con la hora local de la máquina y el dorado tiene que salir igual en cualquier portátil;
- el token de la previsualización se sustituye por uno fijo: el del oráculo es aleatorio, y el
  port lo recibe inyectado justamente para que esto se pueda comparar.

Uso:

    python3 rust/tools/python-oracle/make_historial_goldens.py
"""

from __future__ import annotations

import asyncio
import copy
import json
import os
import sys
import tempfile
import time
from datetime import datetime
from pathlib import Path
from typing import Any

# El oráculo formatea con `datetime.fromtimestamp` (hora local de la máquina) y `fromisoformat`
# sobre fechas ingenuas. Se fija el huso antes de tocar nada para que el dorado sea el mismo en
# Madrid, en Londres o en un contenedor en UTC, y el port use la hora de Madrid, que es la del repo.
os.environ["TZ"] = "Europe/Madrid"
time.tzset()

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures"

USER_ID = 4242
OTRA_CUENTA = 777

# El reloj de las pruebas: 2026-12-09 10:15 en Madrid.
AHORA = datetime(2026, 12, 9, 10, 15)
AHORA_TS = AHORA.timestamp()
HACE_UN_DIA = AHORA_TS - 86_400
HACE_TRES_DIAS = AHORA_TS - 3 * 86_400
HACE_CUARENTA_DIAS = AHORA_TS - 40 * 86_400

TOKEN = {
    "confirmation_token": "token-fijo-del-dorado",
    "expires_in_seconds": 300,
    "requires_confirmation": True,
}

# --------------------------------------------------------------------------------------------
# Las respuestas de Moodle que alimentan una instantánea. Son sintéticas y llevan ruido a
# propósito: HTML en los nombres, espacios de más, una fecha imposible, un id que no es número y
# campos que faltan, porque cada uno de esos casos es una rama del port.
# --------------------------------------------------------------------------------------------

ENTREGAS: list[Any] = [
    {
        "event_id": 901,
        "name": "Hoja  1  de <b>Cálculo</b>",
        "course_name": "Cálculo I",
        "sort_at": "2026-12-12T01:59:00+01:00",
        "actionable": True,
    },
    {
        "event_id": 902,
        "name": "Práctica 2\n de Redes",
        "course_name": "Redes",
        "starts_at": "2026-12-15 09:30:00",
        "actionable": False,
    },
    {
        "event_id": "12",
        "name": "Cuestionario de Álxebra",
        "course_name": "Álxebra",
        "sort_at": 0,
        "starts_at": "2026-12-18T23:59:00Z",
        "actionable": 1,
    },
    {
        "event_id": 13,
        "name": "x" * 200,
        "course_name": "Cálculo I",
        "sort_at": "2026-02-30T10:00:00",
        "actionable": True,
    },
    {"event_id": 0, "name": "Sin id: no se compara", "course_name": "Redes", "actionable": True},
    {"name": "Sin event_id", "course_name": "Redes", "actionable": True},
    "no soy un objeto",
]

CONTENIDOS_9: dict[str, Any] = {
    "items": [
        {
            "module_id": 301,
            "name": "Tema 1 <i>Límites</i>",
            "visible": True,
            "files": [
                {"file_name": "tema1.pdf", "file_size": 1024, "modified_at": 1765000000},
                {"file_name": "tema1-2.pdf", "file_size": 2048, "modified_at": 1765000100},
            ],
        },
        {
            "module_id": "302",
            "name": "Tema   2",
            "files": [{"file_name": "t2.pdf"}],
        },
        {"module_id": 303, "name": "Carpeta vacía", "visible": False, "files": []},
        {
            "module_id": 304,
            "name": "Solo ruido",
            "visible": 1,
            "files": [{"file_name": "ruido.pdf"}, "no-soy-fichero"],
        },
        {"module_id": 0, "name": "Módulo sin id", "files": []},
        "no soy un objeto",
    ]
}

CONTENIDOS_33: dict[str, Any] = {
    "items": [
        {"module_id": 401, "name": "Prácticas de Redes", "visible": True, "files": []},
        {
            "module_id": 402,
            "name": "Enunciado",
            "visible": True,
            "files": [{"file_name": "enunciado.pdf", "file_size": 12, "modified_at": 1765000200}],
        },
    ]
}

NOTAS: dict[str, Any] = {
    "grades": [
        {"courseid": 9, "grade": "7,50000"},
        {"course_id": 33, "grade": "", "rawgrade": 8.25},
        {"courseid": 0, "grade": "9"},
        {"courseid": 44},
        "no soy un objeto",
    ],
    "warnings": [],
}

AVISOS: list[Any] = [
    {"discussion_id": 501, "title": "Aviso <b>1</b>", "modified_at": "2026-12-02T08:00:00+01:00"},
    {"discussion_id": "502", "title": "Aviso 2", "created_at": "2026-12-03T09:15:00"},
    {"discussion_id": 503, "title": "Aviso sin fecha"},
    {"discussion_id": 0, "title": "Aviso sin id"},
]

NOMBRES = {9: "Cálculo I", 33: "Redes", 44: "Física"}


def _copia(valor: Any) -> Any:
    return copy.deepcopy(valor)


# Las instantáneas que se repiten en muchos casos se guardan una vez, con nombre, y en cada caso
# se cita el nombre: el dorado se lee igual y ocupa una cuarta parte.
NOMBRADAS: dict[int, str] = {}
POR_NOMBRE: dict[str, dict[str, Any]] = {}


def nombrar(nombre: str, instantanea: dict[str, Any]) -> dict[str, Any]:
    NOMBRADAS[id(instantanea)] = nombre
    POR_NOMBRE[nombre] = instantanea
    return instantanea


def ref(instantanea: Any) -> Any:
    """La instantánea citada por su nombre, o ella misma si solo sale una vez."""

    if instantanea is None:
        return None
    nombre = NOMBRADAS.get(id(instantanea))
    if nombre is None:
        # Lo que sale de `json.loads` es una copia: se reconoce por su contenido, no por su id.
        for nombre_conocido, candidata in POR_NOMBRE.items():
            if instantanea == candidata:
                nombre = nombre_conocido
                break
    return nombre if nombre is not None else _copia(instantanea)


def real(valor: Any) -> Any:
    """El valor con las citas cambiadas por la instantánea de verdad.

    El dorado cita por nombre, pero el archivo que lee el oráculo tiene que llevar la instantánea
    entera: el nombre es para leer el dorado, no para el disco.
    """

    if isinstance(valor, str) and valor in POR_NOMBRE:
        return _copia(POR_NOMBRE[valor])
    if isinstance(valor, list):
        return [real(item) for item in valor]
    if isinstance(valor, dict):
        return {clave: real(item) for clave, item in valor.items()}
    return _copia(valor)


def _baseline() -> dict[str, Any]:
    """La instantánea anterior: casi la misma lista, con altas, bajas y cambios de los cuatro tipos.

    Se construye a partir de los mismos fixtures para que la diferencia sea exactamente la que el
    caso dice: un evento con otra fecha, un módulo con un fichero menos, una nota y un aviso que se
    van, y un par de elementos que solo estaban antes.
    """

    entregas = [
        {**_copia(ENTREGAS[0]), "sort_at": "2026-12-10T01:59:00+01:00"},
        _copia(ENTREGAS[1]),
        _copia(ENTREGAS[2]),
        _copia(ENTREGAS[3]),
        {
            "event_id": 905,
            "name": "Hoja que se entregó",
            "course_name": "Redes",
            "sort_at": "2026-12-11T12:00:00+01:00",
            "actionable": True,
        },
    ]
    contenidos_9 = {"items": _copia(CONTENIDOS_9["items"][:4])}
    # Un fichero menos en el módulo 301 y la carpeta 303 visible: dos cambios de contenido.
    contenidos_9["items"][0]["files"] = contenidos_9["items"][0]["files"][:1]
    contenidos_9["items"][2]["visible"] = True
    contenidos_9["items"].append(
        {"module_id": 305, "name": "Tema que ya no está", "visible": True, "files": []}
    )
    notas = {
        "grades": [
            {"courseid": 9, "grade": "6,50000"},
            {"course_id": 33, "grade": "", "rawgrade": 8.25},
            {"courseid": 44, "grade": "7,00000"},
        ]
    }
    avisos = [
        _copia(AVISOS[0]),
        {**_copia(AVISOS[1]), "title": "Aviso 2 (antes)"},
        {
            "discussion_id": 504,
            "title": "Aviso que ya no está",
            "modified_at": "2026-12-01T10:00:00",
        },
    ]
    return {
        "pendientes": entregas,
        "contenidos/9": contenidos_9,
        "contenidos/33": _copia(CONTENIDOS_33),
        "notas": notas,
        "foro": avisos,
    }


class ServicioQueSoloDiceLaCuenta:
    """El servicio del oráculo reducido a lo único que estas herramientas le preguntan: la cuenta.

    Las instantáneas llegan ya leídas (`_campus_snapshot` está sustituido), y el Campus de mentira
    revienta si alguien lo toca, así que este doble demuestra que no se lee nada.
    """

    def __init__(self, identidad: int) -> None:
        self._identidad = identidad

    async def account_identity(self) -> int:
        return self._identidad


class GatewayQueNoSeUsa:
    """El Campus de mentira que falla si alguien lo toca: así «no se leyó» es una aserción."""

    async def status(self) -> dict[str, Any]:
        raise AssertionError("el histórico no debe preguntar el estado de la sesión")

    async def account_identity(self) -> int:
        raise AssertionError("el histórico no debe resolver la cuenta por su cuenta")

    async def invoke(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        raise AssertionError(f"el histórico no debe invocar {function}")


class RelojFijo(datetime):
    """`datetime` con `now()` clavado, para que un `--desde` relativo sea reproducible."""

    @classmethod
    def now(cls, tz: Any = None) -> Any:  # noqa: ANN401 - la firma es la de datetime
        if tz is None:
            return AHORA
        return AHORA.replace(tzinfo=tz)


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import campus_changes, change_history, confirmations
    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    # El reloj y el Campus de mentira: nadie de este dorado sale del proceso.
    campus_changes.datetime = RelojFijo
    servicio_py.create_campus_gateway = lambda _settings=None: GatewayQueNoSeUsa()
    identidad_vigente: dict[str, int] = {"valor": USER_ID}
    servidor._service = lambda: ServicioQueSoloDiceLaCuenta(identidad_vigente["valor"])

    # Los payloads, tal como los lee una pasantía del Campus, en `fixtures/moodle/`.
    (FIXTURES / "moodle").mkdir(parents=True, exist_ok=True)
    payloads = {
        "historial_entregas": ENTREGAS,
        "historial_contenidos_9": CONTENIDOS_9,
        "historial_contenidos_33": CONTENIDOS_33,
        "historial_notas": NOTAS,
        "historial_avisos": AVISOS,
    }
    for nombre, payload in payloads.items():
        (FIXTURES / "moodle" / f"{nombre}.json").write_text(
            json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )

    # El archivo por cuenta vive en un directorio temporal de esta ejecución.
    cache = Path(tempfile.mkdtemp(prefix="historial-dorado-"))
    change_history.disk_cache_root = lambda: cache
    almacen = cache / change_history.NAMESPACE

    def respuestas(
        entregas: list[Any],
        contenidos_9: dict[str, Any],
        contenidos_33: dict[str, Any],
        notas: dict[str, Any],
        avisos: list[Any],
        *,
        fallidas: tuple[str, ...] = (),
        cortadas: tuple[str, ...] = (),
    ) -> dict[str, Any]:
        """Las respuestas de una pasada, con los adaptadores del oráculo aplicados."""

        def answer(datos: Any, clave: str) -> Any:
            if clave in fallidas:
                return campus_changes.Answer(data=None, ok=False)
            return campus_changes.Answer(data=datos, truncated=clave in cortadas)

        return {
            "pendientes": answer(entregas, "pendientes"),
            "contenidos/9": answer(contenidos_9, "contenidos/9"),
            "contenidos/33": answer(contenidos_33, "contenidos/33"),
            "notas": answer(campus_changes.grades_page(notas, NOMBRES), "notas"),
            "foro": answer(campus_changes.announcements_page(avisos), "foro"),
        }

    actual = campus_changes.build(
        respuestas(_copia(ENTREGAS), _copia(CONTENIDOS_9), _copia(CONTENIDOS_33), _copia(NOTAS),
                   _copia(AVISOS)),
        now=AHORA_TS,
    )
    parcial = campus_changes.build(
        respuestas(
            _copia(ENTREGAS),
            _copia(CONTENIDOS_9),
            _copia(CONTENIDOS_33),
            _copia(NOTAS),
            _copia(AVISOS),
            fallidas=("notas",),
            cortadas=("contenidos/33",),
        ),
        now=AHORA_TS,
    )
    nombrar("actual", actual)
    nombrar("parcial", parcial)
    base = _baseline()
    anterior = campus_changes.build(
        respuestas(base["pendientes"], base["contenidos/9"], base["contenidos/33"], base["notas"],
                   base["foro"]),
        now=HACE_TRES_DIAS,
    )
    mas_vieja = campus_changes.build(
        respuestas(base["pendientes"], base["contenidos/9"], base["contenidos/33"], base["notas"],
                   base["foro"]),
        now=HACE_CUARENTA_DIAS,
    )
    nombrar("anterior", anterior)
    nombrar("mas_vieja", mas_vieja)

    # --- el archivo por cuenta, en el directorio temporal ------------------------------------
    def limpiar_almacen() -> None:
        if almacen.exists():
            for ruta in almacen.iterdir():
                ruta.unlink()
        almacen.mkdir(mode=0o700, parents=True, exist_ok=True)

    def escribir_alcance(nombre: str, documento: Any) -> None:
        (almacen / f"{nombre}.json").write_text(
            json.dumps(real(documento), ensure_ascii=False), encoding="utf-8"
        )

    def archivo(cuentas: list[dict[str, Any]]) -> list[dict[str, Any]]:
        """Deja el archivo (o los archivos) de una cuenta y devuelve lo que hay que leer luego."""

        limpiar_almacen()
        for cuenta in cuentas:
            escribir_alcance(cuenta["alcance"], cuenta["documento"])
        return cuentas

    def documento(
        instantaneas: list[Any], cuenta: str = f"u{USER_ID}"
    ) -> dict[str, Any]:
        return {
            "v": change_history.FORMAT,
            "cuenta": cuenta,
            "instantaneas": [ref(instantanea) for instantanea in instantaneas],
        }

    # --- las herramientas, con la instantánea de la pasada sustituida ------------------------
    pasada: dict[str, Any] = {"instantanea": actual, "fallidas": [], "alcance": f"u{USER_ID}"}

    async def _campus_snapshot_falso(
        _service: Any, *, days: int, max_courses: int
    ) -> tuple[dict[str, Any], list[str], str]:
        return pasada["instantanea"], list(pasada["fallidas"]), pasada["alcance"]

    servidor._campus_snapshot = _campus_snapshot_falso

    def ejecutar(herramienta: str, argumentos: dict[str, Any]) -> tuple[Any, str, bool]:
        try:
            valor = asyncio.run(getattr(servidor, herramienta)(**argumentos))
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            return None, f"Error executing tool {herramienta}: {error}", True
        return valor, json.dumps(valor, indent=2, ensure_ascii=False), False

    casos: list[dict[str, Any]] = []

    def caso_lista(
        nombre: str,
        *,
        desde: str | None = None,
        dias: int = 60,
        max_cursos: int = 20,
        identidad: int = USER_ID,
        archivos: list[dict[str, Any]] | None = None,
        instantanea: dict[str, Any] | None = None,
        fallidas: tuple[str, ...] = (),
    ) -> None:
        archivo(archivos or [])
        # La cuenta sale de la identidad que la herramienta resuelve, como en el oráculo.
        identidad_vigente["valor"] = identidad
        pasada["instantanea"] = instantanea if instantanea is not None else actual
        pasada["fallidas"] = list(fallidas)
        pasada["alcance"] = change_history.scope_for(identidad)
        guardado = None
        if archivos:
            guardado = archivos[0]["documento"]
        argumentos = {"since": desde, "days": dias, "max_courses": max_cursos}
        valor, texto, es_error = ejecutar("list_campus_changes", argumentos)
        casos.append(
            {
                "nombre": nombre,
                "herramienta": "list_campus_changes",
                "identidad": identidad,
                "guardado": guardado,
                "actual": ref(pasada["instantanea"]),
                "fallidas": list(fallidas),
                "desde": desde,
                "dias": dias,
                "max_cursos": max_cursos,
                "texto": texto,
                "es_error": es_error,
            }
        )

    caso_lista("sin_historial", archivos=None)
    caso_lista(
        "historial_otra_cuenta",
        archivos=[
            {"alcance": f"u{USER_ID}", "documento": documento([anterior], f"u{OTRA_CUENTA}")}
        ],
    )
    caso_lista(
        "historial_ilegible",
        archivos=[{"alcance": f"u{USER_ID}", "documento": {"v": 7, "cuenta": f"u{USER_ID}"}}],
    )
    caso_lista(
        "diff_completo",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([anterior])}],
    )
    caso_lista(
        "diff_con_fallidas",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([anterior])}],
        instantanea=parcial,
        fallidas=("entregas: el Campus no contestó",),
    )
    caso_lista(
        "diff_sin_fuentes_compartidas",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([anterior])}],
        instantanea=campus_changes.build(
            respuestas(_copia(ENTREGAS), _copia(CONTENIDOS_9), _copia(CONTENIDOS_33),
                       _copia(NOTAS), _copia(AVISOS), fallidas=("pendientes", "foro")),
            now=AHORA_TS,
        ),
    )
    caso_lista(
        "sin_identidad",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([anterior])}],
        identidad=0,
    )
    caso_lista(
        "desde_lista_semana",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([mas_vieja, anterior])}],
        desde="7d",
    )
    caso_lista(
        "desde_todas",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([mas_vieja, anterior])}],
        desde="todas",
    )
    caso_lista(
        "desde_fecha",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([mas_vieja, anterior])}],
        desde="2026-11-29",
    )
    caso_lista(
        "desde_demasiado_antigua",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([mas_vieja, anterior])}],
        desde="2026-01-15",
    )
    caso_lista(
        "desde_no_entendida",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([anterior])}],
        desde="mañá",
    )
    caso_lista(
        "desde_no_entendida_sin_historial",
        archivos=None,
        desde="7s",
    )
    caso_lista("dias_fuera_de_rango", archivos=None, dias=0)
    caso_lista("cursos_fuera_de_rango", archivos=None, max_cursos=41)
    caso_lista(
        "diff_truncado",
        archivos=[{"alcance": f"u{USER_ID}", "documento": documento([anterior])}],
        instantanea=campus_changes.build(
            respuestas(
                [
                    {
                        "event_id": 1000 + numero,
                        "name": f"Tarea nueva {numero}",
                        "course_name": "Redes",
                        "sort_at": "2026-12-20T10:00:00+01:00",
                        "actionable": True,
                    }
                    for numero in range(205)
                ],
                {"items": []},
                {"items": []},
                {},
                [],
            ),
            now=AHORA_TS,
        ),
    )

    # --- la previsualización: el token se inyecta -------------------------------------------
    emisiones: list[dict[str, Any]] = []

    def issue_falso(accion: str, payload: dict[str, Any]) -> dict[str, Any]:
        emisiones.append({"accion": accion, "payload": _copia(payload)})
        return dict(TOKEN)

    issue_real = confirmations.ACTION_CONFIRMATIONS.issue
    confirmations.ACTION_CONFIRMATIONS.issue = issue_falso
    servidor.ACTION_CONFIRMATIONS = confirmations.ACTION_CONFIRMATIONS

    previews: list[dict[str, Any]] = []

    def caso_preview(
        nombre: str,
        *,
        dias: int = 60,
        max_cursos: int = 20,
        identidad: int = USER_ID,
        instantanea: dict[str, Any] | None = None,
        fallidas: tuple[str, ...] = (),
    ) -> None:
        identidad_vigente["valor"] = identidad
        pasada["instantanea"] = instantanea if instantanea is not None else actual
        pasada["fallidas"] = list(fallidas)
        pasada["alcance"] = change_history.scope_for(identidad)
        argumentos = {"days": dias, "max_courses": max_cursos}
        antes = len(emisiones)
        valor, texto, es_error = ejecutar("preview_save_campus_snapshot", argumentos)
        previews.append(
            {
                "nombre": nombre,
                "herramienta": "preview_save_campus_snapshot",
                "identidad": identidad,
                "actual": ref(pasada["instantanea"]),
                "fallidas": list(fallidas),
                "dias": dias,
                "max_cursos": max_cursos,
                "emitido": emisiones[antes:] or None,
                "token": None if len(emisiones) == antes else TOKEN,
                "texto": texto,
                "es_error": es_error,
            }
        )

    caso_preview("preview_completa")
    caso_preview("preview_con_fallidas", fallidas=("entregas: el Campus no contestó",),
                 instantanea=parcial)
    caso_preview("preview_sin_fuentes", instantanea=campus_changes.build({}, now=AHORA_TS))
    caso_preview("preview_sin_identidad", identidad=0)
    caso_preview("preview_dias_fuera_de_rango", dias=367)

    confirmations.ACTION_CONFIRMATIONS.issue = issue_real

    # --- el guardado: el archivo se escribe de verdad, pero en el directorio temporal --------
    guardados: list[dict[str, Any]] = []

    def caso_guardado(
        nombre: str,
        *,
        instantanea: dict[str, Any],
        previo: dict[str, Any] | None = None,
        dias: int = 60,
        max_cursos: int = 20,
        identidad: int = USER_ID,
        fallidas: tuple[str, ...] = (),
        token: str | None = None,
    ) -> str:
        limpiar_almacen()
        if previo is not None:
            escribir_alcance(f"u{USER_ID}", previo)
        identidad_vigente["valor"] = identidad
        pasada["instantanea"] = instantanea
        pasada["fallidas"] = list(fallidas)
        pasada["alcance"] = change_history.scope_for(identidad)
        if token is None:
            alcance = change_history.scope_for(identidad)
            emitido = issue_real(
                servidor.SNAPSHOT_ACTION,
                {"days": dias, "max_courses": max_cursos, "scope": alcance},
            )
            token = emitido["confirmation_token"]
        argumentos = {
            "confirmation_token": token,
            "days": dias,
            "max_courses": max_cursos,
        }
        valor, texto, es_error = ejecutar("save_campus_snapshot", argumentos)
        ruta = almacen / f"u{USER_ID}.json"
        escrito = ruta.read_text(encoding="utf-8") if ruta.exists() else None
        guardados.append(
            {
                "nombre": nombre,
                "herramienta": "save_campus_snapshot",
                "identidad": identidad,
                "previo": previo,
                "actual": ref(instantanea),
                "fallidas": list(fallidas),
                "dias": dias,
                "max_cursos": max_cursos,
                "contenido": escrito,
                "texto": texto,
                "es_error": es_error,
            }
        )
        return escrito or ""

    caso_guardado("guardado_nuevo", instantanea=actual)
    caso_guardado(
        "guardado_sobre_lo_guardado",
        instantanea=actual,
        previo=documento([anterior]),
    )
    caso_guardado(
        "guardado_identico",
        instantanea=actual,
        previo=documento([anterior, actual]),
    )
    caso_guardado("guardado_sin_identidad", instantanea=actual, identidad=0)
    caso_guardado("guardado_dias_fuera_de_rango", instantanea=actual, dias=0)
    caso_guardado(
        "guardado_archivo_ilegible",
        instantanea=actual,
        previo={"v": 2, "cuenta": f"u{USER_ID}", "instantaneas": []},
    )
    caso_guardado("guardado_con_fallidas", instantanea=parcial,
                  fallidas=("notas: el Campus no contestó",))

    # Una pasada que no cambió nada sustituye; seis pasadas distintas dejan las cinco últimas.
    limpiar_almacen()
    identidad_vigente["valor"] = USER_ID
    pasada["instantanea"] = anterior
    pasada["fallidas"] = []
    pasada["alcance"] = f"u{USER_ID}"
    secuencia: list[dict[str, Any]] = []
    pasadas: list[dict[str, Any]] = [anterior, actual, parcial]
    pasadas.append(
        campus_changes.build(
            respuestas(_copia(ENTREGAS), {"items": []}, {"items": []}, {}, []), now=AHORA_TS + 60
        )
    )
    pasadas.append(campus_changes.build({}, now=AHORA_TS + 120))
    pasadas.append(
        campus_changes.build(
            respuestas([], {"items": []}, {"items": []}, {}, []), now=AHORA_TS + 180
        )
    )
    for indice, instantanea in enumerate(pasadas):
        pasada["instantanea"] = instantanea
        emitido = issue_real(
            servidor.SNAPSHOT_ACTION,
            {"days": 60, "max_courses": 20, "scope": f"u{USER_ID}"},
        )
        valor, texto, es_error = ejecutar(
            "save_campus_snapshot",
            {
                "confirmation_token": emitido["confirmation_token"],
                "days": 60,
                "max_courses": 20,
            },
        )
        ruta = almacen / f"u{USER_ID}.json"
        escrito = ruta.read_text(encoding="utf-8") if ruta.exists() else None
        secuencia.append(
            {
                "paso": indice + 1,
                "actual": ref(instantanea),
                "contenido": escrito,
                "texto": texto,
                "es_error": es_error,
            }
        )

    # --- las piezas puras: construir, diff, adaptadores, desde, instantáneas y cuentas -------
    construccion: list[dict[str, Any]] = []

    def caso_construccion(
        nombre: str,
        respuestas_: dict[str, Any],
        *,
        cursos: dict[str, str] | None = None,
        ahora: float = AHORA_TS,
    ) -> None:
        construccion.append(
            {
                "nombre": nombre,
                "respuestas": {
                    clave: {
                        "datos": respuesta.data,
                        "correcta": respuesta.ok,
                        "truncada": respuesta.truncated,
                    }
                    for clave, respuesta in respuestas_.items()
                },
                "cursos": cursos or {},
                "ahora": ahora,
                "instantanea": ref(campus_changes.build(respuestas_, cursos=cursos, now=ahora)),
            }
        )

    caso_construccion(
        "construccion_completa",
        respuestas(_copia(ENTREGAS), _copia(CONTENIDOS_9), _copia(CONTENIDOS_33), _copia(NOTAS),
                   _copia(AVISOS)),
    )
    caso_construccion(
        "construccion_con_nombres_de_curso",
        respuestas(_copia(ENTREGAS), _copia(CONTENIDOS_9), _copia(CONTENIDOS_33), _copia(NOTAS),
                   _copia(AVISOS)),
        cursos={"foro": "Avisos de Redes", "contenidos/9": "Cálculo I"},
    )
    caso_construccion(
        "construccion_parcial",
        respuestas(_copia(ENTREGAS), _copia(CONTENIDOS_9), _copia(CONTENIDOS_33), _copia(NOTAS),
                   _copia(AVISOS), fallidas=("notas",), cortadas=("contenidos/33",)),
    )
    caso_construccion(
        "construccion_vacia",
        {
            "pendientes": campus_changes.Answer(data=[], ok=True),
            "contenidos/9": campus_changes.Answer(data={"items": []}, ok=True),
            "notas": campus_changes.Answer(data={"courses": []}, ok=True),
            "otra/cosa": campus_changes.Answer(data={"lo": "que sea"}, ok=True),
        },
    )
    caso_construccion(
        "construccion_tipos_raros",
        {
            "pendientes": campus_changes.Answer(data="no soy una lista", ok=True),
            "contenidos/9": campus_changes.Answer(data=None, ok=True),
            "notas": campus_changes.Answer(data={"courses": None}, ok=True),
            "foro": campus_changes.Answer(
                data={"discussions": [{"discussion_id": 7, "replies": "3"}]}, ok=True
            ),
        },
    )

    diferencias: list[dict[str, Any]] = []

    def caso_diferencia(nombre: str, referencia: dict[str, Any] | None,
                        despues: dict[str, Any]) -> None:
        encontrados = campus_changes.difference(referencia, despues)
        diferencias.append(
            {
                "nombre": nombre,
                "referencia": ref(referencia),
                "actual": ref(despues),
                "cambios": encontrados,
                "resumen": campus_changes.summary(encontrados),
            }
        )

    caso_diferencia("diff_sin_referencia", None, actual)
    caso_diferencia("diff_completa", anterior, actual)
    caso_diferencia("diff_parcial", anterior, parcial)
    caso_diferencia("diff_nada", anterior, anterior)
    solo_curso = _copia(actual)
    solo_curso["registros"]["foro"]["501"][1] = "Otro nombre de asignatura"
    caso_diferencia("diff_solo_cambia_el_curso", anterior, solo_curso)

    adaptadores: list[dict[str, Any]] = []
    adaptadores.append(
        {
            "funcion": "grades_page",
            "entrada": {"overview": _copia(NOTAS), "nombres": NOMBRES},
            "esperado": campus_changes.grades_page(_copia(NOTAS), NOMBRES),
        }
    )
    adaptadores.append(
        {
            "funcion": "grades_page",
            "entrada": {"overview": {"grades": []}, "nombres": {}},
            "esperado": campus_changes.grades_page({"grades": []}, {}),
        }
    )
    adaptadores.append(
        {
            "funcion": "grades_page",
            "entrada": {"overview": {"otra_cosa": 1}, "nombres": {}},
            "esperado": campus_changes.grades_page({"otra_cosa": 1}, {}),
        }
    )
    adaptadores.append(
        {
            "funcion": "announcements_page",
            "entrada": {"items": _copia(AVISOS)},
            "esperado": campus_changes.announcements_page(_copia(AVISOS)),
        }
    )
    adaptadores.append(
        {
            "funcion": "announcements_page",
            "entrada": {"items": []},
            "esperado": campus_changes.announcements_page([]),
        }
    )

    desde: list[dict[str, Any]] = []
    guardadas = [mas_vieja, anterior, actual]
    for texto in [None, "", "   ", "todas", "TODO", "hoxe", "Hoxe", "onte", "ayer", "semana", "mes",
                  "7d", "12h", "0d", "2026-12-01", "2026/12/01", "2026-12-01T00:00:00+00:00",
                  "2026-01-15", "mañá", "7s", "2026-02-30"]:
        entrada = {
            "texto": texto,
            "ahora": AHORA_TS,
            "guardadas": [ref(mas_vieja), ref(anterior), ref(actual)],
        }
        try:
            campus_changes.check_since(texto)
            entrada["comprueba"] = "ok"
        except ValueError as error:
            entrada["comprueba"] = str(error)
        try:
            referencia, nota = campus_changes.parse_since(texto, guardadas)
        except ValueError as error:
            entrada["error"] = str(error)
            desde.append(entrada)
            continue
        entrada["elegida"] = None if referencia is None else referencia["tomado_en"]
        entrada["nota"] = nota
        desde.append(entrada)

    # Solo instantes dentro de la ventana que declara `campus_core::madrid`: fuera de ella el port
    # se queda en UTC a propósito, en vez de inventar la regla histórica de husos.
    instantes: list[dict[str, Any]] = []
    for marca in [AHORA_TS, HACE_UN_DIA, HACE_CUARENTA_DIAS, 1764544500.5, 820_454_400.0,
                  7_000_000_000.0]:
        instantes.append(
            {
                "entrada": marca,
                "esperado": campus_changes.moment_text({"tomado_en": marca}),
            }
        )

    utilizables = [
        {"entrada": ref(instantanea), "esperado": campus_changes.usable(instantanea)}
        for instantanea in [actual, anterior, {"registros": {}, "fuentes": []}, None, [], "x",
                            {"registros": [], "fuentes": [], "tomado_en": 1},
                            {"registros": {}, "fuentes": {}, "tomado_en": 1},
                            {"registros": {}, "fuentes": [], "tomado_en": 0}]
    ]

    recordadas: list[dict[str, Any]] = []
    for guardadas_, instantanea, retener in [
        ([], actual, 5),
        ([anterior], actual, 5),
        ([anterior, actual], actual, 5),
        ([mas_vieja, anterior], actual, 1),
        ([mas_vieja, anterior], actual, 0),
        ([anterior], parcial, 5),
    ]:
        recordadas.append(
            {
                "guardadas": [ref(instantanea) for instantanea in guardadas_],
                "instantanea": ref(instantanea),
                "retener": retener,
                "esperado": [
                    ref(instantanea)
                    for instantanea in campus_changes.remembered(guardadas_, instantanea,
                                                                keep=retener)
                ],
            }
        )

    cuentas: list[dict[str, Any]] = []
    for identidad in [USER_ID, 1, 0, -3, 10**18]:
        alcance = change_history.scope_for(identidad)
        entrada: dict[str, Any] = {
            "identidad": identidad,
            "alcance": alcance,
            "valido": bool(alcance),
        }
        try:
            ruta = change_history.path_for(alcance)
            entrada["fichero"] = ruta.name
            entrada["espacio"] = ruta.parent.name
        except ValueError as error:
            entrada["error"] = str(error)
        cuentas.append(entrada)

    almacen_casos: list[dict[str, Any]] = []

    def caso_almacen(nombre: str, documentos: list[dict[str, Any]]) -> None:
        archivo(documentos)
        cargado = change_history.load(f"u{USER_ID}")
        almacen_casos.append(
            {
                "nombre": nombre,
                "documentos": documentos,
                "cargado": [ref(instantanea) for instantanea in cargado],
            }
        )

    caso_almacen("almacen_vacio", [])
    caso_almacen(
        "almacen_normal",
        [{"alcance": f"u{USER_ID}", "documento": documento([mas_vieja, anterior, actual])}],
    )
    caso_almacen(
        "almacen_de_otra_cuenta",
        [{"alcance": f"u{USER_ID}", "documento": documento([anterior], f"u{OTRA_CUENTA}")}],
    )
    caso_almacen("almacen_con_basura_dentro", [
        {
            "alcance": f"u{USER_ID}",
            "documento": documento([{"lo": "que sea"}, anterior, "no soy un objeto", actual]),
        }
    ])
    caso_almacen("almacen_con_seis", [
        {
            "alcance": f"u{USER_ID}",
            "documento": documento(
                [
                    mas_vieja,
                    anterior,
                    actual,
                    parcial,
                    campus_changes.build({}, now=AHORA_TS + 60),
                    campus_changes.build({}, now=AHORA_TS + 120),
                ]
            ),
        }
    ])

    dorado = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_historial_goldens.py con un Campus de "
            "mentira y un archivo por cuenta en un directorio temporal. Huso fijado a "
            "Europe/Madrid y reloj clavado. Las instantáneas que se repiten se guardan una vez en "
            "«instantaneas» y los casos las citan por su nombre. No se ha hablado con la USC."
        ),
        "usuario": USER_ID,
        "otra_cuenta": OTRA_CUENTA,
        "ahora": AHORA_TS,
        "retencion": change_history.RETENCION,
        "formato": change_history.FORMAT,
        "espacio": change_history.NAMESPACE,
        "accion": servidor.SNAPSHOT_ACTION,
        "instantaneas": {nombre: _copia(instantanea)
                         for instantanea, nombre in (
                             (instantanea, NOMBRADAS[id(instantanea)])
                             for instantanea in [actual, parcial, anterior, mas_vieja]
                         )},
        "casos": casos,
        "previews": previews,
        "guardados": guardados,
        "secuencia": secuencia,
        "construccion": construccion,
        "diferencias": diferencias,
        "adaptadores": adaptadores,
        "desde": desde,
        "instantes": instantes,
        "utilizables": utilizables,
        "recordadas": recordadas,
        "cuentas": cuentas,
        "almacen": almacen_casos,
    }
    destino = FIXTURES / "golden" / "historial_cases.json"
    destino.write_text(json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    errores = sum(1 for caso in casos + previews + guardados if caso["es_error"])
    print(
        f"escritos: {len(casos)} casos de lista, {len(previews)} previews, "
        f"{len(guardados)} guardados ({errores} de error), {len(construccion)} construcciones, "
        f"{len(diferencias)} diferencias en {destino.relative_to(REPOSITORIO)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
