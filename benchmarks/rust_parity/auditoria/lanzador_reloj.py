"""El oráculo con el reloj fijado, para poder compararlo con el piloto en el mismo instante.

El arnés ya arranca el oráculo con el transporte HTTP redirigido (`arnes.lanzador`), pero
no le fija el reloj. Y el piloto sí tiene reloj fijo (`CAMPUS_USC_RS_AHORA`): los dorados de
#43 se generaron a `1_765_000_000` (2025-12-15T10:26:40Z), que es el instante para el que se
escribieron las fixtures.

Comparar dos servidores con relojes distintos hace que `list_pending_work` salga vacío en los
dos lados —la máquina de hoy está un año por delante de las fixtures— y el arnés lo marca,
con razón, como «vacuo». Eso no mide paridad: mide que el calendario avanzó.

Este lanzador fija el mismo instante en los dos lados y lo dice en el informe. No toca el
producto: parchea `time.time` en el proceso del oráculo, igual que `arnes.lanzador` parchea
`httpx`. Nada de lo que se mide depende de la hora real de la máquina.
"""

from __future__ import annotations

import argparse
import datetime
import sys
import time

#: 2025-12-15T10:26:40Z: el `ahora` con el que se generaron los dorados de #43.
AHORA = 1_765_000_000


class _InstanteFijo(datetime.datetime):
    """`datetime.now()` devolviendo siempre el mismo instante.

    No basta con parchear `time.time`: el motor pregunta por `datetime.now(MADRID)` para
    decidir qué está retrasado y qué cae dentro de los próximos días. Con el reloj real,
    un año después de las fixtures, todos los eventos quedan fuera y el caso sale vacío en
    los dos lados, que no mide paridad sino el paso del calendario.
    """

    @classmethod
    def now(cls, tz=None):  # noqa: ANN001, ANN206 - firma de la biblioteca
        base = datetime.datetime.fromtimestamp(_FIJO, tz=datetime.UTC)
        return base if tz is None else base.astimezone(tz)

    @classmethod
    def utcnow(cls):  # noqa: ANN206
        return datetime.datetime.fromtimestamp(_FIJO, tz=datetime.UTC).replace(tzinfo=None)

    @classmethod
    def today(cls):  # noqa: ANN206
        return cls.now()


_FIJO = 0.0


def instalar(puerto: int, ahora: int) -> None:
    """Redirige el transporte como el arnés y congela el reloj de las dos maneras."""

    global _FIJO  # noqa: PLW0603 - es el punto de instalación, no estado compartido
    from arnes.lanzador import instalar as instalar_transporte

    instalar_transporte(puerto)
    _FIJO = float(ahora)
    time.time = lambda: _FIJO  # type: ignore[assignment]
    time.time_ns = lambda: ahora * 1_000_000_000  # type: ignore[assignment]
    # Antes de importar `mcp_usc`: sus módulos hacen `from datetime import datetime` y una
    # copia posterior del nombre no vería este cambio.
    datetime.datetime = _InstanteFijo  # type: ignore[misc]


def main() -> None:
    parser = argparse.ArgumentParser(description="Oráculo Python con Campus sintético y reloj fijo")
    parser.add_argument("--puerto", type=int, required=True)
    parser.add_argument("--ahora", type=int, default=AHORA)
    argumentos = parser.parse_args()
    instalar(argumentos.puerto, argumentos.ahora)

    from mcp_usc.cli import main as cli_main

    sys.argv = ["mcp-usc", "serve", "--transport", "stdio"]
    cli_main()


if __name__ == "__main__":
    main()
