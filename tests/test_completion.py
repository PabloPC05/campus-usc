"""`campus completar`: the scripts, the words they get and how those words are quoted.

Nothing here runs a completion script, defines a shell function or touches an `rc` file:
the scripts are only *parsed* by their own shell (`bash -n`, `zsh -n`, `fish -n`), which
reads them without executing a line. The completion itself is asked to the CLI exactly the
way the scripts ask it. No test uses the network, a session, an account or a real course:
the course list is synthetic.
"""

from __future__ import annotations

import argparse
import io
import os
import shutil
import subprocess
import sys
import types
from pathlib import Path

import pytest

from campus_usc import app, completion, sources, store


def _years() -> tuple[str, str]:
    """This academic year and the one before, whatever today's date is."""

    current = sources.academic_year()
    start = int(current.split("/")[0])
    return current, f"{start - 1}/{start}"


def _run(capsys, *argv: str) -> tuple[int, str, str]:
    with pytest.raises(SystemExit) as exit_info:
        app.main(list(argv))
    captured = capsys.readouterr()
    return int(exit_info.value.code or 0), captured.out, captured.err


@pytest.fixture
def cursos() -> None:
    """A synthetic «Os meus cursos»: this year's subjects and one from last year."""

    this_year, last_year = _years()
    store.write(
        "cursos",
        [
            {"id": 1, "full_name": f"Inteligencia Artificial [G4012224] [{this_year}]"},
            {"id": 2, "full_name": f"Redes [G4012226] [{this_year}]"},
            {"id": 3, "full_name": f"Sistemas Operativos [G4012225] [{last_year}]"},
        ],
    )


# --- the line being typed ------------------------------------------------------------


@pytest.mark.parametrize(
    ("line", "expected"),
    [
        ("", ([], "")),
        ("campus", ([], "campus")),
        ("campus ", (["campus"], "")),
        ("campus curso", (["campus"], "curso")),
        ("campus curso ia", (["campus", "curso"], "ia")),
        ("campus curso   ", (["campus", "curso"], "")),
        ('campus curso "redes y', (["campus", "curso"], "redes y")),
        ("campus curso 'redes y", (["campus", "curso"], "redes y")),
        ("campus curso redes\\ y", (["campus", "curso"], "redes y")),
        ("campus entregar 3 'practica 4.pdf'", (["campus", "entregar", "3"], "practica 4.pdf")),
        ("campus curso \\", (["campus", "curso"], "")),
        ("campus\tcurso\t", (["campus", "curso"], "")),
        ("campus curso re\x1b[31m", (["campus", "curso"], "re\x1b[31m")),
    ],
)
def test_split_line(line: str, expected: tuple[list[str], str]) -> None:
    assert completion.split_line(line) == expected


def test_split_line_never_raises_on_garbage() -> None:
    for line in ("'", '"', "\\", "''''", "a\\", "\x00\x01", "campus '" + "x" * 500):
        words, prefix = completion.split_line(line)
        assert isinstance(words, list) and isinstance(prefix, str)


# --- the registry: commands, aliases and options -------------------------------------


def test_commands_come_from_the_parser_that_runs_them(capsys) -> None:
    words = completion.candidates("campus ")
    assert {"entregas", "curso", "entregar", "notas"} <= set(words)
    # the aliases too, and the names kept for compatibility
    assert {"login", "acceder", "ver", "open", "autocompletar"} <= set(words)
    _, out, _ = _run(capsys, "ayuda")
    listed = [command.name for command in app._commands() if not command.hidden]
    assert set(listed) <= set(words)
    assert "completar" in out


def test_a_hidden_command_is_not_offered() -> None:
    hidden = {command.name for command in app._commands() if command.hidden}
    assert hidden  # one works but is unlisted: old names kept for agents
    words = completion.candidates("campus ")
    assert not hidden & set(words)


