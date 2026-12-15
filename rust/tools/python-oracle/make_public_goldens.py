"""Genera los dorados de las fuentes públicas desde el oráculo Python.

Este script es de desarrollo, no de ejecución: importa el código Python del repositorio, no
habla con la USC y deja en `rust/fixtures/golden/public_cases.json` el JSON exacto que el
crate `campus-public` tiene que reproducir. Los dorados se commitean, así que las pruebas de
Rust no necesitan Python para correr.

Qué se guarda:

- `momentos`, `nombres`, `uids`, `escapados`, `plegados`, `utc` y `desfases`: las piezas
  sueltas de `calendar_ics`.
- `calendarios`: el texto completo de un iCalendar construido a partir de los eventos
  sintéticos del piloto, normalizados antes con `domain.normalise_event`.
- `paginas`: `public_web._html_lines` sobre HTML sintético escrito aquí mismo.
- `busquedas`: `_matches`, `_snippets` y el patrón `_DATE`.
- `urls`: `security.validate_usc_url`.
- `resumenes`: `public_http_cache.public_cache_summary`.

Uso (con el entorno fijado por `constraints.txt`):

    PYTHONPATH=core/src python3 rust/tools/python-oracle/make_public_goldens.py
"""

from __future__ import annotations

import dataclasses
import json
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from typing import Any

from campus_usc_core import calendar_ics, domain, public_web, security
from campus_usc_core import exam_catalog

RAIZ = Path(__file__).resolve().parents[2]
DESTINO = RAIZ / "fixtures" / "golden" / "public_cases.json"
SINTETICOS = RAIZ / "fixtures" / "synthetic" / "events.json"
EPOCA = datetime(1970, 1, 1, tzinfo=UTC)
AHORA = datetime(2025, 12, 15, 10, 26, 40, tzinfo=UTC)


def dias(valor: date) -> int:
    return (valor - EPOCA.date()).days


def momentos() -> list[dict[str, Any]]:
    casos = [
        "2026-12-01T01:59:00+01:00",
        "2026-12-01T01:59:00Z",
        "2026-12-01T01:59",
        "2026-12-01 01:59",
        "20261201T015900",
        "2026-12-01",
        "2026-07-01T10:00:00Z",
        "2026-01-15T23:30:00-05:00",
        "2026-12-01T24:00:00",
        "2026-12-01T01:59:00+0100",
        "no es una fecha",
        "",
        "2026-13-01T00:00:00",
        " 2026-12-01T01:59:00",
        "1765000000",
        None,
        1765000000,
    ]
    salida = []
    for caso in casos:
        encontrado = calendar_ics.moment(caso)
        salida.append(
            {
                "entrada": caso,
                "esperado": None if encontrado is None else encontrado.isoformat(),
            }
        )
    return salida


def nombres() -> list[dict[str, Any]]:
    casos = [
        "Práctica 4 está pendiente",
        "Práctica 4 (Grupo 3)",
        "Lab is due",
        "Examen final",
        "Práctica 3 pendente de entrega",
        "Traballo péchase",
        "Tarea vence",
        "Entrega debe entregarse",
        "  con espacios  ",
    ]
    return [{"entrada": caso, "esperado": calendar_ics.activity_name({"name": caso})} for caso in casos]


def uids() -> list[dict[str, Any]]:
    casos = [
        ("entrega", ["1234", "42", "practica 4"]),
        ("Entrega", ["1234", "42", "practica 4"]),
        ("entrega", ["1234", "42", "práctica 4"]),
        ("examen", ["G4012224", "2026/2027"]),
        ("  Examen Final  ", ["x"]),
        ("ñandú", ["y"]),
    ]
    return [
        {"tipo": tipo, "partes": partes, "esperado": calendar_ics.uid(tipo, *partes)}
        for tipo, partes in casos
    ]


