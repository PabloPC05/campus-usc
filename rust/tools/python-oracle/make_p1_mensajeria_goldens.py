"""Genera los dorados diferenciales de las seis lecturas P1 de mensajería y foros.

Mismo trato que `make_p1_goldens.py`: se ejecuta el código Python del repositorio con un Campus de
mentira, se guarda el JSON exacto y el texto que el servidor pondría en `content[0].text`, y las
pruebas de Rust comparan byte a byte sin necesitar Python.

Lo que hace distinto a `make_p1_goldens.py`:

- el Campus de mentira **no reimplementa** la lógica del oráculo: `list_courses`,
  `announcements` y `search_message_contacts` se ejecutan tal cual desde `RestMoodleGateway`,
  con lo que la heurística de foros de novedades, el corte por antigüedad y la unión de
  contactos son los del oráculo y no una copia;
- el **guion** de cada caso dice qué payload sirve cada invocación, en orden. Así un caso puede
  pedir dos veces la misma función con respuestas distintas (la sonda de no leídos de
  `list_messages` lo necesita) y el dorado guarda además los argumentos con los que se pidió,
  para que la prueba de Rust compruebe que manda lo mismo;
- el **reloj está fijado**: `list_announcements` corta por `time.time()`, así que se sustituye el
  módulo `time` del servicio por uno que devuelve siempre `AHORA`. Sin eso el dorado caducaría
  solo y la prueba empezaría a fallar con el paso de los días;
- no arranca ningún servidor ni habla con la USC: solo fixtures sintéticos escritos aquí.

Uso (con el entorno fijado por `constraints.txt`):

    python3 rust/tools/python-oracle/make_p1_mensajeria_goldens.py
"""

from __future__ import annotations

import asyncio
import json
import sys
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures"

USER_ID = 4242

# El reloj de los casos, el mismo que congela el resto de dorados del piloto
# (`CAMPUS_USC_RS_AHORA`). `list_announcements` filtra por `time.time() - since_days * 86400`, así
# que se fija aquí y se guarda en el dorado: la prueba de Rust recibe el mismo instante.
AHORA = 1_765_000_000
UN_DIA = 86_400

# -------------------------------------------------------------------------------------------- #
# Las respuestas del Campus de mentira. Llevan ruido a propósito: HTML en los textos, ceros y
# cadenas donde Moodle manda números, listas que no son listas, URLs relativas o en claro que
# tienen que caer del resultado, y un `wstoken` colado en un objeto por si alguien lo copia.
# -------------------------------------------------------------------------------------------- #

CURSOS = {
    "courses": [
        {
            "id": 9,
            "fullname": "Cálculo <b>I</b>",
            "shortname": "CALC1",
            "startdate": 1_765_000_000,
            "enddate": 1_780_000_000,
            "viewurl": "https://cv.usc.es/course/view.php?id=9",
        },
        {
            "id": 10,
            "fullname": "Álgebra",
            "shortname": "ALG",
            "startdate": 0,
            "hidden": False,
        },
    ],
    "nextoffset": 0,
}

FOROS = {
    "forums": [
        {
            "id": 11,
            "course": 9,
            "cmid": 77,
            "type": "general",
            "name": "Foro de <b>dudas</b>",
            "intro": "<p>Pregunta aquí</p>",
            "cancreatediscussions": True,
            "wstoken": "no-debe-salir",
        },
        {
            "id": 12,
            "course": 9,
            "courseid": 9,
            "cmid": 78,
            "type": "news",
            "name": "Novedades",
            "intro": "",
            "cancreatediscussions": 0,
        },
        {
            "id": 13,
            "courseid": 10,
            "cmid": 79,
            "type": "general",
            "name": "Avisos de <i>Álgebra</i>",
            "intro": None,
            "cancreatediscussions": 1,
        },
    ],
    "warnings": [
        {"warningcode": "noforum", "message": "<b>ojo</b>", "item": "13", "itemid": 13},
    ],
}

# La misma respuesta como lista suelta: `allow_list` de `_mapping_items` la admite y hay que
# reproducirlo, porque el oráculo acepta las dos formas.
FOROS_LISTA = [FOROS["forums"][0], FOROS["forums"][2]]

