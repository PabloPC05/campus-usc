"""Escribe los payloads sintéticos de Moodle que usa el transporte del piloto.

Determinista, sin red y sin reloj: las mismas fechas se calculan siempre igual, y los
payloads se escriben ordenados para que el diff sea legible. No habla con la USC.

Uso:

    python3 rust/tools/python-oracle/make_synthetic.py
"""

from __future__ import annotations

import json
from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo

MADRID = ZoneInfo("Europe/Madrid")
RAIZ = Path(__file__).resolve().parents[2]
DESTINO = RAIZ / "fixtures" / "synthetic"

DESCRIPCION_LARGA = (
    "<p>Entrega del <strong>informe de prácticas</strong>: incluye el diseño, las pruebas "
    "y una reflexión sobre lo aprendido. Recuerda citar las fuentes y adjuntar el PDF. "
    "La extensión máxima es de diez páginas y el formato tiene que ser A4.</p>"
    "<ul><li>Diseño de la solución</li><li>Pruebas automatizadas</li>"
    "<li>Conclusiones</li></ul>"
    "<p>La rúbrica valora la claridad de la memoria, la justificación de las decisiones de "
    "diseño, la cobertura de las pruebas y el análisis de los resultados obtenidos. Un "
    "informe sin pruebas no se corrige; uno con pruebas y sin memoria pierde la mitad de la "
    "nota. Los apartados obligatorios son: contexto, requisitos, arquitectura, decisiones, "
    "pruebas, resultados y conclusiones. Se valorará también que el repositorio compile y "
    "que las pruebas se ejecuten sin intervención manual.</p>"
)


def marca(anio: int, mes: int, dia: int, hora: int = 0, minuto: int = 0) -> int:
    return int(datetime(anio, mes, dia, hora, minuto, tzinfo=MADRID).timestamp())


def curso(
    *,
    identificador: int | str,
    shortname: str,
    fullname: str,
    inicio: int,
    fin: int,
    visible: bool | None = True,
    hidden: bool = False,
    viewurl: str | None = None,
) -> dict[str, object]:
    datos: dict[str, object] = {
        "id": identificador,
        "shortname": shortname,
        "fullname": fullname,
        "startdate": inicio,
        "enddate": fin,
        "hidden": hidden,
    }
    if visible is not None:
        datos["visible"] = visible
    if viewurl is not None:
        datos["viewurl"] = viewurl
    return datos


def evento(
    *,
    identificador: int,
    nombre: str,
    descripcion: str,
    tipo: str | None,
    modulo: str | None,
    curso: dict[str, object] | None,
    courseid: int | None,
    inicio: int,
    orden: int,
    duracion: int = 0,
    url: str | None = None,
    accion: dict[str, object] | None = None,
    tiempo_restante: str | None = None,
) -> dict[str, object]:
    datos: dict[str, object] = {
        "id": identificador,
        "name": nombre,
        "description": descripcion,
        "timestart": inicio,
        "timesort": orden,
        "timeduration": duracion,
        "url": url,
        "formattedtime": tiempo_restante,
    }
    if tipo is not None:
        datos["eventtype"] = tipo
    if modulo is not None:
        datos["modulename"] = modulo
    if curso is not None:
        datos["course"] = curso
    if courseid is not None:
        datos["courseid"] = courseid
    if accion is not None:
        datos["action"] = accion
    return datos


