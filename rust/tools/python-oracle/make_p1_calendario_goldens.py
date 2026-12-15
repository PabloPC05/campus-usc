"""Genera los dorados diferenciales de las lecturas P1 de calendario y cuestionarios.

Mismo trato que `make_p1_goldens.py`: se ejecuta el código Python del repositorio con un Campus de
mentira, se guarda el JSON exacto de cada payload y el texto que el servidor pone en
`content[0].text`, y las pruebas de Rust comparan byte a byte sin necesitar Python.

Lo que hace distinto a `make_p1_goldens.py`:

- el Campus de mentira de este script sabe hacer lo que estas cuatro herramientas piden de él:
  `action_events` (el timeline paginado) y `event_by_id` (el detalle de un evento), copiados de
  `campus_usc_core.campus` para no inventar respuestas;
- **el reloj está congelado** en `AHORA`: `list_upcoming_events` calcula su ventana con
  `datetime.now(MADRID)`, así que el dorado fija el instante y lo escribe en el fichero para que
  Rust llame a su función con el mismo `ahora`;
- hay dos gateways: uno con las funciones del calendario habilitadas en el token y otro sin ellas,
  para dorar también el camino que falla cerrado antes de pedir nada;
- además del texto se guardan las llamadas que el servicio hizo al Campus (`pedidas`), sin contar
  el `site_info`, para comparar también los argumentos que salen.

Uso (con el entorno fijado por `constraints.txt`):

    python3 rust/tools/python-oracle/make_p1_calendario_goldens.py
"""

from __future__ import annotations

import asyncio
import json
import sys
from datetime import datetime
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures"

USER_ID = 4242

# 2026-01-15T10:00:00+01:00: invierno, dentro de la ventana de `campus_core::madrid`, y lo bastante
# lejos del cambio de hora como para que sumar días no cruce el horario de verano.
AHORA = 1768471200

# ----------------------------------------------------------------------------------------------
# Las respuestas del Campus de mentira. Llevan ruido a propósito: HTML en los nombres y en las
# descripciones, `0` donde no hay fecha, un evento sin curso y un `wstoken` colado en un objeto de
# Moodle para comprobar que el saneado lo tira.
# ----------------------------------------------------------------------------------------------

SITIO = {
    "sitename": "Campus Virtual <b>USC</b>",
    "username": "alumno.sintetico",
    "fullname": "Alumno Sintético",
    "userid": USER_ID,
    "release": "4.5",
    "uploadfiles": 1,
    "functions": [
        {"name": "core_calendar_get_calendar_events", "version": "4.5"},
        {"name": "core_calendar_get_action_events_by_timesort", "version": "4.5"},
        {"name": "core_calendar_get_calendar_event_by_id", "version": "4.5"},
    ],
}

EVENTOS_DEL_CALENDARIO = {
    "events": [
        {
            "id": 11,
            "name": "Examen <b>Parcial</b>",
            "description": "<p>Trae calculadora</p>",
            "eventtype": "course",
            "modulename": "quiz",
            "courseid": 9,
            "course": {"id": 9, "fullname": "Cálculo <i>I</i>"},
            "timestart": AHORA,
            "timesort": AHORA,
            "timeduration": 3600,
            "url": "https://campus.example/mod/quiz/view.php?id=33",
            "action": {
                "name": "Ver <b>cuestionario</b>",
                "url": "https://campus.example/mod/quiz/view.php?id=33",
                "actionable": True,
            },
            "formattedtime": "Hoy",
            "wstoken": "no-debe-salir",
        },
        {
            "id": 12,
            "name": "Evento <b>de sitio</b>",
            "description": "",
            "eventtype": "site",
            "courseid": 0,
            "timestart": 0,
            "timesort": AHORA,
            "timeduration": 0,
            "formattedtime": "",
        },
        {
            "id": 13,
            "name": "Recordatorio <i>personal</i>",
            "description": "<p>Sin curso</p>",
            "eventtype": "user",
            "timestart": 0,
            "timesort": AHORA + 3600,
            "timeduration": 0,
            "formattedtime": "Mañana",
        },
    ],
    "warnings": [],
}

