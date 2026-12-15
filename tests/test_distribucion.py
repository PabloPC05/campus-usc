"""A release is four wheels, a manifest and their hashes — and the four say one version.

These tests pin what a version *is* (one version in the four pieces, the tag named after it, the
tag pointing at the commit that is built) and what a release folder has to satisfy before it is
published (every byte described, nothing missing, nothing extra).
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import pytest

from ci import distribucion

ROOT = Path(__file__).resolve().parent.parent
COMMIT = "0" * 40
GIT = shutil.which("git") is not None


def _tree(
    tmp_path: Path,
    *,
    version: str = "0.11.0",
    cli_version: str | None = None,
    code: str | None = None,
    python: str = ">=3.11",
) -> Path:
    """A miniature repository: the four pyprojects and the ``__version__`` of each package."""

    for paquete in distribucion.PAQUETES:
        declared = (cli_version or version) if paquete.nombre == "campus-usc" else version
        folder = tmp_path / paquete.directorio
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "pyproject.toml").write_text(
            f'[project]\nname = "{paquete.nombre}"\nversion = "{declared}"\n'
            f'requires-python = "{python}"\nkeywords = []\n',
            encoding="utf-8",
        )
        module = tmp_path / paquete.modulo
        module.parent.mkdir(parents=True, exist_ok=True)
        if paquete.nombre == "mcp-usc":
            module.write_text("from campus_usc_core import __version__\n", encoding="utf-8")
        else:
            module.write_text(f'__version__ = "{code or declared}"\n', encoding="utf-8")
    return tmp_path


def _dist(tmp_path: Path, version: str = "0.11.0") -> Path:
    """The files a build would leave: four wheels, four sdists and the constraints."""

    dist = tmp_path / "dist"
    dist.mkdir(exist_ok=True)
    for nombre in sorted(distribucion.INTERNAS):
        stem = nombre.replace("-", "_")
        (dist / f"{stem}-{version}-py3-none-any.whl").write_bytes(f"wheel {nombre}".encode())
        (dist / f"{nombre}-{version}.tar.gz").write_bytes(f"sdist {nombre}".encode())
    (dist / "constraints.txt").write_text("httpx==0.29.0\n", encoding="utf-8")
    return dist


def _release(tmp_path: Path) -> tuple[Path, Path, dict]:
    tree = _tree(tmp_path)
    dist = _dist(tmp_path)
    manifiesto = distribucion.manifiesto(tree, dist, ref="v0.11.0", commit=COMMIT)
    distribucion.escribir_manifiesto(manifiesto, dist)
    distribucion.escribir_checksums(dist)
    return tree, dist, manifiesto


# --- one version ---------------------------------------------------------------------


def test_the_four_share_one_version(tmp_path):
    tree = _tree(tmp_path)
    assert distribucion.comprobar_version(tree, ref="v0.11.0") == []
    assert distribucion.version_unica(tree) == "0.11.0"


def test_a_version_that_does_not_match_is_reported(tmp_path):
    tree = _tree(tmp_path, cli_version="0.1.0")
    problems = distribucion.comprobar_version(tree)
    assert problems and "la versión no coincide" in problems[0]
    with pytest.raises(SystemExit):
        distribucion.version_unica(tree)


def test_the_code_and_the_pyproject_cannot_drift_apart(tmp_path):
    tree = _tree(tmp_path, code="0.10.0")
    problems = distribucion.comprobar_version(tree)
    assert any("pyproject.toml dice" in problem for problem in problems)


def test_one_python_floor_for_the_four(tmp_path):
    tree = _tree(tmp_path)
    (tree / "core" / "pyproject.toml").write_text(
        '[project]\nname = "campus-usc-core"\nversion = "0.11.0"\nrequires-python = ">=3.12"\n',
        encoding="utf-8",
    )
    problems = distribucion.comprobar_version(tree)
    assert any("requires-python" in problem for problem in problems)


def test_the_tag_has_to_be_the_version(tmp_path):
    tree = _tree(tmp_path)
    problems = distribucion.comprobar_version(tree, ref="v0.12.0")
    assert any("no es la versión de las cuatro piezas" in problem for problem in problems)


def test_a_ref_that_is_not_a_version_is_refused(tmp_path):
    tree = _tree(tmp_path)
    problems = distribucion.comprobar_version(tree, ref="main")
    assert any("no es una etiqueta" in problem for problem in problems)


def test_a_tag_that_does_not_exist_is_refused(tmp_path):
    tree = _tree(tmp_path)
    problems = distribucion.comprobar_version(tree, ref="v0.11.0", tags=["v0.10.0"])
    assert any("no existe" in problem for problem in problems)


def test_a_commit_that_is_not_a_commit_is_refused(tmp_path):
    tree = _tree(tmp_path)
    problems = distribucion.comprobar_version(tree, ref="v0.11.0", commit="abc")
    assert any("no es un commit" in problem for problem in problems)


@pytest.mark.skipif(not GIT, reason="git no está instalado")
def test_the_tag_has_to_point_at_the_commit_that_is_built(tmp_path):
    tree = _tree(tmp_path)
    assert distribucion.git(tree, "init") is not None
    distribucion.git(tree, "add", ".")
    distribucion.git(
        tree, "-c", "user.email=t@example.com", "-c", "user.name=t", "commit", "-m", "x"
    )
    assert distribucion.git(tree, "tag", "v0.11.0") is not None
    head = (distribucion.git(tree, "rev-parse", "HEAD") or "").strip()

    assert distribucion.comprobar_version(tree, ref="v0.11.0", commit=head) == []
    problems = distribucion.comprobar_version(tree, ref="v0.11.0", commit="1" * 40)
    assert any(
        "tiene que construirse desde el commit etiquetado" in problem for problem in problems
    )


# --- the release folder --------------------------------------------------------------


def test_a_complete_release_verifies(tmp_path):
    _, dist, manifiesto = _release(tmp_path)
    assert distribucion.verificar(dist) == []
    assert manifiesto["version"] == "0.11.0"
    assert sorted(manifiesto["paquetes"]) == sorted(distribucion.INTERNAS)
    assert len(manifiesto["ficheros"]) == 9  # 4 wheels + 4 sdists + constraints


def test_la_release_con_sus_notas_se_verifica(tmp_path):
    """Las notas se publican y se firman con los hashes, pero no son un fichero que se instale."""

    tree, dist, _ = _release(tmp_path)
    manifiesto = distribucion.manifiesto(tree, dist, ref="v0.11.0", commit=COMMIT)
    distribucion.escribir_notas(manifiesto, dist)
    distribucion.escribir_checksums(dist)
    assert distribucion.verificar(dist) == []


def test_the_manifest_is_the_same_twice(tmp_path):
    tree, dist, manifiesto = _release(tmp_path)
    again = distribucion.manifiesto(tree, dist, ref="v0.11.0", commit=COMMIT)
    assert json.dumps(again, sort_keys=True) == json.dumps(manifiesto, sort_keys=True)
    assert "generado" not in json.dumps(manifiesto)  # no date: a release can be re-checked later


def test_a_changed_byte_is_reported(tmp_path):
    _, dist, _ = _release(tmp_path)
    wheel = next(dist.glob("campus_usc-0.11.0-*.whl"))
    wheel.write_bytes(wheel.read_bytes() + b"!")
    problems = distribucion.verificar(dist)
    assert problems and "los bytes dan" in problems[0]


def test_a_missing_file_is_reported(tmp_path):
    _, dist, _ = _release(tmp_path)
    next(dist.glob("*.tar.gz")).unlink()
    problems = distribucion.verificar(dist)
    assert any("falta" in problem for problem in problems)


def test_a_file_that_is_not_in_the_manifest_is_reported(tmp_path):
    _, dist, _ = _release(tmp_path)
    (dist / "sorpresa.whl").write_bytes(b"nada")
    problems = distribucion.verificar(dist)
    assert any("no está en el manifiesto" in problem for problem in problems)


def test_the_checksums_have_to_agree_with_the_manifest(tmp_path):
    _, dist, _ = _release(tmp_path)
    sums = (dist / distribucion.CHECKSUMS).read_text(encoding="utf-8")
    lines = []
    for line in sums.splitlines():
        value, _, name = line.partition("  ")
        lines.append(f"{'0' * 64}  {name}" if name == "constraints.txt" else line)
    (dist / distribucion.CHECKSUMS).write_text("\n".join(lines) + "\n", encoding="utf-8")
    problems = distribucion.verificar(dist)
    assert any(distribucion.CHECKSUMS in problem for problem in problems)


def test_a_release_without_the_cli_wheel_is_refused(tmp_path):
    tree = _tree(tmp_path)
    dist = _dist(tmp_path)
    next(dist.glob("campus_usc-0.11.0-*.whl")).unlink()
    with pytest.raises(SystemExit):
        distribucion.manifiesto(tree, dist, ref="v0.11.0", commit=COMMIT)


def test_building_into_a_package_dist_is_refused(tmp_path):
    tree = _tree(tmp_path)
    with pytest.raises(SystemExit):
        distribucion.construir(tree, tree / "dist")


# --- this repository -----------------------------------------------------------------


def test_this_repository_declares_one_version():
    assert distribucion.comprobar_version(ROOT) == []
    version = distribucion.version_unica(ROOT)
    assert version == "0.11.0"