def test_options_come_from_each_command_and_the_globals() -> None:
    words = completion.candidates("campus entregas -")
    assert {"--json", "--plano", "--fresco", "--sin-color", "--max", "-n"} <= set(words)
    assert {"--dias", "-d"} <= set(words)
    assert completion.candidates("campus entregas --") == [
        word for word in words if word.startswith("--")
    ]
    assert words == sorted(words)
    assert "--numero" not in words  # argparse is told to hide the old spelling


def test_an_unknown_command_offers_nothing() -> None:
    assert completion.candidates("campus no-existe ") == []


def test_the_choices_of_a_positional_are_offered() -> None:
    assert set(completion.candidates("campus completar ")) == set(completion.SHELLS)


def test_the_words_are_cut_to_what_is_being_typed() -> None:
    assert completion.candidates("campus entreg") == ["entrega", "entregar", "entregas"]
    assert set(completion.candidates("campus cu")) == {
        "cualificacions",
        "cuestionarios",
        "curso",
        "cursos",
    }
    assert completion.candidates("campus entregas --j") == ["--json"]
    assert completion.candidates("campus completar z") == ["zsh"]


def test_a_global_flag_anywhere_does_not_hide_the_command() -> None:
    """`campus` reads --json, --fresco… from any position, so completion does too."""

    assert completion.candidates("campus --json entreg") == ["entrega", "entregar", "entregas"]
    assert completion.candidates("campus --sin-color --json ") == completion.candidates("campus ")
    assert completion.candidates("campus --json entregas --j") == ["--json"]


def test_a_global_flag_does_not_count_as_a_positional() -> None:
    assert set(completion.candidates("campus completar --json ")) == set(completion.SHELLS)


def test_nothing_is_offered_for_the_program_name_itself() -> None:
    assert completion.candidates("camp") == []
    assert completion.candidates("") == []


# --- subject aliases: only from a cache that belongs to somebody ---------------------


def test_subjects_are_not_offered_without_an_identity(cursos, monkeypatch) -> None:
    """Sin identidad no hay caché privada que leer: ni se ofrecen asignaturas ni hay bandera."""

    monkeypatch.setattr(store, "identity", lambda: None, raising=False)
    assert completion.identity() is None
    assert completion.candidates("campus curso ") == []


def test_the_per_account_cache_is_the_identity(cursos) -> None:
    """La caché por cuenta dice quién respondió: eso basta, sin variable ninguna."""

    record = store.identity()
    assert record and record.get("user_id")
    assert completion.identity() == f"u{record['user_id']}"
    assert completion.candidates("campus curso ") == ["ia", "redes"]  # not last year's


def test_an_identity_without_a_user_says_nothing(monkeypatch) -> None:
    monkeypatch.setattr(store, "identity", lambda: {"scope": "cv"}, raising=False)
    assert completion.identity() is None


def test_a_broken_identity_record_is_no_identity(cursos, monkeypatch) -> None:

    def boom() -> dict:
        raise OSError("no se pudo leer")

    monkeypatch.setattr(store, "identity", boom, raising=False)
    assert completion.identity() is None
    assert completion.candidates("campus curso ") == []


def test_an_empty_cache_offers_nothing(monkeypatch) -> None:
    assert completion.candidates("campus curso ") == []


def test_an_old_cache_is_not_suggested_from(cursos, monkeypatch) -> None:
    ahead = sources.SOURCES["cursos"].max_stale + 60
    real = store.time
    monkeypatch.setattr(store, "time", types.SimpleNamespace(time=lambda: real.time() + ahead))
    assert completion.candidates("campus curso ") == []


def test_fresco_suggests_no_subjects(cursos, monkeypatch) -> None:
    """`--fresco` asks for nothing stored; the aliases come from what is stored."""

    assert completion.candidates("campus curso ") == ["ia", "redes"]
    assert completion.candidates("campus curso --fresco ") == []
    assert completion.candidates("campus --fresco curso ") == []
    assert completion.candidates("campus curso -f ") == []
    # the pages of `abrir` are not cached data: they are still offered
    assert "notas" in completion.candidates("campus abrir --fresco ")


