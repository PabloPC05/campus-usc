"""«Cambios»: the snapshot of what the Campus answered and the difference with the next one.

Invented data only, read from the cache: no network, no session and no real account. The
tests cover the rules the command promises — a first run is a baseline, records are
matched by Moodle's id, a failed or half-answered source never looks like a deletion, the
history is private, bounded and of one account only, and nothing is stored unverified.
"""

from __future__ import annotations

import json
import sys
import time
from datetime import datetime, timedelta

import pytest

from campus_usc import app, changes, sources, store, style

YEAR = sources.academic_year()
REDES = f"Redes [G0000001] [{YEAR}]"
IA = f"Intelixencia Artificial [G0000002] [{YEAR}]"
COURSES = [{"id": 301, "full_name": REDES}, {"id": 302, "full_name": IA}]


def _history_path():
    """The file the history lives in (inside the account's cache, so `salir` takes it too)."""

    return store.account_dir() / "cambios_historial.json"


@pytest.fixture(autouse=True)
def _offline(tmp_path, monkeypatch):
    """Every test: its own cache, no network, no colours, and an invented account."""

    monkeypatch.setenv("MCP_USC_CACHE_DIR", str(tmp_path / "cache"))
    monkeypatch.setenv("NO_COLOR", "1")
    monkeypatch.setenv("COLUMNS", "100")
    monkeypatch.setattr(
        sources,
        "fetch_now",
        lambda keys, quiet=False: {key: sources.Result(key, error="sen rede") for key in keys},
    )
    # La caché por cuenta de #3: la cuenta se sabe sin preguntar al Campus (u1 en estos tests).
    store.learn_identity(1)
    style.caps.reset()
    yield
    style.caps.reset()


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as exit_info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(exit_info.value.code or 0), captured.out, captured.err


# --- invented answers ----------------------------------------------------------------


def _event(number: int, name: str, when: str, **extra) -> dict:
    return {
        "event_id": number,
        "name": name,
        "module": "assign",
        "course_id": 301,
        "course_name": REDES,
        "sort_at": when,
        "actionable": True,
        "url": f"https://cv.usc.es/mod/assign/view.php?id={number}",
        "content_is_untrusted": True,
        **extra,
    }


def _contents(items: list[dict]) -> dict:
    return {"items": items, "has_more": False, "content_is_untrusted": True}


def _module(
    number: int, name: str, *, files: int = 1, size: int = 10, visible: bool = True
) -> dict:
    return {
        "course_id": 301,
        "module_id": number,
        "module_type": "resource",
        "name": name,
        "section_number": 1,
        "visible": visible,
        "files": [
            {
                "file_name": f"tema{index}.pdf",
                "file_size": size,
                "modified_at": "2026-11-01T10:00:00+01:00",
            }
            for index in range(files)
        ],
        "content_is_untrusted": True,
    }


# 2026-12-01 01:59, a date every test invents (never a real deadline).
TUESDAY = "2026-12-01T01:59:00+01:00"


def _ok(items: list[dict], *, key: str = "contenidos/301") -> sources.Result:
    """A source that answered completely, with invented items."""

    data = items if key == "pendientes" else _contents(items)
    return sources.Result(key, data, 0.0)


NEWS_FORUM = {
    "course_id": 301,
    "module_id": 9001,
    "module_type": "forum",
    "name": "Foro de novas",
    "section_number": 0,
    "files": [],
    "content_is_untrusted": True,
}


def _seed(
    *,
    events: list[dict] | None = None,
    contents: dict | None = None,
    grades: list[dict] | None = None,
    discussions: list[dict] | None = None,
) -> None:
    store.write("cursos", COURSES)
    store.write("contenidos/301", contents or _contents([NEWS_FORUM, _module(7001, "Tema 1")]))
    store.write("contenidos/302", _contents([_module(7003, "Tema 1")]))
    store.write(
        "foro/9001",
        {
            "forum_name": "Foro de novas",
            "discussions": discussions
            if discussions is not None
            else [
                {
                    "discussion_id": 501,
                    "subject": "Benvenida ao curso",
                    "started_by": "María",
                    "started_at": "2026-11-01T10:00:00+01:00",
                    "last_post_at": "2026-11-01T10:00:00+01:00",
                    "replies": 0,
                }
            ],
            "content_is_untrusted": True,
        },
    )
    store.write(
        "notas",
        {
            "courses": grades
            if grades is not None
            else [{"course_id": 301, "course_name": REDES, "grade": "7,5"}]
        },
    )
    store.write(
        "pendientes",
        events if events is not None else [_event(1001, "Práctica 3", TUESDAY)],
    )


