"""Genera los dorados del catálogo de grados y de los planes de estudio.

Corre el oráculo Python sobre los dos fixtures sintéticos de `rust/fixtures/public/` y sobre los
fragmentos que se escriben aquí mismo: los casos de esquema cambiado, las cabeceras de curso y
las respuestas AJAX son entradas de una línea o dos, así que viven en el generador y no en un
fichero aparte. Todo es determinista y sin red: el parseo de HTML del oráculo solo necesita la
cadena.

Uso:

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_public_catalogo_goldens.py
"""

from __future__ import annotations

import json
import sys
from dataclasses import asdict
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
FIXTURES = RAIZ / "fixtures" / "public"
DESTINO_CATALOGO = RAIZ / "fixtures" / "golden" / "publicos_catalogo.json"
DESTINO_PLANES = RAIZ / "fixtures" / "golden" / "publicos_planes.json"

URL_CATALOGO = "https://www.usc.gal/gl/estudos/graos"
URL_PLAN = "https://www.usc.gal/gl/course/20872/study-plan-by-course/2026"
URL_TITULACION = "https://www.usc.gal/gl/estudos/graos/ciencias/grao-en-matematicas"
URL_FICHA = f"{URL_TITULACION}/materia/proba"
CURSO_ACADEMICO = "2026/2027"

TARJETA = """<article class="{clases}">
  <a class="banner-link" href="{href}">
    <h2 class="at-title">{titulo}</h2>{campus}
  </a>
</article>"""


def tarjeta(
    href: str, titulo: str = "Grao de proba", campus: str | None = "Campus de proba"
) -> str:
    clases = "is-m ml-banner is-studies is-light"
    parrafo = f'\n    <div class="at-text"><p>{campus}</p></div>' if campus is not None else ""
    return TARJETA.format(clases=clases, href=href, titulo=titulo, campus=parrafo)


def catalogo_html(cuerpo: str, segundo_componente: str = "") -> str:
    """El catálogo completo, con dos componentes: el de las titulaciones y uno vacío."""

    seccion = (
        '<section class="org-tier"><usc-content-filter-tier>'
        '<div class="tier-content">{}</div></usc-content-filter-tier></section>'
    )
    return (
        "<html><body><main>"
        + seccion.format(cuerpo)
        + seccion.format(segundo_componente)
        + "</main></body></html>"
    )


def fragmento_plan(cabecera: str | None, celdas: list[str], *, sin_bloque: bool = False) -> str:
    """Un plan mínimo: un bloque de curso con una materia y sus especificaciones."""

    lista = "".join(f"<li>{celda}</li>" for celda in celdas)
    materia = (
        f'<h3 class="at-title"><a href="{URL_FICHA}">Materia de proba</a></h3>'
        f'<ul class="academic-subject-specs-list">{lista}</ul>'
    )
    if cabecera is None:
        contenido = f'<div class="accordion-content">{materia}</div>'
    else:
        contenido = (
            f'<a class="at-accordion-title" href="#c"><span>{cabecera}</span></a>'
            f'<div class="accordion-content">{materia}</div>'
        )
    if sin_bloque:
        contenido = materia
    return (
        '<html><body><div id="study-plan-by-course"><usc-accordion>'
        f"<usc-accordion-item>{contenido}</usc-accordion-item>"
        "</usc-accordion></div></body></html>"
    )


def materia_dict(asignatura: object) -> dict[str, object]:
    """La forma que devuelve `AsignaturaPlan::public_dict` en Rust."""

    return {
        "code": asignatura.code,
        "name": asignatura.name,
        "sheet_url": asignatura.sheet_url,
        "sheet_urls": list(asignatura.sheet_urls),
        "course_number": asignatura.course_number,
        "semester": asignatura.semester,
    }


def plan_dict(asignaturas: object) -> dict[str, object]:
    """La forma que devuelve `PlanEstudios::public_dict` en Rust."""

    return {
        "academic_year": CURSO_ACADEMICO,
        "endpoint_url": URL_PLAN,
        "source_url": URL_PLAN,
        "subjects": [materia_dict(asignatura) for asignatura in asignaturas],
    }


def intentar(funcion, *argumentos, **nombrados) -> dict[str, object]:
    """El resultado del oráculo, o su mensaje de error, con la misma clave."""

    try:
        return {"esperado": funcion(*argumentos, **nombrados)}
    except Exception as error:  # noqa: BLE001 — el dorado guarda el mensaje tal cual.
        return {"error": str(error)}


