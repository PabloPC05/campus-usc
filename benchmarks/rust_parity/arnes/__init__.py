"""Arnés diferencial entre el oráculo Python (#34) y el futuro piloto Rust.

Nada de este paquete forma parte del producto: se ejecuta en desarrollo y en CI, habla con
los dos servidores como un cliente MCP más y compara lo que publican. El producto Rust no
puede depender de nada de aquí, y el oráculo Python no se toca: se lanza tal cual.
"""

from __future__ import annotations

__all__ = ["comparar", "informe", "inventario", "medir", "oraculo", "piloto", "transporte_stdio"]
