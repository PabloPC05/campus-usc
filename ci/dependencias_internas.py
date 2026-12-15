"""The four pieces of this repository point at each other through one immutable ref.

``campus-usc`` (the CLI) needs ``campus-usc-core`` (the engine) and the ``horarios`` module;
``mcp-usc`` needs the engine too. They live in this same repository, so each one declares
the other as a URL instead of a PyPI release::

    campus-usc-core @ https://github.com/PabloPC05/campus-usc/archive/v0.11.0.zip#subdirectory=core

While the project is unreleased, that URL says ``refs/heads/main.zip`` — a branch, which is a
*moving* target: the same wheel installed in January and in June pulls different engines, and
there is no way to say which sources a published file came from. The fix is a **tag**: one
``v<versión>`` per release, the same tag in every reference, written into the tree by
``ci/fijar_dependencias_internas.py`` and checked by ``ci/comprobar_dependencias_internas.py``.

Why a branch is still there today: a tag can only point at a commit that already exists, so a
release pins the tree of its *own* commit and a working tree cannot pin a tag that has not been
created yet. Until the first release is published the branch keeps the developer's
``pip install -e .`` working; the moment a ``v*`` tag exists, a branch reference is an error.
That is the check below: it fails as soon as it could hurt, and never before.
"""

from __future__ import annotations

import re
import subprocess
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from pathlib import Path

REPO = "https://github.com/PabloPC05/campus-usc"
# Every file that names the repository's own zip. `instalar.py` installs the CLI from it, so
# leaving it behind would be the installer pointing at a different sources than the wheel.
SOURCES = ("pyproject.toml", "mcp/pyproject.toml", "modulos/horarios/pyproject.toml", "instalar.py")
_FILES_WITH_REQUIREMENTS = SOURCES[:3]
_BRANCH = "main"
# The ref may be `refs/heads/main` (a branch), `v0.11.0` (a tag) or a commit sha.
_URL = re.compile(re.escape(REPO) + r"/archive/(?P<ref>[^\"'\s]+?)\.zip(?P<rest>#[^\"'\s]*)?")
_TAG = re.compile(r"v\d+[A-Za-z0-9.+-]*\Z")
_SHA = re.compile(r"[0-9a-f]{7,40}\Z")


@dataclass(frozen=True, slots=True)
class Reference:
    file: str  # relative to the repository root
    line: int  # 1-based, for the message
    ref: str  # «refs/heads/main», «v0.11.0» or a commit sha

    @property
    def is_branch(self) -> bool:
        return self.ref.startswith("refs/heads/")


def archive_url(ref: str) -> str:
    """The zip of ``ref``: a tag name, a commit sha, or ``refs/heads/<branch>``."""

    return f"{REPO}/archive/{ref}.zip"


def normalise(ref: str) -> str:
    """Accept ``v1.2.3``, ``main`` or ``refs/heads/main`` and return the form the URL uses."""

    value = ref.strip()
    if not value:
        raise ValueError("Hace falta una etiqueta, un commit o una rama")
    if "/" in value or _TAG.match(value) or _SHA.match(value):
        return value
    return f"refs/heads/{value}"


def references(root: Path) -> list[Reference]:
    """Every internal reference in ``root``, in the order a person would read them."""

    found: list[Reference] = []
    for name in SOURCES:
        path = root / name
        try:
            text = path.read_text(encoding="utf-8")
        except OSError:
            continue
        for number, line in enumerate(text.splitlines(), start=1):
            for match in _URL.finditer(line):
                found.append(Reference(name, number, match.group("ref")))
    return found


def check(
    root: Path,
    *,
    tags: Iterable[str] | None = None,
    expected: str | None = None,
) -> list[str]:
    """What is wrong with the internal references, as messages for a person.

    ``tags`` is the list of ``v*`` tags that exist (``None`` when git cannot tell, as in a
    shallow CI checkout): with at least one release published, a branch is not accepted.
    ``expected`` is the ref a release is being built for; the tree has to agree with it.
    """

    problems: list[str] = []
    found = references(root)
    if not found:
        problems.append(
            "No hay ninguna referencia interna: el CLI, el motor y el módulo dejaron de "
            "declararse entre sí (¿se renombró el repositorio? actualiza "
            "ci/dependencias_internas.py)"
        )
        return problems

    published = sorted(tag for tag in (tags or ()) if _TAG.match(tag))
    wanted = normalise(expected) if expected else None
    for reference in found:
        if reference.is_branch and published:
            problems.append(
                f"{reference.file}:{reference.line}: apunta a la rama «{reference.ref}» y ya "
                f"hay versiones publicadas ({', '.join(published)}): fija la etiqueta con "
                "`python3 ci/fijar_dependencias_internas.py --ref <etiqueta> --apply`"
            )
        if wanted is not None and reference.ref != wanted:
            problems.append(
                f"{reference.file}:{reference.line}: apunta a «{reference.ref}» y se está "
                f"publicando «{wanted}»"
            )
        if _TAG.match(reference.ref) and tags is not None and reference.ref not in published:
            problems.append(
                f"{reference.file}:{reference.line}: la etiqueta «{reference.ref}» no existe"
            )

    distinct = {reference.ref for reference in found}
    if len(distinct) > 1:
        problems.append(
            "Las referencias internas no coinciden ("
            + ", ".join(sorted(distinct))
            + "): las cuatro piezas tienen que venir del mismo commit"
        )
    return problems


def pinned(root: Path, ref: str) -> dict[str, str]:
    """The new content of every file, with each internal reference pointing at ``ref``."""

    url = archive_url(normalise(ref))
    changes: dict[str, str] = {}
    for name in SOURCES:
        path = root / name
        try:
            text = path.read_text(encoding="utf-8")
        except OSError:
            continue
        rewritten = _URL.sub(lambda match: url + (match.group("rest") or ""), text)
        if rewritten != text:
            changes[name] = rewritten
    return changes


def pin(root: Path, ref: str) -> dict[str, str]:
    """Write the new references; returns the files that changed."""

    changes = pinned(root, ref)
    for name, text in changes.items():
        (root / name).write_text(text, encoding="utf-8")
    return changes


def git_tags(root: Path) -> list[str] | None:
    """The ``v*`` tags of this checkout, or ``None`` when git cannot tell."""

    try:
        result = subprocess.run(  # noqa: S603 - fixed arguments, our own repository
            ["git", "tag", "--list", "v*"],  # noqa: S607 - git is on PATH for developers/CI
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if result.returncode != 0:
        return None
    return [line.strip() for line in result.stdout.splitlines() if line.strip()]


def cli_tags(root: Path, value: str | None) -> Sequence[str] | None:
    """``--tags a,b`` for a test or a release, or the checkout's own tags."""

    if value is None:
        return git_tags(root)
    return [item.strip() for item in value.split(",") if item.strip()]