# --- a baseline, then real differences -----------------------------------------------


def test_first_run_sets_a_baseline_and_invents_nothing(capsys):
    _seed()
    code, output, _ = _run(capsys, "cambios")
    assert code == 0
    assert "Primeira instantánea" in output and "liña base" in output
    assert " + " not in output and " ~ " not in output and " − " not in output
    assert _history_path().exists()
    payload = json.loads(json.dumps(store.read(changes.KEY)[0], default=str))
    assert payload["cuenta"] == "u1" and len(payload["instantaneas"]) == 1


def test_second_run_tells_added_changed_and_removed_apart(capsys):
    _seed()
    _run(capsys, "cambios")
    _seed(
        events=[
            _event(1001, "Práctica 3", "2026-12-05T01:59:00+01:00"),  # fecha distinta
            _event(1002, "Práctica 4", "2026-12-10T01:59:00+01:00"),  # nova
        ],
        grades=[{"course_id": 301, "course_name": REDES, "grade": "8,5"}],
        discussions=[
            {
                "discussion_id": 501,
                "subject": "Benvenida ao curso",
                "last_post_at": "2026-11-01T10:00:00+01:00",
                "replies": 0,
            },
        ],
    )
    code, output, _ = _run(capsys, "cambios", "--no-guardar")
    assert code == 0
    assert "+ Práctica 4" in output and "entrega o 2026-12-10 01:59" in output
    assert "~ Práctica 3" in output
    assert "data: 2026-12-01 01:59 → 2026-12-05 01:59" in output
    assert "nota: 7,5 → 8,5" in output
    assert " − " not in output  # nada desapareceu


def test_a_removal_is_reported_when_the_source_answered(capsys):
    _seed(
        events=[
            _event(1001, "Práctica 3", TUESDAY),
            _event(1002, "Práctica 4", "2026-12-10T01:59:00+01:00"),
        ]
    )
    _run(capsys, "cambios")
    _seed(events=[_event(1001, "Práctica 3", "2026-12-01T01:59:00+01:00")])
    _, output, _ = _run(capsys, "cambios")
    assert "− Práctica 4" in output
    assert "Cronograma só lista o que aínda pide algo de ti" in output


def test_nothing_changed_means_no_noise(capsys):
    _seed()
    _run(capsys, "cambios")
    code, output, _ = _run(capsys, "cambios")
    assert code == 0 and "Sen cambios desde" in output
    # the repeated run does not pile up: the snapshot is replaced
    assert len(store.read(changes.KEY)[0]["instantaneas"]) == 1


def test_stable_ids_order_a_moved_list_without_changes(capsys):
    first = _event(1001, "Práctica 3", "2026-12-01T01:59:00+01:00")
    second = _event(1002, "Práctica 4", "2026-12-10T01:59:00+01:00")
    _seed(events=[first, second])
    _run(capsys, "cambios")
    _seed(events=[second, first])  # el Campus cambia el orden: los ids no
    _, output, _ = _run(capsys, "cambios")
    assert "Sen cambios desde" in output


# --- a source that failed never looks like a deletion --------------------------------


def _failed(key: str, *, data=None, error: str | None = "timeout") -> dict:
    return {key: sources.Result(key, data=data, error=error)}


def test_a_failed_source_is_not_compared():
    snapshot = changes.build(_failed("contenidos/301"))
    assert snapshot["fuentes"] == [] and snapshot["fallidas"] == ["contenidos/301"]


def test_a_failed_source_hides_no_deletions():
    before = changes.build({"contenidos/301": _ok([_module(7001, "Tema 1")])})
    after = changes.build(_failed("contenidos/301"))
    assert changes.difference(before, after) == []