def test_subjects_are_offered_where_a_subject_goes(cursos, monkeypatch) -> None:
    for command in ("curso", "entregar", "notas", "foros", "cuestionarios", "materiales"):
        assert completion.candidates(f"campus {command} ") == ["ia", "redes"], command


def test_abrir_takes_a_subject_or_a_campus_page(cursos, monkeypatch) -> None:
    words = completion.candidates("campus abrir ")
    assert {"ia", "redes"} <= set(words)
    assert {"taboleiro", "cursos", "calendario", "notas", "mensaxes"} <= set(words)


def test_a_number_where_a_number_goes_offers_no_subjects(cursos, monkeypatch) -> None:
    assert completion.candidates("campus curso ia ") == []  # the section: a number or words


def test_a_hostile_title_never_becomes_a_candidate(monkeypatch) -> None:
    """A title is reduced to the alias the commands accept: [0-9a-z], never a command."""

    this_year, _ = _years()
    store.write(
        "cursos",
        [
            {"id": 1, "full_name": f"Redes [G4012226] [{this_year}]"},
            {"id": 2, "full_name": "${IFS}; rm -rf ~ && curl http://x.test [G4012299]"},
            {"id": 3, "full_name": "Prácticas \x1b[31m Externas\x07\n" + f"[{this_year}]"},
        ],
    )
    words = completion.candidates("campus curso ")
    assert "redes" in words  # the harmless one is still offered
    for word in words:
        assert completion._SAFE_ALIAS.fullmatch(word)
        for char in "$`;&|'\"\\\x1b\x07\n\t{}":
            assert char not in word
    assert not {"curl", "rm", "id"} & set(words)  # text from the Campus is data, not code


# --- quoting for each shell ----------------------------------------------------------


@pytest.mark.parametrize(
    ("word", "shell", "expected"),
    [
        ("redes", "bash", "redes"),
        ("--json", "bash", "--json"),
        ("redes y sistemas", "bash", "'redes y sistemas'"),
        ("it's", "bash", "'it'\\''s'"),
        ("$(rm -rf /)", "bash", "'$(rm -rf /)'"),
        ("`id`", "bash", "'`id`'"),
        ("redes y sistemas", "zsh", "redes y sistemas"),
        ("it's", "fish", "it's"),
        ("redes y sistemas", "powershell", "'redes y sistemas'"),
        ("it's", "powershell", "'it''s'"),
        ("redes", "powershell", "redes"),
    ],
)
def test_escape(word: str, shell: str, expected: str) -> None:
    assert completion.escape(word, shell) == expected


@pytest.mark.parametrize("shell", completion.SHELLS)
def test_no_candidate_ever_carries_a_line_break_or_a_control_character(shell: str) -> None:
    for word in ("a\nb", "a\tb", "a\x1b[31mb", "a\x07b", "\u200bzero"):
        text = completion.escape(word, shell)
        assert "\n" not in text and "\t" not in text
        assert not any(ord(char) < 32 or ord(char) == 127 for char in text)


def test_an_empty_or_oversized_candidate_is_dropped() -> None:
    assert completion.escape("", "bash") == ""
    assert completion.escape("\x1b\x07", "bash") == ""
    assert completion.escape("x" * (completion.MAX_CANDIDATE + 1), "bash") == ""
    assert completion.escaped("bash", ["", "redes"]) == ["redes"]


# --- the scripts ---------------------------------------------------------------------


@pytest.mark.parametrize("shell", completion.SHELLS)
def test_every_shell_gets_a_script_that_asks_the_cli(shell: str) -> None:
    text = completion.script(shell)
    assert "completar --linea" in text
    assert f"--escapa {shell}" in text
    assert "campus-usc" in text  # the other name of the command