EVENTOS_DEL_TIMELINE = {
    "events": [
        {
            "id": 21,
            "name": "Hoja 3 <b>pendiente</b>",
            "description": "<p>Entrega</p>" + "x" * 450,
            "eventtype": "due",
            "modulename": "assign",
            "courseid": 9,
            "course": {"id": 9, "fullname": "Cálculo <i>I</i>", "fullnamedisplay": "Cálculo I"},
            "timestart": 1769000000,
            "timesort": 1769000000,
            "timeduration": 0,
            "url": "https://campus.example/mod/assign/view.php?id=44",
            "action": {
                "name": "Entregar",
                "url": "https://campus.example/mod/assign/view.php?id=44",
                "actionable": True,
            },
            "formattedtime": "En 6 días",
        },
        {
            "id": 22,
            "name": "Cuestionario <b>2</b>",
            "description": "<p>Cierra</p>",
            "eventtype": "close",
            "modulename": "quiz",
            "courseid": 3,
            "course": {"id": 3, "fullname": "Álgebra"},
            "timestart": 1769100000,
            "timesort": 1769100000,
            "timeduration": 0,
            "formattedtime": "En 7 días",
        },
        {
            "id": 23,
            "name": "Laboratorio",
            "description": "",
            "eventtype": "open",
            "modulename": "quiz",
            "course": {"id": 12, "fullname": "Física <b>II</b>", "fullnamedisplay": "Física II"},
            "timestart": 0,
            "timeduration": 1800,
            "formattedtime": "Sin fecha",
        },
    ],
    "warnings": [{"item": "event", "itemid": 21, "warningcode": "x", "message": "<b>ojo</b>"}],
}

EVENTO_POR_ID = {
    "event": {
        "id": 21,
        "name": "Hoja 3 <b>pendiente</b>",
        "description": "<p>Entrega larga</p>" + "y" * 900,
        "eventtype": "due",
        "modulename": "assign",
        "courseid": 9,
        "course": {"id": 9, "fullname": "Cálculo <i>I</i>"},
        "timestart": 1769000000,
        "timesort": 1769000000,
        "timeduration": 0,
        "url": "https://campus.example/mod/assign/view.php?id=44",
        "action": {
            "name": "Entregar",
            "url": "https://campus.example/mod/assign/view.php?id=44",
            "actionable": True,
        },
        "formattedtime": "En 6 días",
        "sesskey": "no-debe-salir",
    }
}

RESPUESTAS: dict[str, Any] = {
    "core_webservice_get_site_info": SITIO,
    "core_calendar_get_calendar_events": EVENTOS_DEL_CALENDARIO,
    "core_calendar_get_action_events_by_timesort": EVENTOS_DEL_TIMELINE,
    "core_calendar_get_calendar_event_by_id": EVENTO_POR_ID,
}

# Los dos tokens: uno con las funciones del calendario y otro de mínimo privilegio que solo deja
# leer el detalle de un evento.
GATEWAYS: dict[str, list[str]] = {
    "completo": [
        "core_calendar_get_calendar_events",
        "core_calendar_get_action_events_by_timesort",
        "core_calendar_get_calendar_event_by_id",
    ],
    "sin_calendario": ["core_calendar_get_calendar_event_by_id"],
}