class _Truncated(sources.Result):
    """Un `Result` de un motor que además dice que la lista se cortó (PR de seguridad)."""

    def __init__(self, *args: object, **kwargs: object) -> None:
        super().__init__(*args, **kwargs)  # type: ignore[arg-type]
        self.truncated = True  # `truncated` es un campo del dataclass: el atributo de clase no vale


def test_a_truncated_answer_hides_no_deletions():
    data = _contents([_module(7001, "Tema 1")])
    before = changes.build({"contenidos/301": sources.Result("contenidos/301", data, 0.0)})
    after = changes.build({"contenidos/301": _Truncated("contenidos/301", data, 0.0)})
    assert changes.difference(before, after) == []
    assert after["fallidas"] == ["contenidos/301"]


def test_a_source_seen_for_the_first_time_is_not_all_additions():
    before = changes.build({"pendientes": sources.Result("pendientes", [], 0.0)})
    after = changes.build({"pendientes": _ok([_event(1001, "Nova", TUESDAY)], key="pendientes")})
    assert [item["tipo"] for item in changes.difference(before, after)] == ["alta"]


def test_a_course_seen_for_the_first_time_is_not_all_additions():
    data = _contents([_module(7001, "Tema 1")])
    before = changes.build({"contenidos/301": sources.Result("contenidos/301", data, 0.0)})
    after = changes.build(
        {
            "contenidos/301": sources.Result("contenidos/301", data, 0.0),
            "contenidos/302": sources.Result("contenidos/302", data, 0.0),
        }
    )
    assert changes.difference(before, after) == []


def test_the_failure_is_reported_and_the_rest_still_compares(capsys):
    _seed()
    _run(capsys, "cambios")
    # la materia 302 ya no responde: su fuente falla y su lista desaparece de la caché
    (store.account_dir() / "contenidos_302.json").unlink()
    payload = json.loads(_run(capsys, "cambios", "--json", "--no-guardar")[1])
    failed = {item["clave"]: item["ok"] for item in payload["fuentes"]}
    assert failed["contenidos/302"] is False
    assert all(item["clave"] != "contenidos/302" for item in payload.get("cambios", []))
    assert payload["resumen"] == {"altas": 0, "cambios": 0, "baixas": 0}


def test_a_new_course_has_no_baseline_yet(capsys):
    _seed()
    _run(capsys, "cambios")
    third = {"id": 303, "full_name": f"Bases de Datos [G0000003] [{YEAR}]"}
    store.write("cursos", [*COURSES, third])
    store.write("contenidos/303", _contents([_module(7005, "Tema 1")]))
    payload = json.loads(_run(capsys, "cambios", "--json", "--no-guardar")[1])
    assert payload["sin_linea_base"] == ["contenidos/303"]
    assert payload["resumen"] == {"altas": 0, "cambios": 0, "baixas": 0}


# --- the history: private, bounded, of one account -----------------------------------


def _snapshot(stamp: float, name: str = "Tema 1") -> dict:
    return changes.build(
        {"contenidos/301": sources.Result("contenidos/301", _contents([_module(7001, name)]), 0.0)},
        now=stamp,
    )


def test_the_history_is_bounded():
    for index in range(changes.RETENCION + 3):
        changes.remember(_snapshot(1_700_000_000 + index, f"Tema {index}"), "u1")
    kept = changes.history("u1")
    assert len(kept) == changes.RETENCION
    # the oldest were dropped, the newest kept
    assert kept[-1]["registros"]["contenidos/301"]["7001"][0] == f"Tema {changes.RETENCION + 2}"


def test_the_history_belongs_to_one_account():
    changes.remember(_snapshot(1_700_000_000), "u1")
    assert changes.history("u2") == []
    store.learn_identity(2)  # otra cuenta entra en el ordenador
    changes.remember(_snapshot(1_700_000_100), "u2")
    assert changes.history("u1") == [] and len(changes.history("u2")) == 1


