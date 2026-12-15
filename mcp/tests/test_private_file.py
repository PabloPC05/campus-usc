"""Un fichero privado: 0600, carpeta 0700 y sin dejar nada a medias.

Es la regla que comparten el perfil académico (``campus.json`` del servidor) y las preferencias
del CLI. La prueba del corte a mitad es la que importa: si el proceso muere mientras escribe, el
fichero anterior tiene que seguir siendo el bueno, no un JSON truncado.
"""

from __future__ import annotations

import json
import os

import pytest
from campus_usc_core.private_file import write_private


def test_a_private_file_is_readable_only_by_its_owner(tmp_path) -> None:
    path = tmp_path / "perfil" / "campus.json"

    write_private(path, json.dumps({"degree_url": "https://cv.usc.es/x"}))

    assert json.loads(path.read_text(encoding="utf-8"))["degree_url"] == "https://cv.usc.es/x"
    if os.name == "posix":
        assert path.stat().st_mode & 0o777 == 0o600
        assert path.parent.stat().st_mode & 0o777 == 0o700


def test_a_write_that_fails_leaves_the_previous_file_and_no_debris(tmp_path, monkeypatch) -> None:
    path = tmp_path / "campus.json"
    write_private(path, json.dumps({"v": 1}))

    def _explode(*_: object, **__: object) -> None:
        raise OSError("el disco dijo que no")

    monkeypatch.setattr(os, "replace", _explode)
    with pytest.raises(OSError):
        write_private(path, json.dumps({"v": 2}))

    assert json.loads(path.read_text(encoding="utf-8")) == {"v": 1}
    assert sorted(item.name for item in tmp_path.iterdir()) == ["campus.json"]