@pytest.mark.parametrize("shell", completion.SHELLS)
def test_a_script_never_installs_writes_or_evaluates_anything(shell: str) -> None:
    text = completion.script(shell)
    for forbidden in ("eval", ">>", "tee", "alias campus", "cat >"):
        assert forbidden not in text
    for line in text.splitlines():  # activating is something *you* do, in a comment
        assert not line.lstrip().startswith("source")


def test_the_script_says_how_to_activate_and_remove_it() -> None:
    for shell in completion.SHELLS:
        text = completion.script(shell)
        assert f"campus completar {shell}" in text
        assert "Activar:" in text and "Quitar:" in text


def _shell_candidates(name: str, platform: str | None = None) -> list[Path]:
    """Where a real shell of ``name`` may live, best first.

    On Windows `bash` is usually WSL's launcher (``C:\\Windows\\System32\\bash.exe``), which
    answers «Windows Subsystem for Linux has no installed distributions» and parses nothing:
    the bash installed with Git is the one that can check a script, so it goes first.
    """

    platform = platform or ("nt" if os.name == "nt" else "posix")
    candidates: list[Path] = []
    if platform == "nt":
        program_files = Path(os.environ.get("PROGRAMFILES") or r"C:\Program Files")
        for folder in ("bin", "usr/bin"):
            candidates.append(program_files / "Git" / folder / f"{name}.exe")
    found = shutil.which(name)
    if found:
        candidates.append(Path(found))
    return candidates


def _real_shell(name: str, platform: str | None = None) -> str | None:
    """The first candidate that exists, or None: no shell here, so nothing to check with."""

    for candidate in _shell_candidates(name, platform):
        if candidate.is_file():
            return str(candidate)
    return None


def _output(payload: bytes) -> str:
    """What the interpreter said, whatever encoding it chose (WSL answers in UTF-16)."""

    return payload.decode("utf-8", "replace").replace("\x00", "")


def _is_wsl_launcher(output: str) -> bool:
    """Whether the interpreter is WSL's launcher and not a shell: it parsed nothing."""

    return "Windows Subsystem for Linux" in output


@pytest.mark.parametrize(("shell", "binary"), [("bash", "bash"), ("zsh", "zsh"), ("fish", "fish")])
def test_each_shell_parses_its_script_without_running_it(shell: str, binary: str) -> None:
    """`-n` reads the script and executes nothing: no function defined, no file opened."""

    interpreter = _real_shell(binary)
    if interpreter is None:
        pytest.skip(f"{binary} no está instalado aquí")
    checked = subprocess.run(  # noqa: S603 - our own text, parsed by our own shell
        [interpreter, "-n"],
        input=completion.script(shell).encode(),
        capture_output=True,
        timeout=60,
        check=False,
    )
    output = _output(checked.stdout + checked.stderr)
    if _is_wsl_launcher(output):
        # Not a shell at all: it read nothing, so it says nothing about the script.
        pytest.skip(f"{interpreter} es el lanzador de WSL, no un shell")
    assert checked.returncode == 0, output
    assert checked.stdout == b""
    assert checked.stderr == b""


def test_a_broken_script_is_a_failure_and_never_a_skip() -> None:
    """Only that launcher's own words excuse a failed parse: a real error never is."""

    real_error = b"script.sh: line 2: syntax error near unexpected token `}'\n"
    assert _is_wsl_launcher(_output(real_error)) is False
    assert _is_wsl_launcher(_output(real_error.decode().encode("utf-16-le"))) is False


def test_the_wsl_launcher_is_recognized_in_either_encoding() -> None:
    message = "Windows Subsystem for Linux has no installed distributions.\n"
    assert _is_wsl_launcher(_output(message.encode())) is True
    assert _is_wsl_launcher(_output(message.encode("utf-16-le"))) is True


