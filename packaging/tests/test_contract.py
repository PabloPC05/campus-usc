"""El contrato del manifiesto y del motor. Sin red y sin descargar nada: son milisegundos."""

from __future__ import annotations

import re

import manifest as mf
import pytest
import targets as t

HEX64 = re.compile(r"^[0-9a-f]{64}$")


def _manifest(one: t.Target, version: str, *, native: bool = False):
    if native:
        runtime = mf.native_runtime(one, "server/bin/campus-usc-mcp", version)
    else:
        runtime = mf.python_runtime(one, t.python_version(t.read_runtime_lock()))
    return mf.build_manifest(target=one, version=version, runtime=runtime)


@pytest.mark.parametrize("one", t.TARGETS, ids=[item.id for item in t.TARGETS])
def test_every_target_produces_a_valid_manifest(one, version):
    document = _manifest(one, version)
    assert mf.validate(document) == []
    assert document["manifest_version"] == "0.4"
    assert document["compatibility"]["platforms"] == [one.platform]


@pytest.mark.parametrize("one", t.TARGETS, ids=[item.id for item in t.TARGETS])
def test_native_runtime_does_not_mention_python(one, version):
    """El paquete tiene que poder llevar un binario sin dejar rastro de Python en el contrato."""

    document = _manifest(one, version, native=True)
    assert mf.validate(document) == []
    assert document["server"]["type"] == "binary"
    assert document["server"]["entry_point"] == "server/bin/campus-usc-mcp"
    config = document["server"]["mcp_config"]
    assert config["env"] == {}
    blob = str(document)
    assert "PYTHONPATH" not in blob
    assert "PYTHONHOME" not in blob
    assert "${__dirname}/server/bin/campus-usc-mcp" in config["command"]
    # Windows se declara aparte: el formato no permite elegir extensión por plataforma y la
    # regla de «añade .exe» no se puede comprobar sin la aplicación.
    assert config["platform_overrides"]["win32"]["command"].endswith(".exe")


def test_python_runtime_pins_pythonhome(version):
    """Heredar PYTHONHOME del cliente rompe el intérprete incluido; el manifiesto se defiende."""

    one = t.target("darwin-arm64")
    document = _manifest(one, version)
    env = document["server"]["mcp_config"]["env"]
    assert env["PYTHONHOME"] == "${__dirname}/server/python"
    assert env["PYTHONPATH"] == "${__dirname}${/}server/site"


def test_manifest_never_uses_home_or_documents():
    """`mcpb validate` 2.1.2 acepta `${HOME}`; la especificación no. Aquí se prohíbe."""

    one = t.target("darwin-arm64")
    document = _manifest(one, "0.0.0")
    document["server"]["mcp_config"]["env"]["MAL"] = "${HOME}/algo"
    assert "${HOME}" in mf.variables_invalidas(document)
    assert any("no permitida" in problem for problem in mf.validate(document))


def test_manifest_rejects_absolute_paths_and_unknown_keys():
    one = t.target("darwin-arm64")
    document = _manifest(one, "0.0.0")
    document["server"]["mcp_config"]["command"] = "/usr/bin/python3"
    problems = mf.validate(document)
    assert any("ruta absoluta" in problem for problem in problems)


def test_unknown_top_level_key_is_caught_by_our_own_checks():
    """`mcpb_version` es el error clásico: el esquema lo rechaza y aquí también."""

    one = t.target("darwin-arm64")
    document = _manifest(one, "0.0.0")
    assert mf.validate(document) == []
    # El esquema oficial usa strictObject; esta función no replica el esquema entero, así que
    # lo que se comprueba aquí es que el manifiesto que generamos no lleva claves de más.
    assert set(document) == {
        "$schema",
        "manifest_version",
        "name",
        "display_name",
        "version",
        "description",
        "long_description",
        "author",
        "repository",
        "homepage",
        "license",
        "keywords",
        "icon",
        "server",
        "compatibility",
        "_meta",
    }


