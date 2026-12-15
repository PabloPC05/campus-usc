"""A published file has to come from an immutable commit, not from whatever «main» is today.

The CLI, the engine, the MCP server and the `horarios` module live in one repository and
declare each other by URL. While nothing is released, that URL names the branch (`main.zip`)
so a developer's `pip install -e .` keeps working; the first release pins every one of them to
the same `v<versión>` tag, and from then on a branch reference is an error. These tests pin
that rule, and the pinning script that applies it, without needing git or a published tag.
"""

from __future__ import annotations

from pathlib import Path

import pytest

from ci import dependencias_internas as interno

ROOT = Path(__file__).resolve().parent.parent


def _tree(tmp_path: Path, *, ref: str = "refs/heads/main", installer: str | None = None) -> Path:
    """A miniature repository: the four files that name the repository's own zip."""

    url = interno.archive_url(ref)
    core = f'"campus-usc-core @ {url}#subdirectory=core"'
    horarios = f'"campus-usc-horarios @ {url}#subdirectory=modulos/horarios"'
    (tmp_path / "mcp").mkdir()
    (tmp_path / "modulos" / "horarios").mkdir(parents=True)
    (tmp_path / "pyproject.toml").write_text(
        f'[project]\nname = "campus-usc"\ndependencies = [{core}]\n'
        f"[project.optional-dependencies]\nhorarios = [{horarios}]\n",
        encoding="utf-8",
    )
    (tmp_path / "mcp" / "pyproject.toml").write_text(
        f'[project]\nname = "mcp-usc"\ndependencies = [{core}, "mcp>=1.29,<2"]\n',
        encoding="utf-8",
    )
    (tmp_path / "modulos" / "horarios" / "pyproject.toml").write_text(
        '[project]\nname = "campus-usc-horarios"\ndependencies = []\n', encoding="utf-8"
    )
    (tmp_path / "instalar.py").write_text(
        f'REPO_ZIP = "{interno.archive_url(installer or ref)}"\n', encoding="utf-8"
    )
    return tmp_path


# --- the rule ------------------------------------------------------------------------


def test_an_unreleased_repository_may_still_point_at_the_branch(tmp_path):
    """No tag exists, so there is nothing immutable to point at yet: this passes."""

    tree = _tree(tmp_path)
    assert interno.check(tree, tags=[]) == []


def test_two_references_to_the_same_branch_are_one_reference(tmp_path):
    tree = _tree(tmp_path)
    assert {reference.ref for reference in interno.references(tree)} == {"refs/heads/main"}


def test_once_a_version_is_published_the_branch_is_an_error(tmp_path):
    tree = _tree(tmp_path)
    problems = interno.check(tree, tags=["v0.11.0"])
    assert problems
    assert all("refs/heads/main" in problem for problem in problems[:1])
    assert any("fijar_dependencias_internas.py" in problem for problem in problems)


def test_the_pinned_tree_passes_with_its_own_tag(tmp_path):
    tree = _tree(tmp_path)
    interno.pin(tree, "v0.11.0")
    assert interno.check(tree, tags=["v0.11.0"], expected="v0.11.0") == []


def test_a_tag_that_does_not_exist_is_an_error(tmp_path):
    tree = _tree(tmp_path)
    interno.pin(tree, "v0.11.0")
    problems = interno.check(tree, tags=["v0.12.0"])
    assert problems and "no existe" in problems[0]


def test_pieces_from_different_commits_are_an_error(tmp_path):
    tree = _tree(tmp_path)
    interno.pin(tree, "v0.11.0")
    (tree / "instalar.py").write_text(
        f'REPO_ZIP = "{interno.archive_url("v0.12.0")}"\n', encoding="utf-8"
    )
    problems = interno.check(tree, tags=["v0.11.0", "v0.12.0"])
    assert any("no coinciden" in problem for problem in problems)


def test_the_installer_must_name_the_same_ref_as_the_packages(tmp_path):
    tree = _tree(tmp_path, installer="v0.12.0")
    problems = interno.check(tree, tags=[])
    assert any("no coinciden" in problem for problem in problems)


def test_a_release_refuses_to_build_a_tree_pinned_somewhere_else(tmp_path):
    tree = _tree(tmp_path, ref="v0.11.0")
    problems = interno.check(tree, tags=["v0.11.0"], expected="v0.12.0")
    assert any("se está publicando" in problem for problem in problems)


def test_a_commit_sha_is_accepted_as_an_immutable_ref(tmp_path):
    tree = _tree(tmp_path)
    interno.pin(tree, "c1637b1a2b3c4d5e6f708192a3b4c5d6e7f809a1")
    assert interno.check(tree, tags=["v0.11.0"]) == []  # not a tag: no existence to check


def test_a_tree_without_references_is_an_error(tmp_path):
    (tmp_path / "pyproject.toml").write_text('[project]\nname = "campus-usc"\n', encoding="utf-8")
    problems = interno.check(tmp_path, tags=[])
    assert problems and "referencia interna" in problems[0]


# --- the script ----------------------------------------------------------------------


def test_pinning_writes_every_reference_and_nothing_else(tmp_path):
    tree = _tree(tmp_path)
    before = (tree / "pyproject.toml").read_text(encoding="utf-8")
    changes = interno.pin(tree, "v0.11.0")
    assert set(changes) == {"pyproject.toml", "mcp/pyproject.toml", "instalar.py"}
    after = (tree / "pyproject.toml").read_text(encoding="utf-8")
    assert after == before.replace("refs/heads/main", "v0.11.0")  # only the ref changed
    assert (tree / "modulos/horarios/pyproject.toml").read_text(encoding="utf-8") == (
        '[project]\nname = "campus-usc-horarios"\ndependencies = []\n'
    )


def test_pinning_keeps_the_subdirectory_fragment(tmp_path):
    tree = _tree(tmp_path)
    interno.pin(tree, "v0.11.0")
    text = (tree / "mcp" / "pyproject.toml").read_text(encoding="utf-8")
    assert f"{interno.archive_url('v0.11.0')}#subdirectory=core" in text


def test_pinning_twice_changes_nothing_the_second_time(tmp_path):
    tree = _tree(tmp_path)
    interno.pin(tree, "v0.11.0")
    assert interno.pinned(tree, "v0.11.0") == {}
    assert interno.pinned(tree, "main")  # and back again, for a development tree


def test_short_branch_names_are_normalised(tmp_path):
    tree = _tree(tmp_path)
    assert interno.pinned(tree, "main") == {}  # already there, given as «main»
    assert interno.normalise("main") == "refs/heads/main"
    assert interno.normalise("v0.11.0") == "v0.11.0"
    with pytest.raises(ValueError):
        interno.normalise("  ")


# --- this repository --------------------------------------------------------------


def test_this_repository_passes_its_own_check():
    """Whatever the CI checkout sees (tags unknown or none), the tree has to be coherent."""

    assert interno.check(ROOT, tags=interno.git_tags(ROOT)) == []