def escapados() -> list[dict[str, Any]]:
    casos = [
        "a;b,c\\d",
        "uno\rdos",
        "uno\r\ndos",
        "con\x07control y \x00nulo",
        "comillas «así» y emoji 🎓",
        "x" * 905,
        "",
    ]
    return [{"entrada": caso, "esperado": calendar_ics.escape_text(caso)} for caso in casos]


def plegados() -> list[dict[str, Any]]:
    casos = [
        "SUMMARY:corto",
        "SUMMARY:" + "á" * 80,
        "DESCRIPTION:" + "x" * 200,
        "SUMMARY:" + "a" * 74,
        "SUMMARY:" + "a" * 75,
    ]
    return [{"entrada": caso, "esperado": calendar_ics.fold_line(caso)} for caso in casos]


def utc() -> list[dict[str, Any]]:
    casos = [
        "2026-06-15T12:00:00",
        "2026-12-15T12:00:00",
        "2026-03-29T02:30:00",
        "2026-10-25T02:30:00",
        "2026-01-01T00:00:00",
    ]
    salida = []
    for caso in casos:
        local = datetime.fromisoformat(caso)
        salida.append({"entrada": caso, "esperado": calendar_ics.to_utc(local).isoformat()})
    return salida


def desfases() -> list[dict[str, Any]]:
    casos = [
        "2026-01-15T12:00:00",
        "2026-03-29T00:59:59",
        "2026-03-29T01:00:00",
        "2026-07-01T12:00:00",
        "2026-10-25T00:59:59",
        "2026-10-25T01:00:00",
        "2026-12-15T12:00:00",
    ]
    salida = []
    for caso in casos:
        momento = datetime.fromisoformat(caso)
        salida.append(
            {"entrada": caso, "esperado": calendar_ics.offset_hours(momento)}
        )
    return salida


def calendarios() -> list[dict[str, Any]]:
    crudos = json.loads(SINTETICOS.read_text(encoding="utf-8"))["events"]
    eventos = [domain.normalise_event(evento) for evento in crudos]
    # La ventana cubre el curso académico de los fixtures sintéticos.
    primero = date(2025, 9, 1)
    ultimo = date(2026, 9, 1)
    casos = []
    for nombre, limite in (("todas_las_entregas", 500), ("tope_de_dos", 2)):
        encontrados = calendar_ics.delivery_events(
            eventos, primero, ultimo, limit=limite
        )
        texto = calendar_ics.calendar(
            encontrados,
            name="Campus USC",
            description="Entregas del Campus sintético",
            now=AHORA,
        )
        casos.append(
            {
                "nombre": nombre,
                "eventos": eventos,
                "primero": dias(primero),
                "ultimo": dias(ultimo),
                "limite": limite,
                "ahora": int(AHORA.timestamp()),
                "nombre_calendario": "Campus USC",
                "descripcion": "Entregas del Campus sintético",
                "texto": texto,
            }
        )
    # Ventana vacía: el calendario sale sin eventos, pero con cabecera.
    vacio = calendar_ics.calendar(
        calendar_ics.delivery_events(eventos, date(2030, 1, 1), date(2030, 2, 1)),
        now=AHORA,
    )
    casos.append(
        {
            "nombre": "ventana_sin_eventos",
            "eventos": eventos,
            "primero": dias(date(2030, 1, 1)),
            "ultimo": dias(date(2030, 2, 1)),
            "limite": 500,
            "ahora": int(AHORA.timestamp()),
            "nombre_calendario": "Campus USC",
            "descripcion": "",
            "texto": vacio,
        }
    )
    return casos


