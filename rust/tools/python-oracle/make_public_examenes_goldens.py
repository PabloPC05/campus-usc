"""Genera los dorados del calendario de exámenes y de las piezas puras de `official_exams`.

Todo sale del código Python de este repositorio, sin red y sin la web de la USC: las entradas
son los dos fixtures sintéticos de `rust/fixtures/public/` y cadenas escritas aquí a mano.
Escribe `rust/fixtures/golden/publicos_examenes.json` con las claves ordenadas y los mismos
nombres de función que el oráculo, para que la prueba de paridad se lea al lado del Python.

Qué se cubre:

- `parse_exam_calendar_html` sobre el fixture, con y sin filtro de plan y de nombre, más los
  errores de esquema y de argumento;
- `_explicit_subject_code`, `_subject_semester` y `_subject_exam_slots` a través de
  `parse_subject_sheet_html` sobre el fixture, y las fichas rotas escritas aquí;
- `_validated_calendar_url`, `_validated_subject_url`, `discover_calendar_endpoint`,
  `extract_calendar_insert` y `_ajax_academic_year`;
- `_serialise_calls`, `_sheet_calls`, `_call_signature`, `_merge_calls`,
  `_without_duplicate_calls`, la parte pura de `_combine_candidate_results` y
  `_previous_plan_candidates`.

Qué NO se cubre, porque no es puro: `UscExamCalendarClient` (`fetch_calendar`,
`fetch_subject_sheet`), `_fill_from_subject_sheets`, `_load_calendars`, `_resolve_candidate`,
`_sheet_candidate`, `_combine_sheet_candidates`, `fetch_official_exam_dates` y todo lo que
toca la caché de disco o HTTP.

Uso:

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_public_examenes_goldens.py
"""

from __future__ import annotations

import json
import sys
from dataclasses import asdict
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
DESTINO = RAIZ / "fixtures" / "golden" / "publicos_examenes.json"
FIXTURES = RAIZ / "fixtures" / "public"

CALENDARIO = "public/calendario_examenes.html"
FICHA = "public/ficha_asignatura.html"

URL_CANONICA = "https://www.usc.gal/gl/centro/facultade-matematicas/calendarios/convocatorias"
URL_ENDPOINT = "https://www.usc.gal/gl/course/76/schedules-exams-calendar/5060"
URL_FICHA = (
    "https://www.usc.gal/gl/estudos/graos/enxenaria-arquitectura/"
    "dobre-grao-enxenaria-informatica-matematicas-0/20252026/alxebra-linear-20874-19957-11-109205"
)

# Página canónica sintética: los enlaces de curso que `discover_calendar_endpoint` busca, con
# el mismo envoltorio de Vue que usa usc.gal. Uno de ellos no es del curso pedido.
PAGINA_CANONICA = """
<usc-dropdown-filter><template v-slot:default="slotProps">
  <li><a class="use-ajax" href="/gl/course/77/schedules-exams-calendar/5250"
        >Curso 2026/2027</a></li>
  <li><a class="use-ajax" href="/gl/course/76/schedules-exams-calendar/5060"
        >Curso 2025/2026</a></li>
</template></usc-dropdown-filter>
"""

# Fichas sintéticas y tablas rotas, escritas a mano. Son entradas, no fixtures: van dentro del
# dorado para que la prueba no tenga que repetirlas.
FICHA_VARIANTE = """
<h1>Materia variante</h1>
<span data-subject-code="g1012106b"></span>
<p><b>Call:</b><br>Segundo cuadrimestre</p>
<table><caption>Exámenes</caption><tbody>
  <tr><td>28.05.2026 10:00-14:00</td><td>Grupo 1</td><td>Aula 06</td></tr>
</tbody></table>
"""

FICHA_SIN_TITULO = """
<span class="at-tag">2025/2026</span>
<table><caption>Exames</caption><tbody>
  <tr><td>28.05.2026 10:00-14:00</td><td>Grupo 1</td><td>Aula 06</td></tr>
</tbody></table>
"""

