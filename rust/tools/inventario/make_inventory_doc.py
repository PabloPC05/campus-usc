"""Genera `rust/docs/INVENTARIO-100.md` a partir del inventario calculado.

El inventario de verdad lo calcula `cargo test -p campus-protocol --test inventario` (con
`INVENTARIO_ACTUALIZAR=1`, que escribe `fixtures/inventario/inventario_100.json`). Este script no
cuenta nada por su cuenta: lee ese JSON y lo pinta, para que el documento y la prueba no puedan
decir cosas distintas. Los recuentos de casos dorados sí se leen de `fixtures/golden/`, porque son
un dato del árbol y no de este documento.

Uso:

    python3 rust/tools/inventario/make_inventory_doc.py
"""

from __future__ import annotations

import json
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
INVENTARIO = RAIZ / "fixtures" / "inventario" / "inventario_100.json"
DORADOS = RAIZ / "fixtures" / "golden"
DESTINO = RAIZ / "docs" / "INVENTARIO-100.md"

# El reparto por trabajo pendiente. Es una decisión escrita a mano; lo que se cuenta, no.
GRUPOS: list[tuple[str, list[str]]] = [
    (
        "Previsualización y ejecución de acciones genéricas",
        ["preview_student_action", "execute_student_action"],
    ),
    (
        "Foros y actividades Choice (escrituras y previsualizaciones)",
        [
            "preview_reply_forum_post",
            "reply_forum_post",
            "preview_submit_choice_response",
            "submit_choice_response",
            "preview_cancel_choice_response",
            "cancel_choice_response",
            "preview_inspect_discussion_posts",
            "inspect_discussion_posts",
        ],
    ),
    (
        "Descarga de ficheros del curso al disco (plan, confirmación y nombres saneados)",
        ["preview_download_course_files", "download_course_files"],
    ),
    (
        "Entregas: estado, reapertura, guardado y reemplazo de archivos",
        [
            "preview_inspect_submission_status",
            "inspect_submission_status",
            "check_submission_reopen",
            "preview_save_online_submission",
            "save_online_submission",
            "preview_delete_submission_files",
            "delete_submission_files",
            "preview_remove_submission",
            "remove_submission",
        ],
    ),
    (
        "Fuentes públicas de la USC (horarios, exámenes oficiales, grados y planes)",
        [
            "list_exam_sources",
            "search_exam_dates",
            "list_usc_degrees",
            "list_degree_timetables",
            "get_degree_class_timetable",
            "get_my_class_timetable",
            "get_my_subjects_timetable",
            "locate_usc_subject_codes",
            "list_official_exam_degrees",
            "list_official_exam_subjects",
            "get_official_exam_dates",
            "get_my_official_exam_schedule",
        ],
    ),
    (
        "Cuestionarios: página del intento y las seis de escritura",
        [
            "get_quiz_attempt_page",
            "preview_inspect_quiz_attempt",
            "inspect_quiz_attempt",
            "preview_start_quiz",
            "start_quiz",
            "preview_save_quiz_answers",
            "save_quiz_answers",
            "preview_finish_quiz",
            "finish_quiz",
        ],
    ),
    (
        "Cambios, instantáneas e iCalendar",
        [
            "list_campus_changes",
            "preview_save_campus_snapshot",
            "save_campus_snapshot",
            "export_calendar_ics",
        ],
    ),
]

# Los dorados de cada módulo, que es lo que la sección final cita.
DORADOS_POR_MODULO = [
    ("p1_cases.json", "lecturas de la tanda 1"),
    ("p1_calendario_cases.json", "calendario"),
    ("p1_mensajeria_cases.json", "mensajería"),
    ("p1_contenidos_cases.json", "contenidos y recursos"),
    ("p1_busqueda_cases.json", "búsqueda"),
]

ARNES = [
    ("resultados.json", "con resultado"),
    ("errores.json", "de error"),
    ("protocolo.json", "de protocolo"),
]


def casos(carpeta: Path, nombre: str) -> int:
    with (carpeta / nombre).open(encoding="utf-8") as fichero:
        return len(json.load(fichero)["casos"])


