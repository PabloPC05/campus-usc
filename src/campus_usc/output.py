"""Whether this run has already written something to stdout.

A command that answered with JSON must not have a second JSON document printed after it,
and one that failed before printing anything should still answer a program that asked for
JSON (see ``views.emit_json``). One flag, set where the writing happens, is enough.
"""

from __future__ import annotations

_written = False


def mark() -> None:
    """Remember that stdout already carries this run's answer."""

    global _written
    _written = True


def written() -> bool:
    """Whether anything was written to stdout already."""

    return _written


def reset() -> None:
    """Forget it (tests, one run per process)."""

    global _written
    _written = False


__all__ = ["mark", "reset", "written"]