def test_the_history_is_not_written_into_another_accounts_folder(monkeypatch):
    """La cuenta se verificó hace un momento; el «store» dice otra cosa ahora."""

    monkeypatch.setattr(changes, "store_scope", lambda: "u2")
    assert changes.remember(_snapshot(1_700_000_000), "u1") == 0
    assert changes.history("u2") == []


def test_a_refused_write_is_not_announced_as_saved(monkeypatch, capsys):
    """Si el almacén se niega, no se dice «historial privado» sobre una carpeta vacía.

    `store.write` se traga el fallo (la respuesta se enseña, no se guarda). Aquí se publica con
    la operación congelada, así que `remember` devuelve 0 y la pantalla no anuncia nada.
    """

    _seed()
    monkeypatch.setattr(store, "operation", lambda: None)  # el almacén ya no sabe de quién es

    assert changes.remember(_snapshot(1_700_000_000), "u1") == 0
    assert changes.history("u1") == []

    code, output, _ = _run(capsys, "cambios", "--json")
    payload = json.loads(output)
    assert payload["guardado"] == 0
    assert "Historial privado" not in " ".join(output.split())


def test_without_an_account_nothing_is_written():
    assert changes.remember(_snapshot(1_700_000_000), "") == 0
    assert not _history_path().exists()
    assert changes.history("") == []


def test_a_forgotten_history_starts_again(capsys):
    _seed()
    _run(capsys, "cambios")
    assert changes.history("u1")
    code, output, _ = _run(capsys, "cambios", "--olvidar")
    assert code == 0 and "Borrei o historial" in output
    assert changes.history("u1") == []
    _, output, _ = _run(capsys, "cambios")
    assert "Primeira instantánea" in output


def test_limpiar_and_salir_take_the_history_with_them(capsys):
    _seed()
    _run(capsys, "cambios")
    assert _history_path().exists()
    store.clear()  # lo que hace `campus limpiar` (y `campus salir`) con la caché
    assert changes.history("u1") == []


def test_no_guardar_does_not_move_the_baseline(capsys):
    _seed()
    _run(capsys, "cambios")
    before = store.read(changes.KEY)[0]["instantaneas"][-1]["tomado_en"]
    _seed(events=[_event(1001, "Práctica 3", "2026-12-09T01:59:00+01:00")])
    _, output, _ = _run(capsys, "cambios", "--no-guardar")
    assert "Non se gardou esta instantánea" in output
    assert store.read(changes.KEY)[0]["instantaneas"][-1]["tomado_en"] == before


# --- whose answers are these? --------------------------------------------------------


def test_the_store_namespace_wins_when_it_exists(monkeypatch):
    monkeypatch.setattr(store, "current_scope", lambda: "u7", raising=False)
    monkeypatch.setattr(changes, "ask_the_campus", lambda: pytest.fail("no hace falta preguntar"))
    assert changes.scope() == "u7"


def test_without_the_store_namespace_the_campus_is_asked_once(monkeypatch):
    monkeypatch.setattr(store, "current_scope", lambda: None, raising=False)
    monkeypatch.setattr(changes, "ask_the_campus", lambda: "u3")
    assert changes.scope() == "u3"


def test_an_unverified_account_compares_and_stores_nothing(capsys, monkeypatch):
    monkeypatch.setattr(changes, "scope", lambda: "")
    _seed()
    code, output, error = _run(capsys, "cambios")
    assert code == 1
    assert "Non puiden comprobar con que conta" in output
    assert not _history_path().exists()


def test_no_identity_is_not_an_exception(monkeypatch):
    class Broken:
        def _campus(self):
            raise RuntimeError("sen sesión")

    monkeypatch.setattr(store, "current_scope", lambda: None, raising=False)
    fake = type("M", (), {"UscService": Broken})
    monkeypatch.setitem(sys.modules, "campus_usc_core.service", fake)
    assert changes.ask_the_campus() == ""


# --- snapshots keep ids, not bodies --------------------------------------------------


def test_records_use_moodles_ids_and_skip_what_has_none():
    events = [
        _event(1001, "Práctica 3", "2026-12-01T01:59:00+01:00"),
        {"name": "Sen id", "module": "assign"},
    ]
    snapshot = changes.build({"pendientes": sources.Result("pendientes", events, 0.0)})
    assert list(snapshot["registros"]["pendientes"]) == ["1001"]


