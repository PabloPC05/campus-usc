"""Read-only mode: what it removes from the real server, what it keeps and how it is asked for.

The mode is explicit: the frozen 100-tool inventory of the CLI keeps its full surface, and only
`--solo-lectura` / `MCP_USC_READ_ONLY` (stdio only) takes the writing tools out.
"""

from __future__ import annotations

import asyncio
import json
import subprocess
import sys

import pytest
from mcp.server.fastmcp import FastMCP
from mcp.types import ToolAnnotations

from mcp_usc import cli, server
from mcp_usc.read_only import apply_read_only

# Annotated WRITE in server.py, and it truly writes: creating a forum discussion posts to Moodle.
WRITE_TOOL = "create_forum_discussion"
# Its PREVIEW twin is annotated PREVIEW, which is a read: it must survive the mode.
PREVIEW_TOOL = "preview_create_forum_discussion"

# The probe runs in a throwaway interpreter because `apply_read_only` mutates the module-level
# server: this process must keep the full surface that the frozen-inventory tests expect.
_PROBE = """
import asyncio
import json
import sys

from mcp_usc import server
from mcp_usc.read_only import apply_read_only


def _annotations(tool):
    if tool.annotations is None:
        return None
    return tool.annotations.model_dump(exclude_none=True)


async def _call(name):
    try:
        await server.mcp.call_tool(name, {})
    except Exception as exc:
        return f"{type(exc).__module__}.{type(exc).__name__}"
    return None


async def main():
    before = [[tool.name, _annotations(tool)] for tool in await server.mcp.list_tools()]
    removed = await apply_read_only(server.mcp)
    after = [[tool.name, _annotations(tool)] for tool in await server.mcp.list_tools()]
    return {
        "before": before,
        "after": after,
        "removed": removed,
        "call_result": await _call(sys.argv[1]),
    }


print(json.dumps(asyncio.run(main())))
"""


@pytest.fixture(scope="module")
def report() -> dict[str, object]:
    completed = subprocess.run(
        [sys.executable, "-c", _PROBE, WRITE_TOOL],
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=300,
    )
    assert completed.returncode == 0, completed.stderr
    return json.loads(completed.stdout)


def _read_only_names(surface: list[list[object]]) -> list[str]:
    """The tool names whose own annotations say they only read."""

    return sorted(
        name
        for name, hints in surface
        if hints is not None
        and hints.get("readOnlyHint") is True
        and hints.get("destructiveHint") is not True
    )


def test_apply_read_only_keeps_exactly_the_tools_annotated_as_reads(report) -> None:
    before = report["before"]
    after = report["after"]

    # No hand-written count: what the full surface annotates as a read is what must remain, so
    # the numbers below follow the server itself and cannot drift from it.
    survivors = _read_only_names(before)
    assert sorted(name for name, _ in after) == survivors
    assert len(after) == len(survivors)
    assert len(after) < len(before)
    # The split is total: every tool of the frozen surface is either kept or reported as removed.
    assert sorted(name for name, _ in before) == sorted([*survivors, *report["removed"]])
    for name, hints in after:
        assert hints is not None, name
        assert hints["readOnlyHint"] is True, name
        assert hints.get("destructiveHint") is not True, name


def test_removed_names_are_the_writes_sorted(report) -> None:
    before = dict(report["before"])
    removed = report["removed"]

    expected = sorted(
        name
        for name, hints in before.items()
        if hints is None
        or hints.get("readOnlyHint") is not True
        or hints.get("destructiveHint") is True
    )
    assert removed == expected
    assert removed == sorted(removed)
    assert WRITE_TOOL in removed


def test_a_real_write_tool_is_gone_and_cannot_be_called(report) -> None:
    before = dict(report["before"])
    after = dict(report["after"])

    assert before[WRITE_TOOL]["readOnlyHint"] is False
    assert before[WRITE_TOOL]["destructiveHint"] is True
    assert WRITE_TOOL not in after
    # Calling it raises instead of reaching Moodle: the tool no longer exists on the server.
    assert report["call_result"] == "mcp.server.fastmcp.exceptions.ToolError"


def test_read_only_previews_stay_because_they_only_read(report) -> None:
    """A preview names a write but performs none, so the mode keeps all of them.

    They are recognised by their annotations (`readOnlyHint=True` with `idempotentHint=False`),
    never by their `preview_` prefix and never by a count: the surface decides, so this test
    breaks the day a preview starts reporting itself as a write.
    """

    before = dict(report["before"])
    after = dict(report["after"])

    previews = {
        name
        for name, hints in before.items()
        if hints is not None
        and hints.get("readOnlyHint") is True
        and hints.get("idempotentHint") is False
    }
    assert PREVIEW_TOOL in previews
    assert previews <= set(after)
    assert all(after[name]["readOnlyHint"] is True for name in previews)


