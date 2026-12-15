"""Genera los dorados diferenciales de las lecturas P1 de contenidos desde el oráculo Python.

Es el mismo trato que `make_p1_goldens.py`: se ejecuta el código Python del repositorio con un
Campus de mentira, se guarda el JSON exacto y el texto que el servidor pone en `content[0].text`,
y las pruebas de Rust comparan byte a byte sin necesitar Python. La diferencia es qué se cubre:

- las cuatro lecturas de contenidos, recursos y entrega (`list_course_contents`,
  `list_course_resources`, `read_course_resource` y `get_submission_status`);
- las referencias firmadas de `resource_references.py`, con el reloj y el secreto fijados para
  que los tokens del dorado sean reproducibles: el oráculo los emite con `now=FIXED` y el secreto
  de `MCP_USC_STATE_SECRET`, así que la firma no depende del proceso que genera el fichero;
- **no** cubre PDF ni Office: el oráculo los lee con `pypdf` y con `zipfile`, y el piloto Rust no
  tiene ni extractor ni descompresor. Esa rama devuelve en Rust un motivo explícito y está anotada
  como divergencia; inventar aquí un PDF «extraído» sería falsear el dorado.

Los ficheros de recurso que se descargan son sintéticos, escritos aquí: un texto plano y una
página HTML. Nada sale a la red, ni a la USC, ni a un Campus real.

Uso (con el entorno fijado por `constraints.txt`):

    python3 rust/tools/python-oracle/make_p1_contenidos_goldens.py
"""

from __future__ import annotations

import asyncio
import json
import os
import sys
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures"

USER_ID = 4242

# El secreto y el reloj de las referencias: fijos para que los tokens del dorado se puedan
# reproducir en Rust. El secreto es de pruebas, sintético y no abre nada.
SECRETO = "secreto-de-pruebas-para-las-referencias-de-recursos"
AHORA = 1_765_000_000

# --------------------------------------------------------------------------------------------
# Las respuestas del Campus de mentira. Llevan ruido a propósito: HTML en los nombres, un
# `wstoken` y un `sesskey` colados para comprobar que el saneado los tira, una URL que no pasa la
# política de destinos y una sección sin módulos.
# --------------------------------------------------------------------------------------------