def test_a_snapshot_keeps_no_private_bodies():
    events = [_event(1001, "Práctica 3", "2026-12-01T01:59:00+01:00", description="SEGREDO " * 500)]
    discussions = [
        {
            "discussion_id": 501,
            "subject": "Benvenida",
            "last_post_at": "2026-11-01T10:00:00+01:00",
            "replies": 0,
            "message": "CORPO PRIVADO " * 500,
        }
    ]
    snapshot = changes.build(
        {
            "pendientes": sources.Result("pendientes", events, 0.0),
            "foro/9001": sources.Result("foro/9001", {"discussions": discussions}, 0.0),
        }
    )
    written = json.dumps(snapshot, ensure_ascii=False)
    assert "SEGREDO" not in written and "CORPO PRIVADO" not in written
    assert "Práctica 3" in written and "Benvenida" in written


def test_renaming_a_course_is_not_a_change_of_every_announcement():
    data = {
        "discussions": [
            {
                "discussion_id": 501,
                "subject": "Benvenida",
                "last_post_at": "2026-11-01T10:00:00+01:00",
                "replies": 0,
            }
        ]
    }
    before = changes.build(
        {"foro/9001": sources.Result("foro/9001", data, 0.0)}, cursos={"foro/9001": "Redes"}
    )
    after = changes.build(
        {"foro/9001": sources.Result("foro/9001", data, 0.0)},
        cursos={"foro/9001": "Redes de Computadores"},
    )
    assert changes.difference(before, after) == []


def test_a_folder_with_the_same_files_changed_is_a_change():
    before = changes.build({"contenidos/301": _ok([_module(7001, "Tema 1")])})
    after = changes.build({"contenidos/301": _ok([_module(7001, "Tema 1", size=20)])})
    found = changes.difference(before, after)
    assert [item["tipo"] for item in found] == ["cambio"]
    assert [row["campo"] for row in found[0]["campos"]] == ["firma"]


# --- --desde -------------------------------------------------------------------------


def _snaps(*stamps: float) -> list[dict]:
    return [_snapshot(stamp) for stamp in stamps]


def test_desde_defaults_to_the_last_snapshot():
    snapped = _snaps(100.0, 200.0, 300.0)
    chosen, note = changes.parse_since(None, snapped)
    assert chosen is snapped[-1] and note == ""


def test_desde_accepts_a_date_a_span_and_a_plain_word():
    now = datetime(2026, 12, 15, 10, 0)
    snapped = _snaps(
        (now - timedelta(days=30)).timestamp(),
        (now - timedelta(days=7)).timestamp(),
        (now - timedelta(hours=2)).timestamp(),
    )
    chosen, _ = changes.parse_since((now - timedelta(days=7)).strftime("%Y-%m-%d"), snapped, now)
    assert chosen is snapped[1]
    chosen, _ = changes.parse_since("12h", snapped, now)
    assert chosen is snapped[2]
    chosen, _ = changes.parse_since("semana", snapped, now)
    assert chosen is snapped[1]
    chosen, _ = changes.parse_since("todas", snapped, now)
    assert chosen is snapped[0]


def test_desde_says_so_when_the_snapshot_is_not_that_old():
    now = datetime(2026, 12, 15, 10, 0)
    snapped = _snaps((now - timedelta(days=2)).timestamp())
    chosen, note = changes.parse_since("60d", snapped, now)
    assert chosen is snapped[0] and "Non gardo instantáneas tan antigas" in note


def test_desde_rejects_what_it_cannot_understand(capsys):
    _seed()
    code, _, error = _run(capsys, "cambios", "--desde", "martes")
    assert code == 1 and "No entendo «martes»" in error
    with pytest.raises(ValueError):
        changes.check_since("martes")


# --- --plano and --json ---------------------------------------------------------------


