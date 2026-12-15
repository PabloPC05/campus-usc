"""Genera los dorados diferenciales de ``search_campus_content`` desde el oráculo Python.

Mismo trato que ``make_p1_goldens.py``, pero para la búsqueda: se monta un Campus de mentira con
respuestas fijas, se llama a la herramienta del servidor Python y se guarda el JSON exacto y el
texto que el servidor pondría en ``content[0].text``. Las pruebas de Rust comparan ese texto sin
necesitar Python.

Tres cosas que este generador hace a propósito:

- los payloads se escriben en ``rust/fixtures/moodle/`` con nombre propio (``*_busqueda.json``),
  porque los fixtures de la primera tanda no se tocan y porque ``core_course_get_contents`` no
  tenía ninguno;
- el Campus de mentira sirve un payload por asignatura, así que una asignatura que falla y una que
  devuelve una forma rota conviven con las que responden bien, igual que en el Campus de verdad;
- no arranca ningún servidor ni descarga nada: llama al servicio del oráculo con el gateway falso
  inyectado.

Uso (con el entorno fijado por ``constraints.txt``):

    python3 rust/tools/python-oracle/make_p1_busqueda_goldens.py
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

HERRAMIENTA = "search_campus_content"

# Las asignaturas que el Campus de mentira devuelve, con el ruido de siempre: el sufijo de curso
# académico que Moodle pega al nombre, HTML en el nombre y una `viewurl` que no es del Campus.
CURSOS: dict[str, Any] = {
    "courses": [
        {
            "id": 9,
            "shortname": "REDES",
            "fullname": "Redes [G4012224] [2026/2027]",
            "viewurl": "https://cv.usc.es/course/view.php?id=9",
            "visible": 1,
        },
        {
            "id": 10,
            "shortname": "PRACT",
            "fullname": "Práctica de <b>Sockets</b> [G4012225]",
            "viewurl": "https://otro.example/course/view.php?id=10",
            "visible": 1,
        },
        {
            "id": 55,
            "shortname": "LARGA",
            "fullname": "Asignatura Larga [G4012226]",
            "viewurl": "https://cv.usc.es/course/view.php?id=55",
            "visible": 1,
        },
        {
            "id": 77,
            "shortname": "FALLA",
            "fullname": "Asignatura Que Falla",
            "viewurl": "https://cv.usc.es/course/view.php?id=77",
            "visible": 1,
        },
        {
            "id": 78,
            "shortname": "ROTA",
            "fullname": "Asignatura Rota",
            "viewurl": "https://cv.usc.es/course/view.php?id=78",
            "visible": 1,
        },
    ]
}

# Los contenidos de la asignatura 9: secciones repetidas, etiquetas con descripción, materiales con
# ficheros (uno que repite el nombre del módulo, uno que no es del Campus, uno con token en la
# consulta), un enlace externo que no se puede propagar, un módulo sin id y uno sin nombre.
CONTENIDOS_9: list[dict[str, Any]] = [
    {
        "id": 101,
        "section": 0,
        "name": "Xeral",
        "modules": [
            {
                "id": 1001,
                "instance": 501,
                "modname": "label",
                "name": "Benvida",
                "description": "<p>Apuntes de <b>sockets</b> en PDF</p>",
            },
            {
                "id": 1002,
                "instance": 502,
                "modname": "resource",
                "name": "Tema 1 <b>Sockets</b>",
                "url": "https://cv.usc.es/mod/resource/view.php?id=1002",
                "contents": [
                    {
                        "type": "file",
                        "filename": "tema1-sockets.pdf",
                        "filepath": "/",
                        "filesize": 1024,
                        "mimetype": "application/pdf",
                        "fileurl": "https://cv.usc.es/webservice/pluginfile.php/1/mod_resource/content/tema1.pdf",
                        "timecreated": 1765000000,
                        "timemodified": 1765000000,
                    },
                    {"type": "file", "filename": "Tema 1 Sockets"},
                ],
            },
            {
                "id": 1003,
                "instance": 503,
                "modname": "folder",
                "name": "Cartafol de prácticas",
            },
            {
                "id": 1004,
                "instance": 504,
                "modname": "forum",
                "name": "Foro de dúbidas",
                "description": "Preguntas sobre sockets",
            },
            {
                "id": 1005,
                "instance": 505,
                "modname": "resource",
                "name": "Tema 2",
                "contents": [
                    {"type": "file", "filename": "tema2.pdf", "fileurl": "http://192.168.1.10/x.pdf"},
                    {
                        "type": "file",
                        "filename": "tema2-sockets.pdf",
                        "fileurl": "https://cv.usc.es/x.pdf?wstoken=abc",
                        "filesize": 10,
                    },
                ],
            },
            {
                "id": 1006,
                "instance": 506,
                "modname": "url",
                "name": "Enlace externo",
                "url": "https://example.com/sockets",
            },
        ],
    },
    {
        "id": 102,
        "section": 1,
        "name": "Tema 2: Práctica de sockets",
        "modules": [
            {
                "id": 1007,
                "instance": 507,
                "modname": "assign",
                "name": "Entrega da práctica",
                "description": "<p>Entrega un cliente e servidor de sockets</p>",
            },
            {"id": 1008, "instance": 508, "modname": "quiz", "name": "Cuestionario de sockets", "contents": []},
            {"modname": "resource", "name": "Sen id", "contents": []},
            {"name": "Módulo sen nome nin tipo"},
            "non é un obxecto",
        ],
    },
    {"id": 103, "section": 2, "name": "", "modules": []},
    {
        "id": 104,
        "section": 3,
        "name": "Tema 2: Práctica de sockets",
        "modules": [{"id": 1009, "instance": 509, "modname": "book", "name": "Libro de sockets"}],
    },
    {
        "name": "Sen id de sección",
        "modules": [{"id": 1010, "instance": 510, "modname": "page", "name": "Páxina solta"}],
    },
]


def _contenidos_de(course_id: int, modulos: int) -> list[dict[str, Any]]:
    """Una asignatura con ``modulos`` módulos de material, todos en la misma sección."""

    return [
        {
            "id": course_id * 10 + 1,
            "section": 0,
            "name": "Tema único",
            "modules": [
                {
                    "id": 5000 + indice,
                    "instance": 5000 + indice,
                    "modname": "resource",
                    "name": f"Material {indice}",
                    "contents": [],
                }
                for indice in range(modulos)
            ],
        }
    ]


# Un payload por asignatura: el Campus real también contesta distinto a cada una.
POR_CURSO: dict[int, Any] = {
    9: CONTENIDOS_9,
    # 105 módulos: dos páginas de la lectura y la segunda ya sin más.
    10: _contenidos_de(10, 105),
    # 501 módulos: más de las cinco páginas que lee el oráculo, así que la respuesta se declara
    # truncada en vez de esconder lo que falta.
    55: _contenidos_de(55, 501),
}

# Los casos: nombre y argumentos con los que se invoca igual en Python y en Rust.
CASOS: tuple[tuple[str, dict[str, Any]], ...] = (
    ("busqueda_sockets", {"query": "sockets", "course_ids": [9]}),
    ("busqueda_sockets_pagina", {"query": "sockets", "course_ids": [9], "limit": 3}),
    ("busqueda_sockets_segunda_pagina", {"query": "sockets", "course_ids": [9], "limit": 3, "offset": 3}),
    ("busqueda_offset_por_encima", {"query": "sockets", "course_ids": [9], "offset": 50}),
    ("busqueda_frase", {"query": "practica sockets", "course_ids": [9]}),
    ("busqueda_material", {"query": "sockets", "course_ids": [9], "kind": "material"}),
    ("busqueda_actividad", {"query": "sockets", "course_ids": [9], "kind": "actividad"}),
    ("busqueda_cuestionario", {"query": "sockets", "course_ids": [9], "kind": "cuestionario"}),
    ("busqueda_tema", {"query": "sockets", "course_ids": [9], "kind": "temas"}),
    ("busqueda_sen_resultados", {"query": "blockchain", "course_ids": [9]}),
    ("busqueda_foro", {"query": "sockets", "course_ids": [9], "kind": "foro"}),
    ("busqueda_seccion", {"query": "practica", "course_ids": [9], "kind": "seccion"}),
    ("busqueda_tipo_de_moodle", {"query": "sockets", "course_ids": [9], "kind": "resource"}),
    ("busqueda_tipo_vacio", {"query": "sockets", "course_ids": [9], "kind": ""}),
    ("busqueda_sen_tildes", {"query": "practica", "course_ids": [9]}),
    ("busqueda_dos_cursos", {"query": "sockets", "course_ids": [10, 9], "limit": 5}),
    ("busqueda_max_cursos", {"query": "sockets", "course_ids": [10, 9], "max_courses": 1}),
    ("busqueda_pagina_larga", {"query": "material", "course_ids": [55]}),
    ("busqueda_curso_que_falla", {"query": "sockets", "course_ids": [9, 77]}),
    ("busqueda_curso_roto", {"query": "sockets", "course_ids": [78]}),
    ("busqueda_curso_axeno", {"query": "sockets", "course_ids": [999]}),
    ("busqueda_consulta_baleira", {"query": "   "}),
    ("busqueda_sen_palabras", {"query": "¿¡!!"}),
    ("busqueda_tipo_desconocido", {"query": "sockets", "kind": "inventado"}),
    ("busqueda_limite_fuera", {"query": "sockets", "limit": 999}),
    ("busqueda_max_cursos_fuera", {"query": "sockets", "max_courses": 0}),
    ("busqueda_offset_fuera", {"query": "sockets", "offset": 1001}),
)


class GatewayFalso:
    """Lo que el servicio del oráculo necesita del Campus, con respuestas fijas."""

    def __init__(self) -> None:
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
        return None

    async def available_functions(self) -> set[str]:
        return {"core_course_get_enrolled_courses_by_timeline_classification", "core_course_get_contents"}

    async def list_courses(self, include_archived: bool = False) -> list[dict[str, Any]]:
        return _copia(CURSOS["courses"])

    async def invoke(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        from campus_usc_core.campus import CampusError

        argumentos = dict(arguments or {})
        self.pedidas.append((function, argumentos))
        if function != "core_course_get_contents":
            raise CampusError(f"El Campus de mentira no sabe contestar a {function}.")
        course_id = int(argumentos.get("courseid") or 0)
        if course_id == 77:
            raise CampusError("El Campus Virtual devolvió un error HTTP 500.")
        if course_id == 78:
            return {"sections": "isto non é unha lista"}
        if course_id not in POR_CURSO:
            raise CampusError(f"El Campus de mentira no tiene contenidos de la asignatura {course_id}.")
        return _copia(POR_CURSO[course_id])


def _copia(valor: Any) -> Any:
    return json.loads(json.dumps(valor, ensure_ascii=False))


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    (FIXTURES / "moodle").mkdir(parents=True, exist_ok=True)
    escritos: list[str] = []
    rutas = {
        "core_course_get_enrolled_courses_by_timeline_classification_busqueda.json": CURSOS,
        "core_course_get_contents_busqueda.json": CONTENIDOS_9,
        "core_course_get_contents_busqueda_105.json": POR_CURSO[10],
        "core_course_get_contents_busqueda_501.json": POR_CURSO[55],
    }
    for nombre, payload in rutas.items():
        ruta = FIXTURES / "moodle" / nombre
        ruta.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        escritos.append(nombre)

    falso = GatewayFalso()
    servicio_py.create_campus_gateway = lambda _settings=None: falso

    async def invocar(argumentos: dict[str, Any]) -> Any:
        return await getattr(servidor, HERRAMIENTA)(**argumentos)

    casos: list[dict[str, Any]] = []
    for nombre, argumentos in CASOS:
        try:
            resultado = asyncio.run(invocar(argumentos))
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            casos.append(
                {
                    "nombre": nombre,
                    "herramienta": HERRAMIENTA,
                    "argumentos": argumentos,
                    "texto": f"Error executing tool {HERRAMIENTA}: {error}",
                    "es_error": True,
                }
            )
            continue
        casos.append(
            {
                "nombre": nombre,
                "herramienta": HERRAMIENTA,
                "argumentos": argumentos,
                "texto": json.dumps(resultado, indent=2, ensure_ascii=False),
                "valor": resultado,
                "es_error": False,
            }
        )

    dorado = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_p1_busqueda_goldens.py con un Campus de "
            "mentira. Los payloads están en rust/fixtures/moodle/*_busqueda*.json. No se ha hablado "
            "con la USC."
        ),
        "usuario": USER_ID,
        "respuestas": sorted(escritos),
        "casos": casos,
    }
    destino = FIXTURES / "golden" / "p1_busqueda_cases.json"
    destino.write_text(json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    errores = sum(1 for caso in casos if caso["es_error"])
    print(f"escritos: {len(casos)} casos ({errores} de error) en {destino.relative_to(REPOSITORIO)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
