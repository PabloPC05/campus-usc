"""¿Los fixtures se parecen a un Moodle? Esa pregunta decide qué diferencias son del código.

La prueba diferencial solo es válida si las dos implementaciones reciben el mismo Campus. Y
ese Campus tiene que parecerse al de verdad, porque si no la paridad se consigue copiando un
mundo que no existe. Estos son los defectos de fixture que cambian el resultado, revisados
contra lo que Moodle hace:

* **Orden del timeline.** `core_calendar_get_action_events_by_timesort` devuelve eventos
  ordenados por `timesort` y pagina con `aftereventid`: si el fichero no está ordenado, la
  paginación por `id` no significa nada y el orden de salida es el del fichero, no el de
  Moodle. Un transporte que copia el fichero tal cual hereda ese orden.
* **Identificadores.** Los `aftereventid` de la paginación suponen ids crecientes con el
  tiempo; si el orden y el id no van juntos, una página puede repetir o saltarse eventos.
* **Cursos por clasificación.** `inprogress`, `all` y `hidden` son tres listas distintas; si
  `all` no contiene a `inprogress`, la fusión del oráculo no se está probando.
* **Cobertura del fixture del arnés.** `sesion_ada.json` cubre unas funciones y el piloto
  necesita otras: si falta `gradereport_overview_get_course_grades`, el oráculo contesta
  `accessexception` y la diferencia que se ve es del fixture, no del piloto.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

SINTETICO = Path("rust") / "fixtures" / "synthetic"
ARNES = Path("benchmarks") / "rust_parity" / "fixtures"


def _leer(ruta: Path) -> Any:
    return json.loads(ruta.read_text(encoding="utf-8"))


def revisar(raiz_repo: Path) -> dict[str, Any]:
    """Los defectos de fixture, con el número que los hace comprobables."""

    sintetico = raiz_repo / SINTETICO
    eventos = _leer(sintetico / "events.json").get("events") or []
    orden_fichero = [int(evento.get("id") or 0) for evento in eventos]
    orden_timesort = [
        int(evento.get("id") or 0)
        for evento in sorted(eventos, key=lambda evento: int(evento.get("timesort") or 0))
    ]
    # El timeline pagina por `aftereventid`, así que los ids tienen que crecer con el tiempo
    # aunque el fichero esté ordenado por `timesort`: son dos cosas distintas y la primera no
    # implica la segunda.
    ids_por_timesort = [
        int(evento.get("id") or 0)
        for evento in sorted(eventos, key=lambda evento: int(evento.get("timesort") or 0))
    ]
    ids_crecen_con_el_tiempo = ids_por_timesort == sorted(ids_por_timesort)

    cursos = {
        nombre: _leer(sintetico / f"courses{nombre}.json").get("courses") or []
        for nombre in ("", "_all", "_hidden")
    }
    ids_curso = {
        nombre: [str(curso.get("id")) for curso in lista] for nombre, lista in cursos.items()
    }
    todos = set(ids_curso["_all"])
    en_curso = set(ids_curso[""])

    sitio = _leer(sintetico / "site_info.json")
    notas_globales = _leer(sintetico / "grades_overview.json")
    notas_curso = _leer(sintetico / "grades_course.json")

    fixture_arnes = _leer(raiz_repo / ARNES / "sesion_ada.json")
    funciones_arnes = set((fixture_arnes.get("funciones") or {}).keys())
    funciones_piloto = {
        "core_webservice_get_site_info",
        "core_course_get_enrolled_courses_by_timeline_classification",
        "core_calendar_get_action_events_by_timesort",
        "core_calendar_get_calendar_event_by_id",
        "gradereport_overview_get_course_grades",
        "gradereport_user_get_grade_items",
    }

    hallazgos: list[dict[str, Any]] = []

    def anotar(tipo: str, severidad: str, detalle: Any) -> None:
        hallazgos.append({"tipo": tipo, "severidad": severidad, "detalle": detalle})

    if orden_fichero != orden_timesort:
        anotar(
            "timeline_sin_ordenar",
            "grave",
            {
                "orden_en_el_fichero": orden_fichero,
                "orden_por_timesort": orden_timesort,
                "ids_crecen_con_el_tiempo": ids_crecen_con_el_tiempo,
                "por_que_importa": (
                    "el transporte del piloto recorre el fichero tal cual y pagina por "
                    "aftereventid: con el fichero desordenado el orden de salida no es el de "
                    "Moodle, y la paginación por id no es monótona"
                ),
            },
        )
    if not ids_crecen_con_el_tiempo:
        anotar(
            "identificadores_no_crecen_con_el_tiempo",
            "grave",
            {
                "ids_en_orden_de_timesort": ids_por_timesort,
                "por_que_importa": (
                    "la paginación del timeline es `aftereventid` sobre datos ordenados por "
                    "`timesort`: si el primer evento por fecha lleva el id mayor, la página "
                    "siguiente sale vacía y se pierde el resto del timeline sin ningún error"
                ),
            },
        )
    if not en_curso <= todos:
        anotar(
            "clasificaciones_incoherentes",
            "grave",
            {
                "inprogress": sorted(en_curso),
                "faltan_en_all": sorted(en_curso - todos),
            },
        )
    if len(set(ids_curso[""])) != len(ids_curso[""]):
        anotar("ids_de_curso_repetidos", "grave", ids_curso[""])

    ids_curso_sitio = str(sitio.get("userid"))
    if ids_curso_sitio != "4242":
        anotar(
            "identidad_del_sitio",
            "aviso",
            {"userid_en_site_info": ids_curso_sitio, "userid_del_transporte": "4242"},
        )

    notas = len(notas_globales.get("grades") or []) + len(notas_curso.get("usergrades") or [])
    if notas == 0:
        anotar("notas_vacias", "grave", {"grades": 0, "usergrades": 0})

    faltan_en_el_arnes = sorted(funciones_piloto - funciones_arnes)
    if faltan_en_el_arnes:
        anotar(
            "fixture_del_arnes_incompleto",
            "grave",
            {
                "funciones_que_pide_el_piloto_y_el_fixture_no_tiene": faltan_en_el_arnes,
                "por_que_importa": (
                    "el Campus sintético del arnés no puede servir al oráculo el mismo dato "
                    "que el piloto lleva compilado; sin esto, la diferencia es del fixture"
                ),
            },
        )

    return {
        "eventos": {
            "cuantos": len(eventos),
            "orden_en_el_fichero": orden_fichero,
            "orden_por_timesort": orden_timesort,
        },
        "cursos": ids_curso,
        "funciones_del_fixture_del_arnes": sorted(funciones_arnes),
        "funciones_que_necesita_el_piloto": sorted(funciones_piloto),
        "hallazgos": hallazgos,
        "graves": sum(1 for item in hallazgos if item["severidad"] == "grave"),
    }


def resumen_legible(documento: dict[str, Any]) -> str:
    lineas = [
        f"fixtures: {documento['eventos']['cuantos']} eventos  ·  graves: {documento['graves']}"
    ]
    for hallazgo in documento["hallazgos"]:
        lineas.append(f"  ({hallazgo['severidad']}) {hallazgo['tipo']}")
    return "\n".join(lineas)


__all__ = ["revisar", "resumen_legible"]
