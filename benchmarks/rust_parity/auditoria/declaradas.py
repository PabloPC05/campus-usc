"""Diferencias que el piloto ya declaró por escrito, con su fuente y su estado real.

Una diferencia declarada no deja de existir: cambia de categoría. Se cuenta como aviso y se
publica con el enlace al documento que la declara, para que nadie tenga que fiarse de la
memoria de una conversación.

Y cuando la declaración no coincide con lo que hace el código, se dice también: eso es un
defecto de documentación, y es más caro que el defecto en sí, porque quien lea el ledger se
creerá cubierto.
"""

from __future__ import annotations

from typing import Any

#: `herramienta` → patrón de ruta → {motivo, fuente, correcta}
DECLARADAS: dict[str, list[dict[str, str]]] = {
    "simulate_grade": [
        {
            "ruta": r"\$\.llamadas\[\d+\]\.(texto|familia|campo|contenido)",
            "motivo": (
                "la validación de argumentos no la hace pydantic: el mensaje es propio y la "
                "familia y el campo no coinciden con los del oráculo"
            ),
            "fuente": "rust/docs/PARITY-LEDGER.md, tabla de desviaciones conocidas",
            "declaracion": (
                "el ledger dice que «se usa el mensaje del oráculo para el caso equivalente»; "
                "en el cable el piloto contesta «parts necesita al menos una parte con su "
                "peso», así que la declaración no se cumple"
            ),
        }
    ],
}


def buscar(herramienta: str, ruta: str) -> dict[str, str] | None:
    """La declaración que cubre esa ruta, si existe."""

    import re

    for entrada in DECLARADAS.get(herramienta, []):
        if re.search(entrada["ruta"], ruta):
            return entrada
    return None


def resumen() -> list[dict[str, Any]]:
    """La tabla que va al informe, sin depender de que haya diferencias."""

    return [
        {"herramienta": herramienta, **entrada}
        for herramienta, entradas in sorted(DECLARADAS.items())
        for entrada in entradas
    ]


__all__ = ["DECLARADAS", "buscar", "resumen"]