def test_plain_is_one_tab_separated_line_per_change(capsys):
    _seed()
    _run(capsys, "cambios")
    _seed(
        events=[
            _event(1001, "Práctica 3", "2026-12-05T01:59:00+01:00"),
            _event(1002, "Práctica 4", "2026-12-10T01:59:00+01:00"),
        ]
    )
    code, output, _ = _run(capsys, "cambios", "--plano")
    lines = output.splitlines()
    assert code == 0 and lines[0].startswith("# ")
    rows = [line.split("\t") for line in lines[1:] if line and not line.startswith("# ")]
    assert rows[0][:4] == ["alta", "entregas", "1002", "Práctica 4"]
    moved = "data: 2026-12-01 01:59 → 2026-12-05 01:59"
    assert any(row[0] == "cambio" and moved in row[-1] for row in rows)
    assert "\x1b" not in output


def test_meta_only_wraps_the_payload_and_never_changes_it(capsys):
    """El sobre `--meta` de `cambios`, con la línea base ya tomada.

    Es el único comando que escribe lo que luego compara, así que la tabla de
    `test_meta_contract.py` no puede ejecutarlo dos veces seguidas y comparar. Aquí se toma la
    línea base primero y las dos ejecuciones siguientes ven el mismo estado.
    """

    _seed()
    _run(capsys, "cambios", "--json")  # deja la instantánea que sirve de línea base
    code_plain, plain, _ = _run(capsys, "cambios", "--json")
    code_meta, wrapped, _ = _run(capsys, "cambios", "--json", "--meta")

    assert code_meta == code_plain
    answer = json.loads(wrapped)
    assert sorted(answer) == ["datos", "meta"]
    assert answer["datos"] == json.loads(plain)
    assert answer["meta"]["ok"] is True and answer["meta"]["identity_error"] is None
    assert "pendientes" in answer["meta"]["sources"]  # la salud de cada fuente viaja en meta


def test_json_says_what_was_compared_and_what_changed(capsys):
    _seed()
    first = json.loads(_run(capsys, "cambios", "--json")[1])
    assert first["linea_base"] is True and first.get("cambios", []) == []
    assert first["identidad_verificada"] is True
    assert first["resumen"] == {"altas": 0, "cambios": 0, "baixas": 0}
    _seed(events=[_event(1002, "Práctica 4", "2026-12-10T01:59:00+01:00")])
    second = json.loads(_run(capsys, "cambios", "--json")[1])
    assert second["linea_base"] is False and second["desde"]
    assert second["resumen"]["altas"] == 1 and second["resumen"]["baixas"] == 1
    kinds = {(item["tipo"], item["id"]) for item in second["cambios"]}
    assert kinds == {("alta", "1002"), ("baixa", "1001")}
    assert all(item["content_is_untrusted"] is True for item in second["cambios"])
    assert {item["clave"] for item in second["fuentes"]} == {
        "pendientes",
        "notas",
        "contenidos/301",
        "contenidos/302",
        "foro/9001",
    }


def test_the_command_is_listed_in_the_help(capsys):
    _, output, _ = _run(capsys, "ayuda")
    assert "cambios" in output and "Qué cambiou no Campus" in output


# --- the module on its own ------------------------------------------------------------


def test_section_maps_cache_keys_to_sections():
    assert changes.section("contenidos/301") == "contenidos"
    assert changes.section("foro/9001") == "avisos"
    assert changes.section("cursos") == ""


def test_summary_counts_each_kind():
    found = [
        {"tipo": "alta"},
        {"tipo": "alta"},
        {"tipo": "cambio"},
        {"tipo": "baixa"},
    ]
    assert changes.summary(found) == {"altas": 2, "cambios": 1, "baixas": 1}


def test_a_refreshing_result_is_no_error():
    """Una fuente que se está refrescando cuenta como respuesta, no como fallo."""

    from_disk = sources.Result("pendientes", [], 120.0)
    from_disk.refreshing = True
    per_account = changes.build({"pendientes": from_disk}, per_account=True)
    assert per_account["fuentes"] == ["pendientes"] and per_account["fallidas"] == []
    flat = changes.build({"pendientes": from_disk})
    assert flat["non_atribuibles"] == ["pendientes"] and flat["fallidas"] == []