PAGINAS = {
    "convocatorias": (
        "<html><body><nav>Menú</nav><h1>Convocatorias de exames</h1>"
        "<h2>Primeira convocatoria</h2>"
        "<p>As datas publicaranse no PDF oficial.</p>"
        "<p>As datas publicaranse no PDF oficial.</p>"
        "<table><tr><th>Materia</th><th>Data</th></tr>"
        "<tr><td>Redes</td><td>15/12/2026</td></tr></table>"
        "<ul><li>Consulta a secretaría</li></ul>"
        '<a href="/gl/centro/calendario.pdf">Calendario en PDF</a>'
        '<a href="/gl/centro/examenes">Exames</a>'
        '<a href="/gl/centro/outra">Outra cousa</a>'
        "<script>var x = 1;</script><style>p{color:red}</style>"
        "<footer>Pé de páxina</footer></body></html>"
    ),
    "entidades": (
        "<html><body><h1>Enxeñaría &amp; Matemáticas</h1>"
        "<p>Nota: 7&#44;5 &aacute; media</p>"
        "<p>Redes &amp;amp; Sistemas</p></body></html>"
    ),
    "sin_cuerpo": "<html><body></body></html>",
}


def paginas() -> list[dict[str, Any]]:
    salida = []
    for nombre, html in PAGINAS.items():
        lineas, enlaces = public_web._html_lines(html.encode("utf-8"))
        salida.append(
            {
                "nombre": nombre,
                "html": html,
                "lineas": lineas,
                "enlaces": enlaces,
            }
        )
    return salida


LINEAS_DE_BUSQUEDA = [
    "Convocatoria de decembro",
    "Exame de Redes 15/12/2026 ás 09:00",
    "Aula 2.1 da Escola Técnica Superior de Enxeñaría",
    "Examen de Matemáticas 16.12.26",
    "O 15 de decembro de 2026, ás 16:00",
    "Prácticas de laboratorio",
    "Consulta o calendario oficial",
    "Aula15/12/2026",
    "Exames de Xaneiro",
]


def busquedas() -> list[dict[str, Any]]:
    salida = []
    for consulta in ("", "examen redes", "matematicas", "decembro 2026"):
        terminos = tuple(
            parte
            for parte in public_web.re.findall(
                r"\w+", public_web._normalise_search(consulta)
            )
            if len(parte) >= 2 and parte not in public_web._STOPWORDS
        )
        coincidencias = [
            public_web._matches(linea, terminos, True) for linea in LINEAS_DE_BUSQUEDA
        ]
        fechas = [bool(public_web._DATE.search(linea)) for linea in LINEAS_DE_BUSQUEDA]
        fragmentos = public_web._snippets(
            LINEAS_DE_BUSQUEDA, terminos, max_snippets=3
        )
        salida.append(
            {
                "consulta": consulta,
                "terminos": list(terminos),
                "lineas": LINEAS_DE_BUSQUEDA,
                "coincide": coincidencias,
                "fecha": fechas,
                "fragmentos": fragmentos,
            }
        )
    return salida


URLS = [
    ("https://www.usc.gal/gl/estudos", False),
    ("https://usc.es/x", False),
    ("https://a.b.usc.gal/x", False),
    ("https://cv.usc.es/mod/x", False),
    ("https://cv.usc.es/mod/x", True),
    ("http://www.usc.gal/x", False),
    ("https://usc.gal.ejemplo.test/x", False),
    ("https://ejemplo.test/usc.gal", False),
    ("https://www.usc.gal:8443/x", False),
    ("https://usuario:clave@www.usc.gal/x", False),
    ("https://www.usc.gal/x?wstoken=abc", False),
    ("https://www.usc.gal/x?WSTOKEN=abc", False),
    ("https://www.usc.gal/x?page=2&lang=gl", False),
    ("https://www.usc.gal/x?sesskey=1", False),
    ("https://www.usc.gal", False),
    ("https://www.usc.gal:443/x", False),
]


def urls() -> list[dict[str, Any]]:
    salida = []
    for url, campus in URLS:
        try:
            security.validate_usc_url(url, campus=campus)
            permitida = True
        except security.UnsafeUrlError:
            permitida = False
        salida.append({"url": url, "campus": campus, "permitida": permitida})
    return salida


