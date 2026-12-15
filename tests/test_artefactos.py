"""The manifest of a published version, and the folder where its verified files live.

This is the contract `campus upgrade` and `campus modulos` read: which files are a version, what
their hashes are, and the command that installs *that* version with the extras asked for. No
network and no `uv` here: what the bytes say.
"""

from __future__ import annotations

import json
import pathlib
from pathlib import Path

import pytest

from campus_usc import artefactos

VERSION = "0.11.0"


def _manifiesto(**changes) -> dict:
    ficheros = {
        f"{nombre.replace('-', '_')}-{VERSION}-py3-none-any.whl": "a" * 64
        for nombre in ("campus-usc", "campus-usc-core", "mcp-usc", "campus-usc-horarios")
    }
    ficheros["constraints.txt"] = "b" * 64
    base = {
        "esquema": 1,
        "version": VERSION,
        "ref": f"v{VERSION}",
        "commit": "0" * 40,
        "python": ">=3.11",
        "paquetes": {
            nombre: {
                "wheel": f"{nombre.replace('-', '_')}-{VERSION}-py3-none-any.whl",
                "sdist": f"{nombre}-{VERSION}.tar.gz",
                "extras": [],
            }
            for nombre in ("campus-usc", "campus-usc-core", "mcp-usc", "campus-usc-horarios")
        },
        "ficheros": ficheros,
    }
    base.update(changes)
    return base


def test_a_good_manifest_is_read():
    manifiesto = artefactos.leer(json.dumps(_manifiesto()).encode("utf-8"))
    assert artefactos.version(manifiesto) == VERSION
    assert (
        artefactos.wheel(manifiesto, "campus-usc-core")
        == f"campus_usc_core-{VERSION}-py3-none-any.whl"
    )
    assert artefactos.sha256(manifiesto, "constraints.txt") == "b" * 64


@pytest.mark.parametrize(
    "changes",
    [
        {"esquema": 2},
        {"version": "once"},
        {"ficheros": {}},
        {"ficheros": {"x.whl": "no-es-un-sha"}},
        {"paquetes": {}},
    ],
)
def test_a_manifest_that_cannot_be_trusted_is_refused(changes):
    with pytest.raises(ValueError):
        artefactos.leer(json.dumps(_manifiesto(**changes)))


def test_the_requirement_is_the_exact_version():
    assert artefactos.requisito(VERSION) == f"campus-usc=={VERSION}"
    assert (
        artefactos.requisito(VERSION, ["navegador", "horarios"])
        == f"campus-usc[horarios,navegador]=={VERSION}"
    )


def test_the_command_pins_the_version_the_constraints_and_the_folder():
    carpeta = Path("/artefactos")
    argumentos = artefactos.argv("uv", VERSION, ["horarios"], carpeta_=carpeta)
    assert argumentos[:4] == ["uv", "tool", "install", "--reinstall"]
    assert "--no-config" in argumentos  # a uv.toml in the way cannot add indexes
    assert "--constraint" in argumentos
    assert str(carpeta / "constraints.txt") in argumentos  # the separator is the platform's
    assert "--find-links" in argumentos
    assert str(carpeta) in argumentos
    assert argumentos[-1] == f"campus-usc[horarios]=={VERSION}"


def test_tampered_bytes_are_refused():
    artefactos.comprobar(
        b"los bytes de verdad", artefactos.hashlib.sha256(b"los bytes de verdad").hexdigest()
    )
    with pytest.raises(ValueError):
        artefactos.comprobar(b"otros bytes", "a" * 64)


def test_the_folder_is_under_the_data_directory(monkeypatch, tmp_path):
    monkeypatch.setenv("CAMPUS_ARTEFACTOS", str(tmp_path))
    assert artefactos.carpeta(VERSION) == tmp_path / "artefactos" / VERSION
    monkeypatch.delenv("CAMPUS_ARTEFACTOS")
    assert artefactos.carpeta(VERSION).parent.name == "artefactos"


def test_a_bare_environment_without_a_home_directory_is_not_an_error(monkeypatch):
    """En Windows, `Path.home()` lanza RuntimeError si falta USERPROFILE: importar no puede caer.

    Lo pisa el intérprete que arranca el autocompletado con un entorno mínimo (PATH y la caché),
    y ahí `campus_usc.auth` pide esta carpeta al construir su mensaje.
    """

    def sin_casa() -> Path:
        raise RuntimeError("Could not determine home directory.")

    monkeypatch.delenv("CAMPUS_ARTEFACTOS", raising=False)
    monkeypatch.setattr(pathlib.Path, "home", sin_casa, raising=False)
    carpeta = artefactos.base()
    assert carpeta.name == "campus-usc" and carpeta.is_absolute()


def test_a_piece_that_is_not_in_the_manifest_is_an_error():
    with pytest.raises(ValueError):
        artefactos.wheel(_manifiesto(paquetes={}), "campus-usc")


def test_the_line_is_copy_pasteable():
    linea = artefactos.linea(["uv", "tool", "install", "--find-links", "/ruta con espacios"])
    assert '"/ruta con espacios"' in linea
    assert linea.startswith("uv tool install")