def test_the_cache_entry_is_private_and_json():
    changes.remember(_snapshot(1_700_000_000), "u1")
    entry = json.loads(_history_path().read_text(encoding="utf-8"))["data"]
    assert entry["v"] == changes.FORMAT and entry["cuenta"] == "u1"
    if __import__("os").name != "nt":
        assert _history_path().stat().st_mode & 0o777 == 0o600


def test_the_command_does_not_leave_temporaries():
    changes.remember(_snapshot(time.time()), "u1")
    assert not list(store.account_dir().glob(".tmp-*"))


def test_the_screen_module_imports_nothing_heavy():
    """`campus cambios` es una pantalla más: no arrastra el motor HTTP al importar.

    Tras la auditoría, `store` importa `campus_usc_core.session_state` (un módulo pequeño, sin
    red) porque la generación de sesión vive en un fichero que ven el CLI y el servidor. Lo que
    no puede pasar es que una pantalla se traiga el cliente HTTP ni Playwright.
    """

    import subprocess

    code = (
        "import sys, importlib.util as u, campus_usc.views.cambios;"
        "heavy = [m for m in ('httpx', 'playwright', 'campus_usc_core.service',"
        " 'campus_usc_core.campus') if u.find_spec(m) and m in sys.modules];"
        "print(','.join(heavy) or 'no-heavy')"
    )
    done = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, check=True)
    assert done.stdout.strip() == "no-heavy"


# --- de quién son estos datos --------------------------------------------------------
#
# En `main` la caché es un solo cajón para quien haya usado el ordenador, así que un
# fichero leído de ahí no dice de quién es: solo lo que esta misma ejecución acaba de leer
# del Campus se le puede atribuir. Con la caché por cuenta de #3 sí vale lo guardado. Si no
# se puede demostrar, no se compara ni se guarda nada (falla cerrado).


@pytest.fixture
def flat_cache(monkeypatch):
    """Un almacén que no puede atribuir: lo que hay en disco no prueba de quién es.

    Ya no se simula borrando `store.current_scope`: con la caché por cuenta ese símbolo es el
    que usa el propio almacén, así que borrarlo rompe el almacén en vez de simular nada. Se
    parchean las costuras de `changes`, que son las que deciden si se puede atribuir.
    """

    monkeypatch.setattr(changes, "per_account_cache", lambda: False)
    monkeypatch.setattr(changes, "store_scope", lambda: "")
    monkeypatch.setattr(changes, "scope", lambda: "u1")
    return monkeypatch


def _answers(**overrides) -> dict:
    """Respuestas recién leídas del Campus (edad exactamente 0)."""

    data = {
        "cursos": COURSES,
        "contenidos/301": _contents([NEWS_FORUM, _module(7001, "Tema 1")]),
        "contenidos/302": _contents([_module(7003, "Tema 1")]),
        "foro/9001": {
            "forum_name": "Foro de novas",
            "discussions": [
                {
                    "discussion_id": 501,
                    "subject": "Benvenida ao curso",
                    "last_post_at": "2026-11-01T10:00:00+01:00",
                    "replies": 0,
                }
            ],
        },
        "notas": {"courses": [{"course_id": 301, "course_name": REDES, "grade": "7,5"}]},
        "pendientes": [_event(1001, "Práctica 3", TUESDAY)],
    }
    data.update(overrides)
    return {key: sources.Result(key, value, 0.0) for key, value in data.items()}


def _campus(monkeypatch, answers: dict) -> None:
    """El Campus contestando ahora: lo que no esté en ``answers`` falla."""

    monkeypatch.setattr(
        sources,
        "fetch_now",
        lambda keys, quiet=False: {
            key: answers.get(key) or sources.Result(key, error="sen rede") for key in keys
        },
    )


def test_a_file_read_from_the_shared_cache_is_not_attributable():
    fresh = sources.Result("pendientes", [], 0.0)
    from_disk = sources.Result("pendientes", [], 90.0)
    assert changes.attributable(fresh, per_account=False) is True
    assert changes.attributable(from_disk, per_account=False) is False
    assert changes.attributable(from_disk, per_account=True) is True
    assert changes.per_account_cache() is True  # el fixture simula #3


