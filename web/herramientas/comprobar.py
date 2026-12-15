"""Comprueba el sitio: enlaces, accesibilidad básica y reglas del proyecto.

Uso:

    python3 web/herramientas/comprobar.py

Sale con 1 si hay algún problema, y los enumera con el archivo y el motivo.
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import comprobar_sitio  # noqa: E402

if __name__ == "__main__":
    raise SystemExit(comprobar_sitio.main())
