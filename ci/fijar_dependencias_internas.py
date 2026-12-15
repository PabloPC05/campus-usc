#!/usr/bin/env python3
"""Point the four pieces at one immutable ref instead of at «main».

    python3 ci/fijar_dependencias_internas.py --ref v0.11.0            # shows the plan
    python3 ci/fijar_dependencias_internas.py --ref v0.11.0 --apply    # writes it

It rewrites the URLs of ``pyproject.toml``, ``mcp/pyproject.toml``,
``modulos/horarios/pyproject.toml`` and the installer's ``REPO_ZIP`` so every one of them
downloads the same zip. Without ``--apply`` nothing is written: the release workflow prints
the plan first, so a person can see what it would change.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import dependencias_internas as interno  # noqa: E402 - after the path is ready

ROOT = Path(__file__).resolve().parent.parent


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Fija las referencias internas a una etiqueta")
    parser.add_argument("--ref", required=True, help="Etiqueta (v1.2.3), commit o rama")
    parser.add_argument("--apply", action="store_true", help="Escribe los cambios")
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    root = Path(args.root)
    url = interno.archive_url(interno.normalise(args.ref))
    changes = interno.pinned(root, args.ref)
    if not changes:
        print(f"  Ya apuntan todas a {url}")
        return 0
    for name in sorted(changes):
        print(f"  {'escribo' if args.apply else 'cambiaría'}  {name}")
    if not args.apply:
        print(f"  (sin --apply no se escribe nada; el destino es {url})")
        return 0
    interno.pin(root, args.ref)
    print(f"  Hecho: las cuatro piezas se instalan desde {url}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