SECCIONES: Any = {
    "sections": [
        {
            "id": 101,
            "name": "Tema 1: <b>Fundamentos</b>",
            "section": 1,
            "visible": 1,
            "summary": "<p>Introducción a la materia</p>",
            "modules": [
                {
                    "id": 5001,
                    "instance": 9001,
                    "modname": "resource",
                    "name": "Guía docente",
                    "description": "<p>La guía del curso</p>",
                    "url": "https://cv.usc.es/mod/resource/view.php?id=5001",
                    "visible": 1,
                    "uservisible": True,
                    "availabilityinfo": "",
                    "contents": [
                        {
                            "type": "file",
                            "filename": "guia.pdf",
                            "filepath": "/",
                            "mimetype": "application/pdf",
                            "filesize": 1024,
                            "fileurl": (
                                "https://cv.usc.es/webservice/pluginfile.php/777/mod_resource/"
                                "content/0/guia.pdf?forcedownload=1"
                            ),
                            "timecreated": 1765000000,
                            "timemodified": 1765001000,
                            "isexternalfile": False,
                        }
                    ],
                },
                {
                    "id": 5002,
                    "instance": 0,
                    "modname": "url",
                    "name": "Enlace <i>externo</i>",
                    "description": "",
                    "url": "https://cv.usc.es/mod/url/view.php?id=5002",
                    "visible": 0,
                    "contents": [],
                },
                {
                    "id": 5003,
                    "instance": 9003,
                    "modname": "page",
                    "name": "Página de apuntes",
                    "url": "https://cv.usc.es/mod/page/view.php?id=5003",
                    "contents": [],
                },
                {
                    "id": 5004,
                    "instance": 9004,
                    "modname": "folder",
                    "name": "Materiales",
                    "url": "https://evilejemplo.example/mod/folder/view.php?id=5004",
                    "availabilityinfo": "<b>Solo</b> para el grupo A",
                    "contents": [
                        {
                            "type": "file",
                            "filename": "apuntes.html",
                            "filepath": "/tema1/",
                            "mimetype": "text/html",
                            "filesize": 2048,
                            "fileurl": (
                                "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/"
                                "content/0/tema1/apuntes.html"
                            ),
                            "timecreated": 0,
                            "timemodified": 1765002000,
                            "isexternalfile": False,
                        },
                        {
                            "type": "file",
                            "filename": "con-token.txt",
                            "filepath": "/",
                            "mimetype": "text/plain",
                            "filesize": 12,
                            "fileurl": (
                                "https://cv.usc.es/webservice/pluginfile.php/779/mod_folder/"
                                "content/0/con-token.txt?token=no-debe-salir"
                            ),
                            "timecreated": 1765000000,
                            "timemodified": 1765000000,
                            "isexternalfile": True,
                        },
                    ],
                },
                {
                    "id": 5005,
                    "instance": 9005,
                    "modname": "forum",
                    "name": "Foro de dudas",
                    "url": "https://cv.usc.es/mod/forum/view.php?id=5005",
                    "wstoken": "no-debe-salir",
                },
            ],
        },
        {
            "id": 102,
            "name": "Tema 2",
            "section": 2,
            "visible": 0,
            "modules": [
                {
                    "id": 5006,
                    "instance": 9006,
                    "modname": "book",
                    "name": "Libro de prácticas",
                    "url": "https://cv.usc.es/mod/book/view.php?id=5006",
                    "contents": None,
                }
            ],
        },
        {
            "id": 103,
            "name": None,
            "section": 3,
        },
    ],
    "warnings": [
        {
            "item": "Materiales",
            "itemid": 5004,
            "warningcode": "oculto",
            "message": "<b>Un módulo no está disponible</b>",
        }
    ],
}

ENTREGA: Any = {
    "lastattempt": {
        "submission": {
            "id": 77,
            "userid": USER_ID,
            "attemptnumber": 1,
            "status": "submitted",
            "timemodified": 1765002000,
            "wstoken": "no-debe-salir",
            "plugins": [
                {
                    "type": "file",
                    "name": "Archivos enviados",
                    "fileareas": [
                        {
                            "area": "submission_files",
                            "files": [
                                {
                                    "filename": "informe.pdf",
                                    "fileurl": (
                                        "https://cv.usc.es/webservice/pluginfile.php/900/"
                                        "assignsubmission_file/submission_files/77/informe.pdf"
                                        "?forcedownload=1"
                                    ),
                                    "filesize": 4096,
                                    "sesskey": "no-debe-salir",
                                }
                            ],
                        }
                    ],
                },
                {
                    "type": "onlinetext",
                    "name": "Texto en línea",
                    "editorfields": [
                        {
                            "name": "onlinetext",
                            "description": "<p>Mi <b>respuesta</b></p>",
                            "text": "<p>Mi <b>respuesta</b></p>",
                            "format": "1",
                        }
                    ],
                },
            ],
        },
        "canedit": True,
        "cansubmit": False,
        "submissionsenabled": True,
        "locked": False,
        "graded": True,
        "extensionduedate": 0,
    },
    "feedback": {
        "grade": {"id": 5, "grade": "8.00000", "gradefordisplay": "8,00"},
        "gradefordisplay": "8,00",
        "gradeddate": 1765003000,
        "plugins": [
            {
                "type": "comments",
                "name": "Comentarios",
                "editorfields": [
                    {"name": "comments", "description": "<b>Bien hecho</b>", "format": "1"}
                ],
            }
        ],
    },
    "previousattempts": [
        {
            "attemptnumber": 0,
            "submission": {"status": "draft", "userid": USER_ID, "sesskey": "no-debe-salir"},
        }
    ],
    "warnings": [
        {"item": "informe.pdf", "itemid": 77, "warningcode": "revisado", "message": "<i>Ojo</i>"}
    ],
}

RESPUESTAS: dict[str, Any] = {
    "core_course_get_contents": SECCIONES,
    "mod_assign_get_submission_status": ENTREGA,
}