# Los casos: nombre, herramienta, gateway y argumentos, idénticos en Python y en Rust.
CASOS: tuple[tuple[str, str, str, dict[str, Any]], ...] = (
    (
        "eventos",
        "list_calendar_events",
        "completo",
        {"start": AHORA, "end": AHORA + 604_800},
    ),
    (
        "eventos_filtrados",
        "list_calendar_events",
        "completo",
        {
            "start": AHORA,
            "end": AHORA + 604_800,
            "course_ids": [9],
            "include_user_events": False,
            "include_site_events": False,
        },
    ),
    (
        "eventos_solo_sitio",
        "list_calendar_events",
        "completo",
        {"start": 0, "end": AHORA + 1, "course_ids": [], "include_user_events": False},
    ),
    ("eventos_inicio_negativo", "list_calendar_events", "completo", {"start": -1, "end": 10}),
    ("eventos_intervalo_vacio", "list_calendar_events", "completo", {"start": 10, "end": 10}),
    (
        "eventos_curso_cero",
        "list_calendar_events",
        "completo",
        {"start": 0, "end": 10, "course_ids": [0]},
    ),
    (
        "eventos_curso_negativo",
        "list_calendar_events",
        "completo",
        {"start": 0, "end": 10, "course_ids": [9, -3]},
    ),
    (
        "eventos_demasiados_cursos",
        "list_calendar_events",
        "completo",
        {"start": 0, "end": 10, "course_ids": list(range(1, 102))},
    ),
    (
        "eventos_sin_funcion",
        "list_calendar_events",
        "sin_calendario",
        {"start": AHORA, "end": AHORA + 604_800},
    ),
    ("proximos_por_defecto", "list_upcoming_events", "completo", {}),
    (
        "proximos_siete_dias_un_elemento",
        "list_upcoming_events",
        "completo",
        {"days": 7, "limit": 1},
    ),
    (
        "proximos_por_curso_un_elemento",
        "list_upcoming_events",
        "completo",
        {"course_ids": [9], "limit": 1},
    ),
    (
        "proximos_curso_sin_eventos",
        "list_upcoming_events",
        "completo",
        {"course_ids": [77]},
    ),
    ("proximos_cursos_vacios", "list_upcoming_events", "completo", {"course_ids": []}),
    ("proximos_dias_cero", "list_upcoming_events", "completo", {"days": 0}),
    ("proximos_limite_alto", "list_upcoming_events", "completo", {"limit": 201}),
    ("elemento", "get_work_item", "completo", {"event_id": 21}),
    ("elemento_cero", "get_work_item", "completo", {"event_id": 0}),
    ("elemento_negativo", "get_work_item", "completo", {"event_id": -3}),
    ("elemento_sin_listado", "get_work_item", "sin_calendario", {"event_id": 21}),
    ("resumen_bloqueado", "get_quiz_attempt_summary", "completo", {"attempt_id": 8}),
    ("resumen_bloqueado_cero", "get_quiz_attempt_summary", "completo", {"attempt_id": 0}),
)


class RelojFijo(datetime):
    """El reloj congelado en `AHORA`: `list_upcoming_events` no depende de la hora de la máquina."""

    @classmethod
    def now(cls, tz=None):  # noqa: ANN001, ANN206 - la firma es la de `datetime.now`
        # Se importa aquí y no arriba porque el paquete del oráculo solo está en `sys.path`
        # después de que `main` lo ponga, y este script se lee entero al arrancar.
        from campus_usc_core.domain import MADRID

        momento = datetime.fromtimestamp(AHORA, tz=MADRID)
        return momento if tz is None else momento.astimezone(tz)


