#!/usr/bin/env python3
"""Check that the internal references of this repository are one immutable, published ref.

    python3 ci/comprobar_dependencias_internas.py
    python3 ci/comprobar_dependencias_internas.py --ref v0.11.0   # what a release builds

It fails when:

* a reference points at a branch and there is already a published ``v*`` tag (from then on,
  installing the same file twice could give different sources);
* the four pieces disagree on the ref (a wheel would be built from two different commits);
* the ref is a tag that does not exist;
* ``instalar.py`` names a different ref than the packages it installs.

With no tags at all — an unreleased repository, or a shallow CI checkout — a branch reference
is accepted, because there is no tag to point at yet. That is the only case in which it is.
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
    parser.add_argument("--ref", default=None, help="La referencia que se va a publicar")
    parser.add_argument("--tags", default=None, help="Etiquetas existentes (coma), para pruebas")
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    root = Path(args.root)
    tags = interno.cli_tags(root, args.tags)
    problems = interno.check(root, tags=tags, expected=args.ref)
    refs = sorted({reference.ref for reference in interno.references(root)})
    for problem in problems:
        print(f"  MAL  {problem}", file=sys.stderr)
    if problems:
        return 1
    known = "sin etiquetas visibles" if not tags else ", ".join(tags)
    print(f"  Bien: todas las piezas vienen de {' + '.join(refs)} ({known}).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