FOROS_ALGEBRA = {"forums": [FOROS["forums"][2]], "warnings": []}

DISCUSIONES = {
    "discussions": [
        {
            "discussion": 301,
            "forum": 11,
            "course": 9,
            "name": "¿Cómo se hace el <b>ejercicio</b> 3?",
            "message": "<p>No me sale</p>",
            "userfullname": "Otra Persona",
            "userid": 7,
            "created": 1_765_000_000,
            "timemodified": 1_765_003_600,
            "numreplies": 4,
            "numunread": 1,
            "pinned": False,
            "locked": False,
            "discussionurl": "https://cv.usc.es/mod/forum/discuss.php?d=301",
        },
        {
            "id": 302,
            "forum": 11,
            "course": 9,
            "subject": "Sin userfullname",
            "message": "Texto plano",
            "user": {"fullname": "Tercera <i>Persona</i>"},
            "userid": "7",
            "created": "0",
            "numreplies": "2",
            "pinned": 1,
            "discussionurl": "/mod/forum/discuss.php?d=302",
        },
    ],
    "warnings": [],
}

# Foro de novedades de Cálculo I: un aviso reciente, uno viejo (lo tira el corte de `since_days`)
# y otro sin fecha de modificación, que el oráculo conserva.
AVISOS = {
    "discussions": [
        {
            "discussion": 401,
            "forum": 12,
            "course": 9,
            "name": "Cambio de <b>aula</b>",
            "message": "La clase del viernes se mueve al aula 3",
            "userfullname": "Profesorado",
            "userid": 55,
            "created": AHORA - 2 * UN_DIA,
            "timemodified": AHORA - UN_DIA,
        },
        {
            "discussion": 402,
            "forum": 12,
            "course": 9,
            "name": "Aviso viejo",
            "message": "De hace más de un mes",
            "userfullname": "Profesorado",
            "created": AHORA - 50 * UN_DIA,
            "timemodified": AHORA - 40 * UN_DIA,
        },
    ],
    "warnings": [],
}

AVISOS_ALGEBRA = {
    "discussions": [
        {
            "discussion": 403,
            "forum": 13,
            "course": 10,
            "subject": "Sin fechas",
            "message": "<p>Sin fecha de modificación</p>",
            "author": "Coordinación",
            "url": "https://cv.usc.es/mod/forum/discuss.php?d=403",
        }
    ]
}

MENSAJES = {
    "messages": [
        {
            "id": 101,
            "conversationid": 55,
            "useridfrom": 7,
            "useridto": USER_ID,
            "text": "Hola <b>clase</b>",
            "timecreated": 1_765_000_000,
            "isread": False,
        },
        {
            "id": 102,
            "conversationid": 55,
            "useridfrom": USER_ID,
            "useridto": 7,
            "smallmessage": "Hasta <i>luego</i>",
            "timecreated": 1_765_003_600,
            "isread": True,
            "wstoken": "no-debe-salir",
        },
    ],
    "warnings": [
        {"warningcode": "x", "message": "<b>ojo</b>", "item": "1", "itemid": 1},
    ],
}

# La sonda de no leídos: solo el 101, así que el 102 sale como leído y el 101 como no leído.
MENSAJES_NO_LEIDOS = {
    "messages": [
        {
            "id": 101,
            "useridfrom": 7,
            "useridto": USER_ID,
            "text": "Hola",
            "timecreated": 1_765_000_000,
        }
    ],
    "warnings": [],
}

CONVERSACION = {
    "messages": [
        {
            "id": 201,
            "conversationid": 55,
            "useridfrom": USER_ID,
            "useridto": 7,
            "text": "<p>Mensaje uno</p>",
            "timecreated": 1_765_000_000,
        },
        {
            "id": 202,
            "conversationid": 55,
            "useridfrom": 7,
            "useridto": USER_ID,
            "fullmessage": "Mensaje dos",
            "timecreated": 0,
            "isread": 1,
        },
    ],
    "members": [
        {
            "id": 7,
            "fullname": "Otra <b>Persona</b>",
            "profileimageurl": "https://cv.usc.es/theme/image.php/academi/core/1/u/f1",
        },
        {
            "id": USER_ID,
            "fullname": "Alumno Sintético",
            "profileurl": "http://cv.usc.es/user/profile.php?id=4242",
        },
    ],
    "warnings": [],
}

