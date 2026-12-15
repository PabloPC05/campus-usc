"""The public deployment: a tool surface that needs no session because it needs nobody.

These tests pin the allowlist that makes a hosted, credential-free MCP possible. They fail
if a tool is renamed, if somebody widens the list to a tool that reads the student's own
campus, or if a write ever slips into the public server.
"""

from __future__ import annotations

import pytest
from starlette.testclient import TestClient

from mcp_usc.public_deployment import PUBLIC_TOOLS, build_public_server, public_tool_names
from mcp_usc.server import READ_ONLY
from mcp_usc.server import mcp as local_mcp

# The tools this project would never serve from a shared host: they read one person's campus.
_PRIVATE_TOOLS = (
    "get_my_grades",
    "get_my_profile",
    "list_pending_work",
    "list_courses",
    "read_course_resource",
    "get_my_subjects_timetable",
    "get_my_class_timetable",
    "list_notifications",
    "list_conversations",
)


def _local_tools() -> dict[str, object]:
    return {tool.name: tool for tool in local_mcp._tool_manager.list_tools()}  # noqa: SLF001


def test_every_public_tool_exists_and_is_a_pure_read() -> None:
    local = _local_tools()
    for name in PUBLIC_TOOLS:
        assert name in local, f"{name} ya no existe: renómbralo también aquí"
        assert local[name].annotations == READ_ONLY, f"{name} dejó de ser de solo lectura"


def test_the_allowlist_has_no_duplicates() -> None:
    assert len(set(PUBLIC_TOOLS)) == len(PUBLIC_TOOLS)
    assert public_tool_names() == PUBLIC_TOOLS


@pytest.mark.parametrize("name", _PRIVATE_TOOLS)
def test_a_private_tool_is_never_in_the_public_surface(name: str) -> None:
    assert name in _local_tools(), "la prueba vigila un nombre que ya no existe"
    assert name not in PUBLIC_TOOLS


def test_the_public_server_lists_exactly_the_allowlist() -> None:
    server = build_public_server()
    names = {tool.name for tool in server._tool_manager.list_tools()}  # noqa: SLF001
    assert names == set(PUBLIC_TOOLS)


def test_the_public_server_keeps_the_static_instructions_and_says_it_is_read_only() -> None:
    server = build_public_server()
    assert server.name == local_mcp.name
    assert server.instructions.startswith(local_mcp.instructions)
    assert "solo lectura" in server.instructions


def test_the_local_stdio_server_is_untouched() -> None:
    """Building the public server must not remove tools from the one students run at home."""

    build_public_server()
    local_names = {tool.name for tool in local_mcp._tool_manager.list_tools()}  # noqa: SLF001
    assert set(_PRIVATE_TOOLS) <= local_names
    assert "submit_assignment" in local_names


def test_the_public_surface_is_the_same_over_http_as_in_the_allowlist() -> None:
    app = build_public_server().streamable_http_app()
    with TestClient(app) as client:
        listing = client.post(
            "/mcp",
            headers={
                "accept": "application/json, text/event-stream",
                "content-type": "application/json",
            },
            json={"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
        )

    assert listing.status_code == 200
    listed = {tool["name"] for tool in listing.json()["result"]["tools"]}
    assert listed == set(PUBLIC_TOOLS)
