"""Medir el motor: tamaño, memoria y si de verdad está dormido cuando nadie le habla.

Dos promesas que este proyecto hace y que, si no se miden, son literatura:

* «el paquete no es enorme» → bytes del árbol y del artefacto comprimido;
* «el servidor no gasta nada en reposo» → CPU consumida por el proceso durante una ventana de
  silencio, y memoria residente.

Todo con la biblioteca estándar y ``ps``, que existe en macOS y Linux. **En Windows no hay
``ps``**: allí ``ps_available()`` devuelve falso y las métricas de proceso salen vacías, no
inventadas. El tamaño sí se mide igual en los tres sistemas.
"""

from __future__ import annotations

import shutil
import subprocess
from dataclasses import asdict, dataclass


@dataclass(slots=True)
class TreeStats:
    """Lo que ocupa un directorio, contando bytes reales."""

    files: int
    directories: int
    bytes: int

    @property
    def mebibytes(self) -> float:
        return round(self.bytes / (1024 * 1024), 2)

    def as_dict(self) -> dict[str, object]:
        return {**asdict(self), "mib": self.mebibytes}


def tree_stats(root) -> TreeStats:
    files = 0
    directories = 0
    total = 0
    for path in root.rglob("*"):
        if path.is_symlink():
            continue
        if path.is_dir():
            directories += 1
        elif path.is_file():
            files += 1
            total += path.stat().st_size
    return TreeStats(files=files, directories=directories, bytes=total)


def ps_available() -> bool:
    return shutil.which("ps") is not None


def _ps(pid: int, field: str) -> str | None:
    if not ps_available():
        return None
    result = subprocess.run(
        ["ps", "-p", str(pid), "-o", f"{field}="],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        return None
    return result.stdout.strip() or None


def process_rss_kb(pid: int) -> int | None:
    """Memoria residente del proceso, en KiB, tal y como la da `ps`."""

    value = _ps(pid, "rss")
    if value is None:
        return None
    try:
        return int(value)
    except ValueError:
        return None


def process_cpu_seconds(pid: int) -> float | None:
    """CPU acumulada del proceso. `ps` la da como `[[dd-]hh:]mm:ss[.cc]`."""

    value = _ps(pid, "cputime")
    if not value:
        return None
    days = 0
    text = value
    if "-" in text:
        day_part, _, text = text.partition("-")
        days = int(day_part)
    parts = text.split(":")
    try:
        numbers = [float(part) for part in parts]
    except ValueError:
        return None
    if len(numbers) == 1:
        seconds = numbers[0]
    elif len(numbers) == 2:
        seconds = numbers[0] * 60 + numbers[1]
    else:
        seconds = numbers[0] * 3600 + numbers[1] * 60 + numbers[2]
    return round(days * 86400 + seconds, 3)


def idle_cpu_seconds(pid: int, window: float) -> float | None:
    """CPU que gasta el proceso durante ``window`` segundos sin que nadie le hable.

    Cerca de cero significa que no hay sondeo, ni temporizador, ni hilo repasando nada. Es la
    comprobación que respalda «stdio durmiente».
    """

    import time

    before = process_cpu_seconds(pid)
    if before is None:
        return None
    time.sleep(window)
    after = process_cpu_seconds(pid)
    if after is None:
        return None
    return round(max(after - before, 0.0), 3)


def human_bytes(value: int) -> str:
    """Tamaño legible, con una decimal: suficiente para comparar y no engaña."""

    size = float(value)
    for unit in ("B", "KiB", "MiB", "GiB"):
        if size < 1024 or unit == "GiB":
            return f"{size:.1f} {unit}" if unit != "B" else f"{int(size)} B"
        size /= 1024
    return f"{size:.1f} GiB"
