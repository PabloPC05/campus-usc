"""Genera los dorados de los horarios lectivos públicos desde el propio oráculo.

Todo lo que hay aquí es texto → estructura: se le pasan las páginas sintéticas de
`fixtures/public/` y las respuestas AJAX escritas a mano en este mismo fichero, y se guarda lo
que devuelve `campus_usc_core.class_timetables`. No hay red, ni USC, ni aleatoriedad: dos
ejecuciones seguidas escriben el mismo JSON.

Lo que **no** se puede generar aquí es lo que el oráculo solo calcula pidiendo la web:
`discover_timetable_year_endpoint` (necesita la página ya descargada) y el cliente entero.

Uso:

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_public_horarios_goldens.py
"""

from __future__ import annotations

import json
import sys
from collections.abc import Callable
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
PUBLICOS = RAIZ / "fixtures" / "public"
DESTINO = RAIZ / "fixtures" / "golden" / "publicos_horarios.json"

URL_GRADO = "https://www.usc.gal/gl/estudos/graos/titulacions/enxenaria-de-fixtures"
URL_INDICE = "https://www.usc.gal/gl/centro/escola-sintetica-de-enxenaria/horarios/cursos"
URL_HORARIO = f"{URL_INDICE}/enxenaria-de-fixtures-614-1"
URL_CURSO = "https://www.usc.gal/gl/course/2025/course-detail-controller/33/614-1"
URL_FILTRO = (
    "https://www.usc.gal/gl/course/widget/2025/course-detail-controller-call-filter/33/614-1"
)
URL_SEMESTRE = f"{URL_FILTRO}/2"
URL_SEMANA = (
    "https://www.usc.gal/gl/course/widget/2025/course-detail-controller-week-filter/33/614-1"
)
CURSO = "2025/2026"

# Las clases de excepción del oráculo, traducidas a la categoría que usa el crate.
CATEGORIAS = {
    "UnsafeUrlError": "url",
    "ClassTimetableParseError": "esquema",
    "ClassTimetableSchemaChangedError": "esquema",
    "ClassTimetableError": "fuente",
    "ClassTimetableAcademicYearUnavailable": "fuente",
    "ValueError": "valor",
}


def _caso(calculo: Callable[[], Any]) -> dict[str, Any]:
    """Un caso del dorado: el valor esperado, o el error con su mensaje y su categoría."""

    try:
        return {"esperado": calculo()}
    except Exception as error:  # noqa: BLE001
        return {
            "error": str(error),
            "categoria": CATEGORIAS.get(type(error).__name__, type(error).__name__),
        }


def _cambiar(html: str, viejo: str, nuevo: str, *, todas: bool = False) -> str:
    """Una variante del fixture. Falla si el trozo no está: un caso que no cambia nada miente."""

    if viejo not in html:
        raise SystemExit(f"el fixture no contiene {viejo!r}")
    return html.replace(viejo, nuevo) if todas else html.replace(viejo, nuevo, 1)


def _leer(nombre: str) -> str:
    return (PUBLICOS / nombre).read_text(encoding="utf-8")


def _payload(comandos: list[Any]) -> str:
    return json.dumps(comandos, ensure_ascii=False)


def _insert(selector: str, data: str) -> dict[str, Any]:
    return {"command": "insert", "method": "replaceWith", "selector": selector, "data": data}


def _dia(nombre: str) -> str:
    return (
        '<article class="calendar-day"><header class="calendar-day-header">'
        f'<h3 class="at-title">{nombre}</h3></header></article>'
    )


def _grado(html: str, url: str) -> Any:
    """`[título, [centro.public_dict(), ...]]`, que es lo único que serializa a JSON."""

    from campus_usc_core.class_timetables import parse_degree_page_html

    titulo, centros = parse_degree_page_html(html, url)
    return [titulo, [centro.public_dict() for centro in centros]]


def _semestres(payload: str, base: str) -> Any:
    from campus_usc_core.class_timetables import _semester_links

    return {
        str(semestre): {"etiqueta": etiqueta, "endpoint": endpoint}
        for semestre, (etiqueta, endpoint) in _semester_links(payload, base).items()
    }


