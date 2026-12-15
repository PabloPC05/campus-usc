"""El verificador tiene que detectar de verdad, así que se prueban bundles sintéticos.

Nada de red, nada real: se construyen ZIP pequeños con la forma de un ``.mcpb`` y se comprueba
que el verificador acepta el bueno y rechaza cada forma mala. Si estas pruebas pasan y el
verificador aprobara un bundle roto, no serviría de nada.
"""

from __future__ import annotations

import json
import zipfile

import manifest as mf
import targets as t
import verify


def _write_bundle(path, entries: dict[str, tuple[bytes, int]]) -> None:
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, (payload, mode) in entries.items():
            info = zipfile.ZipInfo(name)
            info.external_attr = mode << 16
            archive.writestr(info, payload)


def _good_document():
    runtime = mf.native_runtime(t.target("darwin-arm64"), "server/bin/campus-usc-mcp", "0.0.0")
    return mf.build_manifest(target=t.target("darwin-arm64"), version="0.0.0", runtime=runtime)


def _good_entries(document) -> dict[str, tuple[bytes, int]]:
    return {
        t.BUNDLE_MANIFEST: (mf.manifest_json(document), 0o644),
        t.BUNDLE_ICON: (b"\x89PNG\r\n\x1a\n" + b"\x00" * 32, 0o644),
        "server/bin/campus-usc-mcp": (b"#!/bin/sh\nexit 0\n", 0o755),
    }


def test_a_good_bundle_passes(tmp_path):
    document = _good_document()
    bundle = tmp_path / "ok.mcpb"
    _write_bundle(bundle, _good_entries(document))

    problems, report = verify.verify(bundle)

    assert problems == []
    assert report["manifest"]["server_type"] == "binary"
    assert "entry_point_mode" in report


def test_manifest_not_at_the_root_is_caught(tmp_path):
    """Un .mcpb con todo dentro de una carpeta no se instala, y no siempre se nota."""

    document = _good_document()
    entries = {f"campus/{name}": value for name, value in _good_entries(document).items()}
    bundle = tmp_path / "nested.mcpb"
    _write_bundle(bundle, entries)

    problems, _ = verify.verify(bundle)

    assert any("raíz" in problem for problem in problems)


def test_pycache_inside_the_bundle_is_caught(tmp_path):
    document = _good_document()
    entries = _good_entries(document)
    entries["server/site/mcp_usc/__pycache__/cli.cpython-312.pyc"] = (b"x", 0o644)
    bundle = tmp_path / "cache.mcpb"
    _write_bundle(bundle, entries)

    problems, _ = verify.verify(bundle)

    assert any("basura de build" in problem for problem in problems)


def test_a_browser_inside_the_bundle_is_caught(tmp_path):
    """El paquete no puede llevar Chromium: es la mitad del tamaño y no hace falta."""

    document = _good_document()
    entries = _good_entries(document)
    entries["server/site/playwright/driver/node"] = (b"x", 0o755)
    bundle = tmp_path / "browser.mcpb"
    _write_bundle(bundle, entries)

    problems, _ = verify.verify(bundle)

    assert any("navegador" in problem for problem in problems)


def test_a_non_executable_command_is_caught(tmp_path):
    """Al extraer sin el bit de ejecución el servidor no arranca; el ZIP tiene que llevarlo."""

    document = _good_document()
    entries = _good_entries(document)
    entries["server/bin/campus-usc-mcp"] = (b"#!/bin/sh\n", 0o644)
    bundle = tmp_path / "noexec.mcpb"
    _write_bundle(bundle, entries)

    problems, _ = verify.verify(bundle)

    assert any("ejecutable" in problem for problem in problems)


def test_python_bundle_without_pythonhome_is_caught(tmp_path):
    document = _good_document()
    document["server"]["type"] = "python"
    document["server"]["mcp_config"]["env"] = {}
    document["server"]["entry_point"] = "server/entry.py"
    entries = _good_entries(document)
    entries["server/entry.py"] = (b"print('x')\n", 0o755)
    bundle = tmp_path / "nohome.mcpb"
    _write_bundle(bundle, entries)

    problems, _ = verify.verify(bundle)

    assert any("PYTHONHOME" in problem for problem in problems)


def test_missing_bundle_is_reported_not_raised(tmp_path):
    problems, _ = verify.verify(tmp_path / "nada.mcpb")
    assert problems and "no existe" in problems[0]


def test_a_non_zip_is_reported_not_raised(tmp_path):
    path = tmp_path / "falso.mcpb"
    path.write_bytes(b"no soy un zip")
    problems, _ = verify.verify(path)
    assert problems and "ZIP" in problems[0]


def test_extract_with_modes_honours_the_executable_bit(tmp_path):
    document = _good_document()
    bundle = tmp_path / "modes.mcpb"
    _write_bundle(bundle, _good_entries(document))

    with zipfile.ZipFile(bundle) as archive:
        executable = verify.extract_with_modes(archive, tmp_path / "out")

    assert executable == 1
    extracted = tmp_path / "out" / "server/bin/campus-usc-mcp"
    assert extracted.stat().st_mode & 0o111


def test_manifest_json_is_byte_stable():
    document = _good_document()
    assert mf.manifest_json(document) == mf.manifest_json(json.loads(mf.manifest_json(document)))
