"""The local graphical onboarding: one window for every desktop packaging.

``auth_flow`` decides the order of the login attempts; this package decides what a person
sees and which button they can press. It is shared by the Claude Desktop bundle and the
ChatGPT Desktop bundle on purpose: two different login screens would be two different sets of
words for the same official flow, and one of them would end up out of date.

* :mod:`.presenter` — what the screen says, with no widgets and no I/O.
* :mod:`.controller` — what a button does, with no widgets and no I/O.
* :mod:`.window` — the Tk window that draws the two above (standard library only).
* :mod:`.__main__` — the launcher the packagings call, with its exit codes.

Run it with ``campus-usc-acceso`` (or ``python -m campus_usc_core.onboarding``). Nothing here
opens a browser or reads a credential until the person presses a button.
"""

from __future__ import annotations

from .controller import Onboarding, keyring_required
from .presenter import event_text, failure, result_summary, screen, writes_state
from .window import display_available, run

__all__ = [
    "Onboarding",
    "display_available",
    "event_text",
    "failure",
    "keyring_required",
    "result_summary",
    "run",
    "screen",
    "writes_state",
]