def _semanas(payload: str, base: str, semestre: int) -> Any:
    from campus_usc_core.class_timetables import _week_links

    return [item.public_dict() for item in _week_links(payload, base, CURSO, semestre)]


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    from campus_usc_core.class_timetables import (
        TimetableWeek,
        _GROUP_CODE,
        _TIME_RANGE,
        _ajax_academic_year,
        _decode_commands,
        _degree_edition,
        _extract_insert,
        _fold,
        _index_for_center,
        _is_explicit_no_data,
        _normalise_degree_name,
        _safe_path,
        _semester_number,
        _url_kind,
        _week_range,
        extract_timetable_insert,
        parse_timetable_html,
        parse_timetable_index_html,
    )
    from campus_usc_core.exam_catalog import normalise_academic_year

    grado = _leer("horario_grado.html")
    indice = _leer("horario_indice.html")
    semana = _leer("horario_semana.html")

    # --- piezas de texto -------------------------------------------------------------------
    plegados = [
        "Luns",
        "MÉRCORES",
        "1º curso",
        "3ª edición",
        "  Redes   Sintéticas ",
        "Straße",
        "ÑANDÚ",
        "",
    ]
    nombres = [
        "Grao en Enxeñaría de Fixtures (3ª edición)",
        "Dobre Grao en Física [S]",
        "Grao en Química (en extinción)",
        "Máster en Fixtures Sintéticos",
        "Grao en Enxeñaría (adscrita)",
        "Grao en Física (2º ciclo)",
        "Grao en X (1 edition)",
        "Grao en Redes (red)",
        "Grao en Enxeñaría [en tramitación]",
        "Dobre Grao en Física e Matemáticas (S)",
        "  Grao   en   Enxeñaría  ",
        "",
    ]
    ediciones = [
        "Grao en Enxeñaría de Fixtures (3ª edición)",
        "Grao en Física (1 edition)",
        "Grao en Física (2º ciclo)",
        "Grao en Física (12 ed)",
        "Grao en Física (ed)",
        "Grao en Física (3ªEdición)",
        "",
    ]
    rangos = [
        "09:00 - 10:30",
        "09:00-10:30",
        "de 16:00 a 17:30",
        "23:59 - 00:00",
        "24:00 - 01:00",
        "9:00 - 10:30",
        "10:00",
        "08:30-10:00 (aula 2)",
        "",
    ]
    grupos = [
        "Grupo A",
        "grupo b",
        "Grupo/CLE_01",
        "Grupo /CLE_01",
        "Grupo: A",
        "GROUPS /X-1",
        "grupo-tarde",
        "Aula 2.4",
        "",
    ]

    # --- rutas -----------------------------------------------------------------------------
    urls = [
        URL_GRADO,
        f"{URL_GRADO}/",
        URL_INDICE,
        f"{URL_INDICE}/",
        "https://www.usc.gal/gl/centro/escola-sintetica-de-enxenaria/schedules/courses",
        URL_HORARIO,
        f"{URL_HORARIO}/",
        URL_CURSO,
        URL_SEMESTRE,
        f"{URL_SEMANA}/2/10",
        "https://www.usc.gal/gl/plan/614/course/1/subject/redes-sinteticas",
        "https://www.usc.gal/es/estudios/grados/titulacions/enxenaria-de-fixtures",
        "https://www.usc.gal/en/studies/degrees/titulacions/enxenaria-de-fixtures",
        "https://www.usc.gal/en/center/escola-sintetica-de-enxenaria/schedules/courses",
        # Fuera de la política de destinos.
        "http://www.usc.gal/gl/estudos/graos/titulacions/enxenaria-de-fixtures",
        "https://ejemplo.test/gl/estudos/graos/titulacions/enxenaria-de-fixtures",
        # Dentro de la política, fuera de las rutas de horarios.
        "https://www.usc.gal/gl/centro/escola-sintetica-de-enxenaria",
        "https://www.usc.gal/gl/estudos/graos/titulacions",
        f"{URL_GRADO}?page=2",
        f"{URL_GRADO}#frag",
        "https://www.usc.gal/gl/centro/escola%2dsintetica/horarios/cursos",
        "https://www.usc.gal/gl/centro/escola-sintetica/horarios/../../etc",
        "https://www.usc.gal/gl/centro/escola-sintetica/horarios/cursos/a-1-1-1",
        "https://www.usc.gal/gl/centro/escola-sintetica/Horarios/cursos",
    ]
    indices = [
        "https://www.usc.gal/gl/centro/escola-sintetica-de-enxenaria",
        "https://www.usc.gal/gl/centro/escola-sintetica-de-enxenaria/",
        "https://www.usc.gal/es/centro/escola-sintetica-de-enxenaria",
        "https://www.usc.gal/en/center/escola-sintetica-de-enxenaria/",
        URL_INDICE,
        "https://ejemplo.test/gl/centro/escola-sintetica-de-enxenaria",
    ]

    # --- respuestas AJAX -------------------------------------------------------------------
    filtro_semestres = (
        '<div id="course-detail-controller-call-filter">'
        f'<a href="{URL_FILTRO}/1">1º semestre</a>'
        f'<a href="{URL_FILTRO}/2">2º semestre</a>'
        f'<a href="{URL_FILTRO}/3">Anual</a>'
        "</div>"
    )
    filtro_numerado = (
        '<div id="course-detail-controller-call-filter">'
        + "".join(f'<a href="{URL_FILTRO}/{numero}">{numero}</a>' for numero in (1, 2))
        + "</div>"
    )
    filtro_numerado_largo = (
        '<div id="course-detail-controller-call-filter">'
        + "".join(f'<a href="{URL_FILTRO}/{numero}">{numero}</a>' for numero in (1, 2, 3))
        + "</div>"
    )
    filtro_ambiguo = (
        '<div id="course-detail-controller-call-filter">'
        f'<a href="{URL_FILTRO}/1">1º semestre</a>'
        f'<a href="{URL_FILTRO}/2">primeiro semestre</a>'
        "</div>"
    )
    filtro_semanas = (
        '<div id="course-detail-controller-week-filter">'
        f'<a href="{URL_SEMANA}/2/9">Do 9 ao 13 de febreiro</a>'
        f'<a href="{URL_SEMANA}/2/10">Do 16 ao 20 de febreiro</a>'
        "</div>"
    )
    sin_datos_gl = (
        '<div id="course-detail-controller">'
        "<p>Non hai datos dispoñibles para este curso académico.</p>"
        "</div>"
    )
    sin_datos_es = (
        '<div id="course-detail-controller"><p>No hay datos disponibles.</p></div>'
    )
    payload_anual = _payload(
        [
            _insert("#course-detail-controller-call-filter", filtro_semestres),
            _insert("#course-detail-controller", semana),
            {"command": "UpdateAcademicCourse", "value": f"Curso académico {CURSO}"},
        ]
    )
    payload_semestral = _payload(
        [
            _insert("#course-detail-controller-week-filter", filtro_semanas),
            _insert("#course-detail-controller", semana),
        ]
    )

    comandos = [
        _payload([_insert("#course-detail-controller", "<p>uno</p>")]),
        _payload([{"command": "UpdateAcademicCourse", "value": CURSO}]),
        "[]",
        "no es json",
        "{}",
        _payload(["texto"]),
        _payload([{"command": "insert", "method": "replaceWith"}] * 65),
    ]
    inserciones = [
        _payload([_insert("#course-detail-controller", "<p>uno</p>")]),
        _payload([_insert("#otro", "<p>uno</p>")]),
        _payload(
            [
                _insert("#course-detail-controller", "<p>uno</p>"),
                _insert("#course-detail-controller", "<p>dos</p>"),
            ]
        ),
        _payload(
            [
                {
                    "command": "insert",
                    "method": "append",
                    "selector": "#course-detail-controller",
                    "data": "<p>uno</p>",
                }
            ]
        ),
        _payload([{"command": "insert", "method": "replaceWith", "selector": "#x", "data": 1}]),
        "no es json",
    ]
    anios = [
        payload_anual,
        payload_semestral,
        _payload([{"command": "UpdateAcademicCourse", "value": "Curso 2024/2025"}]),
        _payload(
            [
                {"command": "UpdateAcademicCourse", "value": "Curso 2024/2025"},
                {"command": "UpdateAcademicCourse", "value": f"Curso {CURSO}"},
            ]
        ),
        _payload([{"command": "UpdateAcademicCourse", "value": "sen curso"}]),
        _payload([{"command": "UpdateAcademicCourse", "value": None}]),
        _payload([{"command": "UpdateAcademicCourse", "value": f"Curso {CURSO}"}] * 2),
    ]
    ausencias = [
        _payload([_insert("#course-detail-controller", sin_datos_gl)]),
        _payload([_insert("#course-detail-controller", sin_datos_es)]),
        _payload([_insert("#course-detail-controller", semana)]),
        _payload([_insert("#otro", sin_datos_gl)]),
    ]
    cursos_academicos = ["2025/2026", " 2025/2026 ", "2025/2027", "25/26", "", "2025-2026"]
    filtros_semestres = [
        payload_anual,
        payload_semestral,
        _payload([_insert("#course-detail-controller-call-filter", filtro_numerado)]),
        _payload([_insert("#course-detail-controller-call-filter", filtro_numerado_largo)]),
        _payload([_insert("#course-detail-controller-call-filter", filtro_ambiguo)]),
    ]
    casos_semestres = [
        {"entrada": entrada, "base": base}
        for entrada in filtros_semestres
        for base in (URL_CURSO,)
    ] + [
        {"entrada": payload_anual, "base": URL_INDICE},
        {"entrada": payload_anual, "base": URL_SEMESTRE},
    ]
    casos_semanas = [
        {"entrada": payload_semestral, "base": URL_SEMESTRE, "semestre": 2},
        {"entrada": payload_anual, "base": URL_SEMESTRE, "semestre": 2},
        {"entrada": payload_semestral, "base": URL_CURSO, "semestre": 2},
        {"entrada": payload_semestral, "base": URL_SEMESTRE, "semestre": 1},
    ]

    # --- semana de referencia ---------------------------------------------------------------
    referencia = TimetableWeek(
        "Do 9 ao 13 de febreiro", *_week_range("Do 9 ao 13 de febreiro", CURSO, 2), URL_SEMESTRE
    )
    corta = TimetableWeek(
        "Do 9 ao 11 de febreiro", *_week_range("Do 9 ao 11 de febreiro", CURSO, 2), URL_SEMESTRE
    )

    # --- variantes rotas --------------------------------------------------------------------
    grado_sin_titulo = '<main><h1 class="at-title"> </h1></main>'
    grado_sin_centros = _cambiar(grado, 'class="center-address-info"', 'class="otra-cosa"')
    grado_centro_sin_nombre = _cambiar(grado, ">Escola Sintética de Enxeñaría</a>", ">   </a>")
    grado_once_centros = (
        '<main><h1 class="at-title">Grao</h1><div class="center-address-info">'
        + "".join(
            f'<a href="/gl/centro/centro-{numero}">Centro {numero}</a>' for numero in range(11)
        )
        + "</div></main>"
    )
    indice_dos_enlaces = _cambiar(
        indice,
        '<article class="ml-banner is-studies">\n'
        '            <a class="banner-link" href="cursos/enxenaria-de-fixtures-614-2">\n'
        '              <h2 class="at-title">2º curso</h2>\n'
        "            </a>\n"
        "          </article>",
        '<article class="ml-banner is-studies">'
        '<a class="banner-link" href="cursos/enxenaria-de-fixtures-614-2">'
        '<h2 class="at-title">2º curso</h2></a>'
        '<a class="banner-link" href="cursos/enxenaria-de-fixtures-614-3">'
        '<h2 class="at-title">3º curso</h2></a>'
        "</article>",
    )
    indice_otro_indice = _cambiar(
        indice,
        'href="cursos/master-fixtures-sinteticos-715-1"',
        'href="/gl/centro/outro-centro/horarios/cursos/master-715-1"',
    )
    indice_otro_host = _cambiar(
        indice,
        'href="cursos/master-fixtures-sinteticos-715-1"',
        'href="https://ejemplo.test/mirror/master-715-1"',
    )
    indice_curso_contradicho = _cambiar(
        indice, '<h2 class="at-title">2º curso</h2>', '<h2 class="at-title">3º curso</h2>'
    )
    indice_sin_entradas = _cambiar(
        indice, 'class="tier-title"', 'class="tier-titulo"', todas=True
    )
    indice_duplicado = _cambiar(
        indice, 'href="cursos/master-fixtures-sinteticos-715-2"', 'href="cursos/enxenaria-de-fixtures-614-1"'
    )
    semana_dos_raices = f"{semana}\n{semana}"
    semana_sin_raiz = (
        '<div id="course-detail-controller">'
        + _dia("Luns")
        + '</div><div id="course-detail-controller">'
        + _dia("Martes")
        + "</div>"
    )
    semana_dia_desconocido = _cambiar(semana, ">Luns<", ">Luns de fixtures<")
    semana_dos_horas = _cambiar(semana, "<li>Grupo A1</li>", "<li>13:00 - 14:00</li>")
    semana_sin_materia = _cambiar(
        semana,
        '<a href="/gl/plan/614/course/2/subject/analise-sintetica">Análise Sintética II</a>',
        "",
    )
    semana_materia_fuera = _cambiar(
        semana,
        'href="/gl/plan/614/course/2/subject/analise-sintetica"',
        'href="https://ejemplo.test/materia"',
    )
    semana_ocho_dias = (
        '<div id="course-detail-controller">'
        + "".join(
            _dia(nombre)
            for nombre in [
                "Luns",
                "Martes",
                "Mércores",
                "Xoves",
                "Venres",
                "Sábado",
                "Domingo",
                "Luns",
            ]
        )
        + "</div>"
    )

    documento = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_public_horarios_goldens.py",
        "fixtures": {
            "grado": "fixtures/public/horario_grado.html",
            "indice": "fixtures/public/horario_indice.html",
            "semana": "fixtures/public/horario_semana.html",
        },
        "plegado": [{"entrada": valor, "esperado": _fold(valor)} for valor in plegados],
        "nombres_titulacion": [
            {"entrada": valor, "esperado": _normalise_degree_name(valor)} for valor in nombres
        ],
        "ediciones": [
            {"entrada": valor, "esperado": _degree_edition(valor)} for valor in ediciones
        ],
        "rangos_horas": [
            {
                "entrada": valor,
                "esperado": (
                    list(coincidencia.groups())
                    if (coincidencia := _TIME_RANGE.search(valor)) is not None
                    else None
                ),
            }
            for valor in rangos
        ],
        "numeros_semestre": [
            {
                "entrada": valor,
                "esperado": _semester_number(_fold(valor)),
            }
            for valor in [
                "1º semestre",
                "2º semestre",
                "Segundo semestre",
                "Primeiro semestre",
                "1",
                "2",
                "Semestre 1",
                "Anual",
                "12",
                "",
            ]
        ],
        "codigos_grupo": [
            {
                "entrada": valor,
                "esperado": (
                    coincidencia.group(1)
                    if (coincidencia := _GROUP_CODE.search(valor)) is not None
                    else None
                ),
            }
            for valor in grupos
        ],
        "tipos_url": [{"entrada": url, **_caso(lambda url=url: _url_kind(url))} for url in urls],
        "rutas_seguras": [
            {"entrada": url, **_caso(lambda url=url: _safe_path(url))} for url in urls
        ],
        "indices_centro": [
            {"entrada": url, **_caso(lambda url=url: _index_for_center(url))} for url in indices
        ],
        "cursos_academicos": [
            {"entrada": valor, **_caso(lambda valor=valor: normalise_academic_year(valor))}
            for valor in cursos_academicos
        ],
        "pagina_titulacion": {
            "url": URL_GRADO,
            **_caso(lambda: _grado(grado, URL_GRADO)),
            "errores": [
                {
                    "nombre": nombre,
                    "html": html,
                    "caso": _caso(lambda html=html: _grado(html, URL_GRADO)),
                }
                for nombre, html in [
                    ("sin_titulo", grado_sin_titulo),
                    ("sin_centros", grado_sin_centros),
                    ("centro_sin_nombre", grado_centro_sin_nombre),
                    ("once_centros", grado_once_centros),
                ]
            ],
            "url_incorrecta": {
                "url": URL_INDICE,
                "caso": _caso(lambda: _grado(grado, URL_INDICE)),
            },
        },
        "indice_horarios": {
            "url": URL_INDICE,
            **_caso(
                lambda: [
                    item.public_dict() for item in parse_timetable_index_html(indice, URL_INDICE)
                ]
            ),
            "errores": [
                {
                    "nombre": nombre,
                    "html": html,
                    "caso": _caso(
                        lambda html=html: [
                            item.public_dict()
                            for item in parse_timetable_index_html(html, URL_INDICE)
                        ]
                    ),
                }
                for nombre, html in [
                    ("dos_enlaces", indice_dos_enlaces),
                    ("otro_indice", indice_otro_indice),
                    ("otro_host", indice_otro_host),
                    ("curso_contradicho", indice_curso_contradicho),
                    ("sin_entradas", indice_sin_entradas),
                    ("duplicado", indice_duplicado),
                ]
            ],
            "url_incorrecta": {
                "url": URL_GRADO,
                "caso": _caso(
                    lambda: [
                        item.public_dict()
                        for item in parse_timetable_index_html(indice, URL_GRADO)
                    ]
                ),
            },
        },
        "semana": {
            "url": URL_SEMESTRE,
            "referencia": referencia.public_dict(),
            **_caso(
                lambda: [
                    item.public_dict()
                    for item in parse_timetable_html(semana, URL_SEMESTRE, week=referencia)
                ]
            ),
            "errores": [
                {
                    "nombre": nombre,
                    "html": html,
                    "caso": _caso(
                        lambda html=html: [
                            item.public_dict()
                            for item in parse_timetable_html(html, URL_SEMESTRE, week=referencia)
                        ]
                    ),
                }
                for nombre, html in [
                    ("dos_raices", semana_dos_raices),
                    ("sin_raiz", semana_sin_raiz),
                    ("dia_desconocido", semana_dia_desconocido),
                    ("dos_horas", semana_dos_horas),
                    ("sin_materia", semana_sin_materia),
                    ("materia_fuera", semana_materia_fuera),
                    ("ocho_dias", semana_ocho_dias),
                ]
            ],
            "fuera_de_semana": {
                "semana": corta.public_dict(),
                "caso": _caso(
                    lambda: [
                        item.public_dict()
                        for item in parse_timetable_html(semana, URL_SEMESTRE, week=corta)
                    ]
                ),
            },
            "url_incorrecta": {
                "url": URL_INDICE,
                "caso": _caso(
                    lambda: [
                        item.public_dict()
                        for item in parse_timetable_html(semana, URL_INDICE, week=referencia)
                    ]
                ),
            },
        },
        "comandos": [
            {"entrada": valor, **_caso(lambda valor=valor: _decode_commands(valor))}
            for valor in comandos
        ],
        "inserciones": [
            {
                "entrada": valor,
                **_caso(lambda valor=valor: _extract_insert(valor, "#course-detail-controller")),
            }
            for valor in inserciones
        ],
        "inserciones_horario": [
            {"entrada": valor, **_caso(lambda valor=valor: extract_timetable_insert(valor))}
            for valor in inserciones
        ],
        "cursos_ajax": [
            {"entrada": valor, **_caso(lambda valor=valor: _ajax_academic_year(valor))}
            for valor in anios
        ],
        "ausencias_explicitas": [
            {"entrada": valor, **_caso(lambda valor=valor: _is_explicit_no_data(valor))}
            for valor in ausencias
        ],
        "semestres": [
            {
                "entrada": caso["entrada"],
                "base": caso["base"],
                **_caso(lambda caso=caso: _semestres(caso["entrada"], caso["base"])),
            }
            for caso in casos_semestres
        ],
        "semanas": [
            {
                "entrada": caso["entrada"],
                "base": caso["base"],
                "semestre": caso["semestre"],
                **_caso(
                    lambda caso=caso: _semanas(caso["entrada"], caso["base"], caso["semestre"])
                ),
            }
            for caso in casos_semanas
        ],
        "rangos_semana": [
            {
                "etiqueta": etiqueta,
                "curso": CURSO,
                "semestre": semestre,
                **_caso(
                    lambda etiqueta=etiqueta, semestre=semestre: [
                        valor.isoformat() for valor in _week_range(etiqueta, CURSO, semestre)
                    ]
                ),
            }
            for etiqueta, semestre in [
                ("Do 9 ao 13 de febreiro", 2),
                ("Do 14 ao 18 de setembro", 1),
                ("Del 20 de diciembre al 8 de enero", 1),
                ("Do 28 de decembro ao 3 de xaneiro", 1),
                ("Do 30 de febreiro ao 3 de marzo", 2),
                ("Semana 9", 2),
                ("Do 18 ao 25 de febreiro", 2),
                ("Do 1 ao 5 de febreiro de 2026", 2),
            ]
        ],
    }

    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text(json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"escrito {DESTINO.relative_to(RAIZ)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
