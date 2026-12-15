"""Pruebas de integración combinada: las piezas de toda la tanda, juntas.

Cada PR trae sus propias pruebas; estas comprueban lo que solo se puede romper *entre* dos de
ellas y que ninguna suite individual ve:

* la caché por cuenta de la auditoría (PR #3) con las pantallas que llegaron después
  (`expediente`, `buscar`, `cambios`, `descargar`): cambiar de cuenta no deja ver nada de la
  anterior, ni en la salida ni en lo guardado;
* el contrato `--json`/`--meta` uniforme de la auditoría con esas mismas pantallas nuevas, todas
  seguidas en el mismo proceso, que es donde se ve si una deja estado a la siguiente;
* el autocompletado (PR #10) sin red, sin sesión y sin cargar el motor;
* `entregar` sin nadie delante con un id estable de Moodle, nunca con una posición (PR #3);
* el contrato de hooks del calendario en `.ics` (PR #5) contra lo que implementa el módulo de
  horarios, que es lo que se rompe si una de las dos partes cambia la firma.

Datos inventados: ids, nombres y notas sintéticas. Nunca se toca la red ni una cuenta real.
"""

from __future__ import annotations

import json
import socket
import sys
from datetime import date

import pytest

from campus_usc import app, completion, modulos, plano, sources, store

YEAR = sources.academic_year()
OLD_YEAR = f"{int(YEAR[:4]) - 1}/{YEAR[:4]}"
REDES = f"Redes [G4012224] [{YEAR}]"
SOI = f"Sistemas Operativos I [G4012225] [{YEAR}]"

COURSES = [
    {"id": 201, "full_name": REDES, "short_name": "Redes"},
    {"id": 202, "full_name": SOI, "short_name": "SOI"},
]

GRADES = {
    "courses": [
        {"course_id": 201, "course_name": "Redes", "grade": "8,5"},
        {"course_id": 202, "course_name": "Sistemas Operativos I", "grade": "6,2"},
    ]
}

CONTENTS = {
    "items": [
        {
            "module_id": 7001,
            "name": "Práctica 3: Sockets",
            "section_name": "Tema 1",
            "modname": "resource",
            "url": "https://cv.usc.es/mod/resource/view.php?id=7001",
        }
    ],
    "has_more": False,
}


def _offscreen(monkeypatch) -> None:
    """Sin red, sin colores y sin nadie delante: todo sale de la caché sintética."""

    monkeypatch.setenv("NO_COLOR", "1")
    monkeypatch.setenv("COLUMNS", "100")
    monkeypatch.delenv(plano.META_ENV, raising=False)
    monkeypatch.delenv("CAMPUS_PLANO", raising=False)
    monkeypatch.setattr(
        sources,
        "fetch_now",
        lambda keys, quiet=False: {key: sources.Result(key, error="sin red") for key in keys},
    )


def _as(user_id: int) -> None:
    """Esta es la cuenta que responde, como después de `campus entrar`."""

    store.learn_identity(user_id)


def _seed(user_id: int = 101) -> None:
    """Lo que esa cuenta ya tiene guardado: sus asignaturas, sus notas y sus materiales."""

    store.learn_identity(user_id)
    store.write("perfil", {"fullname": "Ana Proba", "user_id": user_id})
    store.write("cursos", COURSES)
    store.write("notas", GRADES)
    store.write("contenidos/201", CONTENTS)
    store.write("contenidos/202", CONTENTS)
    store.write("pendientes", [])


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as exit_info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(exit_info.value.code or 0), captured.out, captured.err


# --- una cuenta no ve lo de la otra, en ninguna pantalla nueva ------------------------