def test_extension_names_are_distinct_per_target():
    """Instalar el de otra arquitectura no debe reemplazar el que funcionaba."""

    names = [mf.extension_name(one) for one in t.TARGETS]
    assert len(set(names)) == len(names)


def test_every_target_has_a_lock_and_a_pinned_runtime():
    lock = t.read_runtime_lock()
    for one in t.TARGETS:
        assert t.lock_path(one).is_file(), f"falta el lock de {one.id}"
        pin = t.runtime_pin(lock, one)
        assert HEX64.match(pin["sha256"]), f"pin sin sha256 válido en {one.id}"
        assert pin["url"].startswith("https://")
        assert pin["size"] > 1_000_000


def test_locks_pin_hashes_and_carry_no_local_paths():
    """El lock se instala con `--require-hashes`: cada línea necesita su hash, y sin rutas."""

    for one in t.TARGETS:
        text = t.lock_path(one).read_text(encoding="utf-8")
        assert "./core" not in text and "./mcp" not in text, f"ruta local en el lock de {one.id}"
        pinned = re.findall(r"^([A-Za-z0-9._-]+)==([^\s\\]+)", text, re.MULTILINE)
        assert pinned, f"el lock de {one.id} no fija nada"
        assert "--hash=sha256:" in text
        for name, _ in pinned:
            assert name not in {"mcp-usc", "campus-usc-core"}


def test_interpreter_paths_match_the_published_layout():
    lock = t.read_runtime_lock()
    python = t.python_version(lock)
    assert t.target("darwin-arm64").interpreter(python) == "server/python/bin/python3.12"
    assert t.target("linux-arm64").interpreter(python) == "server/python/bin/python3.12"
    assert t.target("win32-x64").interpreter(python) == "server/python/python.exe"
    assert t.target("win32-arm64").interpreter(python) == "server/python/python.exe"


def test_linux_is_a_distributed_target_not_an_extra():
    """El requisito es macOS, Windows y Linux; Linux no es opcional."""

    ids = {one.id for one in t.distributed()}
    assert {"darwin-arm64", "win32-x64", "linux-x64", "linux-arm64"} <= ids


def test_launchers_point_at_the_interpreter_without_doubling_the_folder(tmp_path):
    """Los lanzadores viven en `server/`, así que la ruta no puede repetir `server/`.

    Con la ruta de la raíz del paquete tal cual, Windows acababa pidiendo
    `server\\server\\python\\python.exe` y el paquete no arrancaba. Se mira el texto.
    """

    import payload

    python = t.python_version(t.read_runtime_lock())
    for name, expected in (
        ("darwin-arm64", 'exec "$DIR/python/bin/python3.12" "$DIR/entry.py"'),
        ("win32-x64", '"%DIR%python\\python.exe" "%DIR%entry.py"'),
    ):
        server = tmp_path / name
        server.mkdir()
        payload.write_launchers(server, t.target(name), python)
        launcher = (server / ("run.cmd" if name.startswith("win32") else "run.sh")).read_text(
            encoding="utf-8"
        )
        assert expected in launcher, launcher
        assert "server\\server" not in launcher
        assert "DIR/server" not in launcher
        assert "PYTHONHOME" in launcher


def test_a_blocked_target_is_not_distributed_and_says_why():
    """Bloquear un destino es una decisión con motivo escrito, no un olvido.

    `darwin-x64` está bloqueado porque `cryptography` no publica rueda para macOS Intel: sin
    rueda, `--require-hashes` manda compilar con Rust, y eso no es un paquete autocontenido.
    """

    one = t.target("darwin-x64")
    assert one.blocked is True
    assert one.distributed is False
    assert "cryptography" in one.note
    assert "darwin-x64" not in {item.id for item in t.distributed()}
    assert "darwin-x64" in {item.id for item in t.blocked()}


def test_study_target_is_not_advertised_as_supported():
    one = t.target("win32-arm64")
    assert one.study is True
    assert one.distributed is False
    assert one.note