FICHA_DOS_CURSOS = """
<h1>Dous cursos</h1>
<span class="at-tag">2025/2026</span><span class="at-tag is-secondary">2026/2027</span>
<table><caption>Exames</caption><tbody>
  <tr><td>28.05.2026 10:00-14:00</td><td>Grupo 1</td><td>Aula 06</td></tr>
</tbody></table>
"""

FICHA_FILA_CORTA = """
<h1>Fila curta</h1>
<table><caption>Exames</caption><tbody>
  <tr><td>28.05.2026 10:00-14:00</td><td>Grupo 1</td></tr>
</tbody></table>
"""

FICHA_CODIGOS_CONTRADICTORIOS = """
<h1>Dous códigos</h1>
<dl><dt>Código</dt><dd>G1012106</dd></dl>
<span data-subject-code="G1012107"></span>
<table><caption>Exames</caption><tbody>
  <tr><td>28.05.2026 10:00-14:00</td><td>Grupo 1</td><td>Aula 06</td></tr>
</tbody></table>
"""

FICHA_SIN_TABLA_DE_EXAMES = """
<h1>Sen exámenes</h1>
<span class="at-tag">2025/2026</span>
<table><caption>Horarios de clases</caption><tbody>
  <tr><td>luns</td><td>10:00</td><td>Aula 06</td></tr>
</tbody></table>
"""

TABLA = """
<div id="schedules-exams-calendar">
  <usc-accordion-item class="subject-class is-type-1500">
    <template v-slot:header><span>Materia curta</span></template>
    <table>
      <thead><tr><th>Convocatoria</th><th>Oportunidade</th><th>Data</th>
                 <th>Aula</th><th>Grupo</th></tr></thead>
      <tbody>{filas}</tbody>
    </table>
  </usc-accordion-item>
</div>
"""

FILA = (
    "<tr><td>1º semestre</td><td>1ª Oportunidade</td><td>15.12.2025 - 09:30</td>"
    "<td>Aula 1</td><td>Grupo A</td></tr>"
)


def tabla(filas: str, cabecera: str | None = None) -> str:
    texto = TABLA.replace("{filas}", filas)
    if cabecera is not None:
        inicio = texto.index("<thead>")
        fin = texto.index("</thead>") + len("</thead>")
        texto = f"{texto[:inicio]}<thead><tr>{cabecera}</tr></thead>{texto[fin:]}"
    return texto


def tabla_sin_tbody() -> str:
    return TABLA.replace("<tbody>{filas}</tbody>", "").replace("{filas}", "")


def tabla_sin_plan() -> str:
    return TABLA.replace(" is-type-1500", "").replace("<tbody>{filas}</tbody>", FILA).replace(
        "{filas}", ""
    )


def calendario_html() -> str:
    return (FIXTURES / "calendario_examenes.html").read_text(encoding="utf-8")


def ficha_html() -> str:
    return (FIXTURES / "ficha_asignatura.html").read_text(encoding="utf-8")


def _llamada(valor: dict) -> "ExamCall":  # noqa: F821
    from campus_usc_core.exam_calendar import ExamCall

    return ExamCall(
        semester=valor["semester"],
        opportunity=valor["opportunity"],
        date_time=valor["date_time"],
        rooms=tuple(valor["rooms"]),
        groups=tuple(valor["groups"]),
    )


