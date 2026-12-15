"""Screens of the `campus` command. Each module exposes ``COMMANDS``.

A typical screen declares the cache keys it needs and a ``render(results, args)`` that
returns lines; :func:`show` does the rest (cache policy, --json, navbar, footer).
"""

from __future__ import annotations

import argparse
import sys
import time
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any

from .. import plano, sources
from ..ui import navbar, out, status_line


@dataclass(frozen=True, slots=True)
class Command:
    name: str
    help: str
    run: Callable[[argparse.Namespace], int]
    configure: Callable[[argparse.ArgumentParser], None] | None = None
    aliases: tuple[str, ...] = ()  # other names that work too; `campus ayuda` shows only `name`
    hidden: bool = False  # works, but `campus ayuda` does not list it (old names, for agents)


Render = Callable[[dict[str, sources.Result], argparse.Namespace], list[str]]
# The compact twin of a Render (``--plano``): one tab-separated line per item, nothing else.
Plain = Callable[[dict[str, sources.Result], argparse.Namespace], list[str]]


def words_as_flags(args: argparse.Namespace, field: str, flags: dict[str, set[str]]) -> None:
    """Plain words instead of options: «campus entregas atrasadas» is «campus entregas -a».

    The words in ``args.<field>`` that spell a flag set it; the rest stay as ``<field>``
    (joined, or None), so «campus entregas ia atrasadas» is still the course «ia».
    """

    from ..ui import fold

    value = getattr(args, field, None)
    words = value if isinstance(value, list) else ([value] if value else [])
    rest = []
    for word in words:
        flag = next((flag for flag, spellings in flags.items() if fold(word) in spellings), None)
        if flag:
            setattr(args, flag, True)
        else:
            rest.append(word)
    setattr(args, field, " ".join(rest) or None)


def add_max(parser: argparse.ArgumentParser, default: int | None, what: str) -> None:
    """``-n/--max N``: how many to show. «--numero» is the old spelling, still accepted."""

    shown = f" ({default})" if default else ""
    parser.add_argument("-n", "--max", type=int, default=default, help=f"Cuántos {what}{shown}")
    parser.add_argument(
        "--numero", dest="max", type=int, default=argparse.SUPPRESS, help=argparse.SUPPRESS
    )


def emit_json(
    args: argparse.Namespace,
    payload: Any,
    results: dict[str, sources.Result] | None = None,
    *,
    lean: bool | frozenset[str] = False,
    ok: bool | None = None,
    extra: dict[str, Any] | None = None,
) -> None:
    """Print one JSON answer: the same envelope for every command, errors included.

    ``results`` are the sources the answer came from (their age and errors travel in
    ``meta``); commands that answer about a write pass ``ok`` instead.
    """

    if not plano.wants_meta(args):
        plano.printable(payload, args, lean)
        return
    meta = (
        sources.metadata(results, strict=bool(getattr(args, "fresco", False)))
        if results is not None
        else sources.write_metadata(
            ok=True if ok is None else ok,
            strict=bool(getattr(args, "fresco", False)),
            extra=extra,
        )
    )
    plano.printable(plano.envelope(plano.leaned(payload, args, lean), meta), args, False)


def emit_error(args: argparse.Namespace, message: str) -> None:
    """The same envelope for a failure: a program gets an answer, not an empty stdout."""

    meta = sources.write_metadata(ok=False, strict=bool(getattr(args, "fresco", False)))
    meta["error"] = plano.clean(message)
    plano.printable(plano.envelope(None, meta), args, False)


def plain_problems(results: dict[str, sources.Result]) -> list[str]:
    """What went wrong, one plain line each (for stderr in ``--plano``)."""

    lines = []
    if any(r.login_needed for r in results.values()):
        lines.append("! sesión caducada o sin entrar: ejecuta `campus entrar`")
    identity = sources.identity_note(results)
    if identity:
        lines.append(f"! {plano.clean(identity)}")
    for result in results.values():
        if result.error and not result.login_needed:
            lines.append(f"! {result.key.split('/')[0]}: {plano.clean(result.error)}")
        note = sources.truncation_note(result)
        if note:
            lines.append(f"! {result.key.split('/')[0]}: {plano.clean(note)}")
    return lines


def show(
    args: argparse.Namespace,
    keys: list[str],
    render: Render,
    crumbs: list[str],
    *,
    json_payload: Callable[[dict[str, sources.Result]], Any] | None = None,
    defer_slow: bool = False,
    plain: Plain | None = None,
    lean: bool | frozenset[str] = False,
) -> int:
    """Load ``keys`` (plus the profile, for the navbar), print the screen, return status.

    ``--json`` prints ``json_payload`` (lean when ``lean``, unless ``--completo``);
    ``--plano`` prints ``plain``'s lines, or, for a screen without a compact form, the
    normal one without colours or navbar.
    """

    started = time.perf_counter()
    as_json = bool(args.json)
    as_plain = plano.wanted(args) and not as_json
    wanted = [*keys, "perfil"] if not (as_json or as_plain) else list(keys)
    results = sources.load(wanted, force=args.fresco, defer_slow=defer_slow and not as_json)
    main = {key: results[key] for key in keys}
    if as_json:
        payload = (
            json_payload(main)
            if json_payload
            else (main[keys[0]].data if len(keys) == 1 else {k: r.data for k, r in main.items()})
        )
        emit_json(args, payload, main, lean=lean)
        return 0 if all(r.ok for r in main.values()) else 1
    if as_plain:
        if plain is None:
            from ..style import caps

            caps.reset(color=False)
        lines = (
            plain(main, args)
            if plain
            else [x for line in render(main, args) for x in line.split("\n") if x.strip()]
        )
        out([plano.UNTRUSTED, *lines])
        for problem in plain_problems(main):
            sys.stderr.write(problem + "\n")
        return 0 if any(r.ok or r.refreshing for r in main.values()) else 1
    user = (results.get("perfil").data or {}).get("fullname") if results.get("perfil") else None
    lines = [navbar(crumbs, user)]
    lines.extend(render(main, args))
    footer = status_line(main, started)
    if footer:
        lines.append("")
        lines.append(footer)
    out(lines)
    if not any(r.ok or r.refreshing for r in main.values()):
        return 1
    return 0


LAST_ERROR: str | None = None


def reset_error() -> None:
    """Forget the last failure (one run per process, and between tests)."""

    global LAST_ERROR
    LAST_ERROR = None


def fail(message: str) -> int:
    """Say what went wrong on stderr, and remember it for the ``--json`` answer."""

    global LAST_ERROR
    from ..style import RED, WHITE, paint

    LAST_ERROR = message
    sys.stderr.write(paint(" ! ", WHITE, RED, bold=True) + " " + message + "\n")
    return 1
