#!/usr/bin/env python3
"""Build the four packages twice and compare the bytes.

A distribution is only trustworthy if the same sources give the same file: whoever builds
`campus-usc-core` from this commit must get the wheel whose hash is published, not a
different one every day. With ``SOURCE_DATE_EPOCH`` the build is deterministic, and this
script proves it on every run instead of trusting it.

    python3 ci/comprobar_reproducibilidad.py
"""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGES = ("core", "mcp", ".", "modulos/horarios")
EPOCH = "1700000000"  # a fixed date: the build stamps files with it, so bytes repeat


def _build(package: str, folder: Path) -> list[Path]:
    environment = {**os.environ, "SOURCE_DATE_EPOCH": EPOCH}
    # Each build starts from nothing: a leftover wheel would count as a second package.
    shutil.rmtree(ROOT / package / "dist", ignore_errors=True)
    result = subprocess.run(  # noqa: S603 - our own package, fixed arguments
        [sys.executable, "-m", "hatchling", "build", "-t", "wheel", "-t", "sdist"],
        cwd=ROOT / package,
        env=environment,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        if "hatchling" in result.stderr and "No module named" in result.stderr:
            raise SystemExit(
                "Falta el backend de build. Instálalo fijado: "
                "`uv pip install -c constraints.txt hatchling`"
            )
        raise SystemExit(f"No se pudo construir {package}:\n{result.stderr}")
    built = sorted((ROOT / package / "dist").glob("*"))
    moved = []
    for item in built:
        target = folder / item.name
        shutil.move(str(item), target)
        moved.append(target)
    shutil.rmtree(ROOT / package / "dist", ignore_errors=True)
    return moved


def _digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    failures: list[str] = []
    with tempfile.TemporaryDirectory() as first, tempfile.TemporaryDirectory() as second:
        for package in PACKAGES:
            one = _build(package, Path(first))
            two = _build(package, Path(second))
            names = {path.name for path in one}
            if names != {path.name for path in two}:
                failures.append(f"{package}: los dos builds no producen los mismos ficheros")
                continue
            for path in one:
                other = Path(second) / path.name
                if _digest(path) != _digest(other):
                    failures.append(f"{package}: {path.name} cambia entre dos builds")
                else:
                    print(f"  igual  {path.name}  {_digest(path)[:16]}")
    if failures:
        for line in failures:
            print(f"  DISTINTO  {line}", file=sys.stderr)
        return 1
    print("  Reproducible: los cuatro paquetes dan el mismo wheel y el mismo sdist dos veces.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