def codigos() -> list[dict[str, Any]]:
    codigos_crudos = [
        "G4012224",
        " g4012224b ",
        "G4012",
        "X4012224",
        "",
        "G4012224B",
    ]
    normalizados = []
    for valor in codigos_crudos:
        try:
            normalizados.append({"entrada": valor, "esperado": exam_catalog.normalise_subject_code(valor)})
        except ValueError as error:
            normalizados.append({"entrada": valor, "error": str(error)})
    anios = []
    for valor in ("2025/2026", "2025/2027", " 2025/2026 ", "25/26"):
        try:
            anios.append({"entrada": valor, "esperado": exam_catalog.normalise_academic_year(valor)})
        except ValueError as error:
            anios.append({"entrada": valor, "error": str(error)})
    extraidos = [
        {"entrada": "Redes [G4012224]", "esperado": exam_catalog.extract_subject_code("Redes [G4012224]")},
        {"entrada": "sin código", "esperado": exam_catalog.extract_subject_code("sin código")},
        {"entrada": "Curso 2025/2026", "esperado": exam_catalog.extract_academic_year("Curso 2025/2026")},
        {"entrada": "Curso 2025-26", "esperado": exam_catalog.extract_academic_year("Curso 2025-26")},
        {"entrada": "nada", "esperado": exam_catalog.extract_academic_year("nada")},
    ]
    perfiles = [
        perfil.public_dict() for perfil in exam_catalog.DEGREE_EXAM_PROFILES.values()
    ]
    return {
        "codigos": normalizados,
        "anios": anios,
        "extraidos": extraidos,
        "perfiles": perfiles,
    }


def resumenes() -> list[dict[str, Any]]:
    try:
        from campus_usc_core.public_http_cache import (
            PublicHttpCacheMetadata,
            public_cache_summary,
        )
    except Exception as error:  # pragma: no cover - solo si falta httpx
        print(f"aviso: sin resúmenes de caché ({error})")
        return []

    def metadatos(**cambios: Any) -> Any:
        base = {
            "status": "fresh",
            "requested_url": "https://www.usc.gal/a",
            "final_url": "https://www.usc.gal/a",
            "cache_hit": True,
            "fetched_at": "2025-12-15T10:00:00+00:00",
            "validated_at": "2025-12-15T10:00:00+00:00",
            "age_seconds": 12.3456,
            "ttl_seconds": 300.0,
            "media_type": "text/html",
        }
        base.update(cambios)
        return PublicHttpCacheMetadata(**base)

    casos = {
        "vacio": [],
        "una_fresca": [metadatos()],
        "fresca_y_degradada": [
            metadatos(),
            metadatos(
                status="degraded",
                cache_hit=True,
                age_seconds=1_000.0,
                degraded_reason="fallo transitorio de transporte",
            ),
        ],
        "varias_degradadas": [
            metadatos(status="degraded", degraded_reason="motivo A", age_seconds=10.0),
            metadatos(status="degraded", degraded_reason="motivo B", age_seconds=20.0),
            metadatos(status="revalidated", cache_hit=False, age_seconds=30.0),
        ],
        "sin_exito_de_cache": [metadatos(cache_hit=False, age_seconds=0.0)],
    }
    return [
        {
            "nombre": nombre,
            # Los metadatos se serializan como los ve el resumen: los campos públicos.
            "metadatos": [dataclasses.asdict(item) for item in datos],
            "esperado": public_cache_summary(datos),
        }
        for nombre, datos in casos.items()
    ]


def main() -> None:
    documento = {
        "oraculo": "Python campus-usc",
        "generado_con": "rust/tools/python-oracle/make_public_goldens.py",
        "momentos": momentos(),
        "nombres": nombres(),
        "uids": uids(),
        "escapados": escapados(),
        "plegados": plegados(),
        "utc": utc(),
        "desfases": desfases(),
        "calendarios": calendarios(),
        "paginas": paginas(),
        "busquedas": busquedas(),
        "urls": urls(),
        "codigos": codigos(),
        "resumenes": resumenes(),
    }
    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text(
        json.dumps(documento, indent=2, ensure_ascii=False, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(f"escrito {DESTINO} con {DESTINO.stat().st_size} bytes")


if __name__ == "__main__":
    main()
