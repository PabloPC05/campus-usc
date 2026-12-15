"""Read-only mode: serve the local MCP server without the tools that can write.

The desktop packaging starts with academic writes off, but the CLI inventory is frozen at 100
tools and the HTTP path has its own gate, so nothing leaves the surface unless the caller asks
for this mode explicitly.
"""

from __future__ import annotations

from mcp.server.fastmcp import FastMCP
from mcp.types import Tool


def _may_write(tool: Tool) -> bool:
    """Fail closed: annotations we cannot read as read-only mean the tool writes."""

    annotations = tool.annotations
    if annotations is None or annotations.readOnlyHint is not True:
        return True
    return annotations.destructiveHint is True


async def apply_read_only(server: FastMCP) -> list[str]:
    """Remove every tool that may write and return the removed names, sorted.

    `readOnlyHint=False` without `destructiveHint` is removed as well: it is a stateful read
    that changes something on the Campus side. Previews are reads (`readOnlyHint=True`) and
    stay, which is the point of the mode: the student can still see what a write would do.
    """

    removed = sorted(tool.name for tool in await server.list_tools() if _may_write(tool))
    for name in removed:
        server.remove_tool(name)
    return removed
