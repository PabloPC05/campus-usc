"""Waits until GitHub serves this commit in the channel that moves — and only in that one.

The installer a student runs comes from a release asset: a tag, which does not move, with the
sha256 of its ``instalar.py`` written into the bootstrap itself. There is nothing to wait for
there. The channel that *does* move is the development one (``--desarrollo``): the raw
``instalar.py`` and the branch zip. GitHub caches both for some minutes after a push, and a check
that installed what was there before the push would be testing the previous version.

The raw installer is read **at the commit**, never from ``main``: pinning the read is what makes
this a check of this push instead of a check of whatever the branch says now. Without
``GITHUB_SHA`` there is no commit to check, so it says so instead of guessing a ref.
"""

from __future__ import annotations

import io
import os
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

RAW = "https://raw.githubusercontent.com/PabloPC05/campus-usc/{ref}/instalar.py"
ZIP = "https://github.com/PabloPC05/campus-usc/archive/refs/heads/main.zip"


def fetch(url: str) -> bytes:
    with urllib.request.urlopen(f"{url}?t={time.time()}", timeout=60) as response:
        return response.read()


def main() -> int:
    local = Path(__file__).resolve().parents[1].joinpath("instalar.py").read_bytes()
    sha = os.environ.get("GITHUB_SHA", "").strip()
    if not sha:
        print("Sin GITHUB_SHA no hay commit que comprobar: no adivino una rama.", file=sys.stderr)
        return 1
    for attempt in range(60):
        raw_ok = fetch(RAW.format(ref=sha)).replace(b"\r\n", b"\n") == local.replace(b"\r\n", b"\n")
        zip_ok = sha.encode() in zipfile.ZipFile(io.BytesIO(fetch(ZIP))).comment
        if raw_ok and zip_ok:
            print(f"GitHub ya sirve {sha[:12]} (intento {attempt + 1}).")
            return 0
        time.sleep(15)
    print("GitHub sigue sirviendo otra versión tras 15 minutos.")
    return 1


if __name__ == "__main__":
    sys.exit(main())