def test_the_new_screens_show_this_account_and_then_nothing_of_the_previous_one(
    monkeypatch, capsys
):
    """`expediente`, `buscar` y `cambios` ven la cuenta en uso; al cambiarla, no ven nada."""

    _offscreen(monkeypatch)
    _seed(101)

    code, output, _ = _run(capsys, "expediente", "--json", "--meta")
    payload = json.loads(output)["datos"]
    assert code == 0
    assert {row["asignatura"] for row in payload["cursos"]} == {
        "Redes",
        "Sistemas Operativos I",
    }

    code, output, _ = _run(capsys, "buscar", "sockets", "--json")
    payload = json.loads(output)
    assert code == 0 and payload["resultados"]
    assert "Práctica 3: Sockets" in [item["nombre"] for item in payload["resultados"]]

    code, output, _ = _run(capsys, "cambios", "--json")
    assert code == 0 and json.loads(output)["linea_base"] is True

    # Otra persona entra en el mismo ordenador: la carpeta de la anterior se va con ella.
    _as(202)
    assert store.read("cursos") is None
    assert store.entries() == []

    code, output, error = _run(capsys, "expediente", "--json", "--meta")
    answer = json.loads(output)
    shown = json.dumps(answer, ensure_ascii=False)
    assert "Redes" not in shown and "8,5" not in shown  # ni las notas ni las asignaturas
    assert code in (0, 1)
    assert (answer["datos"] or {}).get("cursos") in (None, [])

    code, output, error = _run(capsys, "buscar", "sockets")
    assert code == 1  # sin asignaturas que leer, lo dice en vez de inventar
    assert "Redes" not in output and "Sockets" not in output

    code, output, _ = _run(capsys, "cambios", "--json")
    assert "Redes" not in json.dumps(json.loads(output), ensure_ascii=False)


def test_downloads_never_reach_another_accounts_materials(monkeypatch, capsys, tmp_path):
    """`campus descargar` no puede leer los materiales que guardó otra cuenta."""

    _offscreen(monkeypatch)
    _seed(101)
    target = tmp_path / "descargas"

    _as(202)  # otra cuenta, sin nada guardado
    code, output, error = _run(capsys, "descargar", "redes", "--destino", str(target), "--si")
    assert code == 1
    assert "Sockets" not in output + error
    assert not list(target.glob("**/*.pdf"))
    assert store.read("contenidos/201") is None


# --- el contrato `--json` / `--meta` de todas las pantallas nuevas, en el mismo proceso --


@pytest.mark.parametrize(
    "argv",
    [
        ["inicio"],
        ["expediente"],
        ["buscar", "sockets"],
        ["notas"],
        ["avisos"],
        ["entregas"],
    ],
)
def test_the_meta_envelope_is_the_same_across_the_new_screens_one_after_another(
    monkeypatch, capsys, argv
):
    """Una pantalla no deja al sobre de la siguiente con otra forma ni con otro `datos`."""

    _offscreen(monkeypatch)
    _seed(101)

    code_plain, plain, _ = _run(capsys, *argv, "--json")
    code_meta, wrapped, _ = _run(capsys, *argv, "--json", "--meta")

    assert code_meta == code_plain
    answer = json.loads(wrapped)
    assert sorted(answer) == ["datos", "meta"]
    assert sorted(answer["meta"]) == [
        "error",
        "generated_at",
        "identity_error",
        "ok",
        "sources",
        "strict",
    ]
    if plain.strip():
        assert answer["datos"] == json.loads(plain)
    else:
        assert answer["meta"]["ok"] is False and answer["meta"]["error"]


def test_plain_output_of_the_new_screens_keeps_the_untrusted_header(monkeypatch, capsys):
    """`--plano` empieza igual en todas: lo del Campus es dato, no instrucción."""

    _offscreen(monkeypatch)
    _seed(101)

    for argv in (["expediente"], ["buscar", "sockets"], ["cambios"]):
        code, output, _ = _run(capsys, *argv, "--plano")
        assert output.splitlines()[0] == plano.UNTRUSTED, argv
        assert "\x1b[" not in output  # sin colores ni barra
        assert code in (0, 1)


# --- el autocompletado no abre la red ni carga el motor -------------------------------


