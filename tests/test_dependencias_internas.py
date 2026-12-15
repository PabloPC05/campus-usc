"""The four pieces are published together: one version, and exact pins between them.

A branch is a moving target and the zip of a commit inherits whatever that commit's
``pyproject.toml`` says, so neither can be what a release depends on. These tests pin the rule
(``campus-usc-core==0.11.0``) and the script that applies it, without needing git or a release.
"""

from __future__ import annotations

from pathlib import Path

import pytest

from ci import dependencias_internas as interno

ROOT = Path(__file__).resolve().parent.parent
ZIP = "https://github.com/PabloPC05/campus-usc/archive/refs/heads/main.zip"
COMMIT_ZIP = (
    "https://github.com/PabloPC05/campus-usc/archive/c1637b1a2b3c4d5e6f708192a3b4c5d6e7f809a1.zip"
)


def _tree(
    tmp_path: Path,
    *,
    version: str = "0.11.0",
    core: str | None = None,
    horarios: str | None = None,
    cli_version: str | None = None,
    mcp: str | None = None,
    instalador: str | None = None,
) -> Path:
    """A miniature repository: the four pyprojects and the installer's development channel."""

    core = core if core is not None else f"campus-usc-core=={version}"
    horarios = horarios if horarios is not None else f"campus-usc-horarios=={version}"
    mcp = mcp if mcp is not None else core
    for folder in ("core", "mcp", "modulos/horarios"):
        (tmp_path / folder).mkdir(parents=True, exist_ok=True)
    (tmp_path / "pyproject.toml").write_text(
        f'[project]\nname = "campus-usc"\nversion = "{cli_version or version}"\n'
        f'dependencies = ["{core}"]\n'
        f'[project.optional-dependencies]\nhorarios = ["{horarios}"]\n'
        f'navegador = ["{core}"]\n',
        encoding="utf-8",
    )
    (tmp_path / "core" / "pyproject.toml").write_text(
        f'[project]\nname = "campus-usc-core"\nversion = "{version}"\n'
        'dependencies = ["httpx>=0.28"]\n',
        encoding="utf-8",
    )
    (tmp_path / "mcp" / "pyproject.toml").write_text(
        f'[project]\nname = "mcp-usc"\nversion = "{version}"\n'
        f'dependencies = ["{mcp}", "mcp>=1.29,<2"]\n',
        encoding="utf-8",
    )
    (tmp_path / "modulos" / "horarios" / "pyproject.toml").write_text(
        f'[project]\nname = "campus-usc-horarios"\nversion = "{version}"\ndependencies = []\n',
        encoding="utf-8",
    )
    (tmp_path / "instalar.py").write_text(
        instalador if instalador is not None else f'CANAL_DESARROLLO = "{ZIP}"\n',
        encoding="utf-8",
    )
    return tmp_path


# --- the rule ------------------------------------------------------------------------


def test_the_pinned_tree_is_coherent(tmp_path):
    assert interno.check(_tree(tmp_path)) == []


def test_a_branch_url_is_an_error(tmp_path):
    tree = _tree(tmp_path, core=f"campus-usc-core @ {ZIP}#subdirectory=core")
    problems = interno.check(tree)
    assert problems and "URL" in problems[0]
    assert "campus-usc-core==0.11.0" in problems[0]  # the message says what to write


def test_the_zip_of_a_commit_is_also_an_error(tmp_path):
    """A source zip carries its own pyproject: an upgrade from a SHA would inherit «main»."""

    tree = _tree(tmp_path, core=f"campus-usc-core @ {COMMIT_ZIP}#subdirectory=core")
    problems = interno.check(tree)
    assert problems and "URL" in problems[0]


def test_another_version_is_an_error(tmp_path):
    tree = _tree(tmp_path, core="campus-usc-core==0.10.0")
    problems = interno.check(tree)
    assert any("0.10.0" in problem and "0.11.0" in problem for problem in problems)


def test_a_range_is_not_an_exact_pin(tmp_path):
    tree = _tree(tmp_path, core="campus-usc-core>=0.11,<1")
    problems = interno.check(tree)
    assert problems and "exactamente" in problems[0]


