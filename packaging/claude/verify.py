#!/usr/bin/env python3
"""Comprueba un ``.mcpb`` ya construido, sin fiarse de quien lo construyó.

    python3 packaging/claude/verify.py --bundle dist/campus-usc-mcp-darwin-arm64-0.11.0.mcpb
    python3 packaging/claude/verify.py --bundle … --idle 3 --run

Comprueba el contrato, no el resultado del build:

* el ZIP abre y ``manifest.json`` está en la raíz, no dentro de una carpeta;
* el manifiesto cumple lo que exige el esquema, y además lo que el validador oficial de 2.1.2
  **no** mira (variables no permitidas, rutas absolutas);
* ``entry_point`` existe de verdad dentro del ZIP;
* no entra basura de build (``__pycache__``, ``.git``, tests, árboles de ``node_modules``);
* no entra ningún navegador (Playwright/Chromium), que es lo que mantiene el paquete pequeño;
* el ejecutable de arranque lleva permiso de ejecución en el ZIP;
* con ``--run``, se extrae a un directorio temporal y se le habla MCP por stdio.

Lo que **no** puede comprobar: que Claude Desktop lo instale y lo cargue. Eso necesita la
aplicación real, y este trabajo no la toca.
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
MOTOR = HERE.parent / "motor"
for entry in (str(HERE), str(MOTOR)):
    if entry not in sys.path:
        sys.path.insert(0, entry)

import manifest as mf  # noqa: E402
import measure  # noqa: E402
import protocol  # noqa: E402
import targets as t  # noqa: E402

BASURA = ("__pycache__/", ".git/", ".pytest_cache/", ".ruff_cache/", "node_modules/.bin/")
BASURA_SUFIJOS = (".pyc", ".pyo", ".orig", ".rej")
NAVEGADORES = ("playwright", "pyppeteer", "chromium", "selenium")
SECRETOS = (
    "cookies.json",
    "moodlesession",
    "secrets.json",
    "credentials.json",
    "id_rsa",
    ".env",
)


def _fail(problems: list[str], message: str) -> None:
    problems.append(message)


def extract_with_modes(archive: zipfile.ZipFile, root: Path) -> int:
    """Extrae el ZIP respetando los permisos Unix que lleva dentro.

    ``zipfile.extractall`` los ignora: deja todo en 0644 y el intérprete incluido da
    «Permission denied» al arrancar. El formato MCPB sí guarda el modo en los atributos
    externos del ZIP (y el cargador oficial vuelve a aplicarlo), así que aquí se replica lo
    que hace un extractor correcto. Devuelve cuántos ficheros quedaron ejecutables.

    Que este paso haga falta es la limitación más importante del paquete: si el anfitrión
    extrae sin restaurar modos, el bundle no arranca. Con la aplicación real no se puede
    comprobar desde aquí.
    """

    executable = 0
    for info in archive.infolist():
        if info.is_dir():
            continue
        target = root / info.filename
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(archive.read(info.filename))
        mode = (info.external_attr >> 16) & 0o777
        if mode:
            target.chmod(mode)
            if mode & 0o111:
                executable += 1
    return executable


def verify(bundle: Path, *, run: bool = False, idle: float = 0.0) -> tuple[list[str], dict]:
    problems: list[str] = []
    report: dict = {"bundle": bundle.name, "bytes": 0}

    if not bundle.is_file():
        return [f"no existe {bundle}"], report
    report["bytes"] = bundle.stat().st_size
    if not zipfile.is_zipfile(bundle):
        return ["el .mcpb no es un ZIP válido"], report

    with zipfile.ZipFile(bundle) as archive:
        infos = archive.infolist()
        names = {info.filename for info in infos}
        report["entries"] = len(infos)

        if t.BUNDLE_MANIFEST not in names:
            return [
                "manifest.json no está en la raíz del ZIP "
                "(un .mcpb con todo dentro de una carpeta no se instala)"
            ], report

        document = json.loads(archive.read(t.BUNDLE_MANIFEST).decode("utf-8"))
        report["manifest"] = {
            "name": document.get("name"),
            "version": document.get("version"),
            "server_type": (document.get("server") or {}).get("type"),
            "entry_point": (document.get("server") or {}).get("entry_point"),
            "platforms": (document.get("compatibility") or {}).get("platforms"),
        }

        for problem in mf.validate(document, files=names):
            _fail(problems, problem)

        for name in sorted(names):
            lowered = name.lower()
            if any(part in lowered for part in BASURA) or lowered.endswith(BASURA_SUFIJOS):
                _fail(problems, f"basura de build dentro del paquete: {name}")
            if any(bad in lowered for bad in NAVEGADORES):
                _fail(problems, f"navegador dentro del paquete: {name}")
            if any(bad in lowered for bad in SECRETOS):
                _fail(problems, f"nombre sospechoso de secreto: {name}")

        entry = (document.get("server") or {}).get("entry_point") or ""
        info = next((item for item in infos if item.filename == entry), None)
        if info is None:
            _fail(problems, f"el entry_point no está en el ZIP: {entry!r}")
        else:
            mode = (info.external_attr >> 16) & 0o777
            report["entry_point_mode"] = oct(mode)
            if not mode & 0o111:
                _fail(
                    problems,
                    f"el entry_point no lleva permiso de ejecución en el ZIP ({oct(mode)}): "
                    "al extraerlo, el servidor no arrancaría",
                )

        config = (document.get("server") or {}).get("mcp_config") or {}
        command = str(config.get("command") or "")
        # El comando puede llevar ${__dirname}: dentro del ZIP es una ruta relativa.
        inside = command.replace("${__dirname}/", "").replace("${__dirname}", "")
        inside = inside.replace("${/}", "/").replace("${pathSeparator}", "/")
        if inside and inside != command or (inside and not inside.startswith("/")):
            target = next((item for item in infos if item.filename == inside), None)
            if target is None:
                _fail(problems, f"el comando del manifiesto no está en el paquete: {command!r}")
            else:
                mode = (target.external_attr >> 16) & 0o777
                if not mode & 0o111:
                    _fail(
                        problems,
                        f"el comando {inside!r} no es ejecutable dentro del ZIP ({oct(mode)})",
                    )
        env = config.get("env") or {}
        if (document.get("server") or {}).get("type") == "python" and "PYTHONHOME" not in env:
            _fail(
                problems,
                "un bundle python sin PYTHONHOME explícito hereda el del cliente y el "
                "intérprete incluido no encuentra su biblioteca estándar",
            )

        if run:
            with tempfile.TemporaryDirectory(prefix="campus-mcpb-verify-") as work:
                root = Path(work)
                report["executable_entries"] = extract_with_modes(archive, root)
                probe = protocol.run_probe(
                    root,
                    document,
                    timeout=180.0,
                    idle_seconds=idle,
                    extra_env={"PYTHONHOME": "/nonexistent", "PYTHONPATH": "/nonexistent"},
                )
                report["probe"] = {
                    "protocol_version": probe.protocol_version,
                    "server": probe.server_info,
                    "tools": len(probe.tools),
                    "resources": len(probe.resources),
                    "prompts": len(probe.prompts),
                    "timings": probe.timings,
                    "metrics": probe.metrics,
                    "stdout_clean": probe.clean,
                }
                if not probe.clean:
                    _fail(
                        problems,
                        "el servidor escribió algo que no es protocolo en stdout: "
                        f"{probe.non_protocol_lines[:3]}",
                    )
    return problems, report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Comprueba un .mcpb de Claude Desktop")
    parser.add_argument("--bundle", required=True)
    parser.add_argument("--run", action="store_true", help="Extráelo y habla MCP con él")
    parser.add_argument("--idle", type=float, default=0.0, help="Segundos de silencio a medir")
    parser.add_argument("--json", action="store_true", help="Informe en JSON")
    args = parser.parse_args(argv)

    problems, report = verify(Path(args.bundle), run=args.run, idle=args.idle)

    if args.json:
        report["problems"] = problems
        print(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True))
    else:
        print(f"· {report['bundle']}")
        print(f"  tamaño: {measure.human_bytes(report['bytes'])}")
        manifest = report.get("manifest") or {}
        print(
            f"  manifiesto: {manifest.get('name')} {manifest.get('version')} · "
            f"tipo {manifest.get('server_type')} · platforms {manifest.get('platforms')}"
        )
        if "entry_point_mode" in report:
            print(f"  entry_point: {manifest.get('entry_point')} ({report['entry_point_mode']})")
        probe = report.get("probe")
        if probe:
            print(
                f"  protocolo: {probe['protocol_version']} · {probe['tools']} herramientas · "
                f"stdout limpio: {probe['stdout_clean']}"
            )
            print(f"  arranque: {probe['timings']}")
            if probe.get("metrics"):
                print(f"  proceso: {probe['metrics']}")
        if problems:
            print(f"\n  {len(problems)} problema(s):")
            for problem in problems:
                print(f"    - {problem}")
        else:
            print("\n  Sin problemas en lo que se puede comprobar sin la aplicación real.")
    return 1 if problems else 0


if __name__ == "__main__":
    raise SystemExit(main())
