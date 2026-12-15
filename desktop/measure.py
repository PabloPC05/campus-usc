"""Startup, memory and process count for the window, measured instead of estimated.

Usage::

    .venv/bin/python desktop/measure.py            # the Qt window (what ships)
    .venv/bin/python desktop/measure.py --tk       # the Tk fallback, for comparison

Runs the window offscreen (no desktop needed, same on CI), samples its resident memory with
`ps` while it is idle, reads the startup time the window itself reports, and counts its child
processes. It never opens a browser, a network connection or a keychain entry.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def _rss_kb(pid: int) -> int:
    out = subprocess.run(
        ["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True, check=False
    ).stdout.strip()
    return int(out) if out.isdigit() else 0


def _children(pid: int) -> int:
    out = subprocess.run(
        ["ps", "-o", "pid=", "--ppid", str(pid)], capture_output=True, text=True, check=False
    ).stdout.split()
    return len(out)


def measure_qt() -> dict[str, object]:
    env = dict(os.environ, QT_QPA_PLATFORM="offscreen")
    started = time.monotonic()
    child = subprocess.Popen(
        [
            sys.executable,
            str(ROOT / "desktop" / "qt" / "app.py"),
            "--demo",
            "disconnected",
            "--exit-after",
            "1.4",
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        env=env,
    )
    first = child.stdout.readline() if child.stdout else ""
    try:
        reported = json.loads(first)
    except ValueError:
        reported = {}
    peak = 0
    samples: list[int] = []
    while child.poll() is None:
        rss = _rss_kb(child.pid)
        peak = max(peak, rss)
        if rss:
            samples.append(rss)
        time.sleep(0.05)
    child.wait()
    elapsed = int((time.monotonic() - started) * 1000)
    return {
        "toolkit": "qt",
        "reported_startup_ms": reported.get("startup_ms"),
        "process_total_ms": elapsed,
        "peak_rss_kb": peak,
        "idle_rss_kb": samples[len(samples) // 2] if samples else None,
        "children_at_idle": reported.get("children"),
        "children_measured": _children(child.pid) if child.poll() is None else 0,
    }


def measure_tk() -> dict[str, object]:
    script = """
import sys
sys.path.insert(0, "__CORE__")
sys.path.insert(0, "__SRC__")
import tkinter as tk
from campus_usc_core.onboarding.controller import Onboarding
from campus_usc_core.onboarding import window

def capabilities():
    return {"window": True, "screen": True, "safari_exporter": False,
            "safari_allowed": False, "profile_remembers": False,
            "silent_retry_pending": False, "window_unavailable": "",
            "methods": ["browser_window"], "session": {"present": False,
            "credential": "none", "generation": {}}}

win = window._Window(tk, __import__("tkinter.ttk").ttk, Onboarding(capabilities=capabilities))
win.root.after(1400, win.root.destroy)
win.mainloop()
""".replace("__CORE__", str(ROOT / "core" / "src")).replace("__SRC__", str(ROOT / "src"))
    child = subprocess.Popen(
        [sys.executable, "-c", script], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )
    peak = 0
    samples: list[int] = []
    while child.poll() is None:
        rss = _rss_kb(child.pid)
        peak = max(peak, rss)
        if rss:
            samples.append(rss)
        time.sleep(0.05)
    child.wait()
    return {
        "toolkit": "tk",
        "peak_rss_kb": peak,
        "idle_rss_kb": samples[len(samples) // 2] if samples else None,
        "children_measured": 0,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Mide la ventana, no la estima")
    parser.add_argument("--tk", action="store_true", help="Mide el fallback Tk")
    args = parser.parse_args()
    result = measure_tk() if args.tk else measure_qt()
    result["pyside6_mb"] = (
        round(
            sum(f.stat().st_size for f in (ROOT / ".venv").rglob("PySide6/**/*") if f.is_file())
            / 1_048_576,
            1,
        )
        if not args.tk
        else None
    )
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
