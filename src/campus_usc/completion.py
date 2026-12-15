"""Tab completion for `campus`, generated for the shell you use (``campus completar``).

``campus completar bash|zsh|fish|powershell`` prints a script: nothing is installed, no
`rc` file is touched and nothing is run here. You activate it by hand, once, the way your
shell says (see the comments of each script, or the README).

What gets completed, always from the *existing* registry and never from a second copy of
it:

* the command names, their aliases and their options — everything the argparse parser of
  :mod:`campus_usc.app` already knows, so a command added today is completed today;
* the values of a positional argument that declares ``choices`` (the shells themselves);
* the subject aliases (``ia``, ``soi``, ``redes``…), and only from a cache that can be
  attributed to the account in use. Without a known identity they are not offered: on a
  computer another student also used, guessing would suggest their subjects.

The scripts talk at Tab time: they ask ``campus completar --linea`` and hand the answer to
the shell. That is why the suggestions follow whatever commands and courses exist at that
moment, and why a Tab costs one interpreter and one JSON read: this module never uses the
network, never logs in, never opens a window and never imports the engine.

What came from the Campus is data, never code. Candidates are cut down to a short set of
characters, stripped of control characters and quoted for the shells that insert words
literally (bash, PowerShell); zsh and fish quote what they insert themselves.
"""

from __future__ import annotations

import argparse
import contextlib
import os
import re
import sys
from collections.abc import Iterable
from dataclasses import dataclass, field

SHELLS = ("bash", "zsh", "fish", "powershell")

# Positional arguments whose value is a subject (the rest are numbers, names or files).
COURSE_DESTS = frozenset({"asignatura", "curso", "materia"})
# ...and the one that is a subject or a Campus page: `campus abrir redes`, `… abrir notas`.
TARGET_DESTS = frozenset({"destino"})

# Whose cached course list this is. The per-account cache (the security work in progress)
# records it; the layout in use today keeps one cache per computer and cannot prove whose
# it is, so subjects are offered then only if the person says there is a single account.
CACHE_FLAG = "CAMPUS_COMPLETAR_CACHE"
_TRUTHY = {"1", "true", "yes", "si", "sí", "on"}

# A candidate is one shell word: no tab, no line break, no escape, no control character.
_SAFE_ALIAS = re.compile(r"[0-9a-z]{1,32}")
_UNSAFE = re.compile(r"[\x00-\x1f\x7f\u200b-\u200f\u2028\u2029]")
MAX_CANDIDATE = 64


# --- what the registry says ----------------------------------------------------------


@dataclass(frozen=True, slots=True)
class Option:
    strings: tuple[str, ...]
    help: str = ""


@dataclass(slots=True)
class Entry:
    """One command, as the parser knows it: the single source of the suggestions."""

    name: str
    help: str
    aliases: tuple[str, ...] = ()
    options: tuple[Option, ...] = ()
    #: positional index → the words it accepts, when the parser declares ``choices``.
    choices: dict[int, tuple[str, ...]] = field(default_factory=dict)
    #: positional index of the subject, for the commands that take one.
    course_at: int | None = None
    #: positional index of a target that is a subject or a Campus page (`abrir`).
    target_at: int | None = None


def _options(parser: argparse.ArgumentParser) -> tuple[Option, ...]:
    """Every option the parser accepts, minus the ones argparse is told to hide."""

    found: list[Option] = []
    for action in parser._actions:  # noqa: SLF001 - argparse offers no public listing
        if not action.option_strings or action.help is argparse.SUPPRESS:
            continue
        found.append(Option(tuple(action.option_strings), str(action.help or "")))
    return tuple(found)


