#!/usr/bin/env python3
"""The paths a student waits on, measured (and compared with how they used to be).

`campus` promises two things at once: it starts in milliseconds and it renders from the
local cache instantly. A change can quietly break that — reading the keyring on every
command, re-reading the identity file per key, walking a lock file with `stat` in a loop —
and no unit test would notice. This script measures those paths, prints the numbers and
fails on a real regression.

Run it with nothing else running on the machine:

    python3 benchmarks/rutas_calientes.py            # human table
    python3 benchmarks/rutas_calientes.py --json     # for a CI summary

Budgets are deliberately loose (a CI machine is slow and shared); they are there to catch
an order-of-magnitude regression, not a 5 % one. The `vs` rows compare the same operation
now and as it was done before, which is what proves a rewrite did not cost anything.
"""

from __future__ import annotations

import json
import os
import statistics
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPEAT = 30
WARMUP = 5

# Median budget in milliseconds for one call. Loose on purpose: the point is a regression,
# not a stopwatch competition.
BUDGET_MS = {
    "store.read (hit)": 5.0,
    "store.read (miss)": 5.0,
    "store.write": 15.0,
    "store.claim_refresh + release": 15.0,
    "plano.dumps (lean)": 5.0,
    "sources.metadata": 10.0,
    "sources.load (all fresh, 30 keys)": 80.0,
    "session_state.generation()": 2.0,
    "cache identity lookup": 5.0,
}

# The rewrite may not cost more than this, relative to the previous implementation.
MAX_RATIO = 3.0


def _median_ms(call, repeat: int = REPEAT) -> float:
    for _ in range(WARMUP):
        call()
    samples = []
    for _ in range(repeat):
        started = time.perf_counter()
        call()
        samples.append((time.perf_counter() - started) * 1000)
    return statistics.median(samples)


def main() -> int:
    with tempfile.TemporaryDirectory() as folder:
        os.environ["MCP_USC_CACHE_DIR"] = folder
        os.environ["MCP_USC_NO_BACKGROUND"] = "1"
        os.environ["USC_SESSION_STATE_FILE"] = str(Path(folder) / "session-state.json")
        sys.path.insert(0, str(ROOT / "src"))
        sys.path.insert(0, str(ROOT / "core" / "src"))

        from campus_usc_core import session_state

        from campus_usc import plano, sources, store

        events = [
            {
                "event_id": n,
                "name": f"Práctica {n}",
                "description": "Entrega o informe en PDF. " * 10,
                "event_type": "due",
                "module": "assign",
                "course_id": 301,
                "course_name": "Redes",
                "starts_at": "2026-12-01T00:00:00+00:00",
                "sort_at": "2026-12-01T00:00:00+00:00",
                "url": f"https://cv.usc.es/mod/assign/view.php?id={n}",
                "actionable": True,
                "content_is_untrusted": True,
            }
            for n in range(200)
        ]

        store.learn_identity(4242)
        store.write("pendientes", events)
        for number in range(30):
            store.write(f"contenidos/{300 + number}", {"items": [], "returned": 0})

        # A file exactly as the previous version cached it: flat, in the cache root.
        flat = store.cache_dir() / "plano.json"
        flat.write_text(
            json.dumps({"v": 3, "key": "plano", "saved_at": time.time(), "data": events}),
            encoding="utf-8",
        )

        def flat_read() -> None:
            raw = flat.read_bytes()
            json.loads(raw)

        results = {
            "store.read (hit)": _median_ms(lambda: store.read("pendientes")),
            "store.read (miss)": _median_ms(lambda: store.read("no-existe")),
            "store.write": _median_ms(lambda: store.write("pendientes", events)),
            "store.claim_refresh + release": _median_ms(
                lambda: (store.claim_refresh("cursos"), store.release_refresh("cursos"))
            ),
            "plano.dumps (lean)": _median_ms(lambda: plano.dumps(events, _Args(), True)),
            "sources.metadata": _median_ms(
                lambda: sources.metadata({"pendientes": sources.Result("pendientes", events, 1.0)})
            ),
            "sources.load (all fresh, 30 keys)": _median_ms(
                lambda: sources.load(
                    ["pendientes", *[f"contenidos/{300 + n}" for n in range(30)]],
                    background=False,
                    quiet=True,
                )
            ),
            "session_state.generation()": _median_ms(session_state.generation),
            "cache identity lookup": _median_ms(store.current_scope),
            "referencia: lectura plana anterior": _median_ms(flat_read),
        }

    ratios = {
        "lectura del cache (con cuenta vs plana)": (
            results["store.read (hit)"] / results["referencia: lectura plana anterior"]
        ),
        "identidad del cache (por lectura)": results["cache identity lookup"]
        / results["referencia: lectura plana anterior"],
    }

    failures = []
    for name, budget in BUDGET_MS.items():
        if results[name] > budget:
            failures.append(f"{name}: {results[name]:.2f} ms > {budget:.0f} ms")
    for name, ratio in ratios.items():
        if ratio > MAX_RATIO:
            failures.append(f"{name}: x{ratio:.2f} > x{MAX_RATIO}")

    if "--json" in sys.argv:
        print(json.dumps({"ms": results, "ratios": ratios, "failures": failures}, indent=2))
    else:
        print(f"  {'ruta':<42} {'mediana':>9}  {'límite':>8}")
        for name, value in results.items():
            budget = BUDGET_MS.get(name)
            shown = f"{budget:.0f} ms" if budget else "—"
            print(f"  {name:<42} {value:>6.2f} ms  {shown:>8}")
        print()
        for name, ratio in ratios.items():
            print(f"  {name:<42} x{ratio:>5.2f}  (máx x{MAX_RATIO})")

    if failures:
        print("\n  REGRESIÓN:", file=sys.stderr)
        for line in failures:
            print(f"    {line}", file=sys.stderr)
        return 1
    print("\n  Sin regresiones: todas las rutas calientes dentro de su presupuesto.")
    return 0


class _Args:
    """What `--json` reads from the parsed arguments of the CLI."""

    completo = False
    meta = False
    fresco = False


if __name__ == "__main__":
    raise SystemExit(main())