class GatewayFalso:
    """Lo que el servicio del oráculo necesita del Campus, con respuestas fijas."""

    def __init__(self, respuestas: dict[str, Any], funciones: list[str]) -> None:
        self._respuestas = respuestas
        self._funciones = set(funciones)
        self.pedidas: list[tuple[str, dict[str, Any]]] = []

    async def status(self) -> dict[str, Any]:
        return {
            "authenticated": True,
            "method": "moodle_webservice",
            "site_name": "Campus Virtual USC",
            "user_name": "Alumno Sintético",
            "user_id": USER_ID,
        }

    async def verify_status(self) -> dict[str, Any]:
        return await self.status()

    async def account_identity(self) -> int:
        return USER_ID

    async def require_functions(self, functions: set[str]) -> None:
        from campus_usc_core.campus import CampusCapabilityUnavailable

        faltan = sorted(functions - self._funciones)
        if faltan:
            raise CampusCapabilityUnavailable(
                "El token de Moodle no habilita estas funciones requeridas: " + ", ".join(faltan)
            )

    async def available_functions(self) -> set[str]:
        return set(self._funciones)

    async def invoke(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        from campus_usc_core.campus import CampusCapabilityUnavailable

        self.pedidas.append((function, dict(arguments or {})))
        if function not in self._respuestas:
            raise CampusCapabilityUnavailable(
                f"La función de Moodle {function} no está disponible para esta cuenta o servidor."
            )
        return json.loads(json.dumps(self._respuestas[function]))

    async def action_events(self, start: int, end: int, limit: int) -> list[dict[str, Any]]:
        """El timeline como lo pagina Moodle: 50 cada vez, continuando tras el último id."""

        if isinstance(limit, bool) or not isinstance(limit, int) or not 1 <= limit <= 200:
            raise ValueError("limit debe estar entre 1 y 200")
        if start < 0 or end <= start:
            raise ValueError("El intervalo de eventos no es válido")
        eventos: list[dict[str, Any]] = []
        despues = 0
        while len(eventos) < limit:
            tamano = min(50, limit - len(eventos))
            payload = await self.invoke(
                "core_calendar_get_action_events_by_timesort",
                {
                    "timesortfrom": start,
                    "timesortto": end,
                    "aftereventid": despues,
                    "limitnum": tamano,
                },
            )
            pagina = payload.get("events") if isinstance(payload, dict) else None
            pagina = [item for item in pagina if isinstance(item, dict)] if pagina else []
            eventos.extend(pagina)
            ultimo = pagina[-1].get("id") if pagina else None
            if len(pagina) < tamano or not isinstance(ultimo, int) or ultimo == despues:
                break
            despues = ultimo
        return eventos[:limit]

    async def event_by_id(self, event_id: int) -> dict[str, Any]:
        from campus_usc_core.campus import CampusProtocolError

        if isinstance(event_id, bool) or not isinstance(event_id, int) or event_id <= 0:
            raise ValueError("event_id debe ser positivo")
        payload = await self.invoke(
            "core_calendar_get_calendar_event_by_id", {"eventid": event_id}
        )
        if isinstance(payload, dict) and isinstance(payload.get("event"), dict):
            return dict(payload["event"])
        if isinstance(payload, dict):
            return dict(payload)
        raise CampusProtocolError("Moodle devolvió un evento con un formato inesperado.")


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    servicio_py.datetime = RelojFijo

    # Solo se escriben los payloads del calendario: los que ya existen en `fixtures/moodle/` son de
    # otra tanda y no se tocan.
    (FIXTURES / "moodle").mkdir(parents=True, exist_ok=True)
    escritos: dict[str, str] = {}
    for funcion, payload in RESPUESTAS.items():
        if funcion == "core_webservice_get_site_info":
            continue
        nombre = f"{funcion}.json"
        ruta = FIXTURES / "moodle" / nombre
        ruta.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        escritos[funcion] = nombre

    falsos = {nombre: GatewayFalso(RESPUESTAS, funciones) for nombre, funciones in GATEWAYS.items()}
    actual = {"gateway": falsos["completo"]}
    servicio_py.create_campus_gateway = lambda _settings=None: actual["gateway"]

    async def invocar(herramienta: str, argumentos: dict[str, Any]) -> Any:
        funcion = getattr(servidor, herramienta)
        return await funcion(**argumentos)

    casos: list[dict[str, Any]] = []
    for nombre, herramienta, gateway, argumentos in CASOS:
        falso = falsos[gateway]
        actual["gateway"] = falso
        falso.pedidas.clear()
        try:
            resultado = asyncio.run(invocar(herramienta, argumentos))
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            casos.append(
                {
                    "nombre": nombre,
                    "herramienta": herramienta,
                    "gateway": gateway,
                    "argumentos": argumentos,
                    "pedidas": [
                        [funcion, datos]
                        for funcion, datos in falso.pedidas
                        if funcion != "core_webservice_get_site_info"
                    ],
                    "texto": f"Error executing tool {herramienta}: {error}",
                    "es_error": True,
                }
            )
            continue
        casos.append(
            {
                "nombre": nombre,
                "herramienta": herramienta,
                "gateway": gateway,
                "argumentos": argumentos,
                "pedidas": [
                    [funcion, datos]
                    for funcion, datos in falso.pedidas
                    if funcion != "core_webservice_get_site_info"
                ],
                "texto": json.dumps(resultado, indent=2, ensure_ascii=False),
                "valor": resultado,
                "es_error": False,
            }
        )

    dorado = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_p1_calendario_goldens.py con un Campus de "
            "mentira y el reloj congelado en `ahora`. Los payloads están en rust/fixtures/moodle/. "
            "No se ha hablado con la USC."
        ),
        "usuario": USER_ID,
        "ahora": AHORA,
        "gateways": GATEWAYS,
        "fixtures": escritos,
        "casos": casos,
    }
    destino = FIXTURES / "golden" / "p1_calendario_cases.json"
    destino.write_text(json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    errores = sum(1 for caso in casos if caso["es_error"])
    print(
        f"escritos: {len(casos)} casos ({errores} de error) "
        f"en {destino.relative_to(REPOSITORIO)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
