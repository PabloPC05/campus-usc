"""Entry point of the local onboarding: ``python -m campus_usc_core.onboarding``.

The same executable is what the two desktop packagings launch — the Claude Desktop bundle
and the ChatGPT Desktop bundle — so both run this one window and this one login ladder. How
they launch it, what they may set and what they must not, is
``docs/ONBOARDING-ESCRITORIO.md``; this file only has to be honest about it.

What the launcher does **not** do:

* it never runs as a side effect of ``tools/list``, a resource read or an MCP prompt;
* it never opens a browser while building the screen: the browser appears when the person
  presses «Entrar», inside :func:`campus_usc_core.auth_flow.log_in`;
* it never asks for a password, never reads the personal browser's cookies unless the person
  ticks that option, and never writes the session anywhere but the OS keychain.

``--check`` is for packaging: it answers what this machine can do, with no window, no network
and no secret, so an installer can fail with a sentence instead of a traceback.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import sys
from typing import Any

from .. import __version__
from .controller import KEYRING_ENV, Onboarding, keyring_required
from .window import display_available as tk_display_available
from .window import run as run_tk

LAUNCHER = "campus-usc-acceso/1"
STRICT_KEYRING = "required"
EXIT_OK = 0
EXIT_CLOSED_DURING_ATTEMPT = 2
EXIT_NO_WINDOW = 3
_NO_WINDOW = (
    "Esta instalación necesita una ventana para entrar en el Campus y aquí no hay ninguna "
    "disponible. Abre la aplicación desde el escritorio de tu ordenador (no por SSH), o pide "
    "a quien la instaló que compruebe el soporte gráfico de Python (Tk)."
)


def _qt_available() -> bool:
    """Whether the preferred window can be used here (Qt installed, not the fallback)."""

    return importlib.util.find_spec("PySide6") is not None


def display_available() -> bool:
    """Whether this machine can show the onboarding window at all, with either shell."""

    if _qt_available():
        from . import qt_window

        return qt_window.display_available()
    return tk_display_available()


def check_report() -> dict[str, Any]:
    """What this computer can do, without opening anything and without a secret."""

    from .. import auth_flow
    from ..settings import Settings

    try:
        capabilities = auth_flow.capabilities(Settings.from_env())
    except Exception:  # noqa: BLE001 - a broken environment is reported, not raised
        capabilities = {"error": "no se pudo leer la configuración de este equipo"}
    return {
        "launcher": LAUNCHER,
        "window": "qt" if _qt_available() else "tk",
        "version": __version__,
        "display": display_available(),
        "keyring": STRICT_KEYRING if keyring_required() else "auto",
        "writes_enabled": False,
        "capabilities": capabilities,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="campus-usc-acceso",
        description=(
            "Ventana local para entrar en el Campus Virtual de la USC. Ningún asistente la "
            "abre por su cuenta: se ejecuta cuando la persona la pide."
        ),
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Responde en JSON qué puede hacer este equipo; no abre ventana ni usa la red",
    )
    parser.add_argument(
        "--minutes",
        type=int,
        default=15,
        help="Minutos para terminar el acceso en la ventana oficial (1-120)",
    )
    args = parser.parse_args(argv)

    if args.check:
        print(json.dumps(check_report(), ensure_ascii=False, sort_keys=True))
        return EXIT_OK

    # The desktop distribution never falls back to a plaintext file: if the keychain is not
    # there, the person is told and nothing is stored. An explicit environment value wins,
    # because that is a decision somebody wrote down, not a silent fallback.
    os.environ.setdefault(KEYRING_ENV, STRICT_KEYRING)

    if _qt_available():
        from . import qt_window

        if not qt_window.display_available():
            print(_NO_WINDOW, file=sys.stderr)
            return EXIT_NO_WINDOW
        try:
            return qt_window.main(["--minutes", str(args.minutes)])
        except KeyboardInterrupt:
            return EXIT_CLOSED_DURING_ATTEMPT

    # The fallback: no Qt installed. It says the same with Tk and worse accessibility, which is
    # why the packaging installs Qt; a machine without it still gets a window.
    if not tk_display_available():
        print(_NO_WINDOW, file=sys.stderr)
        return EXIT_NO_WINDOW

    try:
        onboarding = Onboarding(minutes=args.minutes)
        return run_tk(onboarding)
    except KeyboardInterrupt:
        return EXIT_CLOSED_DURING_ATTEMPT
    except Exception as error:  # noqa: BLE001 - a launcher reports, it does not crash
        print(f"No se pudo abrir la ventana de acceso: {type(error).__name__}.", file=sys.stderr)
        return EXIT_NO_WINDOW


if __name__ == "__main__":  # pragma: no cover - exercised through main()
    raise SystemExit(main())
