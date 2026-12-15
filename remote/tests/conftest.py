"""Deja importables las herramientas de `remote/` desde sus pruebas."""

from __future__ import annotations

import sys
from pathlib import Path

REMOTE = Path(__file__).resolve().parents[1]
PAQUETE = REMOTE / "paquete-demo"

for ruta in (REMOTE, PAQUETE):
    if str(ruta) not in sys.path:
        sys.path.insert(0, str(ruta))