def test_only_what_can_be_attributed_is_compared():
    snapshot = changes.build(
        {
            "pendientes": sources.Result("pendientes", [_event(1001, "Nova", TUESDAY)], 0.0),
            "notas": sources.Result("notas", {"courses": []}, 3600.0),
        }
    )
    assert snapshot["fuentes"] == ["pendientes"]
    assert snapshot["non_atribuibles"] == ["notas"]
    assert snapshot["orixe"] == "fresco"
    assert "notas" not in snapshot["registros"]
    # una fuente no atribuible no produce ni altas ni bajas
    assert changes.difference(snapshot, snapshot) == []


def test_on_a_flat_cache_the_comparison_comes_from_the_campus(capsys, flat_cache):
    assert changes.per_account_cache() is False
    _campus(flat_cache, _answers())
    code, output, _ = _run(capsys, "cambios")
    assert code == 0 and "Primeira instantánea" in output
    entry = json.loads(_history_path().read_text(encoding="utf-8"))["data"]
    assert entry["cuenta"] == "u1"
    assert entry["instantaneas"][0]["orixe"] == "fresco"


def test_a_flat_cache_never_feeds_the_comparison(capsys, flat_cache):
    """Otra cuenta dejó sus respuestas en el disco: no son de quien está ahora."""

    store.write("cursos", COURSES)
    store.write("contenidos/301", _contents([NEWS_FORUM, _module(7001, "Tema 1")]))
    store.write("contenidos/302", _contents([_module(7003, "Tema 1")]))
    store.write("foro/9001", {"discussions": []})
    store.write("notas", {"courses": [{"course_id": 999, "course_name": "Alleas", "grade": "9"}]})
    store.write("pendientes", [_event(9999, "Entrega allea", TUESDAY)])
    _campus(flat_cache, _answers())
    code, output, _ = _run(capsys, "cambios", "--json")
    payload = json.loads(output)
    assert code == 0 and payload["origen"] == "fresco"
    entry = json.loads(_history_path().read_text(encoding="utf-8"))["data"]
    written = json.dumps(entry, ensure_ascii=False)
    assert "Entrega allea" not in written and "Alleas" not in written
    assert "Práctica 3" in written and "Benvenida" in written


def test_a_changed_account_stops_the_comparison(capsys, monkeypatch):
    seen = iter(["u1", "u2"])
    monkeypatch.setattr(changes, "scope", lambda: next(seen, "u2"))
    _seed()
    code, output, _ = _run(capsys, "cambios")
    assert code == 1
    assert "A conta do Campus cambiou mentres lía" in output
    assert not _history_path().exists()


def test_a_logout_mid_run_stores_nothing(capsys, monkeypatch):
    seen = iter(["u1", ""])
    monkeypatch.setattr(changes, "scope", lambda: next(seen, ""))
    _seed()
    code, output, _ = _run(capsys, "cambios")
    assert code == 1
    assert "Non puiden comprobar con que conta" in output
    assert not _history_path().exists()


def test_nothing_attributable_is_reported_and_stored_nowhere(capsys, flat_cache):
    _seed()  # lo que hay en disco puede ser de otra cuenta, y el Campus no contesta
    code, output, _ = _run(capsys, "cambios", "--json")
    payload = json.loads(output)
    assert code == 1
    assert "Non puiden ler ningunha fonte que poida atribuír" in (payload.get("error") or "")
    assert not _history_path().exists()


def test_a_partial_failure_compares_the_rest_and_never_invents_deletions(capsys):
    _seed()
    _run(capsys, "cambios")
    _seed(events=[_event(1002, "Práctica 4", "2026-12-10T01:59:00+01:00")])
    (store.account_dir() / "notas.json").unlink()  # «Cualificacións» deja de contestar
    payload = json.loads(_run(capsys, "cambios", "--json")[1])
    failed = {item["clave"]: item["ok"] for item in payload["fuentes"]}
    assert failed["notas"] is False
    # la nota anterior no se borra ni se toca: esa fuente no se compara
    assert all(item["seccion"] != "notas" for item in payload.get("cambios", []))
    # y lo que sí contestó se compara con normalidad
    assert payload["resumen"] == {"altas": 1, "cambios": 0, "baixas": 1}
