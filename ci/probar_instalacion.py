#!/usr/bin/env python3
"""Instala las cuatro piezas desde los artefactos generados aquí, en un entorno limpio.

Lo que demuestra, en orden:

1. los cuatro wheels y ``constraints.txt`` se construyen desde este checkout
   (``ci/distribucion.py``), con el manifiesto y los hashes de la versión;
2. un entorno virtual **nuevo** (sin nada de este checkout en el ``path``) instala el CLI con uv
   y **sin índice** (``--no-index``): las cuatro piezas solo pueden venir de la carpeta de
   artefactos que se acaba de construir;
3. el mundo de fuera va fijado por ``constraints.txt``, la misma combinación que se prueba;
4. los extras que se piden llegan: ``campus-usc[horarios]==<versión>`` deja instalado
   ``campus_usc_horarios``, y el wheel del CLI pide ``campus-usc-core==<versión>``;
5. el CLI arranca y ``campus --version`` dice esa versión;
6. ningún ``Requires-Dist`` de las cuatro piezas apunta a una URL: una versión publicada no
   depende de un zip que se mueve.

De la red solo salen las dependencias de fuera, a las versiones de ``constraints.txt``: las cuatro
piezas nunca se descargan. Todo ocurre en una carpeta temporal y no toca el ``campus`` instalado
en este equipo (no se usa ``uv tool``, para no pisar el del usuario).

    python3 ci/probar_instalacion.py                 # construye y prueba
    python3 ci/probar_instalacion.py --dist dist     # prueba una carpeta ya construida
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import distribucion  # noqa: E402 - after the path is ready

ROOT = Path(__file__).resolve().parent.parent
VENV = ".venv"


def correr(args: list[str], **kwargs) -> subprocess.CompletedProcess:
    result = subprocess.run(args, capture_output=True, text=True, check=False, **kwargs)
    if result.returncode != 0:
        print("  MAL  " + " ".join(args), file=sys.stderr)
        print(result.stdout[-2000:], file=sys.stderr)
        print(result.stderr[-4000:], file=sys.stderr)
    return result


def de_fuera(root: Path) -> list[str]:
    """The requirements that come from outside this repository, as declared."""

    requirements: list[str] = []
    for paquete in distribucion.PAQUETES:
        project = distribucion.leer_pyproject(root, paquete)
        for requirement in project.get("dependencies") or []:
            text = str(requirement)
            if "@" in text or text.split("=")[0].split("[")[0].strip() in distribucion.INTERNAS:
                continue
            if text not in requirements:
                requirements.append(text)
    return requirements


def python_de(venv: Path) -> Path:
    for name in ("bin/python", "Scripts/python.exe", "Scripts/python"):
        candidate = venv / name
        if candidate.exists():
            return candidate
    raise SystemExit(f"no encuentro el python de {venv}")


def _comprobar(condicion: bool, message: str, failures: list[str]) -> None:
    print(("  Bien  " if condicion else "  MAL   ") + message)
    if not condicion:
        failures.append(message)


def prueba(root: Path, dist: Path, version: str) -> list[str]:
    """Install from ``dist`` in a throwaway venv and check what came out."""

    failures: list[str] = []
    with tempfile.TemporaryDirectory() as folder:
        venv = Path(folder) / VENV
        if correr(["uv", "venv", "--quiet", str(venv)]).returncode != 0:
            return ["no se pudo crear el entorno limpio"]
        python = python_de(venv)

        outside = de_fuera(root)
        # The outer world first, at the pinned versions: only then ours, with no index at all.
        print(f"  Las de fuera, fijadas: {len(outside)} requisitos")
        if (
            correr(
                [
                    "uv",
                    "pip",
                    "install",
                    "--quiet",
                    "--python",
                    str(python),
                    "-c",
                    "constraints.txt",
                    *outside,
                ]
            ).returncode
            != 0
        ):
            return ["no se pudieron instalar las dependencias de fuera"]

        # The CLI with one real extra (pure Python, from this repository) and the MCP server:
        # the four pieces, and only from the folder that was just built.
        requirement = f"campus-usc[horarios]=={version}"
        print(f"  Las cuatro, desde {dist} y sin índice: {requirement} mcp-usc=={version}")
        if (
            correr(
                [
                    "uv",
                    "pip",
                    "install",
                    "--quiet",
                    "--python",
                    str(python),
                    "--no-index",
                    "--find-links",
                    str(dist),
                    "-c",
                    str(dist / "constraints.txt"),
                    requirement,
                    f"mcp-usc=={version}",
                ]
            ).returncode
            != 0
        ):
            return ["la instalación desde los artefactos generados falló"]

        def leer_metadata(package: str) -> tuple[str, list[str], dict]:
            code = (
                "import importlib.metadata as m, json, sys\n"
                f"d = m.distribution({package!r})\n"
                "print(json.dumps({'version': d.version,"
                " 'requires': d.requires or [],"
                " 'direct': (d.read_text('direct_url.json') or '{}')}))\n"
            )
            done = correr([str(python), "-c", code])
            if done.returncode != 0:
                return "", [], {}
            data = json.loads(done.stdout or "{}")
            return (
                data.get("version", ""),
                data.get("requires", []),
                json.loads(data.get("direct") or "{}"),
            )

        cli_version, cli_requires, cli_direct = leer_metadata("campus-usc")
        _comprobar(cli_version == version, f"campus-usc instalado es {version}", failures)
        _comprobar(
            f"campus-usc-core=={version}" in " ".join(cli_requires),
            f"el CLI pide campus-usc-core=={version}",
            failures,
        )
        _comprobar(
            any(
                item.startswith(f"campus-usc-horarios=={version}") and "horarios" in item
                for item in cli_requires
            ),
            f"el extra horarios se declara como campus-usc-horarios=={version}",
            failures,
        )
        # With `--no-index` and `--find-links` an install has no origin URL at all; anything with
        # an http(s) origin would mean it came from somewhere else.
        url = str((cli_direct or {}).get("url") or "")
        _comprobar(
            not url.startswith(("http://", "https://")),
            "el CLI no se descargó de la red: salió de la carpeta de artefactos",
            failures,
        )
        horarios_version, _, _ = leer_metadata("campus-usc-horarios")
        _comprobar(
            horarios_version == version, "el extra horarios dejó instalado su módulo", failures
        )
        module = correr(
            [
                str(python),
                "-c",
                "import campus_usc_horarios; print(campus_usc_horarios.__version__)",
            ]
        )
        _comprobar(
            module.returncode == 0 and module.stdout.strip() == version,
            "campus_usc_horarios importa y es de esta versión",
            failures,
        )
        _comprobar(
            correr([str(python), "-c", "import campus_usc"]).returncode == 0,
            "campus_usc importa con las dependencias de fuera",
            failures,
        )

        campus = venv / ("Scripts/campus.exe" if os.name == "nt" else "bin/campus")
        done = correr([str(campus), "--version"])
        _comprobar(
            done.returncode == 0 and version in done.stdout,
            f"campus --version dice {version}",
            failures,
        )

        for paquete in distribucion.INTERNAS:
            _, requires, _ = leer_metadata(paquete)
            _comprobar(
                not any("://" in item for item in requires),
                f"{paquete} no pide ninguna URL",
                failures,
            )
    return failures


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Instala desde los artefactos generados aquí")
    parser.add_argument(
        "--dist", default=None, help="Carpeta ya construida (por defecto, una temporal)"
    )
    args = parser.parse_args(argv)

    root = ROOT
    version = distribucion.version_unica(root)
    with tempfile.TemporaryDirectory() as folder:
        if args.dist:
            dist = Path(args.dist)
        else:
            dist = Path(folder) / "dist"
            print(f"  Construyendo {version} en {dist}")
            distribucion.construir(root, dist)
            # El instalador fijado va con la versión: la carpeta que se prueba es la que se
            # publica, y esa carpeta incluye lo que comprueba los hashes.
            distribucion.escribir_bootstrap(root, dist, f"v{version}")
            manifiesto = distribucion.manifiesto(root, dist, ref=f"v{version}", commit="0" * 40)
            distribucion.escribir_manifiesto(manifiesto, dist)
            distribucion.escribir_checksums(dist)
        problems = distribucion.verificar(dist)
        if problems:
            for problem in problems:
                print(f"  MAL  {problem}", file=sys.stderr)
            return 1
        failures = prueba(root, dist, version)
    if failures:
        print(f"\n  {len(failures)} comprobaciones fallaron.", file=sys.stderr)
        return 1
    print(f"\n  Bien: {version} se instala en un entorno limpio desde sus propios artefactos.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