def main() -> int:
    with INVENTARIO.open(encoding="utf-8") as fichero:
        inventario = json.load(fichero)

    filas = inventario["herramientas"]
    totales = inventario["totales"]
    oraculo = inventario["oraculo"]
    ausentes = [fila["name"] for fila in filas if fila["estado"] == "ausente"]
    escrituras = [fila["name"] for fila in filas if fila["crate"] == "campus-writes"]
    protocolo = [fila["name"] for fila in filas if fila["crate"] == "campus-protocol"]
    anunciadas = [fila["name"] for fila in filas if fila["anunciada"]]

    dorados = ", ".join(
        f"{casos(DORADOS, nombre)} ({etiqueta})" for nombre, etiqueta in DORADOS_POR_MODULO
    )
    arnes = ", ".join(
        f"{casos(RAIZ.parent / 'benchmarks' / 'rust_parity' / 'casos', nombre)} {etiqueta}"
        for nombre, etiqueta in ARNES
    )

    lineas: list[str] = [
        "# Inventario de las 100 herramientas del oráculo, clasificadas",
        "",
        "Este documento no se escribe a mano: lo pinta",
        "`rust/tools/inventario/make_inventory_doc.py` desde el inventario versionado",
        "(`fixtures/inventario/inventario_100.json`), que a su vez calcula la prueba",
        "`campus-protocol/tests/inventario.rs` con lo que el árbol tiene cargado. Si alguien",
        "implementa una herramienta y no regenera, la prueba falla con el nombre delante.",
        "",
        "Regenerar, después de cambiar la superficie:",
        "",
        "```",
        "cd rust",
        "INVENTARIO_ACTUALIZAR=1 cargo test -p campus-protocol --test inventario",
        "python3 tools/inventario/make_inventory_doc.py",
        "```",
        "",
        "El oráculo es `mcp-usc` #34 (`d2c5867`), del que se copió `tools/list` en",
        "`fixtures/golden/tools_manifest.json`: "
        f"{oraculo['total']} herramientas, {oraculo['lectura_sola']} con",
        "`readOnlyHint: true` (54 lecturas y las 23 previsualizaciones, que no escriben pero",
        "preparan).",
        "",
        "## Los tres estados, que no son lo mismo",
        "",
        "| Pregunta | Qué significa | Cuántas |",
        "| --- | --- | --- |",
        f"| **Implementada** | hay código en este árbol que sabe contestarla | {totales['implementadas']} |",
        f"| **Registrada** | está en una tabla de despacho: una llamada por su nombre encuentra código | {totales['registradas']} |",
        f"| **Anunciada** | sale en el `tools/list` del binario: es la única que un cliente MCP ve | {totales['anunciadas']} |",
        f"| **Ausente** | no hay código | {totales['ausente']} |",
        "",
        f"De las {totales['implementadas']} implementadas, {totales['servida']} se anuncian (las cuatro del",
        f"piloto) y {totales['implementada_y_registrada']} están implementadas y registradas pero **no**",
        "anunciadas: el binario del piloto lleva un Campus sintético que solo contesta seis",
        "funciones webservice, y anunciar ahí `list_quizzes` sería prometer lo que ese transporte",
        "no sirve. El registro (`Registro::por_entorno`) ya despacha las "
        f"{totales['implementadas']}; quien las anuncia a un",
        "cliente es `HERRAMIENTAS_ANUNCIADAS`, y ampliarla es la decisión de conectar el",
        "transporte real.",
        "",
        f"Las {len(escrituras)} de escritura viven en `campus-writes`, con su propio registro y su propio",
        "catálogo copiado del oráculo: implementadas y registradas allí, **fuera** del servidor",
        "MCP. Dos pruebas lo sujetan: ninguna está en el registro del servidor, y las dieciséis",
        "del catálogo las reconoce el despacho (`campus-writes/tests/paridad.rs`).",
        "",
        f"## Las {len(anunciadas)} que el binario anuncia hoy",
        "",
        *[f"- `{nombre}`" for nombre in anunciadas],
        "",
        f"## Las {len(protocolo)} implementadas en `campus-protocol` (4 del piloto y 34 lecturas P1)",
        "",
        "Ver `docs/PARITY-LEDGER.md`, que se genera con `make_parity_ledger.py` y cubre las 34",
        "lecturas P1. La última en entrar es `read_course_resource`: valida los topes, resuelve la",
        "referencia firmada y pide los bytes con `TransporteCampus::descargar`, que lee por trozos",
        "con el techo de la llamada y sigue las redirecciones de `pluginfile.php` validando cada",
        "salto.",
        "",
        f"## Las {len(ausentes)} ausentes, agrupadas por lo que les falta",
        "",
        "No es el orden del oráculo: es el reparto por trabajo pendiente. Ninguna se anuncia.",
        "",
    ]

    vistas: set[str] = set()
    for titulo, nombres in GRUPOS:
        presentes = [nombre for nombre in nombres if nombre in ausentes]
        vistas.update(presentes)
        lineas.extend([f"### {titulo} ({len(presentes)})", "", "```"])
        lineas.extend(presentes)
        lineas.extend(["```", ""])

    resto = [nombre for nombre in ausentes if nombre not in vistas]
    if resto:
        lineas.extend([f"### Sin clasificar ({len(resto)})", "", "```"])
        lineas.extend(resto)
        lineas.extend(["```", ""])

    lineas.extend(
        [
            "## Lo que este inventario no afirma",
            "",
            "- **No afirma paridad** de las implementadas: eso lo dicen las pruebas diferenciales",
            "  contra los dorados del oráculo, herramienta por herramienta, y el ledger.",
            "- **No afirma que lo ausente sea fácil**: la previsualización y la escritura necesitan",
            "  el modelo de confirmación, la idempotencia y el `sesskey` de formularios, y las fuentes",
            "  públicas necesitan red propia con su caché.",
            f"- **No promete plazos.** Casos dorados por módulo: {dorados}. El arnés del piloto",
            f"  (`benchmarks/rust_parity`) cubre además las cuatro del piloto con {arnes}.",
        ]
    )

    DESTINO.write_text("\n".join(lineas) + "\n", encoding="utf-8")
    print(f"escrito {DESTINO.relative_to(RAIZ)} con {len(ausentes)} ausentes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