def _ficha(valor: dict) -> "SubjectSheet":  # noqa: F821
    from campus_usc_core.exam_calendar import SubjectExamSlot, SubjectSheet

    return SubjectSheet(
        source_url=valor.get("source_url", URL_FICHA),
        title=valor.get("title", "Materia"),
        academic_year=valor.get("academic_year"),
        semester=valor.get("semester"),
        exam_slots=tuple(
            SubjectExamSlot(
                date_time=franja["date_time"],
                rooms=tuple(franja["rooms"]),
                groups=tuple(franja["groups"]),
            )
            for franja in valor.get("exam_slots", [])
        ),
        code=valor.get("code"),
    )


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    from campus_usc_core.exam_calendar import (
        _ajax_academic_year,
        _validated_calendar_url,
        _validated_subject_url,
        discover_calendar_endpoint,
        extract_calendar_insert,
        parse_exam_calendar_html,
        parse_subject_sheet_html,
    )
    from campus_usc_core.degree_catalog import DegreeCatalogEntry
    from campus_usc_core.official_exams import (
        _call_signature,
        _combine_candidate_results,
        _merge_calls,
        _previous_plan_candidates,
        _serialise_calls,
        _sheet_calls,
        _without_duplicate_calls,
    )

    html_calendario = calendario_html()
    html_ficha = ficha_html()

    # --- parse_exam_calendar_html ---------------------------------------------------------
    filtros = []
    for plan_id, nombre in (
        (None, None),
        ("is-type-20411", None),
        (19999, None),
        (None, "Álxebra Linear"),
        (20411, "Álxebra Linear"),
        (20411, "Física Xeral"),
        (1, None),
        (999_999_999, None),
        ("is-type-20411", "Física Xeral"),
    ):
        filtros.append(
            {
                "plan_id": plan_id,
                "subject_name": nombre,
                "esperado": [
                    asdict(materia)
                    for materia in parse_exam_calendar_html(
                        html_calendario, plan_id=plan_id, subject_name=nombre
                    )
                ],
            }
        )

    errores_calendario = []
    for html in (
        tabla(FILA.replace("<td>15.12.2025 - 09:30</td>", "<td></td>")),
        tabla(FILA, cabecera="<th>Convocatoria</th><th>Oportunidade</th><th>Aula</th>"),
        tabla(FILA.replace('<td>1º semestre</td>', '<td rowspan="4">1º semestre</td>')),
        tabla_sin_tbody(),
        tabla_sin_plan(),
        tabla(
            '<tr><td>1º semestre</td><td rowspan="2">1ª Oportunidade</td>'
            "<td>15.12.2025 - 09:30</td><td>Aula 1</td><td>Grupo A</td></tr>"
            '<tr><td colspan="2">solapa</td></tr>'
        ),
        tabla(FILA.replace('<td>Aula 1</td>', '<td rowspan="moitos">Aula 1</td>')),
        tabla(FILA.replace('<td>Aula 1</td>', '<td colspan="0">Aula 1</td>')),
        '<div class="subject-class">sen plan</div>',
        "",
    ):
        caso: dict[str, object] = {"html": html}
        try:
            caso["esperado"] = [
                asdict(materia) for materia in parse_exam_calendar_html(html)
            ]
            caso["error"] = None
            caso["tipo_error"] = None
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        errores_calendario.append(caso)

    argumentos = []
    for plan_id, nombre in (
        (0, None),
        ("materia-1", None),
        ("is-type-", None),
        ("is-type-abc", None),
        (1_000_000_000, None),
        (None, "  "),
    ):
        caso: dict[str, object] = {"plan_id": plan_id, "subject_name": nombre}
        try:
            parse_exam_calendar_html(html_calendario, plan_id=plan_id, subject_name=nombre)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        else:
            raise AssertionError(f"({plan_id}, {nombre!r}) tenía que fallar")
        argumentos.append(caso)

    # --- URLs y descubrimiento del endpoint ------------------------------------------------
    urls_calendario = []
    for url in (
        URL_CANONICA,
        URL_ENDPOINT,
        "https://www.usc.gal/en/center/facultade-matematicas/calendars/exams",
        "https://www.usc.gal/gl/course/76/schedules-exams-calendar/5060/",
        "https://evil.example/gl/centro/facultade-matematicas/calendarios/convocatorias",
        "https://www.usc.gal/gl/centro/facultade-matematicas/calendarios/convocatorias?token=x",
        "https://www.usc.gal/gl/course/76/schedules-exams-calendar/5060#frag",
        "https://www.usc.gal/gl/course/76/schedules-exams-calendar/../../admin",
        "https://www.usc.gal/gl/course/76/schedules-exams-calendar/%2e%2e/admin",
        "https://www.usc.gal/gl/course/76/schedules-exams-calendar/5060%2f5061",
        "https://www.usc.gal/gl/centro/facultade-matematicas/inicio",
        "http://www.usc.gal/gl/centro/facultade-matematicas/calendarios/convocatorias",
    ):
        caso = {"url": url}
        try:
            caso["esperado"] = _validated_calendar_url(url)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        urls_calendario.append(caso)

    urls_ficha = []
    for url in (
        URL_FICHA,
        "https://www.usc.gal/en/studies/graos/enxenaria-arquitectura/dobre-grao-0/20252026/alxebra",
        "https://www.usc.gal/gl/estudos/graos/enxenaria-arquitectura/dobre-grao-0/2025202/alxebra",
        "https://www.usc.gal/gl/centro/facultade-matematicas/calendarios/convocatorias",
        "https://evil.example/gl/estudos/graos/x/20252026/materia",
        "https://www.usc.gal/gl/estudos/graos/x/20252026/materia?wstoken=x",
    ):
        caso = {"url": url}
        try:
            caso["esperado"] = _validated_subject_url(url)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        urls_ficha.append(caso)

    endpoints = []
    for pagina, url, curso in (
        (PAGINA_CANONICA, URL_CANONICA, "2025/2026"),
        (PAGINA_CANONICA, URL_CANONICA, "2026/2027"),
        (PAGINA_CANONICA, URL_CANONICA, "2027/2028"),
        (PAGINA_CANONICA, URL_CANONICA, "2025/2028"),
        (PAGINA_CANONICA, URL_ENDPOINT, "2025/2026"),
        (
            '<a href="https://evil.example/gl/course/76/schedules-exams-calendar/5060">'
            "Curso 2025/2026</a>",
            URL_CANONICA,
            "2025/2026",
        ),
        (
            '<a href="/gl/centro/facultade-matematicas/calendarios/convocatorias">'
            "Curso 2025/2026</a>",
            URL_CANONICA,
            "2025/2026",
        ),
        (
            '<a href="/gl/course/76/schedules-exams-calendar/5060">Curso 2025/2026</a>'
            '<a href="/gl/course/76/schedules-exams-calendar/5060">Curso 2025/2026</a>',
            URL_CANONICA,
            "2025/2026",
        ),
        (
            '<a href="/gl/course/76/schedules-exams-calendar/5060" '
            'aria-label="Curso 2025/2026"></a>',
            URL_CANONICA,
            "2025/2026",
        ),
    ):
        caso = {"pagina": pagina, "url": url, "curso": curso}
        try:
            caso["esperado"] = discover_calendar_endpoint(pagina, url, curso)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        endpoints.append(caso)

    # --- respuesta AJAX --------------------------------------------------------------------
    corto = '<div id="schedules-exams-calendar"><p>Ola</p></div>'
    # Cada caso lleva su carga ya serializada: la del fixture se escribe aparte porque el
    # fragmento esperado es el propio fixture y repetirlo aquí engordaría el dorado sin decir
    # nada nuevo (`esperado_igual_al_fixture`).
    inserto = []
    for comandos in (
        [
            {"command": "UpdateAcademicCourse", "value": "Curso 2025/2026"},
            {"command": "insert", "selector": "#schedules-exams-calendar", "data": corto},
        ],
        [{"command": "insert", "selector": "#outro-selector", "data": corto}],
        [{"command": "insert", "selector": "#schedules-exams-calendar", "data": corto}] * 33,
        [{"command": "insert", "selector": "#schedules-exams-calendar", "data": 7}],
        [{"command": "insert", "selector": "#schedules-exams-calendar", "data": 7}] * 2,
        [{"command": ["insert"], "selector": "#schedules-exams-calendar", "data": corto}],
        [],
    ):
        caso: dict[str, object] = {"carga": json.dumps(comandos, ensure_ascii=False)}
        try:
            caso["esperado"] = extract_calendar_insert(caso["carga"])
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        inserto.append(caso)
    for carga in ("[{", '{"command": "insert"}', "null", "7"):
        caso = {"carga": carga}
        try:
            extract_calendar_insert(carga)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        else:
            raise AssertionError(f"«{carga}» tenía que fallar")
        inserto.append(caso)
    inserto.append(
        {
            "carga_igual_al_fixture": CALENDARIO,
            "esperado_igual_al_fixture": CALENDARIO,
        }
    )

    curso_ajax = []
    for comandos in (
        [{"command": "UpdateAcademicCourse", "value": "Curso 2025/2026"}],
        [{"command": "UpdateAcademicCourse", "value": "  2025/2026 "}],
        [{"command": "UpdateAcademicCourse", "value": "Curso 2026/2027"},
         {"command": "UpdateAcademicCourse", "value": "curso 2026/2027"}],
        [
            {"command": "UpdateAcademicCourse", "value": "Curso 2025/2026"},
            {"command": "UpdateAcademicCourse", "value": "Curso 2026/2027"},
        ],
        [{"command": "UpdateAcademicCourse", "value": "sen curso"}],
        [{"command": "outra", "value": "Curso 2025/2026"}],
        [{"command": "UpdateAcademicCourse", "value": {"curso": "2025/2026"}}],
        [{"command": "UpdateAcademicCourse", "value": "Curso 2025/2026 e 2026/2027"}],
        [{"command": "UpdateAcademicCourse", "value": None}],
        [{"command": "UpdateAcademicCourse", "value": 2025}],
        [],
    ):
        caso = {"comandos": comandos}
        try:
            caso["esperado"] = _ajax_academic_year(json.dumps(comandos, ensure_ascii=False))
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        curso_ajax.append(caso)

    # --- la cadena pura de `fetch_calendar`, sin HTTP --------------------------------------
    endpoint = discover_calendar_endpoint(PAGINA_CANONICA, URL_CANONICA, "2025/2026")
    carga = json.dumps(
        [
            {"command": "UpdateAcademicCourse", "value": "Curso 2025/2026"},
            {"command": "insert", "selector": "#schedules-exams-calendar", "data": html_calendario},
        ],
        ensure_ascii=False,
    )
    calendario_completo = [
        {
            "pagina": PAGINA_CANONICA,
            "url": URL_CANONICA,
            "curso": "2025/2026",
            "plan_id": "is-type-20411",
            "subject_name": "Álxebra Linear",
            "esperado": {
                "academic_year": _ajax_academic_year(carga),
                "endpoint_url": endpoint,
                "subjects": [
                    asdict(materia)
                    for materia in parse_exam_calendar_html(
                        extract_calendar_insert(carga),
                        plan_id="is-type-20411",
                        subject_name="Álxebra Linear",
                    )
                ],
            },
        },
        {
            "pagina": PAGINA_CANONICA,
            "url": URL_CANONICA,
            "curso": "2025/2026",
            "plan_id": None,
            "subject_name": None,
            "esperado": {
                "academic_year": _ajax_academic_year(carga),
                "endpoint_url": endpoint,
                "subjects": [
                    asdict(materia) for materia in parse_exam_calendar_html(
                        extract_calendar_insert(carga)
                    )
                ],
            },
        },
    ]

    # --- fichas de asignatura --------------------------------------------------------------
    fichas = []
    for html, url in (
        (html_ficha, URL_FICHA),
        (FICHA_VARIANTE, URL_FICHA),
        (FICHA_SIN_TABLA_DE_EXAMES, URL_FICHA),
        (FICHA_SIN_TITULO, URL_FICHA),
        (FICHA_DOS_CURSOS, URL_FICHA),
        (FICHA_FILA_CORTA, URL_FICHA),
        (FICHA_CODIGOS_CONTRADICTORIOS, URL_FICHA),
        (html_ficha, "https://evil.example/gl/estudos/graos/x/20252026/materia"),
        (html_ficha, URL_CANONICA),
    ):
        caso: dict[str, object] = {"html": html, "url": url}
        try:
            ficha = parse_subject_sheet_html(html, url)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        else:
            esperado = asdict(ficha)
            esperado.pop("cache_metadata")
            caso["esperado"] = esperado
        fichas.append(caso)

    # --- piezas puras de official_exams ----------------------------------------------------
    llamadas_calendario = []
    for curso, llamadas in (
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "15.12.2025 - 09:30",
                    "rooms": ["Aula 2.1", "Aula 2.2"],
                    "groups": ["Grupo A"],
                },
                {
                    "semester": "2º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "28.05.2026 - 10:00",
                    "rooms": [],
                    "groups": ["Grupo B"],
                },
            ],
        ),
        (
            "2026/2027",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "Única",
                    "date_time": "08.01.2027 - 10:00",
                    "rooms": [],
                    "groups": [],
                }
            ],
        ),
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "15.12.2025 09:30",
                    "rooms": [],
                    "groups": [],
                }
            ],
        ),
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "5.1.2026 - 9:05",
                    "rooms": [],
                    "groups": [],
                }
            ],
        ),
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "15.12.2025    -  09:30 ",
                    "rooms": [],
                    "groups": [],
                }
            ],
        ),
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "15.12.2026 - 09:30",
                    "rooms": [],
                    "groups": [],
                }
            ],
        ),
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "31.02.2026 - 09:30",
                    "rooms": [],
                    "groups": [],
                }
            ],
        ),
        (
            "2025/2026",
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "01.09.2025 - 00:00",
                    "rooms": [],
                    "groups": [],
                },
                {
                    "semester": "2º semestre",
                    "opportunity": "2ª Oportunidade",
                    "date_time": "31.08.2026 - 23:59",
                    "rooms": [],
                    "groups": [],
                },
            ],
        ),
    ):
        caso = {"curso": curso, "llamadas": llamadas}
        try:
            caso["esperado"] = _serialise_calls(
                tuple(_llamada(valor) for valor in llamadas), curso
            )
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        llamadas_calendario.append(caso)

    llamadas_ficha = []
    for curso, ficha in (
        (
            "2025/2026",
            {
                "semester": "Primeiro semestre",
                "exam_slots": [
                    {
                        "date_time": "15.12.2025 09:30-12:30",
                        "rooms": ["Aula 2.1"],
                        "groups": ["Grupo A", "Grupo B"],
                    },
                    {
                        "date_time": "13.01.2026 16:00",
                        "rooms": ["Aula 2.1"],
                        "groups": ["Grupo A"],
                    },
                ],
            },
        ),
        (
            "2025/2026",
            {
                "semester": "Segundo cuadrimestre",
                "exam_slots": [
                    {
                        "date_time": " 28.05.2026   10:00 - 14:00 ",
                        "rooms": [],
                        "groups": [],
                    }
                ],
            },
        ),
        ("2025/2026", {"semester": None, "exam_slots": []}),
        (
            "2025/2026",
            {
                "semester": "Único",
                "exam_slots": [{"date_time": "28/05/2026 10:00", "rooms": [], "groups": []}],
            },
        ),
        (
            "2025/2026",
            {
                "semester": "Único",
                "exam_slots": [{"date_time": "28.05.2027 10:00", "rooms": [], "groups": []}],
            },
        ),
        (
            "2025/2026",
            {
                "semester": "Único",
                "exam_slots": [{"date_time": "28.02.2026 10:00-08:00", "rooms": [], "groups": []}],
            },
        ),
    ):
        caso = {"curso": curso, "ficha": ficha}
        try:
            caso["esperado"] = _sheet_calls(_ficha(ficha), curso)
        except BaseException as error:  # noqa: BLE001
            caso["error"] = str(error)
            caso["tipo_error"] = type(error).__name__
        llamadas_ficha.append(caso)

    firmas = []
    for llamadas in (
        [
            {
                "semester": "2º semestre",
                "opportunity": "1ª Oportunidade",
                "date_time": "28.05.2026 - 10:00",
                "starts_at": "2026-05-28T10:00:00+02:00",
                "rooms": [],
                "groups": [],
                "timezone": "Europe/Madrid",
            },
            {
                "semester": "1º semestre",
                "opportunity": "1ª Oportunidade",
                "date_time": "15.12.2025 - 09:30",
                "starts_at": "2025-12-15T09:30:00+01:00",
                "rooms": [],
                "groups": [],
                "timezone": "Europe/Madrid",
            },
        ],
        [],
    ):
        firmas.append(
            {
                "llamadas": llamadas,
                "esperado": [list(firma) for firma in _call_signature(llamadas)],
            }
        )

    fusiones = []
    for conjuntos in (
        [
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "15.12.2025 - 09:30",
                    "starts_at": "2025-12-15T09:30:00+01:00",
                    "rooms": ["Aula 2.1"],
                    "groups": ["Grupo A"],
                    "timezone": "Europe/Madrid",
                }
            ],
            [
                {
                    "semester": "1º semestre",
                    "opportunity": "1ª Oportunidade",
                    "date_time": "15.12.2025 - 09:30",
                    "starts_at": "2025-12-15T09:30:00+01:00",
                    "rooms": ["Aula 2.2", "Aula 2.1"],
                    "groups": ["Grupo B"],
                    "timezone": "Europe/Madrid",
                },
                {
                    "semester": None,
                    "opportunity": None,
                    "date_time": "13.01.2026 - 16:00",
                    "starts_at": "2026-01-13T16:00:00+01:00",
                    "rooms": [],
                    "groups": [],
                    "timezone": "Europe/Madrid",
                },
            ],
        ],
        [[], []],
        [],
    ):
        fusiones.append({"conjuntos": conjuntos, "esperado": _merge_calls(conjuntos)})

    sin_duplicadas = []
    llamada_publica = {
        "semester": "1º semestre",
        "opportunity": "1ª Oportunidade",
        "date_time": "15.12.2025 - 09:30",
        "starts_at": "2025-12-15T09:30:00+01:00",
        "rooms": ["Aula 2.1"],
        "groups": ["Grupo A"],
        "timezone": "Europe/Madrid",
    }
    llamada_distinta = {**llamada_publica, "date_time": "13.01.2026 - 16:00"}
    candidato_base = {
        "degree_key": "dobre_grao",
        "subject_code": "G1012106",
        "status": "matched",
        "calls": [llamada_publica],
        "evidence": [
            {"source_url": URL_CANONICA, "calls": [llamada_distinta]},
            {"source_url": URL_ENDPOINT},
        ],
        "source_errors": {},
    }
    candidato_igual = {
        **candidato_base,
        "evidence": [
            {"source_url": URL_CANONICA, "calls": [llamada_publica]},
            {"source_url": URL_ENDPOINT, "calls": []},
            {"source_url": URL_ENDPOINT},
        ],
    }
    for candidato in (candidato_base, candidato_igual, {**candidato_base, "calls": []}):
        sin_duplicadas.append(
            {"candidato": candidato, "esperado": _without_duplicate_calls(candidato)}
        )

    combinados = []
    parcial = {
        "subject_code": "G1012106",
        "status": "matched",
        "calls": [llamada_publica],
        "evidence": [{"source_url": URL_CANONICA, "calls": [llamada_publica]}],
        "source_errors": {},
    }
    completo = {**parcial, "status": "matched_partial", "source_errors": {URL_ENDPOINT: "fallo"}}
    for codigo, resultados, incompletas in (
        ("G1012106", [], False),
        ("G1012106", [], True),
        ("G1012106", [parcial], False),
        ("G1012106", [parcial], True),
        ("G1012106", [parcial, dict(parcial)], False),
        ("G1012106", [parcial, completo], False),
        (
            "G1012106",
            [
                parcial,
                {
                    **parcial,
                    "status": "conflict_between_official_sources",
                    "calls": [{**llamada_publica, "date_time": "16.12.2025 - 09:30"}],
                },
            ],
            False,
        ),
    ):
        combinados.append(
            {
                "codigo": codigo,
                "resultados": resultados,
                "fuentes_incompletas": incompletas,
                "esperado": _combine_candidate_results(
                    codigo, resultados, incomplete_sources=incompletas
                ),
            }
        )

    planes_anteriores = []
    for bases, conocidas in (
        (
            (
                DegreeCatalogEntry(
                    name="Grao en Matemáticas (2ª edición)",
                    url="https://www.usc.gal/gl/estudos/graos/ciencias/grao-matematicas-2a-edicion",
                    area_slug="ciencias",
                    campus="Santiago",
                ),
                DegreeCatalogEntry(
                    name="Grao en Medicina",
                    url="https://www.usc.gal/gl/estudos/ciencias-da-saude/grao-medicina",
                    area_slug="ciencias-da-saude",
                    campus="Santiago",
                ),
            ),
            set(),
        ),
        (
            (
                DegreeCatalogEntry(
                    name="Grao en Física",
                    url="https://www.usc.gal/gl/estudos/ciencias/grao-fisica-0",
                    area_slug="ciencias",
                    campus=None,
                ),
            ),
            {
                "https://www.usc.gal/gl/estudos/ciencias/grao-fisica",
                "https://www.usc.gal/gl/estudos/ciencias/grao-fisica-2a-edicion",
            },
        ),
        ((), set()),
        (
            (
                DegreeCatalogEntry(
                    name="Grao en Química (2ª Edición)",
                    url="https://www.usc.gal/gl/estudos/ciencias/grao-quimica-3",
                    area_slug="ciencias",
                    campus="Santiago",
                ),
                DegreeCatalogEntry(
                    name="Grao en Bioloxía (1a edicion)",
                    url="https://www.usc.gal/gl/estudos/ciencias/grao-bioloxia-0",
                    area_slug="ciencias",
                    campus="Lugo",
                ),
                DegreeCatalogEntry(
                    name="Grao en Xeoloxía (II edición)",
                    url="https://www.usc.gal/gl/estudos/ciencias/grao-xeoloxia-2020",
                    area_slug="ciencias",
                    campus=None,
                ),
                DegreeCatalogEntry(
                    name="Grao en Enxeñaría",
                    url="https://www.usc.gal/gl/estudos/enxenaria/grao-enxenaria",
                    area_slug="enxenaria",
                    campus="Santiago",
                ),
                DegreeCatalogEntry(
                    name="Titulación sen slug",
                    url="https://www.usc.gal/gl/estudos/enxenaria/",
                    area_slug="enxenaria",
                    campus=None,
                ),
            ),
            {"https://www.usc.gal/gl/estudos/ciencias/grao-bioloxia-2a-edicion"},
        ),
    ):
        planes_anteriores.append(
            {
                "bases": [asdict(entrada) for entrada in bases],
                "conocidas": sorted(conocidas),
                "esperado": [
                    asdict(entrada) for entrada in _previous_plan_candidates(bases, conocidas)
                ],
            }
        )

    documento = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_public_examenes_goldens.py",
        "fixtures": {"calendario": CALENDARIO, "ficha": FICHA},
        "parse_exam_calendar_html": {"filtros": filtros, "errores": errores_calendario,
                                     "argumentos": argumentos},
        "urls_calendario": urls_calendario,
        "urls_ficha": urls_ficha,
        "descubrir_endpoint": endpoints,
        "extraer_inserto": inserto,
        "curso_ajax": curso_ajax,
        "calendario_completo": calendario_completo,
        "fichas": fichas,
        "llamadas_calendario": llamadas_calendario,
        "llamadas_ficha": llamadas_ficha,
        "firmas": firmas,
        "fusiones": fusiones,
        "sin_duplicadas": sin_duplicadas,
        "combinados": combinados,
        "planes_anteriores": planes_anteriores,
    }
    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text(
        json.dumps(documento, ensure_ascii=False, indent=2, sort_keys=False) + "\n",
        encoding="utf-8",
    )
    print(f"escrito {DESTINO.relative_to(RAIZ)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
