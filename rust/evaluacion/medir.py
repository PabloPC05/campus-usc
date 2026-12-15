"""Mide una sonda ya compilada: RSS en reposo y pico, sin tocar nada más.

    cargo build --release   # en slint/ y en iced/
    python3 rust/evaluacion/medir.py
"""

from __future__ import annotations

import json
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROBES = {
    "slint": HERE / "slint" / "target" / "release" / "slint-probe",
    "iced": HERE / "iced" / "target" / "release" / "iced-probe",
}


def measure(binary: Path) -> dict[str, object]:
    if not binary.exists():
        return {"binary": str(binary), "error": "no compilado"}
    process = subprocess.Popen([str(binary)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    samples: list[int] = []
    for _ in range(30):
        out = subprocess.run(
            ["ps", "-o", "rss=", "-p", str(process.pid)], capture_output=True, text=True
        ).stdout.strip()
        if out.isdigit():
            samples.append(int(out))
        time.sleep(0.05)
    process.kill()
    process.wait()
    return {
        "binary": binary.name,
        "size_kb": binary.stat().st_size // 1024,
        "idle_rss_kb": samples[len(samples) // 2] if samples else None,
        "peak_rss_kb": max(samples) if samples else None,
    }


print(json.dumps({name: measure(path) for name, path in PROBES.items()}, indent=2, sort_keys=True))