def intentar_plan(
    funcion, html: str, url_fuente: str, curso: str | None = None
) -> dict[str, object]:
    """El fragmento leído, ya en la forma JSON del port, o el mensaje de error."""

    try:
        asignaturas = funcion(html, url_fuente, academic_year=curso)
    except Exception as error:  # noqa: BLE001 — el dorado guarda el mensaje tal cual.
        return {"error": str(error)}
    return {"esperado": [materia_dict(asignatura) for asignatura in asignaturas]}


def intentar_pagina(funcion, html: str, url_fuente: str) -> dict[str, object]:
    """La página de titulación, ya en la forma JSON del port, o el mensaje de error."""

    try:
        pagina = funcion(html, url_fuente)
    except Exception as error:  # noqa: BLE001 — el dorado guarda el mensaje tal cual.
        return {"error": str(error)}
    return {
        "esperado": {
            "source_url": pagina.source_url,
            "title": pagina.title,
            "endpoint_urls": list(pagina.endpoint_urls),
        }
    }


def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    from campus_usc_core.degree_catalog import parse_degree_catalog_html
    from campus_usc_core.exam_catalog import (
        DEGREE_EXAM_PROFILES,
        extract_academic_year,
        extract_subject_code,
        normalise_academic_year,
        normalise_subject_code,
        normalise_subject_title,
    )
    from campus_usc_core.study_plans import (
        extract_study_plan_insert,
        parse_study_plan_html,
        parse_study_plan_page_html,
        study_plan_academic_year,
    )

    html_catalogo = (FIXTURES / "catalogo.html").read_text(encoding="utf-8")
    html_plan = (FIXTURES / "plan_estudios.html").read_text(encoding="utf-8")

    catalogo = parse_degree_catalog_html(html_catalogo, URL_CATALOGO)
    esperado_catalogo = {
        "source_url": catalogo.source_url,
        "degrees": [entrada.public_dict() for entrada in catalogo.degrees],
    }

    asignaturas = parse_study_plan_html(html_plan, URL_PLAN, academic_year=CURSO_ACADEMICO)

    # --- casos de esquema cambiado del catálogo ------------------------------------------
    esquemas_catalogo = [
        {
            "nombre": "sin_componente",
            "html": "<html><body><main><p>Sen catálogo</p></main></body></html>",
            **intentar(parse_degree_catalog_html, "<p>Sen catálogo</p>", URL_CATALOGO),
        },
        {
            "nombre": "dos_componentes",
            "html": catalogo_html(
                tarjeta("/gl/estudos/graos/ciencias/grao-a"),
                tarjeta("/gl/estudos/graos/ciencias/grao-b"),
            ),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(
                    tarjeta("/gl/estudos/graos/ciencias/grao-a"),
                    tarjeta("/gl/estudos/graos/ciencias/grao-b"),
                ),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "tarjeta_sin_estructura",
            "html": catalogo_html(
                '<article class="ml-banner is-studies">'
                '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                '<h2 class="at-title">Grao de proba</h2></a></article>'
            ),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(
                    '<article class="ml-banner is-studies">'
                    '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                    '<h2 class="at-title">Grao de proba</h2></a></article>'
                ),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "sin_enlace",
            "html": catalogo_html(
                '<article class="is-m ml-banner is-studies is-light">'
                '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                '<h2 class="at-title">Grao de proba</h2></a>'
                '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-b">'
                '<h2 class="at-title">Outro</h2></a></article>'
            ),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(
                    '<article class="is-m ml-banner is-studies is-light">'
                    '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                    '<h2 class="at-title">Grao de proba</h2></a>'
                    '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-b">'
                    '<h2 class="at-title">Outro</h2></a></article>'
                ),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "sin_titulo",
            "html": catalogo_html(
                '<article class="is-m ml-banner is-studies is-light">'
                '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                '<div class="at-text"><p>Campus de proba</p></div></a></article>'
            ),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(
                    '<article class="is-m ml-banner is-studies is-light">'
                    '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                    '<div class="at-text"><p>Campus de proba</p></div></a></article>'
                ),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "campus_ambiguo",
            "html": catalogo_html(
                '<article class="is-m ml-banner is-studies is-light">'
                '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                '<h2 class="at-title">Grao de proba</h2>'
                '<div class="at-text"><p>Campus de Santiago</p><p>Campus de Lugo</p></div>'
                "</a></article>"
            ),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(
                    '<article class="is-m ml-banner is-studies is-light">'
                    '<a class="banner-link" href="/gl/estudos/graos/ciencias/grao-a">'
                    '<h2 class="at-title">Grao de proba</h2>'
                    '<div class="at-text"><p>Campus de Santiago</p><p>Campus de Lugo</p></div>'
                    "</a></article>"
                ),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "ruta_que_no_es_titulacion",
            "html": catalogo_html(tarjeta("/gl/centro/escola/x")),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(tarjeta("/gl/centro/escola/x")),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "duplicada",
            "html": catalogo_html(
                tarjeta("/gl/estudos/graos/ciencias/grao-a")
                + tarjeta("/gl/estudos/graos/ciencias/grao-a", titulo="Outro nome")
            ),
            **intentar(
                parse_degree_catalog_html,
                catalogo_html(
                    tarjeta("/gl/estudos/graos/ciencias/grao-a")
                    + tarjeta("/gl/estudos/graos/ciencias/grao-a", titulo="Outro nome")
                ),
                URL_CATALOGO,
            ),
        },
        {
            "nombre": "fuente_que_no_es_el_catalogo",
            "html": html_catalogo,
            **intentar(
                parse_degree_catalog_html,
                html_catalogo,
                f"{URL_TITULACION}/materia/proba",
            ),
        },
        {
            "nombre": "fuente_con_consulta",
            "html": html_catalogo,
            **intentar(parse_degree_catalog_html, html_catalogo, f"{URL_CATALOGO}?page=2"),
        },
    ]

    # --- vocabulario de códigos y cursos --------------------------------------------------
    codigos = [
        {"entrada": valor, **intentar(normalise_subject_code, valor)}
        for valor in [
            "G4011101",
            "g4011101",
            "  G4011101B  ",
            "G4011101b",
            "G401110",
            "G40111011",
            "X4011101",
            "G4011101-B",
            "",
            "G4011101B2",
        ]
    ]
    codigos_extraidos = [
        {"entradas": entradas, "esperado": extract_subject_code(*entradas)}
        for entradas in [
            ["sen código"],
            ["materia G4011101 de proba"],
            ["materia g4011101b", "G4011101"],
            ["G4011101", "G4011102"],
            ["XG4011101"],
            ["G4011101X"],
            ["materia G401110"],
            ["G40111011"],
            ["", "anexo G4011101"],
        ]
    ]
    titulos = [
        {"entrada": valor, "esperado": normalise_subject_title(valor)}
        for valor in [
            "Análise Matemática",
            "  ANÁLISE   Matemática ",
            "A\u0301lxebra Lineal",
            "Straße",
            "",
        ]
    ]
    cursos = [
        {"entrada": valor, **intentar(normalise_academic_year, valor)}
        for valor in [
            "2025/2026",
            " 2025/2026 ",
            "2025/2027",
            "2026/2025",
            "25/26",
            "2025-2026",
            "2025/2026 ",
            "",
        ]
    ]
    cursos_extraidos = [
        {"entradas": entradas, "esperado": extract_academic_year(*entradas)}
        for entradas in [
            ["sen curso"],
            ["curso 2025/2026"],
            ["curso 2025-2026", "curso 2026/2027"],
            ["curso 2025-26"],
            ["curso 2025 / 2026"],
            ["12025/2026"],
            ["2025/2027"],
            ["", "no ano 2024/2025"],
        ]
    ]

    for caso in esquemas_catalogo:
        caso.setdefault("url_fuente", URL_CATALOGO)
    esquemas_catalogo[-2]["url_fuente"] = f"{URL_TITULACION}/materia/proba"
    esquemas_catalogo[-1]["url_fuente"] = f"{URL_CATALOGO}?page=2"

    documento_catalogo = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_public_catalogo_goldens.py",
        "catalogo": {
            "fixture": "rust/fixtures/public/catalogo.html",
            "url_fuente": URL_CATALOGO,
            "esperado": esperado_catalogo,
        },
        "esquemas": esquemas_catalogo,
        "codigos": codigos,
        "codigos_extraidos": codigos_extraidos,
        "titulos": titulos,
        "cursos": cursos,
        "cursos_extraidos": cursos_extraidos,
        "perfiles_examen": [asdict(perfil) for perfil in DEGREE_EXAM_PROFILES.values()],
    }

    # --- esquemas cambiados del plan ------------------------------------------------------
    esquemas_plan = [
        {
            "nombre": "sin_contenedor",
            "html": "<html><body><p>Sen plan</p></body></html>",
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html, "<html><body><p>Sen plan</p></body></html>", URL_PLAN, None
            ),
        },
        {
            "nombre": "titulo_sin_enlace",
            "html": '<div id="study-plan-by-course"><h3 class="at-title">Sen enlace</h3>'
            '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                '<div id="study-plan-by-course"><h3 class="at-title">Sen enlace</h3>'
                '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
                URL_PLAN,
            ),
        },
        {
            "nombre": "sin_lista_de_especificaciones",
            "html": '<div id="study-plan-by-course"><h3 class="at-title">'
            f'<a href="{URL_FICHA}">Materia de proba</a></h3>'
            '<div class="outra-cousa">G4011101</div></div>',
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                '<div id="study-plan-by-course"><h3 class="at-title">'
                f'<a href="{URL_FICHA}">Materia de proba</a></h3>'
                '<div class="outra-cousa">G4011101</div></div>',
                URL_PLAN,
            ),
        },
        {
            "nombre": "codigo_invalido",
            "html": fragmento_plan(None, ["X4011101"]),
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html, fragmento_plan(None, ["X4011101"]), URL_PLAN, None
            ),
        },
        {
            "nombre": "titulos_contradictorios",
            "html": '<div id="study-plan-by-course">'
            f'<h3 class="at-title"><a href="{URL_FICHA}">Un nome</a></h3>'
            '<ul class="academic-subject-specs-list"><li>G4011101</li></ul>'
            f'<h3 class="at-title"><a href="{URL_FICHA}-b">Outro nome</a></h3>'
            '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                '<div id="study-plan-by-course">'
                f'<h3 class="at-title"><a href="{URL_FICHA}">Un nome</a></h3>'
                '<ul class="academic-subject-specs-list"><li>G4011101</li></ul>'
                f'<h3 class="at-title"><a href="{URL_FICHA}-b">Outro nome</a></h3>'
                '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
                URL_PLAN,
            ),
        },
        {
            "nombre": "ficha_compartida",
            "html": '<div id="study-plan-by-course">'
            f'<h3 class="at-title"><a href="{URL_FICHA}">Unha materia</a></h3>'
            '<ul class="academic-subject-specs-list"><li>G4011101</li></ul>'
            f'<h3 class="at-title"><a href="{URL_FICHA}">Outra materia</a></h3>'
            '<ul class="academic-subject-specs-list"><li>G4011102</li></ul></div>',
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                '<div id="study-plan-by-course">'
                f'<h3 class="at-title"><a href="{URL_FICHA}">Unha materia</a></h3>'
                '<ul class="academic-subject-specs-list"><li>G4011101</li></ul>'
                f'<h3 class="at-title"><a href="{URL_FICHA}">Outra materia</a></h3>'
                '<ul class="academic-subject-specs-list"><li>G4011102</li></ul></div>',
                URL_PLAN,
            ),
        },
        {
            "nombre": "nombre_demasiado_largo",
            "html": '<div id="study-plan-by-course"><h3 class="at-title">'
            f'<a href="{URL_FICHA}">{"M" * 501}</a></h3>'
            '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                '<div id="study-plan-by-course"><h3 class="at-title">'
                f'<a href="{URL_FICHA}">{"M" * 501}</a></h3>'
                '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
                URL_PLAN,
            ),
        },
        {
            "nombre": "ficha_que_no_es_de_estudios",
            "html": '<div id="study-plan-by-course"><h3 class="at-title">'
            '<a href="/gl/centro/escola/x">Materia de proba</a></h3>'
            '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                '<div id="study-plan-by-course"><h3 class="at-title">'
                '<a href="/gl/centro/escola/x">Materia de proba</a></h3>'
                '<ul class="academic-subject-specs-list"><li>G4011101</li></ul></div>',
                URL_PLAN,
            ),
        },
        {
            "nombre": "fuente_que_no_es_de_estudios",
            "html": fragmento_plan(None, ["G4011101"]),
            "url_fuente": "https://www.usc.gal/gl/centro/escola/x",
            "curso_academico": None,
            **intentar_plan(
                parse_study_plan_html,
                fragmento_plan(None, ["G4011101"]),
                "https://www.usc.gal/gl/centro/escola/x",
            ),
        },
        {
            "nombre": "curso_academico_invalido",
            "html": fragmento_plan(None, ["G4011101"]),
            "url_fuente": URL_PLAN,
            "curso_academico": "2026/2028",
            **intentar_plan(
                parse_study_plan_html,
                fragmento_plan(None, ["G4011101"]),
                URL_PLAN,
                "2026/2028",
            ),
        },
    ]

    # --- cabeceras de curso y semestres ---------------------------------------------------
    muestras: list[dict[str, object]] = []
    for cabecera in [
        "1ro curso",
        "2do curso",
        "3º curso",
        "1er curso",
        "4to curso",
        "9ª curso",
        "Curso 3",
        "  Curso   12 ",
        "1st year",
        "2nd course",
        "12 curso",
        "Curso 13",
        "Grao 2",
        "Primeiro curso",
        "",
    ]:
        html = fragmento_plan(cabecera, ["G4011101", "Obrigatoria", "6", "Primeiro semestre"])
        muestras.append(
            {
                "nombre": f"cabecera:{cabecera}",
                "html": html,
                "url_fuente": URL_PLAN,
                "curso_academico": None,
                **intentar_plan(parse_study_plan_html, html, URL_PLAN, None),
            }
        )
    html_sin_cabecera = fragmento_plan(None, ["G4011101", "Obrigatoria", "6", "Primeiro semestre"])
    muestras.append(
        {
            "nombre": "cabecera:ausente",
            "html": html_sin_cabecera,
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(parse_study_plan_html, html_sin_cabecera, URL_PLAN, None),
        }
    )
    html_sin_bloque = fragmento_plan("1ro curso", ["G4011101", "Obrigatoria"], sin_bloque=True)
    muestras.append(
        {
            "nombre": "cabecera:sen bloque de acordeón",
            "html": html_sin_bloque,
            "url_fuente": URL_PLAN,
            "curso_academico": None,
            **intentar_plan(parse_study_plan_html, html_sin_bloque, URL_PLAN, None),
        }
    )
    for celdas in [
        ["G4011101", "Formación básica", "6", "Primeiro semestre"],
        ["G4011101", "Formación básica", "6", "Segundo semestre"],
        ["G4011101", "Formación básica", "6", "first semester"],
        ["G4011101", "Formación básica", "6", "2o semestre"],
        ["G4011101", "Formación básica", "6", "1º semestre"],
        ["G4011101", "Formación básica", "6", "  segundo   semestre  "],
        ["G4011101", "Formación básica", "6", "Cuatrimestre 1"],
        ["G4011101", "Formación básica", "6"],
        ["G4011101"],
    ]:
        html = fragmento_plan("1ro curso", celdas)
        muestras.append(
            {
                "nombre": "semestre:" + "|".join(celdas[1:]),
                "html": html,
                "url_fuente": URL_PLAN,
                "curso_academico": None,
                **intentar_plan(parse_study_plan_html, html, URL_PLAN, None),
            }
        )

    # --- páginas de titulación ------------------------------------------------------------
    def pagina(enlaces: list[str], titulo: str = "Grao en Matemáticas") -> str:
        enlaces_html = [f'<a href="{enlace}">{indice}</a>' for indice, enlace in enumerate(enlaces)]
        cuerpo = "".join(enlaces_html)
        return f"<html><body><h1>{titulo}</h1><div>{cuerpo}</div></body></html>"

    endpoint_a = "https://www.usc.gal/gl/course/20872/study-plan-by-course/2026"
    endpoint_b = "https://www.usc.gal/gl/course/20872/study-plan-by-course/2025"
    paginas = []

    def pagina_dorada(nombre: str, html: str, url_fuente: str) -> dict[str, object]:
        return {
            "nombre": nombre,
            "html": html,
            "url_fuente": url_fuente,
            **intentar_pagina(parse_study_plan_page_html, html, url_fuente),
        }

    paginas.append(
        pagina_dorada(
            "anuncia_dous_endpoints",
            pagina(
                [
                    endpoint_a,
                    endpoint_a,
                    endpoint_b,
                    "/gl/estudos/graos/ciencias/grao-en-matematicas/materia/proba",
                    "/gl/course/20872/study-plan-by-module/3",
                    "https://exemplo.test/gl/course/1/study-plan-by-course/2",
                    "mailto:alguen@exemplo.test",
                    "#contido",
                ]
            ),
            URL_TITULACION,
        )
    )
    paginas.append(
        pagina_dorada(
            "sen_titulo",
            '<html><body><a href="/gl/course/20872/study-plan-by-course/2026">'
            "plan</a></body></html>",
            URL_TITULACION,
        )
    )
    paginas.append(
        pagina_dorada("titulo_vacio", "<html><body><h1>   </h1></body></html>", URL_TITULACION)
    )
    paginas.append(
        pagina_dorada(
            "fuente_que_no_es_de_estudios",
            pagina([endpoint_a]),
            "https://www.usc.gal/gl/centro/escola/x",
        )
    )
    paginas.append(
        pagina_dorada(
            "demasiados_endpoints",
            pagina([f"/gl/course/1/study-plan-by-course/{numero}" for numero in range(21)]),
            URL_TITULACION,
        )
    )

    # --- respuestas AJAX ------------------------------------------------------------------
    insercion = {
        "command": "insert",
        "method": "replaceWith",
        "selector": "#study-plan-by-course",
        "data": '<div id="study-plan-by-course"><p>plan</p></div>',
    }
    payloads = [
        ("unica_insercion", json.dumps([{"command": "otra"}, insercion, 7, None])),
        ("sen_comandos", "[]"),
        ("non_e_json", "isto non é json"),
        ("non_e_lista", json.dumps({"command": "insert"})),
        ("metodo_distinto", json.dumps([{**insercion, "method": "append"}])),
        ("selector_distinto", json.dumps([{**insercion, "selector": "outro"}])),
        ("datos_que_non_son_texto", json.dumps([{**insercion, "data": 42}])),
        ("dous_insertos", json.dumps([insercion, insercion])),
        ("demasiados_comandos", json.dumps([{"command": "outra"}] * 65)),
    ]
    inserciones = [
        {"nombre": nombre, "payload": payload, **intentar(extract_study_plan_insert, payload)}
        for nombre, payload in payloads
    ]

    cursos_declarados_payloads = [
        (
            "curso_no_valor",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": " Curso académico 2026/2027 ",
                    }
                ]
            ),
        ),
        ("sen_comandos", "[]"),
        (
            "outro_selector",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "outro",
                        "value": "2026/2027",
                    }
                ]
            ),
        ),
        (
            "outra_orde",
            json.dumps([{"command": "insert", "value": "2026/2027"}]),
        ),
        (
            "sen_curso",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "sen curso",
                    }
                ]
            ),
        ),
        (
            "dous_cursos",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "2026/2027",
                    },
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "2025/2026",
                    },
                ]
            ),
        ),
        (
            "curso_repetido",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "2026/2027",
                    },
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "2026/2027",
                    },
                ]
            ),
        ),
        (
            "curso_con_guion",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "2026-2027",
                    }
                ]
            ),
        ),
        (
            "curso_non_consecutivo",
            json.dumps(
                [
                    {
                        "command": "UpdateAcademicCourse",
                        "selector": "study-plan-by-course",
                        "value": "2026/2028",
                    }
                ]
            ),
        ),
        (
            "non_e_lista",
            json.dumps({"command": "UpdateAcademicCourse"}),
        ),
    ]
    cursos_declarados = [
        {"nombre": nombre, "payload": payload, **intentar(study_plan_academic_year, payload)}
        for nombre, payload in cursos_declarados_payloads
    ]

    documento_planes = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_public_catalogo_goldens.py",
        "plan": {
            "fixture": "rust/fixtures/public/plan_estudios.html",
            "url_fuente": URL_PLAN,
            "curso_academico": CURSO_ACADEMICO,
            "esperado": plan_dict(asignaturas),
        },
        "esquemas": esquemas_plan,
        "muestras": muestras,
        "paginas": paginas,
        "inserciones": inserciones,
        "cursos_declarados": cursos_declarados,
    }

    for destino, documento in (
        (DESTINO_CATALOGO, documento_catalogo),
        (DESTINO_PLANES, documento_planes),
    ):
        destino.parent.mkdir(parents=True, exist_ok=True)
        destino.write_text(
            json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        print(f"escrito {destino.relative_to(RAIZ)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