# --------------------------------------------------------------------------------------------
# Los dos ficheros que el Campus de mentira entrega cuando `read_course_resource` los pide. Son
# texto escrito aquí: no hay PDF ni Office porque esta fase no sabe leerlos.
# --------------------------------------------------------------------------------------------

URL_TEXTO = "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/content/0/guia.txt"
URL_HTML = "https://cv.usc.es/webservice/pluginfile.php/778/mod_folder/content/0/apuntes.html"

FICHEROS: dict[str, tuple[bytes, str]] = {
    URL_TEXTO: (
        "Guía de la materia\n\nTema 1:  introducción.   Resumen con   espacios.\n".encode(),
        "text/plain",
    ),
    URL_HTML: (
        (
            "<html><body><h1>Tema 1</h1><p>Con <b>negrita</b> y &amp;amp; ampersand.</p>"
            "<script>no sale</script></body></html>"
        ).encode(),
        "text/html",
    ),
}


def referencia(url: str, nombre: str, tipo: str, tamano: int) -> dict[str, Any]:
    return {"url": url, "filename": nombre, "media_type": tipo, "declared_size": tamano}


class GatewayFalso:
    """Lo que el servicio del oráculo necesita del Campus, con respuestas fijas."""

    def __init__(self, respuestas: dict[str, Any]) -> None:
        self._respuestas = respuestas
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

    def session_forms(self) -> None:
        """El camino REST, como el gateway del oráculo sin sesión de navegador."""
        return None

    async def invoke(self, function: str, arguments: dict[str, Any] | None = None) -> Any:
        from campus_usc_core.campus import CampusCapabilityUnavailable

        self.pedidas.append((function, dict(arguments or {})))
        if function not in self._respuestas:
            raise CampusCapabilityUnavailable(
                f"La función de Moodle {function} no está disponible para esta cuenta o servidor."
            )
        return json.loads(json.dumps(self._respuestas[function]))

    async def fetch_file(self, url: str, max_bytes: int) -> tuple[bytes, str, str]:
        from campus_usc_core.campus import CampusCapabilityUnavailable

        self.pedidas.append((url, {"max_bytes": max_bytes}))
        if url not in FICHEROS:
            raise CampusCapabilityUnavailable("El fichero de pruebas no existe")
        contenido, tipo = FICHEROS[url]
        return contenido, tipo, url


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    # El secreto va antes de construir ninguna referencia: `_key()` lo lee en cada llamada.
    os.environ["MCP_USC_STATE_SECRET"] = SECRETO

    from campus_usc_core import resource_references as referencias_py
    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    (FIXTURES / "moodle").mkdir(parents=True, exist_ok=True)
    for funcion, payload in RESPUESTAS.items():
        ruta = FIXTURES / "moodle" / f"{funcion}.json"
        ruta.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    falso = GatewayFalso(RESPUESTAS)
    servicio_py.create_campus_gateway = lambda _settings=None: falso
    # El reloj entra fijado en las dos puntas para que los tokens del dorado no caduquen nunca.
    servicio_py.issue_resource_reference = lambda ref: referencias_py.issue_resource_reference(
        ref, now=AHORA
    )
    servicio_py.resolve_resource_reference = lambda token: referencias_py.resolve_resource_reference(
        token, now=AHORA
    )

    token_texto = referencias_py.issue_resource_reference(
        referencia(URL_TEXTO, "guia.txt", "text/plain", 68), now=AHORA
    )
    token_html = referencias_py.issue_resource_reference(
        referencia(URL_HTML, "apuntes.html", "text/html", 132), now=AHORA
    )
    token_caducado = referencias_py.issue_resource_reference(
        referencia(URL_TEXTO, "guia.txt", "text/plain", 68), now=AHORA - 700
    )

    casos: tuple[tuple[str, str, dict[str, Any]], ...] = (
        ("contenidos", "list_course_contents", {"course_id": 12}),
        ("contenidos_seccion", "list_course_contents", {"course_id": 12, "section_id": 102}),
        ("contenidos_pagina", "list_course_contents", {"course_id": 12, "offset": 2, "limit": 2}),
        ("contenidos_curso_cero", "list_course_contents", {"course_id": 0}),
        ("contenidos_seccion_cero", "list_course_contents", {"course_id": 12, "section_id": 0}),
        ("contenidos_limite", "list_course_contents", {"course_id": 12, "limit": 101}),
        ("contenidos_offset_negativo", "list_course_contents", {"course_id": 12, "offset": -1}),
        ("recursos", "list_course_resources", {"course_id": 12}),
        ("recursos_seccion", "list_course_resources", {"course_id": 12, "section_id": 101}),
        ("recursos_pagina", "list_course_resources", {"course_id": 12, "offset": 1, "limit": 1}),
        ("recursos_limite_cero", "list_course_resources", {"course_id": 12, "limit": 0}),
        ("recursos_curso_invalido", "list_course_resources", {"course_id": -4}),
        ("lectura_texto", "read_course_resource", {"resource_token": token_texto}),
        ("lectura_texto_recortada", "read_course_resource", {"resource_token": token_texto, "max_chars": 10}),
        ("lectura_html", "read_course_resource", {"resource_token": token_html}),
        ("lectura_sin_token", "read_course_resource", {"resource_token": ""}),
        ("lectura_token_invalido", "read_course_resource", {"resource_token": "no-es-un-token"}),
        ("lectura_token_caducado", "read_course_resource", {"resource_token": token_caducado}),
        ("lectura_max_bytes", "read_course_resource", {"resource_token": token_texto, "max_bytes": 0}),
        ("lectura_max_chars", "read_course_resource", {"resource_token": token_texto, "max_chars": 500_001}),
        (
            "lectura_max_paginas",
            "read_course_resource",
            {"resource_token": token_texto, "max_pdf_pages": 301},
        ),
        ("entrega", "get_submission_status", {"assignment_id": 77}),
        ("entrega_sin_ids", "get_submission_status", {"assignment_id": None}),
        (
            "entrega_solo_modulo",
            "get_submission_status",
            {"assignment_id": None, "course_module_id": 5001},
        ),
        ("entrega_id_cero", "get_submission_status", {"assignment_id": 0}),
        ("entrega_id_negativo", "get_submission_status", {"assignment_id": -3}),
    )

    async def invocar(herramienta: str, argumentos: dict[str, Any]) -> Any:
        funcion = getattr(servidor, herramienta)
        return await funcion(**argumentos)

    dorado: list[dict[str, Any]] = []
    for nombre, herramienta, argumentos in casos:
        try:
            resultado = asyncio.run(invocar(herramienta, argumentos))
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            dorado.append(
                {
                    "nombre": nombre,
                    "herramienta": herramienta,
                    "argumentos": argumentos,
                    "texto": f"Error executing tool {herramienta}: {error}",
                    "es_error": True,
                }
            )
            continue
        dorado.append(
            {
                "nombre": nombre,
                "herramienta": herramienta,
                "argumentos": argumentos,
                "texto": json.dumps(resultado, indent=2, ensure_ascii=False),
                "valor": resultado,
                "es_error": False,
            }
        )

    salida = {
        "oraculo": "Python campus-usc",
        "nota": (
            "Generado por rust/tools/python-oracle/make_p1_contenidos_goldens.py con un Campus de "
            "mentira. Los payloads están en rust/fixtures/moodle/ y los dos ficheros de recurso son "
            "texto sintético escrito a mano. No se ha hablado con la USC. La rama de PDF y Office "
            "no está aquí a propósito: el piloto Rust no sabe leerla."
        ),
        "usuario": USER_ID,
        "referencias": {"secreto": SECRETO, "ahora": AHORA},
        "respuestas": sorted(RESPUESTAS),
        "casos": dorado,
    }
    destino = FIXTURES / "golden" / "p1_contenidos_cases.json"
    destino.write_text(json.dumps(salida, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    errores = sum(1 for caso in dorado if caso["es_error"])
    print(f"escritos: {len(dorado)} casos ({errores} de error) en {destino.relative_to(REPOSITORIO)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
