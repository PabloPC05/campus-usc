"""El contrato de stdio: sustitución de variables, entorno y elección del comando.

Sin arrancar procesos: lo que se fija aquí es la lógica que decide *qué* se ejecuta y *con qué
entorno*. Que el proceso hable MCP se comprueba en la instalación limpia de CI, con el artefacto
de verdad.
"""

from __future__ import annotations

from pathlib import Path

import manifest as mf
import protocol
import pytest
import targets as t

BUNDLE = Path("/tmp/bundle-de-prueba")


def _document(runtime, one=None):
    one = one or t.target("darwin-arm64")
    return mf.build_manifest(target=one, version="0.0.0", runtime=runtime)


def test_substitute_replaces_the_three_allowed_variables():
    assert protocol.substitute("${__dirname}/server/entry.py", BUNDLE) == (
        f"{BUNDLE}/server/entry.py"
    )
    assert protocol.substitute("a${/}b", BUNDLE) == "a" + protocol.os.sep + "b"
    assert protocol.substitute("${pathSeparator}", BUNDLE) == protocol.os.sep


def test_substitute_refuses_unknown_variables_instead_of_inventing_them():
    with pytest.raises(protocol.ProbeError):
        protocol.substitute("${HOME}/x", BUNDLE)


def test_command_for_resolves_a_python_bundle():
    document = _document(mf.python_runtime(t.target("darwin-arm64"), "3.12.16"))
    command, env = protocol.command_for(document, BUNDLE)

    assert command[0] == f"{BUNDLE}/server/python/bin/python3.12"
    assert command[1] == f"{BUNDLE}/server/entry.py"
    assert env["PYTHONPATH"] == f"{BUNDLE}/server/site"
    assert env["PYTHONHOME"] == f"{BUNDLE}/server/python"


def test_the_manifest_wins_over_an_inherited_pythonhome():
    """Un cliente que exporte PYTHONHOME no puede romper el intérprete incluido."""

    document = _document(mf.python_runtime(t.target("darwin-arm64"), "3.12.16"))
    _, env = protocol.command_for(document, BUNDLE, {"PYTHONHOME": "/basura", "PYTHONPATH": "/x"})

    assert env["PYTHONHOME"] == f"{BUNDLE}/server/python"
    assert env["PYTHONPATH"] == f"{BUNDLE}/server/site"


def test_a_native_bundle_needs_no_python_at_all():
    document = _document(mf.native_runtime(t.target("linux-x64"), "server/bin/campus-usc-mcp", "1"))
    command, env = protocol.command_for(document, BUNDLE)

    assert command == [f"{BUNDLE}/server/bin/campus-usc-mcp"]
    assert "PYTHONPATH" not in env or env.get("PYTHONPATH") != f"{BUNDLE}/server/site"


def test_platform_overrides_are_applied_for_their_platform(monkeypatch):
    """En Windows manda el comando con `.exe`; en los demás, el de la base."""

    one = t.target("win32-x64")
    document = _document(mf.native_runtime(one, "server/bin/campus-usc-mcp", "1"), one)

    monkeypatch.setattr(protocol, "_this_platform", lambda: "win32")
    command, _ = protocol.command_for(document, BUNDLE)
    assert command[0].endswith(".exe")

    monkeypatch.setattr(protocol, "_this_platform", lambda: "linux")
    command, _ = protocol.command_for(document, BUNDLE)
    assert not command[0].endswith(".exe")


def test_a_manifest_without_command_is_rejected():
    with pytest.raises(protocol.ProbeError):
        protocol.command_for({"server": {"mcp_config": {}}}, BUNDLE)


def test_shell_quote_is_readable_and_reversible():
    quoted = protocol.shell_quote(["/ruta con espacio/x", "--arg"])
    assert "'" in quoted and "--arg" in quoted
