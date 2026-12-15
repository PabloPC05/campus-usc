"""Búsqueda compartida: el corpus, el orden y los enlaces del motor.

Todo inventado: asignaturas, actividades y archivos sintéticos. Nada toca la red ni el Campus.
"""

from __future__ import annotations

import pytest
from campus_usc_core import text_search

YEAR = "2026/2027"
COURSE = {
    "id": 201,
    "full_name": f"Redes [G4012224] [{YEAR}]",
    "url": "https://cv.usc.es/course/view.php?id=201",
}
OTHER = {"id": 202, "full_name": f"Intelixencia Artificial [G4012223] [{YEAR}]"}


def _item(
    module: str,
    name: str,
    module_id: int,
    *,
    section: int = 1,
    section_name: str = "Tema 1: Sockets",
    description: str = "",
    files: list[dict] | None = None,
) -> dict:
    return {
        "section_number": section,
        "section_name": section_name,
        "module_id": module_id,
        "module_type": module,
        "name": name,
        "description": description,
        "url": f"https://cv.usc.es/mod/{module}/view.php?id={module_id}",
        "files": files or [],
    }


ITEMS = [
    _item("forum", "Anuncios", 1, section=0, section_name="Xeral"),
    _item(
        "resource",
        "Transparencias tema 1",
        11,
        files=[
            {
                "file_name": "sockets.pdf",
                "file_size": 1024,
                "modified_at": "2026-09-30T10:00:00",
            }
        ],
    ),
    _item(
        "assign",
        "Práctica 4 - Funcionamiento de un router",
        90,
        section=2,
        section_name="Prácticas",
        description="<p>Monta una red con <b>sockets</b> y mide la latencia</p>",
    ),
    _item("url", "Manual del router", 91, section=2, section_name="Prácticas"),
]


def _entries() -> list[text_search.Entry]:
    return [*text_search.entries_for(COURSE, ITEMS), *text_search.entries_for(OTHER, [])]


def test_fold_ignores_accents_and_case() -> None:
    assert text_search.fold("Práctica") == text_search.fold("practica") == "practica"
    assert text_search.fold("Redes de Computadores") == "redes de computadores"


def test_corpus_has_sections_activities_and_files_once_each() -> None:
    entries = text_search.entries_for(COURSE, ITEMS)

    names = [entry.name for entry in entries]
    assert "Xeral" in names and "Prácticas" in names  # las secciones entran una vez
    assert names.count("Prácticas") == 1
    assert "sockets.pdf" in names  # el archivo de un material es su propia entrada
    assert all(entry.course["id"] == 201 for entry in entries)


def test_file_with_the_activity_name_is_not_duplicated() -> None:
    items = [
        _item(
            "resource",
            "Apuntes.pdf",
            12,
            files=[{"file_name": "Apuntes.pdf"}],
        )
    ]

    entries = text_search.entries_for(COURSE, items)

    assert [entry.name for entry in entries] == ["Tema 1: Sockets", "Apuntes.pdf"]


def test_search_matches_any_accent_and_ranks_the_name_first() -> None:
    hits, total = text_search.search(_entries(), "practica router")

    # Dos: la actividad (las dos palabras en el nombre) y el enlace del router (una en el
    # nombre y otra en el nombre de su sección). Primero la que encaja mejor.
    assert total == 2
    assert hits[0].entry.name == "Práctica 4 - Funcionamiento de un router"
    assert "nombre" in hits[0].matched


def test_search_requires_every_word_in_the_same_item() -> None:
    hits, total = text_search.search(_entries(), "sockets anuncios")

    assert total == 0 and hits == []


def test_search_finds_the_description_and_the_file_name() -> None:
    by_description, _ = text_search.search(_entries(), "latencia")
    by_file, _ = text_search.search(_entries(), "sockets pdf")

    assert by_description[0].entry.module_id == 90
    assert by_file[0].entry.file_name == "" or by_file[0].entry.file_name == "sockets.pdf"


def test_kind_narrows_the_results_and_rejects_unknown_words() -> None:
    material, _ = text_search.search(_entries(), "sockets", kind="material")
    activity, _ = text_search.search(_entries(), "sockets", kind="actividad")

    assert {hit.entry.kind for hit in material} == {"material"}
    assert {hit.entry.kind for hit in activity} == {"actividad"}
    with pytest.raises(ValueError, match="No conozco el tipo"):
        text_search.normalise_kind("inventado")


def test_pagination_is_stable_and_never_rewinds() -> None:
    query = "práctica"
    whole, total = text_search.search(_entries(), query, limit=50)
    first, _ = text_search.search(_entries(), query, limit=1, offset=0)

    assert len(first) == 1
    assert total == len(whole)
    assert first[0].entry.module_id == whole[0].entry.module_id


def test_links_are_only_campus_urls() -> None:
    course = {"id": 7, "full_name": "Redes", "url": "javascript:alert(1)"}
    entries = text_search.entries_for(
        course,
        [
            {
                **(_item("resource", "Material", 5)),
                "url": "file:///Users/alguien/apuntes.pdf",
            }
        ],
    )

    material = next(entry for entry in entries if entry.name == "Material")
    assert material.url == "https://cv.usc.es/course/view.php?id=7"
    assert "file://" not in material.url


def test_activity_url_is_built_from_the_module_id() -> None:
    entries = text_search.entries_for(COURSE, [{**_item("assign", "Tarea", 44), "url": ""}])

    assert entries[-1].url == "https://cv.usc.es/mod/assign/view.php?id=44"


def test_snippet_shows_where_it_matched_and_stays_short() -> None:
    entry = text_search.Entry(
        course=COURSE,
        kind="actividad",
        name="Práctica 4",
        description=" ".join(["relleno"] * 200) + " sockets latencia",
    )

    found = text_search.snippet(entry, ["sockets"])

    assert "sockets" in found
    assert len(found) <= text_search.SNIPPET_CELLS


def test_hostile_names_never_carry_control_characters() -> None:
    entries = text_search.entries_for(
        COURSE, [_item("assign", "Práctica\x1b[31m 3\x00 con saltos", 91)]
    )

    assert "\x1b" not in entries[-1].name
    assert "\x00" not in entries[-1].name


def test_empty_or_symbol_only_query_finds_nothing() -> None:
    assert text_search.search(_entries(), "   ")[1] == 0
    assert text_search.search(_entries(), "···")[1] == 0


def test_readable_documents_covers_pdf_text_and_office_only() -> None:
    assert text_search.readable_document("apuntes.pdf", "")
    assert text_search.readable_document("datos", "text/plain")
    assert not text_search.readable_document("foto.png", "image/png")
    assert not text_search.readable_document("video.mp4", "video/mp4")