def test_tools_without_annotations_or_destructive_reads_are_treated_as_writes() -> None:
    """Fail closed: an annotation that cannot be read as a read means the tool goes."""

    fake = FastMCP("prueba sin anotaciones")
    fake.add_tool(unannotated_tool)
    fake.add_tool(
        destructive_read_tool,
        annotations=ToolAnnotations(readOnlyHint=True, destructiveHint=True),
    )
    fake.add_tool(
        plain_read_tool,
        annotations=ToolAnnotations(readOnlyHint=True, destructiveHint=False),
    )

    removed = asyncio.run(apply_read_only(fake))

    assert removed == ["destructive_read_tool", "unannotated_tool"]
    assert [tool.name for tool in asyncio.run(fake.list_tools())] == ["plain_read_tool"]


async def unannotated_tool() -> dict[str, str]:
    return {"estado": "sin anotaciones"}


async def destructive_read_tool() -> dict[str, str]:
    return {"estado": "se dice lectura pero borra"}


async def plain_read_tool() -> dict[str, str]:
    return {"estado": "lectura"}


def _fake_server() -> FastMCP:
    """A two-tool stand-in: the CLI wiring is what is being tested, not the 100 real tools."""

    fake = FastMCP("prueba del CLI")
    fake.add_tool(
        plain_read_tool, annotations=ToolAnnotations(readOnlyHint=True, destructiveHint=False)
    )
    fake.add_tool(
        destructive_read_tool, annotations=ToolAnnotations(readOnlyHint=False, destructiveHint=True)
    )
    return fake


def test_parser_accepts_the_read_only_flag_and_defaults_to_off() -> None:
    assert cli._parser().parse_args(["serve", "--solo-lectura"]).solo_lectura is True
    assert cli._parser().parse_args(["serve"]).solo_lectura is False


def test_stdio_read_only_flag_removes_writes_and_warns_once_on_stderr(monkeypatch, capsys) -> None:
    fake = _fake_server()
    served: list[bool] = []
    monkeypatch.delenv("MCP_USC_READ_ONLY", raising=False)
    monkeypatch.setattr(server, "mcp", fake)
    monkeypatch.setattr(server, "run", lambda: served.append(True))
    monkeypatch.setattr(sys, "argv", ["mcp-usc", "serve", "--solo-lectura"])

    cli.main()

    captured = capsys.readouterr()
    assert served == [True]
    assert captured.out == ""
    assert captured.err == "Servidor en solo lectura: 1 herramientas retiradas.\n"
    assert [tool.name for tool in asyncio.run(fake.list_tools())] == ["plain_read_tool"]


def test_the_environment_variable_asks_for_the_same_mode(monkeypatch, capsys) -> None:
    fake = _fake_server()
    served: list[bool] = []
    monkeypatch.setenv("MCP_USC_READ_ONLY", "1")
    monkeypatch.setattr(server, "mcp", fake)
    monkeypatch.setattr(server, "run", lambda: served.append(True))
    monkeypatch.setattr(sys, "argv", ["mcp-usc", "serve"])

    cli.main()

    captured = capsys.readouterr()
    assert served == [True]
    assert captured.err == "Servidor en solo lectura: 1 herramientas retiradas.\n"
    assert [tool.name for tool in asyncio.run(fake.list_tools())] == ["plain_read_tool"]


def test_without_the_flag_the_stdio_surface_is_untouched(monkeypatch, capsys) -> None:
    fake = _fake_server()
    served: list[bool] = []
    monkeypatch.delenv("MCP_USC_READ_ONLY", raising=False)
    monkeypatch.setattr(server, "mcp", fake)
    monkeypatch.setattr(server, "run", lambda: served.append(True))
    monkeypatch.setattr(sys, "argv", ["mcp-usc", "serve"])

    cli.main()

    captured = capsys.readouterr()
    assert served == [True]
    assert captured.out == ""
    assert captured.err == ""
    assert len(asyncio.run(fake.list_tools())) == 2


def test_serve_refuses_read_only_over_http(monkeypatch, capsys) -> None:
    monkeypatch.delenv("MCP_USC_READ_ONLY", raising=False)
    monkeypatch.setattr(sys, "argv", ["mcp-usc", "serve", "--transport", "http", "--solo-lectura"])

    with pytest.raises(SystemExit) as exit_info:
        cli.main()

    assert exit_info.value.code != 0
    captured = capsys.readouterr()
    assert captured.out == ""
    assert "MCP_USC_ALLOW_WRITES" in captured.err


def test_serve_refuses_the_environment_variable_over_http(monkeypatch, capsys) -> None:
    monkeypatch.setenv("MCP_USC_READ_ONLY", "true")
    monkeypatch.setattr(sys, "argv", ["mcp-usc", "serve", "--transport", "http"])

    with pytest.raises(SystemExit) as exit_info:
        cli.main()

    assert exit_info.value.code != 0
    assert "MCP_USC_ALLOW_WRITES" in capsys.readouterr().err