CONTACTOS = {
    "contacts": [
        {"id": 7, "fullname": "Otra <b>Persona</b>", "iscontact": True},
        {"userid": 8, "name": "  Sin   espacios  ", "iscontact": False},
        {"id": 7, "fullname": "Duplicada", "iscontact": True},
    ],
    "noncontacts": [{"id": 9, "fullname": "No contacto"}],
    "users": [{"id": 0, "fullname": "Cero"}, {"id": 10, "fullname": "Usuario 10"}],
}

# Nombre del fixture -> (función de Moodle que lo sirve, payload). El nombre del fichero puede
# no coincidir con la función cuando hay dos respuestas distintas para la misma función.
FIXTURES_MOODLE: dict[str, tuple[str, Any]] = {
    "core_course_get_enrolled_courses_by_timeline_classification": (
        "core_course_get_enrolled_courses_by_timeline_classification",
        CURSOS,
    ),
    "core_message_get_messages": ("core_message_get_messages", MENSAJES),
    "core_message_get_messages_no_leidos": ("core_message_get_messages", MENSAJES_NO_LEIDOS),
    "core_message_get_conversation_messages": (
        "core_message_get_conversation_messages",
        CONVERSACION,
    ),
    "core_message_search_contacts": ("core_message_search_contacts", CONTACTOS),
    "mod_forum_get_forums_by_courses": ("mod_forum_get_forums_by_courses", FOROS),
    "mod_forum_get_forums_by_courses_lista": ("mod_forum_get_forums_by_courses", FOROS_LISTA),
    "mod_forum_get_forums_by_courses_algebra": (
        "mod_forum_get_forums_by_courses",
        FOROS_ALGEBRA,
    ),
    "mod_forum_get_forum_discussions": ("mod_forum_get_forum_discussions", DISCUSIONES),
    "mod_forum_get_forum_discussions_avisos": ("mod_forum_get_forum_discussions", AVISOS),
    "mod_forum_get_forum_discussions_avisos_algebra": (
        "mod_forum_get_forum_discussions",
        AVISOS_ALGEBRA,
    ),
}