def entries() -> list[Entry]:
    """The commands of the CLI, read from the parser that actually runs them."""

    from . import app

    commands = app._commands()  # noqa: SLF001 - the same registry `main` builds
    parser, _ = app.build_parser(commands)
    subparsers = next(
        (
            action
            for action in parser._actions  # noqa: SLF001
            if isinstance(action, argparse._SubParsersAction)
        ),
        None,
    )
    if subparsers is None:  # pragma: no cover - every version of `main` has subcommands
        return []
    found: list[Entry] = []
    for command in commands:
        if command.hidden:
            continue
        sub = subparsers.choices.get(command.name)
        if sub is None:  # pragma: no cover - a command without a parser cannot be run
            continue
        choices: dict[int, tuple[str, ...]] = {}
        course_at = None
        target_at = None
        index = 0
        for action in sub._actions:  # noqa: SLF001
            if action.option_strings or action.dest == argparse.SUPPRESS:
                continue
            if action.choices:
                choices[index] = tuple(str(value) for value in action.choices)
            elif course_at is None and action.dest in COURSE_DESTS:
                course_at = index
            elif target_at is None and action.dest in TARGET_DESTS:
                target_at = index
            index += 1
        found.append(
            Entry(
                command.name,
                command.help,
                tuple(command.aliases),
                _options(sub),
                choices,
                course_at,
                target_at,
            )
        )
    return found


def global_options() -> tuple[str, ...]:
    """The flags every command accepts (``--json``, ``--plano``…): that same table."""

    from . import app

    return tuple(sorted(app._GLOBAL_FLAGS))  # noqa: SLF001


# --- the line being typed ------------------------------------------------------------


def split_line(line: str) -> tuple[list[str], str]:
    """The words already finished and the one being typed, quotes removed.

    Only what a person typed arrives here, and nothing is ever executed: this says which
    word the cursor is in. Quotes and backslashes group words the way a shell does; an
    unfinished quote, a trailing backslash or a control character end the word where they
    are instead of raising.
    """

    words: list[str] = []
    current: list[str] = []
    quote = ""
    escaped = False
    started = False
    for char in line:
        if escaped:
            current.append(char)
            started = True
            escaped = False
            continue
        if char == "\\" and quote != "'":
            escaped = True
            started = True
            continue
        if quote:
            if char == quote:
                quote = ""
            else:
                current.append(char)
            started = True
            continue
        if char in "\"'":
            quote = char
            started = True
            continue
        if char.isspace():
            if started:
                words.append("".join(current))
                current = []
                started = False
            continue
        current.append(char)
        started = True
    if started:
        words.append("".join(current))
        return words[:-1], words[-1]
    return words, ""


# --- what to offer -------------------------------------------------------------------


def identity() -> str | None:
    """Opaque tag of the account the cached answers belong to, or None when unknown.

    The per-account cache records *who* answered, and its own reads return only that
    account's files, so its record is the answer. The layout in use today keeps one cache
    for the whole computer and cannot prove whose it is: then the local cache is used only
    when ``CAMPUS_COMPLETAR_CACHE`` says this computer has a single account.
    """

    from . import store

    record = getattr(store, "identity", None)
    if callable(record):
        try:
            known = record()
        except Exception:  # noqa: BLE001 - an unreadable record is «no identity»
            known = None
        if isinstance(known, dict):
            user_id = str(known.get("user_id") or "").strip()
            if user_id.isdigit() and int(user_id) > 0:
                return f"u{user_id}"
    if os.environ.get(CACHE_FLAG, "").strip().casefold() in _TRUTHY:
        return "local"
    return None


def subject_aliases(fresh: bool = False) -> tuple[str, ...]:
    """Subject aliases of the cached «Os meus cursos», or nothing when none can be trusted.

    ``fresh`` is the line's own ``--fresco``: whoever asks for no stored answers does not
    want subjects suggested from them either.
    """

    if fresh or identity() is None:
        return ()
    from . import sources, store
    from .courses import current
    from .ui import course_alias

    cached = store.read("cursos")
    if cached is None:
        return ()
    data, age = cached
    if age > sources.SOURCES["cursos"].max_stale or not isinstance(data, list):
        return ()  # older than the screen would show: `campus actualizar` brings it back
    aliases = {
        course_alias(course.get("full_name"))
        for course in current([item for item in data if isinstance(item, dict)])
        if isinstance(course.get("full_name"), str)
    }
    return tuple(sorted(alias for alias in aliases if _SAFE_ALIAS.fullmatch(alias)))


def page_words() -> tuple[str, ...]:
    """The Campus pages `campus abrir` also takes (read from the view that defines them)."""

    from .views import curso

    return tuple(sorted(curso.PAGES))