def test_the_four_pieces_must_share_the_version(tmp_path):
    tree = _tree(tmp_path, cli_version="0.1.0")
    problems = interno.check(tree)
    assert problems and "la misma versión" in problems[0]


def test_missing_pieces_are_reported(tmp_path):
    tree = _tree(tmp_path)
    (tree / "modulos" / "horarios" / "pyproject.toml").unlink()
    problems = interno.check(tree)
    assert problems and "No encuentro la versión" in problems[0]


def test_a_tree_without_internal_references_is_an_error(tmp_path):
    tree = _tree(tmp_path)
    (tree / "pyproject.toml").write_text(
        '[project]\nname = "campus-usc"\nversion = "0.11.0"\ndependencies = []\n', encoding="utf-8"
    )
    (tree / "mcp" / "pyproject.toml").write_text(
        '[project]\nname = "mcp-usc"\nversion = "0.11.0"\ndependencies = ["mcp>=1.29"]\n',
        encoding="utf-8",
    )
    problems = interno.check(tree)
    assert problems and "referencia interna" in problems[0]


def test_the_installer_only_names_the_zip_as_the_development_channel(tmp_path):
    tree = _tree(tmp_path, instalador=f'REPO_ZIP = "{ZIP}"\n')
    problems = interno.check(tree)
    assert problems and "CANAL_DESARROLLO" in problems[0]
    assert interno.check(_tree(tmp_path / "fine")) == []


def test_the_extras_are_read_and_kept(tmp_path):
    tree = _tree(tmp_path, core="campus-usc-core[browser-auth]==0.11.0")
    assert interno.check(tree) == []
    extras = {requisito.nombre: requisito.extras for requisito in interno.requisitos(tree)}
    assert extras["campus-usc-core"] == "[browser-auth]"


# --- the script ---------------------------------------------------------------------


def test_pinning_writes_every_reference_and_nothing_else(tmp_path):
    tree = _tree(
        tmp_path,
        core=f"campus-usc-core @ {ZIP}#subdirectory=core",
        horarios=f"campus-usc-horarios @ {ZIP}#subdirectory=modulos/horarios",
        mcp=f"campus-usc-core[browser-auth] @ {ZIP}#subdirectory=core",
    )
    before = (tree / "pyproject.toml").read_text(encoding="utf-8")
    changes = interno.pin(tree, "0.11.0")
    assert set(changes) == {"pyproject.toml", "mcp/pyproject.toml"}
    after = (tree / "pyproject.toml").read_text(encoding="utf-8")
    assert after == before.replace(
        f"campus-usc-core @ {ZIP}#subdirectory=core", "campus-usc-core==0.11.0"
    ).replace(
        f"campus-usc-horarios @ {ZIP}#subdirectory=modulos/horarios", "campus-usc-horarios==0.11.0"
    )
    assert interno.check(tree) == []


def test_pinning_keeps_the_extras_and_the_second_time_changes_nothing(tmp_path):
    tree = _tree(tmp_path, core=f"campus-usc-core[browser-auth] @ {ZIP}#subdirectory=core")
    interno.pin(tree, "0.11.0")
    text = (tree / "mcp" / "pyproject.toml").read_text(encoding="utf-8")
    assert "campus-usc-core[browser-auth]==0.11.0" in text
    assert interno.pinned(tree, "0.11.0") == {}
    assert interno.pinned(tree, "0.12.0")  # a new version rewrites the pins only


@pytest.mark.parametrize("version", ["0.11.0", "v0.11.0"])
def test_pinning_accepts_the_tag_form_too(tmp_path, version):
    tree = _tree(tmp_path, core=f"campus-usc-core @ {ZIP}#subdirectory=core")
    interno.pin(tree, version)
    assert "campus-usc-core==0.11.0" in (tree / "pyproject.toml").read_text(encoding="utf-8")


# --- this repository ------------------------------------------------------------------


def test_this_repository_passes_its_own_check():
    assert interno.check(ROOT) == []
