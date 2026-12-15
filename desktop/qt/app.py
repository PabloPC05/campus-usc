"""Ventana Qt desde el árbol de fuentes: la implementación vive en el paquete.

El empaquetado no ejecuta este archivo: llama a `campus-usc-acceso`, que usa
`campus_usc_core.onboarding.qt_window` si Qt está instalado y la ventana Tk si no. Esto existe
para trabajar desde el checkout sin instalar el paquete.
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "core" / "src"))
sys.path.insert(0, str(ROOT / "src"))

from campus_usc_core.onboarding.qt_window import main  # noqa: E402

if __name__ == "__main__":
    raise SystemExit(main())