def candidates(line: str) -> list[str]:
    """What to offer for ``line``: command names, options or subject aliases.

    The words are cut to the one being typed: zsh and fish match again on their own, and
    bash inserts whatever it is handed, so a list that does not fit would be shown as if it
    did. Matching uses the word as typed, before any quoting for that shell. Global flags
    (``--json``, ``--fresco``…) are skipped wherever they appear, because ``campus`` itself
    reads them from any position.
    """

    words, prefix = split_line(line)
    if not words:  # only the program's own name so far
        return []
    flags = set(global_options())
    known = entries()
    by_name = {entry.name: entry for entry in known}
    for entry in known:
        for alias in entry.aliases:
            by_name.setdefault(alias, entry)
    at = next((index for index in range(1, len(words)) if words[index] not in flags), None)
    if at is None:  # still choosing the command (`campus <TAB>`, `campus --json <TAB>`)
        named = {name for entry in known for name in (entry.name, *entry.aliases)}
        return _matching(named, prefix)
    entry = by_name.get(words[at])
    if entry is None:  # an unknown word: no guessing, no noise
        return []
    if prefix.startswith("-"):
        options = {string for option in entry.options for string in option.strings}
        return _matching(options | flags, prefix)
    index = len([word for word in words[at + 1 :] if word not in flags])
    fresh = bool({"-f", "--fresco"} & set(words))  # it asks for nothing stored: neither here
    if index in entry.choices:
        return _matching(entry.choices[index], prefix)
    if index == entry.course_at:
        return _matching(subject_aliases(fresh), prefix)
    if index == entry.target_at:
        return _matching({*page_words(), *subject_aliases(fresh)}, prefix)
    return []


def _matching(words: Iterable[str], prefix: str) -> list[str]:
    """``words`` that start with what is being typed, once each and in order."""

    return sorted({word for word in words if word.startswith(prefix)})


# --- quoting for the shell that inserts the word -------------------------------------


def escape(word: str, shell: str) -> str:
    """``word`` as ``shell`` needs it: quoted where the shell inserts text literally."""

    word = _UNSAFE.sub("", str(word))
    if not word or len(word) > MAX_CANDIDATE:
        return ""
    if shell in {"bash", "powershell"}:  # these put the text back exactly as given
        if re.fullmatch(r"[A-Za-z0-9_./:@%+=,-]+", word):
            return word
        if shell == "bash":
            return "'" + word.replace("'", "'\\''") + "'"
        return "'" + word.replace("'", "''") + "'"
    return word  # zsh (compadd) and fish quote what they insert themselves


def escaped(shell: str, words: list[str]) -> list[str]:
    return [text for text in (escape(word, shell) for word in words) if text]


# --- the scripts ---------------------------------------------------------------------

_INSTRUCTIONS = {
    "bash": (
        "Activar:  añade al final de ~/.bashrc la línea",
        "  source /ruta/al/fichero",
        "  (o pega el script entero al final de ~/.bashrc; también vale ~/.bash_profile).",
        "Quitar:   borra el fichero y su línea en ~/.bashrc. Nada más que deshacer.",
    ),
    "zsh": (
        "Activar:  añade al final de ~/.zshrc la línea",
        "  source /ruta/al/fichero",
        "  (con los completados de zsh, guárdalo como ~/.zsh/completions/_campus y pon",
        '  fpath=("$HOME/.zsh/completions" $fpath) antes de compinit).',
        "Quitar:   borra el fichero y su línea en ~/.zshrc (o el _campus de completions).",
    ),
    "fish": (
        "Activar:  guarda esto como ~/.config/fish/completions/campus.fish (fish lo carga solo).",
        "Quitar:   borra ~/.config/fish/completions/campus.fish.",
    ),
    "powershell": (
        "Activar:  añade al final de tu $PROFILE la línea",
        "  . /ruta/al/fichero.ps1",
        "Quitar:   borra el fichero y su línea en $PROFILE.",
    ),
}