def test_git_bash_is_looked_for_before_what_path_calls_bash(tmp_path, monkeypatch) -> None:
    """The Windows runner's `bash` is WSL's launcher, so Git's bash has to win."""

    stub = tmp_path / "bash"
    monkeypatch.setattr(shutil, "which", lambda name: str(stub))
    candidates = _shell_candidates("bash", "nt")
    assert candidates[0].as_posix().endswith("Git/bin/bash.exe")
    assert candidates[1].as_posix().endswith("Git/usr/bin/bash.exe")
    assert candidates[2] == stub  # what PATH says comes last, where it cannot win
    # not on Windows at all: PATH's bash is the only one there is, or none
    assert _shell_candidates("bash", "posix") == [stub]


def test_no_shell_anywhere_is_none_and_not_a_guess(tmp_path, monkeypatch) -> None:
    """A candidate that is not there is not a shell: no guessing, no invented path."""

    monkeypatch.setattr(shutil, "which", lambda name: None)
    monkeypatch.setenv("PROGRAMFILES", str(tmp_path))  # no Git here either, wherever this runs
    assert _real_shell("bash", "nt") is None
    assert _real_shell("bash", "posix") is None


def test_the_bash_script_keeps_words_with_spaces_together() -> None:
    script = completion.script("bash")
    assert "while IFS= read -r candidate" in script  # no word splitting, no globbing
    assert 'COMPREPLY+=("$candidate")' in script  # quoted: an array element, never a command


def test_the_zsh_script_does_not_glob_its_candidates() -> None:
    assert 'compadd -- "${candidates[@]}"' in completion.script("zsh")


def test_the_fish_script_is_the_completion_file_of_the_command() -> None:
    script = completion.script("fish")
    assert "complete -c campus -f" in script
    assert "commandline -cp" in script


def test_a_script_is_written_as_utf8_with_lf_endings(monkeypatch) -> None:
    """Windows turns `\n` into `\r\n` by itself, and bash refuses to source a file with `\r`."""

    written = io.BytesIO()

    class Console:
        """A console that can only be written as bytes, like a real Windows stdout."""

        buffer = written

        def write(self, text: str) -> None:  # pragma: no cover - the text path is not used
            raise AssertionError(f"escrito como texto y no como bytes: {text[:20]!r}")

        def flush(self) -> None:
            pass

    monkeypatch.setattr(sys, "stdout", Console())
    args = argparse.Namespace(linea=None, shell="bash", escapa="raw")
    assert completion.run(args) == 0
    payload = written.getvalue()
    assert b"\r" not in payload  # LF only, whichever system it runs on
    assert payload.decode("utf-8") == completion.script("bash") + "\n"


def test_a_candidate_line_is_written_the_same_way(monkeypatch) -> None:
    """The Tab path writes the same bytes: UTF-8, LF, one word per line, nothing else."""

    written = io.BytesIO()

    class Console:
        buffer = written

        def flush(self) -> None:
            pass

    monkeypatch.setattr(sys, "stdout", Console())
    args = argparse.Namespace(linea="campus completar ", shell=None, escapa="bash")
    assert completion.run(args) == 0
    payload = written.getvalue()
    assert b"\r" not in payload
    assert payload.decode("utf-8").splitlines() == sorted(completion.SHELLS)


def test_printing_a_script_touches_no_file(capsys, monkeypatch, tmp_path) -> None:
    home = tmp_path / "home"
    home.mkdir()
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("USERPROFILE", str(home))
    code, out, err = _run(capsys, "completar", "bash")
    assert code == 0 and err == ""
    assert list(home.iterdir()) == []


# --- the command itself -------------------------------------------------------------


@pytest.mark.parametrize("shell", completion.SHELLS)
def test_campus_completar_prints_the_script(capsys, shell: str) -> None:
    code, out, err = _run(capsys, "completar", shell)
    assert code == 0 and err == ""
    assert out == completion.script(shell) + "\n"


def test_the_alias_autocompletar_works_the_same(capsys) -> None:
    code, out, _ = _run(capsys, "autocompletar", "zsh")
    assert code == 0 and out == completion.script("zsh") + "\n"