def main() -> None:
    DESTINO.mkdir(parents=True, exist_ok=True)

    activo = curso(
        identificador=101,
        shortname="G2021V01",
        fullname="Enxeñaría do Software <small>(G2021V01)</small>",
        inicio=marca(2025, 9, 1),
        fin=marca(2026, 1, 31),
        viewurl="https://campusvirtual.usc.es/course/view.php?id=101",
    )
    sin_visible = curso(
        identificador=102,
        shortname="G2021V02",
        fullname="Bases de Datos &amp; Concorrencia",
        inicio=marca(2025, 9, 1),
        fin=marca(2026, 1, 31),
        visible=None,
        hidden=False,
    )
    oculto = curso(
        identificador="103",
        shortname="G2021V03",
        fullname="Enxeñaría de Requisitos",
        inicio=marca(2025, 9, 1),
        fin=marca(2026, 1, 31),
        visible=True,
        hidden=True,
    )
    archivado = curso(
        identificador=104,
        shortname="G2020V01",
        fullname="Sistemas Operativos (2020-21)",
        inicio=marca(2020, 9, 1),
        fin=marca(2021, 1, 31),
        visible=False,
        hidden=True,
        viewurl="https://campusvirtual.usc.es/course/view.php?id=104&wstoken=abc&sesskey=xyz",
    )

    escribir("courses.json", {"courses": [activo, sin_visible, oculto]})
    escribir("courses_all.json", {"courses": [activo, sin_visible, oculto, archivado]})
    escribir("courses_hidden.json", {"courses": [oculto, archivado]})

    breve = evento(
        identificador=5001,
        nombre="Entrega: <b>informe</b> de prácticas",
        descripcion=DESCRIPCION_LARGA,
        tipo="assign",
        modulo="assign",
        curso={"id": 101, "fullname": activo["fullname"]},
        courseid=None,
        inicio=marca(2025, 12, 12, 23, 59),
        orden=marca(2025, 12, 12, 23, 59),
        url="https://campusvirtual.usc.es/mod/assign/view.php?id=5001",
        accion={
            "name": "Añadir entrega",
            "url": "https://campusvirtual.usc.es/mod/assign/view.php?id=5001&action=editsubmission",
            "actionable": True,
        },
        tiempo_restante="Faltan 3 días",
    )
    heredado_del_curso = evento(
        identificador=5002,
        nombre="Cuestionario de repaso",
        descripcion="Sin descripción larga.",
        tipo="quiz",
        modulo="quiz",
        curso={"id": 102, "fullname": sin_visible["fullname"]},
        courseid=0,
        inicio=marca(2025, 12, 15, 9, 0),
        orden=marca(2025, 12, 15, 9, 0),
        duracion=3_600,
        tiempo_restante="Faltan 6 días",
    )
    sin_curso = evento(
        identificador=5003,
        nombre="Aviso general del campus",
        descripcion="",
        tipo="other",
        modulo=None,
        curso=None,
        courseid=None,
        inicio=marca(2025, 12, 20, 12, 0),
        orden=marca(2025, 12, 20, 12, 0),
        tiempo_restante="Faltan 11 días",
    )
    del_anio_pasado = evento(
        # 5000 y no 5004: el timeline se ordena por `timesort` y pagina con `aftereventid`,
        # así que el identificador tiene que crecer con el tiempo. Este evento es el más
        # antiguo de los cuatro, y con el 5004 era el mayor: la segunda página salía vacía.
        identificador=5000,
        nombre="Entrega antigua sin cerrar",
        descripcion="<p>De septiembre.</p>",
        tipo="assign",
        modulo="assign",
        curso={"id": 101, "fullname": activo["fullname"]},
        courseid=101,
        inicio=marca(2025, 9, 20, 23, 59),
        orden=marca(2025, 9, 20, 23, 59),
        accion={"name": "Añadir entrega", "actionable": False},
        tiempo_restante="Retrasada",
    )
    # Ordenados por `timesort`, que es el orden en que los devuelve Moodle: la auditoría
    # (`benchmarks/rust_parity/auditoria/fixtures.py`) lo comprueba, y sin él la paginación por
    # `aftereventid` no significa nada. Y como el timeline también pagina por id, el id crece con
    # el tiempo: 5000 (septiembre) < 5001 (diciembre) < 5002 < 5003.
    escribir(
        "events.json",
        {
            "events": sorted(
                [heredado_del_curso, del_anio_pasado, breve, sin_curso],
                key=lambda evento: evento["timesort"],
            )
        },
    )

    escribir(
        "grades_overview.json",
        {
            "grades": [
                {
                    "courseid": 101,
                    "courseidnumber": "G2021V01",
                    "grade": "7.85",
                    "rawgrade": "7.85000",
                    "str_long_grade": "Notable",
                },
                {
                    "courseid": 102,
                    "courseidnumber": "G2021V02",
                    "grade": "5.00",
                    "rawgrade": "5.00000",
                },
            ],
            "warnings": [],
        },
    )
    escribir(
        "grades_course.json",
        {
            "usergrades": [
                {
                    "courseid": 101,
                    "courseidnumber": "G2021V01",
                    "userid": 4242,
                    "userfullname": "Alumno Sintético",
                    "gradeitems": [
                        {
                            "id": 1,
                            "itemname": "Prácticas",
                            "itemtype": "mod",
                            "itemmodule": "assign",
                            "graderaw": 8.5,
                            "gradeformatted": "8,50",
                            "gradepercentage": "85 %",
                            "feedback": "<p>Buen trabajo, revisa las <em>citas</em>.</p>",
                            "gradedategraded": marca(2025, 12, 1),
                            "token": "no-debe-salir",
                        },
                        {
                            "id": 2,
                            "itemname": "Examen final",
                            "itemtype": "manual",
                            "itemmodule": None,
                            "graderaw": None,
                            "gradeformatted": "–",
                        },
                        {
                            "id": 3,
                            "itemname": "Enlace con clave",
                            "itemtype": "manual",
                            "feedback": (
                                "Ver https://campusvirtual.usc.es/mod/resource/view.php?"
                                "id=9&wstoken=secreto123&extra=1#frag y la clave=secreta también"
                            ),
                        },
                    ],
                }
            ],
            "warnings": [],
        },
    )
    escribir(
        "site_info.json",
        {
            "sitename": "Campus Virtual USC",
            "username": "alumno.sintetico",
            "userid": 4242,
            "release": "4.5",
            "functions": [{"name": nombre, "version": "4.5"} for nombre in FUNCTION_NAMES],
        },
    )


FUNCTION_NAMES = [
    "core_webservice_get_site_info",
    "core_course_get_enrolled_courses_by_timeline_classification",
    "core_calendar_get_action_events_by_timesort",
    "core_calendar_get_calendar_event_by_id",
    "gradereport_overview_get_course_grades",
    "gradereport_user_get_grade_items",
]


def escribir(nombre: str, contenido: object) -> None:
    ruta = DESTINO / nombre
    ruta.write_text(
        json.dumps(contenido, ensure_ascii=False, indent=2, sort_keys=False) + "\n",
        encoding="utf-8",
    )
    print(f"escrito {ruta.relative_to(RAIZ)}")


if __name__ == "__main__":
    main()