_SCRIPTS = {
    "bash": """\
_campus_completar() {{
    local candidate line="${{COMP_LINE:0:COMP_POINT}}"
    COMPREPLY=()
    while IFS= read -r candidate; do
        [ -n "$candidate" ] && COMPREPLY+=("$candidate")
    done < <(command {program} completar --linea "$line" --escapa bash 2>/dev/null)
}}
complete -F _campus_completar campus campus-usc
""",
    "zsh": """\
_campus_completar() {{
    local -a candidates
    local answer
    answer="$(command {program} completar --linea "${{BUFFER[1,CURSOR]}}" --escapa zsh 2>/dev/null)"
    candidates=(${{(f)"$answer"}})
    (( ${{#candidates}} )) || return 1
    compadd -- "${{candidates[@]}}"
}}
compdef _campus_completar campus campus-usc
""",
    "fish": """\
function __campus_completar
    command {program} completar --linea (commandline -cp) --escapa fish 2>/dev/null
end
complete -c campus -f -a '(__campus_completar)'
complete -c campus-usc -f -a '(__campus_completar)'
""",
    "powershell": """\
Register-ArgumentCompleter -Native -CommandName 'campus', 'campus-usc' -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $line = $commandAst.ToString()
    if ($wordToComplete -and -not $line.EndsWith($wordToComplete)) {{ $line += $wordToComplete }}
    & '{program}' completar --linea $line --escapa powershell 2>$null | ForEach-Object {{
        if ($_) {{
            $type = 'ParameterValue'
            [System.Management.Automation.CompletionResult]::new($_, $_, $type, $_)
        }}
    }}
}}
""",
}


def program() -> str:
    """The name this command was run as, when it is one of the two the project installs."""

    name = os.path.basename(sys.argv[0] or "").removesuffix(".exe")
    return name if name in {"campus", "campus-usc"} else "campus"


def script(shell: str) -> str:
    """The activation script for ``shell`` and how to activate and remove it (comments)."""

    lines = [
        f"# campus completar {shell} — autocompletado de `campus` para {shell}.",
        "# No instala nada ni toca tus ficheros: esto lo colocas tú donde quieras.",
        "#",
    ]
    lines += ["#   " + line for line in _INSTRUCTIONS[shell]]
    lines += ["", _SCRIPTS[shell].format(program=program()).rstrip("\n")]
    return "\n".join(lines)


# --- the command ---------------------------------------------------------------------


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "shell",
        nargs="?",
        choices=SHELLS,
        metavar="SHELL",
        help="bash, zsh, fish o powershell: el script para ese shell",
    )
    parser.add_argument(
        "--linea",
        metavar="LÍNEA",
        help=argparse.SUPPRESS,  # what the generated scripts ask on every Tab
    )
    parser.add_argument(
        "--escapa",
        default="raw",
        help=argparse.SUPPRESS,  # how the words are quoted for that line's shell
    )


def run(args: argparse.Namespace) -> int:
    if args.linea is not None:
        shell = args.escapa if args.escapa in SHELLS else "raw"
        return _write(escaped(shell, candidates(args.linea)))
    if not args.shell:
        sys.stderr.write(
            "  Di para qué shell: campus completar bash|zsh|fish|powershell"
            "  (o campus autocompletar).\n"
        )
        return 2
    return _write(script(args.shell).split("\n"))


def _write(lines: list[str]) -> int:
    """Lines to stdout as UTF-8 with LF, one per line.

    The endings are written by hand because Windows turns ``\\n`` into ``\\r\\n`` on its own,
    and bash refuses a sourced script that carries ``\\r`` («$'\\r': command not found»):
    `campus completar bash > ~/.campus.bash` has to be a file bash can read there too.
    A closed pipe (`campus completar bash | head`) is not an error.
    """

    text = "".join(line + "\n" for line in lines)
    try:
        buffer = getattr(sys.stdout, "buffer", None)
        if buffer is not None:  # bytes: no newline translation, UTF-8 whichever the console is
            buffer.write(text.encode("utf-8"))
            buffer.flush()
        else:  # a text stream without a buffer under it (tests, an embedded caller)
            sys.stdout.write(text)
            sys.stdout.flush()
    except BrokenPipeError:
        with contextlib.suppress(OSError):
            os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
    return 0
