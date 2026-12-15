#!/usr/bin/env python3
"""Arranque del servidor MCP del paquete: `python3 ${PLUGIN_ROOT}/runtime/arranque.py`.

Es el único punto de entrada que conoce `mcp.json`. No importa nada de fuera de la
biblioteca estándar, así que el paquete funciona con el Python que ya haya en el
ordenador, sin instalar dependencias del paquete.
"""

from __future__ import annotations

import os
import sys

AQUI = os.path.dirname(os.path.abspath(__file__))
if AQUI not in sys.path:
    sys.path.insert(0, AQUI)

from proxy import main  # noqa: E402 - después de ajustar sys.path, a propósito

if __name__ == "__main__":
    raise SystemExit(main())