# nombre del caso, herramienta, argumentos de la herramienta y guion (fixtures servidos en orden).
CASOS: tuple[tuple[str, str, dict[str, Any], tuple[str, ...]], ...] = (
    (
        "mensajes_recibidos_todos",
        "list_messages",
        {},
        ("core_message_get_messages", "core_message_get_messages_no_leidos"),
    ),
    (
        "mensajes_recibidos_pagina",
        "list_messages",
        {"offset": 1, "limit": 1},
        ("core_message_get_messages", "core_message_get_messages_no_leidos"),
    ),
    # La cadena vacía es un valor y el oráculo la rechaza; el envoltorio no puede convertirla en
    # «recibidos» y devolver una lectura que él no devuelve.
    (
        "mensajes_direccion_vacia",
        "list_messages",
        {"direction": ""},
        # El oráculo lo rechaza antes de llamar al Campus: el caso no gasta ninguna respuesta.
        (),
    ),
    (
        "mensajes_enviados_no_leidos",
        "list_messages",
        {"direction": "sent", "read_status": "unread", "limit": 5},
        ("core_message_get_messages_no_leidos",),
    ),
    (
        "mensajes_leidos",
        "list_messages",
        {"read_status": "read"},
        ("core_message_get_messages",),
    ),
    ("mensajes_direccion_rara", "list_messages", {"direction": "todas"}, ()),
    ("mensajes_tipo_raro", "list_messages", {"message_type": "avisos"}, ()),
    ("mensajes_estado_raro", "list_messages", {"read_status": "todos"}, ()),
    ("mensajes_limite_cero", "list_messages", {"limit": 0}, ()),
    ("mensajes_offset_negativo", "list_messages", {"offset": -1}, ()),
    (
        "conversacion_mensajes",
        "list_conversation_messages",
        {"conversation_id": 55},
        ("core_message_get_conversation_messages",),
    ),
    (
        "conversacion_minimo",
        "list_conversation_messages",
        {
            "conversation_id": 55,
            "offset": 0,
            "limit": 1,
            "newest": False,
            "time_from": 1_765_000_000,
        },
        ("core_message_get_conversation_messages",),
    ),
    ("conversacion_sin_id", "list_conversation_messages", {"conversation_id": 0}, ()),
    (
        "conversacion_tiempo_negativo",
        "list_conversation_messages",
        {"conversation_id": 55, "time_from": -1},
        (),
    ),
    (
        "foros",
        "list_forums",
        {},
        ("mod_forum_get_forums_by_courses",),
    ),
    (
        "foros_por_curso",
        "list_forums",
        {"course_ids": [9, 9, 10], "offset": 1, "limit": 1},
        ("mod_forum_get_forums_by_courses",),
    ),
    (
        "foros_lista_suelta",
        "list_forums",
        {},
        ("mod_forum_get_forums_by_courses_lista",),
    ),
    ("foros_curso_cero", "list_forums", {"course_ids": [9, 0]}, ()),
    (
        "foros_demasiados",
        "list_forums",
        {"course_ids": list(range(1, 102))},
        (),
    ),
    (
        "discusiones",
        "list_forum_discussions",
        {"forum_id": 11},
        ("mod_forum_get_forum_discussions",),
    ),
    (
        "discusiones_pagina",
        "list_forum_discussions",
        {"forum_id": 11, "page": 2, "per_page": 10},
        ("mod_forum_get_forum_discussions",),
    ),
    (
        "discusiones_por_pagina_cero",
        "list_forum_discussions",
        {"forum_id": 11, "per_page": 0},
        (),
    ),
    ("discusiones_foro_cero", "list_forum_discussions", {"forum_id": 0}, ()),
    (
        "anuncios",
        "list_announcements",
        {},
        (
            "core_course_get_enrolled_courses_by_timeline_classification",
            "mod_forum_get_forums_by_courses",
            "mod_forum_get_forum_discussions_avisos",
            "mod_forum_get_forum_discussions_avisos_algebra",
        ),
    ),
    (
        "anuncios_limite_uno",
        "list_announcements",
        {"since_days": 30, "limit": 1},
        (
            "core_course_get_enrolled_courses_by_timeline_classification",
            "mod_forum_get_forums_by_courses",
            "mod_forum_get_forum_discussions_avisos",
        ),
    ),
    (
        "anuncios_por_curso",
        "list_announcements",
        {"course_ids": [10], "since_days": 90},
        (
            "core_course_get_enrolled_courses_by_timeline_classification",
            "mod_forum_get_forums_by_courses_algebra",
            "mod_forum_get_forum_discussions_avisos_algebra",
        ),
    ),
    ("anuncios_sin_dias", "list_announcements", {"since_days": 0}, ()),
    ("anuncios_limite_largo", "list_announcements", {"since_days": 30, "limit": 101}, ()),
    (
        "contactos",
        "search_message_contacts",
        {"query": "  Otra  "},
        ("core_message_search_contacts",),
    ),
    (
        "contactos_limite_tres",
        "search_message_contacts",
        {"query": "otra", "limit": 3},
        ("core_message_search_contacts",),
    ),
    ("contactos_consulta_corta", "search_message_contacts", {"query": "a"}, ()),
    (
        "contactos_limite_cero",
        "search_message_contacts",
        {"query": "ana", "limit": 0},
        (),
    ),
    (
        "contactos_limite_largo",
        "search_message_contacts",
        {"query": "ana", "limit": 51},
        (),
    ),
    (
        "contactos_consulta_larga",
        "search_message_contacts",
        {"query": "x" * 201},
        (),
    ),
)


class Reloj:
    """El reloj fijo de los casos, con la forma del módulo `time` del servicio."""

    def time(self) -> float:
        return float(AHORA)

    def monotonic(self) -> float:
        return 1_000.0


