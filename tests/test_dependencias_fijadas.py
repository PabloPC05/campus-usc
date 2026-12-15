"""Every declared dependency has an exact pin in `constraints.txt`.

`pyproject.toml` keeps generous ranges so `campus` does not fight with what is already
installed; `constraints.txt` fixes the combination that is tested and built. If someone
adds a dependency (or renames one) without pinning it, the two drift apart and the build
is no longer reproducible, so this test fails before that reaches `main`.
"""

from __future__ import annotations

import re
import tomllib
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
PACKAGES = ("core", "mcp", ".", "modulos/horarios")
_LOCAL = {"campus-usc", "campus-usc-core", "mcp-usc", "campus-usc-horarios"}
_NAME = re.compile(r"^\s*([A-Za-z0-9][A-Za-z0-9._-]*)")


def _normalise(name: str) -> str:
    return name.strip().casefold().replace("_", "-").replace(".", "-")


def _pins() -> dict[str, str]:
    pins: dict[str, str] = {}
    for line in (ROOT / "constraints.txt").read_text(encoding="utf-8").splitlines():
        text = line.split("#", 1)[0].strip()
        if not text:
            continue
        name, _, version = text.partition("==")
        pins[_normalise(name)] = version.strip()
    return pins


def _declared() -> dict[str, list[str]]:
    """Requirement name -> the packages that declare it (URL and local ones skipped)."""

    found: dict[str, list[str]] = {}
    for package in PACKAGES:
        document = tomllib.loads((ROOT / package / "pyproject.toml").read_text(encoding="utf-8"))
        project = document["project"]
        requirements = list(project.get("dependencies") or [])
        for extra in (project.get("optional-dependencies") or {}).values():
            requirements += list(extra)
        for requirement in requirements:
            if "@" in requirement:  # a URL or a path: it is this repository
                continue
            match = _NAME.match(requirement)
            if match is None:
                continue
            name = _normalise(match.group(1))
            if name in _LOCAL:
                continue
            found.setdefault(name, []).append(package)
    return found


def test_constraints_pins_every_declared_dependency():
    pins = _pins()
    missing = {name: packages for name, packages in _declared().items() if name not in pins}
    assert not missing, f"sin versión fijada en constraints.txt: {missing}"


def test_every_constraint_is_an_exact_version():
    pins = _pins()
    assert pins, "constraints.txt está vacío"
    vague = {name: version for name, version in pins.items() if not version}
    assert not vague, f"pins sin versión exacta: {vague}"
    for name, version in pins.items():
        assert re.fullmatch(r"[0-9][^\s]*", version), f"{name}=={version} no es una versión"


def test_constraints_cover_the_transitive_graph_too():
    """Not just the direct ones: the resolved graph is what makes a build reproducible."""

    pins = _pins()
    for expected in ("httpx", "beautifulsoup4", "keyring", "platformdirs", "pypdf", "websockets"):
        assert expected in pins, expected


@pytest.mark.parametrize("package", PACKAGES)
def test_each_package_declares_a_python_floor(package):
    document = tomllib.loads((ROOT / package / "pyproject.toml").read_text(encoding="utf-8"))
    requires = document["project"]["requires-python"]
    assert requires == ">=3.11"
