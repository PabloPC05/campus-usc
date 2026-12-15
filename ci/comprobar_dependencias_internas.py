#!/usr/bin/env python3
"""Comprueba que las cuatro piezas se declaran entre sí por versión exacta, no por una URL.

    python3 ci/comprobar_dependencias_internas.py

Falla cuando:

* una referencia interna es una URL (una rama o un commit: los dos se mueven);
* una referencia interna no es exacta, o no pide la versión de las cuatro;
* las cuatro piezas no declaran la misma versión;
* ``instalar.py`` nombra el zip del repositorio fuera del canal de desarrollo.

La etiqueta de la versión y el commit que se publica los comprueba
``python3 ci/distribucion.py version --ref v0.11.0``.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import dependencias_internas as interno  # noqa: E402 - after the path is ready

ROOT = Path(__file__).resolve().parent.parent


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Comprueba las referencias internas")
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    root = Path(args.root)
    problems = interno.check(root)
    for problem in problems:
        print(f"  MAL  {problem}", file=sys.stderr)
    if problems:
        return 1
    version = interno.versiones(root)
    exactas = sorted(
        {f"{requisito.nombre}{requisito.extras}" for requisito in interno.requisitos(root)}
    )
    print(
        f"  Bien: {', '.join(exactas)} a la misma versión "
        f"({', '.join(f'{name} {value}' for name, value in sorted(version.items()))})."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
