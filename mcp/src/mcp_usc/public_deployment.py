"""The only surface that can be served on the internet without holding anybody's session.

A public deployment answers questions about what the USC publishes for everyone — exam
calendars, degree catalogues, timetables — from ``usc.gal`` alone. It never touches
``cv.usc.es``, so it needs no Moodle cookie, no login window and no per-student state: that
is what makes it compatible with a custom connector on a phone (Claude Free allows one) and
with the 0–5 EUR budget of the roadmap.

The allowlist is explicit and short on purpose. A tool that reads the student's own campus
(``get_my_grades``, ``read_course_resource``, anything ``preview_*``) is *not* here: on a
shared host there is no student whose session it could use, and quietly falling back to a
server-side session is exactly what this project must never do.

Nothing in the CLI or in ``mcp-usc serve`` imports this module yet: publishing a URL is a
decision, not a side effect. See ``MCP_REMOTO.md``.
"""

from __future__ import annotations

from mcp.server.fastmcp import FastMCP

from .http_app import build_http_server

# Every one of these reads only usc.gal (public web) and keeps its source URL in the answer.
PUBLIC_TOOLS: tuple[str, ...] = (
    "list_exam_sources",
    "search_exam_dates",
    "list_official_exam_degrees",
    "list_official_exam_subjects",
    "get_official_exam_dates",
    "list_usc_degrees",
    "list_degree_timetables",
    "get_degree_class_timetable",
    "locate_usc_subject_codes",
)


def public_tool_names() -> tuple[str, ...]:
    return PUBLIC_TOOLS


def build_public_server() -> FastMCP:
    """A read-only server whose tool list is exactly :data:`PUBLIC_TOOLS`."""

    server = build_http_server(allow_writes=False)
    tools = server._tool_manager._tools  # noqa: SLF001
    for name in [name for name in tools if name not in PUBLIC_TOOLS]:
        del tools[name]
    return server


__all__ = ["PUBLIC_TOOLS", "build_public_server", "public_tool_names"]