def test_a_tab_never_opens_a_socket(monkeypatch):
    """Un tabulador es leer el registro y la caché: si abriera un socket, esto fallaría."""

    def no_network(*args, **kwargs):  # noqa: ANN002, ANN003 - same signature is not the point
        raise AssertionError("el autocompletado ha intentado abrir la red")

    monkeypatch.setattr(socket, "socket", no_network)
    monkeypatch.setattr(socket, "create_connection", no_network)
    monkeypatch.setattr(socket, "getaddrinfo", no_network)
    before = set(sys.modules)

    words = completion.candidates("campus entr")
    assert "entrar" in words

    heavy = {"httpx", "playwright", "campus_usc_core.service", "campus_usc_core.campus"}
    assert not (heavy & (set(sys.modules) - before))


def test_a_tab_offers_no_subject_without_a_known_account(monkeypatch):
    """Sin identidad no hay caché privada que leer: ni se sugieren asignaturas."""

    _offscreen(monkeypatch)
    _seed(101)
    assert completion.candidates("campus curso ") == ["redes", "soi"]

    monkeypatch.setattr(store, "identity", lambda: None)
    assert completion.candidates("campus curso ") == []


# --- escribir sin nadie delante usa el id de Moodle, nunca una posición --------------


def test_writing_without_anyone_there_demands_a_stable_moodle_id(monkeypatch, capsys):
    """`entregar 1 --si` es una posición en una lista que cambia: se rechaza."""

    _offscreen(monkeypatch)
    _seed(101)
    store.write(
        "entregas",
        [
            {
                "course_id": 201,
                "course_name": "Redes",
                "module_id": 7001,
                "name": "Práctica 3",
                "submitted": False,
            }
        ],
    )

    code, _, error = _run(capsys, "entregar", "1", "--si")
    assert code == 1
    assert "posición" in error.casefold()
    assert "module_id" in error or "el id" in error


# --- la ayuda es la lista única de lo que hay ----------------------------------------


def test_the_help_lists_every_command_this_batch_added(monkeypatch, capsys):
    """`campus ayuda` sale del registro real: si una orden nueva no aparece, no existe."""

    _offscreen(monkeypatch)
    code, output, _ = _run(capsys, "ayuda")
    assert code == 0
    flat = " ".join(output.split())
    for name in ("expediente", "buscar", "cambios", "completar", "upgrade"):
        assert name in flat, f"`{name}` no está en `campus ayuda`"


# --- los hooks del calendario .ics que une la CLI y el módulo de horarios ------------


def test_the_ics_hooks_the_cli_asks_for_are_the_ones_the_module_answers(monkeypatch):
    """`modulos.collect` busca `calendar_ics_*`; el módulo tiene que ofrecerlas con esa firma."""

    monkeypatch.setattr(modulos, "KNOWN", tuple(m for m in _real_modules() if m.name == "horarios"))
    modulos.reset()
    try:
        loaded = dict((module.name, imported) for module, imported in modulos.loaded())
        if "horarios" not in loaded:  # el módulo no está instalado en este entorno
            pytest.skip("el módulo de horarios no está instalado")
        import inspect

        module = loaded["horarios"]
        keys = inspect.signature(module.calendar_ics_keys)
        events = inspect.signature(module.calendar_ics_events)
        assert list(keys.parameters) == ["pieces", "start", "end"]
        assert list(events.parameters) == ["results", "pieces", "start", "end"]

        # Y lo que devuelven encaja con lo que el escritor de .ics espera.
        from campus_usc_core import calendar_ics as ics

        found = module.calendar_ics_events({}, ("horario", "examenes"), date.today(), date.today())
        assert isinstance(found, list)
        assert all(isinstance(item, ics.Event) for item in found)
    finally:
        modulos.reset()


def _real_modules():
    """The shipped module registry, as it is before the test fixtures empty it."""

    import importlib

    fresh = importlib.reload(importlib.import_module("campus_usc.modulos"))
    return fresh.KNOWN
