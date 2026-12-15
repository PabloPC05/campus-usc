"""Las preferencias del CLI (``campus.json``): privadas y escritas de una vez."""

from __future__ import annotations

import contextlib
import json
import os

from campus_usc import config


def test_a_preference_is_private_and_survives_a_broken_write(tmp_path, monkeypatch) -> None:
    monkeypatch.setenv("MCP_USC_CLI_CONFIG", str(tmp_path / "mcp-usc" / "campus.json"))

    config.set_value("grupos", {"Redes": "G1"})
    assert config.get("grupos") == {"Redes": "G1"}

    path = config.config_path()
    if os.name == "posix":  # en Windows no hay bits que mirar: decide la ACL
        assert path.stat().st_mode & 0o777 == 0o600
    assert json.loads(path.read_text(encoding="utf-8")) == {"grupos": {"Redes": "G1"}}

    # Un fallo a mitad no puede dejar el fichero anterior truncado.
    monkeypatch.setattr(os, "replace", lambda *a, **k: (_ for _ in ()).throw(OSError("no")))
    with contextlib.suppress(OSError):
        config.set_value("grupos", {"Redes": "G2"})
    assert json.loads(path.read_text(encoding="utf-8")) == {"grupos": {"Redes": "G1"}}
