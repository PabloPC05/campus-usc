#!/usr/bin/env python3
"""Apunta las cuatro piezas internas a una versión exacta.

    python3 ci/fijar_dependencias_internas.py --version 0.11.0            # enseña el plan
    python3 ci/fijar_dependencias_internas.py --version 0.11.0 --apply    # escribe

Reescribe la dependencia del motor y del módulo en ``pyproject.toml`` y ``mcp/pyproject.toml``
para que digan ``campus-usc-core==0.11.0`` y ``campus-usc-horarios==0.11.0``, tanto si venían de
una URL de GitHub (el árbol de antes de la primera release) como si pedían otra versión. Sin
``--apply`` no escribe nada: el plan se puede leer antes de tocar el árbol.

La versión de las cuatro piezas no se cambia aquí: subir de versión es una decisión de release
(los cuatro ``pyproject.toml`` y los tres ``__version__``, a la vez). Este script solo se asegura
de que las referencias internas piden esa versión.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import dependencias_internas as interno  # noqa: E402 - after the path is ready

ROOT = Path(__file__).resolve().parent.parent


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Fija las referencias internas a una versión")
    parser.add_argument("--version", required=True, help="La versión de las cuatro piezas (0.11.0)")
    parser.add_argument("--apply", action="store_true", help="Escribe los cambios")
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    root = Path(args.root)
    version = args.version.strip()
    changes = interno.pinned(root, version)
    if not changes:
        print(f"  Ya piden todas la versión {version}: no hay nada que cambiar")
        return 0
    for name in sorted(changes):
        print(f"  {'escribo' if args.apply else 'cambiaría'}  {name}")
    if not args.apply:
        print(f"  (sin --apply no se escribe nada; quedarían en {version})")
        return 0
    interno.pin(root, version)
    print(f"  Hecho: las piezas internas se piden a la versión {version}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
