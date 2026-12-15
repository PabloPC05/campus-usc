#!/usr/bin/env python3
"""Construye la release dos veces y compara los bytes, manifiesto incluido.

Una distribución solo es de fiar si las mismas fuentes dan el mismo fichero: quien construya
`campus-usc-core` desde este commit tiene que obtener el wheel cuyo sha256 está publicado, no uno
distinto cada día. Con ``SOURCE_DATE_EPOCH`` fijo el build es determinista, y el manifiesto
(``artefactos.json``) no lleva fecha, así que dos builds del mismo commit dan el mismo manifiesto:
eso es lo que permite comprobar una release años después y volver a una versión concreta.

    python3 ci/comprobar_reproducibilidad.py
"""

from __future__ import annotations

import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import distribucion  # noqa: E402 - after the path is ready

ROOT = Path(__file__).resolve().parent.parent


def _construir(carpeta: Path) -> dict[str, str]:
    """The whole release as it would be published: files, manifest, notes and checksums."""

    version = distribucion.version_unica(ROOT)
    distribucion.construir(ROOT, carpeta, distribucion.EPOCH_POR_DEFECTO)
    # El instalador fijado también cuenta: si dos builds del mismo commit dieran un `instalar.sh`
    # distinto, el sha256 que se publica no diría qué se ejecuta al instalar.
    distribucion.escribir_bootstrap(ROOT, carpeta, f"v{version}")
    manifiesto = distribucion.manifiesto(ROOT, carpeta, ref=f"v{version}", commit="0" * 40)
    distribucion.escribir_manifiesto(manifiesto, carpeta)
    distribucion.escribir_notas(manifiesto, carpeta)
    distribucion.escribir_checksums(carpeta)
    return {path.name: distribucion.digests(path) for path in sorted(carpeta.iterdir())}


def main() -> int:
    failures: list[str] = []
    with tempfile.TemporaryDirectory() as first, tempfile.TemporaryDirectory() as second:
        one = _construir(Path(first))
        two = _construir(Path(second))
        if set(one) != set(two):
            failures.append(
                f"los dos builds no producen los mismos ficheros: {sorted(set(one) ^ set(two))}"
            )
        for name in sorted(set(one) & set(two)):
            if one[name] != two[name]:
                failures.append(f"{name} cambia entre dos builds")
            else:
                print(f"  igual  {name}  {one[name][:16]}")
    if failures:
        for line in failures:
            print(f"  DISTINTO  {line}", file=sys.stderr)
        return 1
    print(
        "  Reproducible: los cuatro wheels, los cuatro sdists, el manifiesto y los hashes "
        "salen iguales dos veces."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