class GatewayFalso:
    """El Campus de mentira: sirve el guion del caso y apunta lo que se le pidió.

    Lo único que implementa aquí es el cable (`invoke`, `status`); la lógica de cursos, avisos y
    contactos se ejecuta desde `RestMoodleGateway` para que sea la del oráculo sin copiarla.
    """

    def __init__(self, guion: tuple[str, ...]) -> None:
        self._guion = list(guion)
        self.intercambios: list[dict[str, Any]] = []

    async def _call(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        return await self.invoke(function, arguments)

    async def invoke(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        if not self._guion:
            raise AssertionError(f"el guion del caso se acabó antes de pedir {function}")
        nombre = self._guion.pop(0)
        esperada, payload = FIXTURES_MOODLE[nombre]
        if esperada != function:
            raise AssertionError(f"el guion esperaba {esperada} y se pidió {function}")
        self.intercambios.append(
            {
                "funcion": function,
                "argumentos": json.loads(json.dumps(arguments or {})),
                "fixture": nombre,
            }
        )
        return json.loads(json.dumps(payload))

    def pendiente(self) -> list[str]:
        return list(self._guion)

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

    async def _info(self, refresh: bool = False) -> dict[str, Any]:
        del refresh
        return {"userid": USER_ID}

    async def list_courses(self, include_archived: bool = False) -> list[dict[str, Any]]:
        from campus_usc_core.campus import RestMoodleGateway

        return await RestMoodleGateway.list_courses(self, include_archived)

    async def announcements(
        self, courses: Any, limit: int
    ) -> list[dict[str, Any]]:
        from campus_usc_core.campus import RestMoodleGateway

        return await RestMoodleGateway.announcements(self, courses, limit)

    async def search_message_contacts(self, query: str, limit: int) -> Any:
        from campus_usc_core.campus import RestMoodleGateway

        return await RestMoodleGateway.search_message_contacts(self, query, limit)


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    (FIXTURES / "moodle").mkdir(parents=True, exist_ok=True)
    for nombre, (_funcion, payload) in FIXTURES_MOODLE.items():
        ruta = FIXTURES / "moodle" / f"{nombre}.json"
        cuerpo = json.dumps(payload, ensure_ascii=False, indent=2) + "\n"
        # Nunca se pisa un fixture con otro contenido: los de este script se reescriben solos si no
        # han cambiado, y si alguien quiere otro payload borra el fichero a mano.
        if ruta.exists() and ruta.read_text(encoding="utf-8") != cuerpo:
            raise SystemExit(f"no se sobreescribe un fixture distinto: {ruta.name}")
        ruta.write_text(cuerpo, encoding="utf-8")

    servicio_py.time = Reloj()
    actual = {"falso": None}
    servicio_py.create_campus_gateway = lambda _settings=None: actual["falso"]

    async def invocar(herramienta: str, argumentos: dict[str, Any]) -> Any:
        funcion = getattr(servidor, herramienta)
        return await funcion(**argumentos)

    casos: list[dict[str, Any]] = []
    for nombre, herramienta, argumentos, guion in CASOS:
        falso = GatewayFalso(guion)
        actual["falso"] = falso
        caso: dict[str, Any] = {
            "nombre": nombre,
            "herramienta": herramienta,
            "argumentos": argumentos,
        }
        try:
            resultado = asyncio.run(invocar(herramienta, argumentos))
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            caso["texto"] = f"Error executing tool {herramienta}: {error}"
            caso["valor"] = None
            caso["es_error"] = True
        else:
            caso["texto"] = json.dumps(resultado, indent=2, ensure_ascii=False)
            caso["valor"] = resultado
            caso["es_error"] = False
        pendiente = falso.pendiente()
        if pendiente:
            raise SystemExit(f"el caso {nombre} no gastó su guion: {pendiente}")
        caso["intercambios"] = falso.intercambios
        casos.append(caso)

    dorado = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_p1_mensajeria_goldens.py con un Campus de "
            "mentira y el reloj fijo en `ahora`. Los payloads están en rust/fixtures/moodle/. "
            "No se ha hablado con la USC."
        ),
        "usuario": USER_ID,
        "ahora": AHORA,
        "respuestas": sorted(FIXTURES_MOODLE),
        "casos": casos,
    }
    destino = FIXTURES / "golden" / "p1_mensajeria_cases.json"
    destino.write_text(
        json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    errores = sum(1 for caso in casos if caso["es_error"])
    print(f"escritos: {len(casos)} casos ({errores} de error) en {destino.relative_to(REPOSITORIO)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
