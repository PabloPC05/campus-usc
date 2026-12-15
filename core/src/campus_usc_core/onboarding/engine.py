"""The JSON line protocol a native shell speaks, with the logic on this side.

A native window (AppKit on macOS, WinUI on Windows) should not reimplement the login ladder,
the wording or the state machine: this module is the only door it needs. It is deliberately
small and boring — one JSON object per line, no framing, no version negotiation beyond
:data:`PROTOCOL` — because every line it writes is another thing a shell can get wrong.

Commands (one JSON object per input line, or ``--once`` with the command on the command line)::

    {"command": "state"}                       -> the current screen state
    {"command": "check_session"}               -> one request, only if a session is stored
    {"command": "log_in", "safari": false}     -> the official ladder, blocking
    {"command": "reconnect"}                   -> the remembered account, with no window
    {"command": "log_out", "remote": true}     -> close it here and on the Campus
    {"command": "install_browser"}             -> the explicit ~160 MB download
    {"command": "cancel"}                      -> stop the attempt in progress
    {"command": "quit"}                        -> leave (cancelling anything in flight)

Output lines (exactly one terminal ``state`` per command, plus ``status`` lines while it runs)::

    {"type": "status", "text": "…"}
    {"type": "state", "state": {…}}
    {"type": "error", "code": "unknown_command", "message": "…"}

SIGINT means «cancelar», not «matar»: the handler sets the same flag the ladder checks between
steps, so nothing is stored and the isolated login browser is left to close on its own. A shell
that closes the pipe gets a clean exit; a shell that dies leaves no process behind, because
there is no daemon here: one process, one command, one answer.
"""

from __future__ import annotations

import argparse
import contextlib
import json
import signal
import sys
import threading
from collections.abc import Iterable
from typing import Any, TextIO

from .controller import Onboarding

PROTOCOL = 1


def _write(stream: TextIO, payload: dict[str, Any], lock: threading.Lock) -> None:
    line = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
    with lock:
        stream.write(line + "\n")
        stream.flush()


def _state_line(state: dict[str, Any]) -> dict[str, Any]:
    return {"type": "state", "protocol": PROTOCOL, "state": state}


def handle(onboarding: Onboarding, document: Any) -> list[dict[str, Any]]:
    """Run one command and return the lines it produces (pure: no streams, no threads)."""

    if not isinstance(document, dict):
        return [{"type": "error", "code": "not_an_object", "message": "se esperaba un objeto"}]
    name = str(document.get("command") or "")
    known = {
        "state",
        "check_session",
        "log_in",
        "reconnect",
        "log_out",
        "install_browser",
        "cancel",
        "quit",
    }
    if name not in known:
        return [
            {
                "type": "error",
                "code": "unknown_command",
                "message": f"orden desconocida: {name or '(vacía)'}",
            }
        ]
    if name == "quit":
        return []
    try:
        state = onboarding.command(
            name,
            safari=document.get("safari"),
            remote=document.get("remote", True),
        )
    except ValueError as exc:
        return [{"type": "error", "code": "invalid_command", "message": str(exc)}]
    return [_state_line(state)]


def serve(
    onboarding: Onboarding,
    *,
    lines: Iterable[str],
    out: TextIO = sys.stdout,
    cancel_on_sigint: bool = True,
) -> int:
    """Read commands until ``quit``/EOF, writing ``status`` and one ``state`` per command."""

    lock = threading.Lock()
    onboarding.set_status_sink(lambda text: _write(out, {"type": "status", "text": text}, lock))
    if cancel_on_sigint:
        previous = signal.getsignal(signal.SIGINT)
        signal.signal(signal.SIGINT, lambda *_: onboarding.cancel())

        # The shell may also close the pipe instead of asking to quit.
        with contextlib.suppress(AttributeError, ValueError):
            signal.signal(signal.SIGTERM, lambda *_: onboarding.cancel())
    else:
        previous = None
    job: threading.Thread | None = None
    try:
        for line in lines:
            line = line.strip()
            if not line:
                continue
            try:
                document = json.loads(line)
            except ValueError:
                _write(
                    out,
                    {"type": "error", "code": "invalid_json", "message": "no es JSON"},
                    lock,
                )
                continue
            command = document.get("command") if isinstance(document, dict) else ""
            if command == "quit":
                break
            if command == "cancel":
                # No state line of its own: the attempt in flight answers with its final
                # state, which is the only true thing to say about a cancelled login.
                onboarding.cancel()
                continue
            if job is not None and job.is_alive():
                _write(
                    out,
                    {
                        "type": "error",
                        "code": "busy",
                        "message": "hay una orden en marcha; espera o manda cancel",
                    },
                    lock,
                )
                continue
            job = threading.Thread(
                target=_run_command, args=(onboarding, document, out, lock), daemon=True
            )
            job.start()
        onboarding.cancel()  # EOF: do not leave an attempt running
        if job is not None:
            job.join(timeout=10)  # the ladder is cooperative: it stops between steps
        return 0
    finally:
        if previous is not None:
            with contextlib.suppress(ValueError, TypeError):
                signal.signal(signal.SIGINT, previous)


def _run_command(onboarding: Onboarding, document: Any, out: TextIO, lock: threading.Lock) -> None:
    # A blocking command (log_in, install_browser) runs in a thread so that ``cancel`` and
    # ``quit`` keep being read while it waits for a person in the official window.
    for payload in handle(onboarding, document):
        _write(out, payload, lock)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="campus-usc-motor",
        description="Motor JSON del acceso local: una orden por línea, una respuesta por orden.",
    )
    parser.add_argument(
        "--once",
        metavar="ORDEN",
        help="Ejecuta una sola orden, escribe su respuesta y termina (state, log_in, …)",
    )
    args = parser.parse_args(argv)
    onboarding = Onboarding()
    if args.once:
        document: dict[str, Any] = {"command": args.once}
        if args.once == "log_in":
            document["safari"] = False
        lock = threading.Lock()
        onboarding.set_status_sink(
            lambda text: _write(sys.stdout, {"type": "status", "text": text}, lock)
        )
        # SIGINT from the shell is «cancelar», the same flag the ladder checks between steps.
        for name in (signal.SIGINT, signal.SIGTERM):
            with contextlib.suppress(AttributeError, ValueError, OSError):
                signal.signal(name, lambda *_: onboarding.cancel())
        for payload in handle(onboarding, document):
            _write(sys.stdout, payload, lock)
        return 0
    return serve(onboarding, lines=sys.stdin)


if __name__ == "__main__":  # pragma: no cover - exercised through main()
    raise SystemExit(main())