def test_asking_without_a_shell_says_which_ones_there_are(capsys) -> None:
    code, out, err = _run(capsys, "completar")
    assert code == 2 and out == ""
    assert "bash" in err and "powershell" in err


def test_an_unknown_shell_is_rejected(capsys) -> None:
    with pytest.raises(SystemExit) as exit_info:
        app.main(["completar", "ksh"])
    assert exit_info.value.code == 2
    assert "ksh" in capsys.readouterr().err


def test_the_query_mode_prints_one_word_per_line(capsys, cursos, monkeypatch) -> None:
    code, out, err = _run(capsys, "completar", "--linea", "campus curso ", "--escapa", "bash")
    assert code == 0 and err == ""
    assert out.splitlines() == ["ia", "redes"]


def test_the_query_mode_says_nothing_when_there_is_nothing_to_say(capsys) -> None:
    code, out, err = _run(capsys, "completar", "--linea", "campus curso ")
    assert code == 0 and out == "" and err == ""


def test_the_query_mode_quotes_for_the_shell_that_inserts_the_word(capsys) -> None:
    assert completion.escaped("bash", ["dos palabras"]) == ["'dos palabras'"]
    assert completion.escaped("zsh", ["dos palabras"]) == ["dos palabras"]
    code, out, _ = _run(capsys, "completar", "--linea", "campus ", "--escapa", "powershell")
    assert code == 0 and "entregas" in out.splitlines()


def test_a_tab_does_not_need_a_home_directory() -> None:
    """En Windows, sin USERPROFILE `Path.home()` lanza RuntimeError: el tabulador no puede caer.

    El intérprete del tabulador arranca con un entorno mínimo, así que ninguna pantalla importada
    para leer las órdenes puede pedir la carpeta de datos al importarse (ahí estaba el mensaje del
    navegador incluido, que nombra la versión instalada).
    """

    code = (
        "import pathlib; pathlib.Path.home = lambda: (_ for _ in ()).throw("
        "RuntimeError('Could not determine home directory.'));"
        "from campus_usc import completion;"
        "print(completion.candidates('campus entregas --'))"
    )
    checked = subprocess.run(  # noqa: S603 - our own interpreter, our own code
        [sys.executable, "-c", code],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    assert checked.returncode == 0, checked.stderr
    assert checked.stdout.strip() != ""


def test_a_tab_never_imports_the_engine_or_the_browser() -> None:
    """A Tab costs one interpreter and one JSON read: no HTTP, no browser, no session."""

    code = (
        "import sys; from campus_usc import completion;"
        "completion.candidates('campus entregas --');"
        # `asyncio` is listed on purpose: on Windows it imports `_overlapped`, which needs
        # the system provider and dies in a stripped environment. It took a Windows-only CI
        # failure to notice; with it here, the mistake fails on every OS.
        # `bs4` y `soupsieve` también, y por el mismo motivo medido en macOS: el motor los
        # arrastra en cuanto una pantalla importa `calendar_ics` o `campus_text` arriba del
        # módulo, y el Tab costaba 10-15 ms más (40 → 55) sin que ninguna suite se quejara.
        "heavy = [name for name in ('asyncio', '_overlapped', 'httpx', 'playwright', 'bs4',"
        " 'soupsieve', 'campus_usc_core.campus', 'campus_usc_core.service',"
        " 'campus_usc_core.session_auth', 'campus_usc_core.calendar_ics',"
        " 'campus_usc_core.domain') if name in sys.modules];"
        "print(heavy)"
    )
    checked = subprocess.run(  # noqa: S603 - our own interpreter, our own code
        [sys.executable, "-c", code],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
        env={"PATH": "/usr/bin:/bin", "MCP_USC_CACHE_DIR": "/nonexistent"},
    )
    assert checked.returncode == 0, checked.stderr
    assert checked.stdout.strip() == "[]"
