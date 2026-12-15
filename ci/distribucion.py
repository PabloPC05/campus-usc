#!/usr/bin/env python3
"""Una versión publicada son cuatro wheels, un manifiesto y sus hashes.

The four pieces of this repository — ``campus-usc`` (the CLI), ``campus-usc-core`` (the engine),
``mcp-usc`` (the MCP server) and ``campus-usc-horarios`` (the module) — are released together:
one version, one tag, four wheels. They name each other with **exact pins**
(``campus-usc-core==0.11.0``), never with the zip of a branch and never with the zip of a
commit, because neither of those is what a student ends up installing:

* the zip of ``main`` moves, so the same wheel would install a different engine in January and
  in June, and there is no way to say which sources a published file came from;
* the zip of a commit is a *source* tree: its ``pyproject.toml`` is the one committed at that
  SHA, so pinning a URL inside a release would need the tag to exist before the tag exists, and
  a later upgrade from a SHA would still inherit whatever that tree declares.

A wheel with ``campus-usc-core==0.11.0`` is already immutable: it says one version, that version
is on the release page with its sha256, and nothing can be re-resolved to something else. So the
release is the set of files, and this script is the only thing that builds it::

    python3 ci/distribucion.py version --ref v0.11.0
    python3 ci/distribucion.py build --out dist --ref v0.11.0 --commit "$(git rev-parse HEAD)"
    python3 ci/distribucion.py verificar --dist dist

``build`` leaves in ``--out``: the four wheels, the four sdists, ``constraints.txt``,
``artefactos.json`` (the manifest: version, tag, commit, extras, and the sha256 of every file),
``SHA256SUMS``, the notes — and the installer of that version: ``instalar.py`` with the two
bootstrap templates (``instalar.sh``, ``instalar.ps1``) pinned to the tag and to the sha256 of
that ``instalar.py``. The installer verifies the release, so the release has to carry the
installer it was verified with; otherwise the one piece nobody checks is the one that decides
what to install. The manifest carries no timestamps, so two builds of the same commit give
the same manifest and a release can be re-checked years later — which is what makes the rollback
honest: going back to a version is installing *those* bytes again, not asking the network for
whatever a moving ref says today.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ESQUEMA = 1
MANIFIESTO = "artefactos.json"
CHECKSUMS = "SHA256SUMS"
NOTAS = "NOTAS.md"
CONSTRAINTS = "constraints.txt"
# El instalador viaja con la versión: el `instalar.py` que comprueba los hashes y las dos
# plantillas que lo leen, fijadas a la etiqueta y a su sha256 (ver `escribir_bootstrap`).
INSTALADOR = "instalar.py"
BOOTSTRAPS = ("instalar.sh", "instalar.ps1")
# La marca de «sin fijar» y lo que la sustituye. Se cambia una sola vez por fichero: si apareciera
# dos veces, el fichero no diría una única versión y es mejor parar que publicarlo.
_MARCAS = (
    ("VERSION=''", "VERSION='{version}'"),
    ("INSTALAR_PY_SHA256=''", "INSTALAR_PY_SHA256='{sha256}'"),
    ("$VERSION = ''", "$VERSION = '{version}'"),
    ("$INSTALAR_PY_SHA256 = ''", "$INSTALAR_PY_SHA256 = '{sha256}'"),
)

# A build that is stamped with the same date twice gives the same bytes; without an explicit
# epoch the release uses the commit's own date (see `--epoch`), never «now».
EPOCH_POR_DEFECTO = "1700000000"
_SHA256 = re.compile(r"[0-9a-f]{64}\Z")
_TAG = re.compile(r"v[0-9][A-Za-z0-9.+-]*\Z")


@dataclass(frozen=True, slots=True)
class Paquete:
    nombre: str  # the name in `[project] name`
    directorio: str  # relative to the repository root
    modulo: str  # where `__version__` lives, relative to the root


PAQUETES = (
    Paquete("campus-usc", ".", "src/campus_usc/__init__.py"),
    Paquete("campus-usc-core", "core", "core/src/campus_usc_core/__init__.py"),
    Paquete("mcp-usc", "mcp", "mcp/src/mcp_usc/__init__.py"),
    Paquete(
        "campus-usc-horarios",
        "modulos/horarios",
        "modulos/horarios/src/campus_usc_horarios/__init__.py",
    ),
)
INTERNAS = frozenset(paquete.nombre for paquete in PAQUETES)


# --- what a version is ---------------------------------------------------------------


def leer_pyproject(root: Path, paquete: Paquete) -> dict:
    """The ``[project]`` table of one piece, as data."""

    import tomllib

    with (root / paquete.directorio / "pyproject.toml").open("rb") as handle:
        return tomllib.load(handle).get("project") or {}


def versiones(root: Path) -> dict[str, str]:
    """Each piece's declared version, in the order of ``PAQUETES``."""

    found: dict[str, str] = {}
    for paquete in PAQUETES:
        path = root / paquete.directorio / "pyproject.toml"
        if not path.exists():
            continue
        found[paquete.nombre] = str(leer_pyproject(root, paquete).get("version") or "")
    return found


def _declarada_en_codigo(root: Path, paquete: Paquete) -> str | None:
    """``__version__ = "0.11.0"`` from the package itself, or ``None`` if it re-exports it."""

    path = root / paquete.modulo
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return None
    match = re.search(r'^__version__\s*=\s*"([^"]+)"', text, flags=re.MULTILINE)
    return match.group(1) if match else None


def version_unica(root: Path) -> str:
    """The one version of the four pieces; exits explaining the mismatch when there is none."""

    declared = versiones(root)
    distinct = {value for value in declared.values() if value}
    if len(distinct) != 1 or len(declared) != len(INTERNAS):
        raise SystemExit(
            "Las cuatro piezas tienen que declarar la misma versión:\n  "
            + "\n  ".join(
                f"{name}=={value or '(sin versión)'}" for name, value in sorted(declared.items())
            )
        )
    return distinct.pop()


def comprobar_version(
    root: Path,
    *,
    ref: str | None = None,
    commit: str | None = None,
    tags: list[str] | None = None,
) -> list[str]:
    """What is wrong with the version of the four pieces, and with the ref being released.

    ``ref`` is the tag a release is being built for (``v0.11.0``); ``commit`` is the commit the
    workflow has checked out. ``tags`` is the list of tags git can see (``None`` when it cannot).
    """

    problems: list[str] = []
    declared = versiones(root)
    missing = sorted(INTERNAS - set(declared))
    if missing:
        problems.append(f"no encuentro el pyproject.toml de: {', '.join(missing)}")
    empty = sorted(name for name, value in declared.items() if not value)
    if empty:
        problems.append(f"sin versión en pyproject.toml: {', '.join(empty)}")
    distinct = {value for value in declared.values() if value}
    if len(distinct) > 1:
        problems.append(
            "la versión no coincide entre las cuatro piezas ("
            + ", ".join(f"{name}=={value}" for name, value in sorted(declared.items()))
            + "): se publican juntas, así que comparten una sola versión"
        )
    if not distinct:
        return problems

    version = sorted(distinct)[0]
    # `__init__.py` and `pyproject.toml` cannot drift apart: `campus --version` would lie.
    for paquete in PAQUETES:
        in_code = _declarada_en_codigo(root, paquete)
        if in_code is not None and in_code != declared.get(paquete.nombre):
            problems.append(
                f"{paquete.nombre}: pyproject.toml dice {declared.get(paquete.nombre)} y "
                f"{paquete.modulo} dice {in_code}"
            )
    # One Python floor for the four: they are installed into the same environment.
    floors = {
        paquete.nombre: str(leer_pyproject(root, paquete).get("requires-python") or "")
        for paquete in PAQUETES
    }
    if len(set(floors.values())) > 1:
        problems.append(
            "requires-python no coincide: "
            + ", ".join(f"{name} {value}" for name, value in sorted(floors.items()))
        )

    if ref is not None:
        if not _TAG.match(ref):
            problems.append(f"«{ref}» no es una etiqueta de versión (vX.Y.Z)")
        elif ref != f"v{version}":
            problems.append(
                f"la etiqueta «{ref}» no es la versión de las cuatro piezas ({version}): "
                f"sería {ref} para publicar {version}"
            )
        if tags is not None and ref not in tags:
            problems.append(f"la etiqueta «{ref}» no existe en este repositorio")
        if commit is not None:
            problems.extend(_comprobar_commit(root, ref, commit))
    return problems


def _comprobar_commit(root: Path, ref: str, commit: str) -> list[str]:
    """The tag must point at the checked-out commit, or the release builds another tree."""

    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        return [f"«{commit}» no es un commit (40 hex)"]
    tag_commit = git(root, "rev-parse", "--verify", f"refs/tags/{ref}^{{commit}}")
    if tag_commit is None:
        return [f"no se puede resolver la etiqueta «{ref}» a un commit en este checkout"]
    if tag_commit.strip() != commit:
        return [
            f"la etiqueta «{ref}» apunta a {tag_commit.strip()[:12]} y se ha comprobado "
            f"{commit[:12]}: la release tiene que construirse desde el commit etiquetado"
        ]
    return []


def git(root: Path, *args: str) -> str | None:
    """``git <args>`` in ``root``, or ``None`` when git cannot tell (no git, no such ref)."""

    try:
        result = subprocess.run(  # noqa: S603 - fixed arguments, our own repository
            ["git", *args],  # noqa: S607 - git is on PATH for developers and CI
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return result.stdout if result.returncode == 0 else None


def git_tags(root: Path) -> list[str] | None:
    """The ``v*`` tags of this checkout, or ``None`` when git cannot tell."""

    output = git(root, "tag", "--list", "v*")
    if output is None:
        return None
    return [line.strip() for line in output.splitlines() if line.strip()]


# --- building ------------------------------------------------------------------------


def digests(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def construir(root: Path, out: Path, epoch: str = EPOCH_POR_DEFECTO) -> list[Path]:
    """Build wheel and sdist of the four pieces into ``out``; returns what was written.

    Every package builds into its own ``dist/`` (that is where hatchling writes) and the files
    are *moved* to ``out``: ``out`` is never the folder being read, so nothing is moved onto
    itself, and a leftover wheel can never be counted twice.
    """

    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    environment = {**os.environ, "SOURCE_DATE_EPOCH": str(epoch)}
    built: list[Path] = []
    for paquete in PAQUETES:
        folder = (root / paquete.directorio).resolve()
        local = folder / "dist"
        if local == out:
            raise SystemExit(
                f"{paquete.nombre}: --out no puede ser el dist/ del paquete "
                "(se movería sobre sí mismo)"
            )
        shutil.rmtree(local, ignore_errors=True)
        result = subprocess.run(  # noqa: S603 - our own package, fixed arguments
            [sys.executable, "-m", "hatchling", "build", "-t", "wheel", "-t", "sdist"],
            cwd=folder,
            env=environment,
            capture_output=True,
            text=True,
            check=False,
        )
        if result.returncode != 0:
            if "No module named" in result.stderr and "hatchling" in result.stderr:
                raise SystemExit(
                    "Falta el backend de build. Instálalo fijado: "
                    "`uv pip install -c constraints.txt hatchling`"
                )
            raise SystemExit(f"No se pudo construir {paquete.nombre}:\n{result.stderr}")
        for item in sorted(local.glob("*")):
            target = out / item.name
            if target.exists():
                raise SystemExit(f"{paquete.nombre}: {item.name} ya estaba en {out}")
            shutil.move(str(item), str(target))
            built.append(target)
        shutil.rmtree(local, ignore_errors=True)
    constraints = root / CONSTRAINTS
    if constraints.exists():
        shutil.copy2(constraints, out / CONSTRAINTS)
    return built


def escribir_bootstrap(root: Path, out: Path, ref: str) -> list[Path]:
    """El instalador de esta versión: el `instalar.py` y las dos plantillas, fijadas.

    El `instalar.py` de una release no lo comprueba nadie: es el que comprueba. Por eso viaja con
    la versión y por eso la plantilla que lo lee viene fijada dos veces, en el mismo fichero que
    se descarga: de qué etiqueta se lee (una etiqueta no se mueve) y qué sha256 tiene que dar antes
    de ejecutar una sola línea suya. Sin etiqueta no hay versión a la que fijarse y las plantillas
    van tal cual: eso es una carpeta de desarrollo, no una release, y `verificar` lo dice.
    """

    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    source = root / INSTALADOR
    if not source.exists():
        raise SystemExit(f"falta {INSTALADOR} en {root}: sin él no hay instalador que fijar")
    installed = out / INSTALADOR
    installed.write_bytes(source.read_bytes())
    written = [installed]
    sha256 = digests(installed)

    if ref and not _TAG.match(ref):
        raise SystemExit(f"«{ref}» no es una etiqueta de versión (vX.Y.Z): no sé a qué fijarme")
    version = ref[1:] if ref else ""

    for name in BOOTSTRAPS:
        template = root / name
        if not template.exists():
            raise SystemExit(f"falta {name} en {root}: una release publica su propio instalador")
        text = template.read_text(encoding="utf-8")
        for mark, replacement in _MARCAS:
            times = text.count(mark)
            if times == 0:
                continue
            if times > 1:
                raise SystemExit(f"{name}: «{mark}» aparece {times} veces; solo puede haber una")
            text = text.replace(mark, replacement.format(version=version, sha256=sha256))
        if version and any(mark in text for mark, _ in _MARCAS):
            raise SystemExit(f"{name}: se quedó sin fijar (¿cambió la marca sin cambiar esto?)")
        target = out / name
        target.write_text(text, encoding="utf-8")
        written.append(target)
    return written


def _check_bootstrap(dist: Path, ref: str) -> list[str]:
    """Lo que se publica como instalador tiene que estar fijado a la etiqueta de la release."""

    if not _TAG.match(ref):
        return []
    version = ref[1:]
    if not any((dist / name).exists() for name in (INSTALADOR, *BOOTSTRAPS)):
        return []
    problems: list[str] = []
    instalador = dist / INSTALADOR
    if not instalador.exists():
        return [f"falta {INSTALADOR} en {dist}: el instalador no va con la versión"]
    sha256 = digests(instalador)
    for name in BOOTSTRAPS:
        path = dist / name
        if not path.exists():
            problems.append(f"falta {name} en {dist}: la release no publica su instalador")
            continue
        text = path.read_text(encoding="utf-8")
        if version not in text:
            problems.append(f"{name}: no nombra la versión {version} de esta release")
        if sha256 not in text:
            problems.append(
                f"{name}: no lleva el sha256 del {INSTALADOR} de esta release "
                f"({sha256[:16]}): no comprueba lo que ejecuta"
            )
        for mark, _ in _MARCAS:
            if mark in text:
                problems.append(f"{name}: sigue sin fijar («{mark}»)")
    return problems


def _fichero_de(dist: Path, nombre: str, version: str) -> dict[str, str]:
    """The wheel and the sdist of one package, as they are named in the folder."""

    wheel_prefix = f"{nombre.replace('-', '_')}-{version}-"
    wheels = sorted(path.name for path in dist.glob("*.whl") if path.name.startswith(wheel_prefix))
    sdist = f"{nombre}-{version}.tar.gz"
    found: dict[str, str] = {}
    if len(wheels) == 1:
        found["wheel"] = wheels[0]
    if (dist / sdist).exists():
        found["sdist"] = sdist
    return found


def manifiesto(root: Path, dist: Path, *, ref: str, commit: str) -> dict:
    """The description of a release: what is inside, from which commit, with which hashes."""

    version = version_unica(root)
    paquetes: dict[str, dict] = {}
    for paquete in PAQUETES:
        project = leer_pyproject(root, paquete)
        ficheros = _fichero_de(dist, paquete.nombre, version)
        if "wheel" not in ficheros:
            raise SystemExit(f"{paquete.nombre}: no hay un wheel {version} en {dist}")
        paquetes[paquete.nombre] = {
            **ficheros,
            "extras": sorted((project.get("optional-dependencies") or {}).keys()),
        }
    ficheros = {
        path.name: digests(path)
        for path in sorted(dist.iterdir())
        if path.is_file() and path.name not in (MANIFIESTO, CHECKSUMS, NOTAS)
    }
    return {
        "esquema": ESQUEMA,
        "version": version,
        "ref": ref,
        "commit": commit,
        "python": str(leer_pyproject(root, PAQUETES[0]).get("requires-python") or ""),
        "paquetes": paquetes,
        "ficheros": ficheros,
    }


def escribir_manifiesto(manifiesto_: dict, dist: Path) -> Path:
    """``artefactos.json``: sorted keys and no timestamps, so two builds give the same bytes."""

    path = dist / MANIFIESTO
    path.write_text(
        json.dumps(manifiesto_, indent=2, sort_keys=True, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    return path


def escribir_checksums(dist: Path) -> Path:
    """``SHA256SUMS`` in the format `sha256sum -c` and every other tool understands."""

    lines = [
        f"{digests(path)}  {path.name}"
        for path in sorted(dist.iterdir())
        if path.is_file() and path.name != CHECKSUMS
    ]
    path = dist / CHECKSUMS
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def escribir_notas(manifiesto_: dict, dist: Path) -> Path:
    """The release notes, written from the manifest so they cannot describe another build."""

    lines = [
        f"campus-usc {manifiesto_['version']} — construido desde `{manifiesto_['ref']}` "
        f"(`{manifiesto_['commit']}`).",
        "",
        "Cuatro wheels y cuatro sdists, con las dependencias de fuera fijadas en",
        "`constraints.txt`.",
        "La instalación lleva `--constraint` y los cuatro wheels de esta release; nada se resuelve",
        "contra una rama.",
        "",
        "| Fichero | sha256 |",
        "|---|---|",
    ]
    lines += [
        f"| `{name}` | `{value}` |" for name, value in sorted(manifiesto_["ficheros"].items())
    ]
    lines += [
        "",
        "Comprobación de los bytes: `sha256sum -c SHA256SUMS` dentro de la carpeta de descarga.",
        "Para volver a una versión anterior, instala su manifiesto: ver `DISTRIBUCION.md`.",
    ]
    if manifiesto_["ref"]:
        lines += [
            "",
            "Instalar esta versión. El enlace es un asset de esta release y el `instalar.sh` viene",
            "fijado a la etiqueta y al sha256 de este `instalar.py`: no lee ninguna rama.",
            "",
            "    curl -LsSf https://github.com/PabloPC05/campus-usc/releases/download/"
            f"{manifiesto_['ref']}/instalar.sh | sh",
            "",
            "En Windows, el `instalar.ps1` de la misma carpeta, con el mismo nombre.",
        ]
    lines += [""]
    path = dist / NOTAS
    path.write_text("\n".join(lines), encoding="utf-8")
    return path


# --- checking a release ---------------------------------------------------------------


def verificar(dist: Path) -> list[str]:
    """Every file matches the manifest and ``SHA256SUMS``, and nothing is missing or extra."""

    problems: list[str] = []
    manifiesto_path = dist / MANIFIESTO
    checksums_path = dist / CHECKSUMS
    if not manifiesto_path.exists():
        return [f"falta {MANIFIESTO} en {dist}"]
    if not checksums_path.exists():
        return [f"falta {CHECKSUMS} en {dist}"]
    try:
        manifiesto_ = json.loads(manifiesto_path.read_text(encoding="utf-8"))
    except ValueError as error:
        return [f"{MANIFIESTO} no es JSON válido: {error}"]
    declared = manifiesto_.get("ficheros")
    if not isinstance(declared, dict) or not declared:
        return [f"{MANIFIESTO} no dice los ficheros y sus hashes"]
    if manifiesto_.get("esquema") != ESQUEMA:
        problems.append(
            f"{MANIFIESTO}: esquema {manifiesto_.get('esquema')!r}, se esperaba {ESQUEMA}"
        )

    # `NOTAS.md` se publica y va en `SHA256SUMS`, pero no es un fichero que se instale: como el
    # manifiesto y su lista de hashes, no forma parte de `ficheros`. Sin excluirlo aquí, una
    # release con notas no podía verificarse a sí misma (ni `--dist` sobre una descargada).
    present = {
        path.name: digests(path)
        for path in sorted(dist.iterdir())
        if path.is_file() and path.name not in (MANIFIESTO, CHECKSUMS, NOTAS)
    }
    for name, expected in sorted(declared.items()):
        if not isinstance(expected, str) or not _SHA256.match(expected):
            problems.append(f"{MANIFIESTO}: {name} no tiene un sha256 válido")
            continue
        if name not in present:
            problems.append(f"falta {name}: está en el manifiesto y no en la carpeta")
        elif present[name] != expected:
            problems.append(
                f"{name}: el manifiesto dice {expected[:16]} y los bytes dan {present[name][:16]}"
            )
    for name in sorted(set(present) - set(declared)):
        problems.append(f"{name} no está en el manifiesto: no se publica lo que no se describe")

    sums: dict[str, str] = {}
    for line in checksums_path.read_text(encoding="utf-8").splitlines():
        text = line.strip()
        if not text:
            continue
        value, _, name = text.partition("  ")
        sums[name] = value
    for name, value in sorted(declared.items()):
        if sums.get(name) != value:
            problems.append(f"{CHECKSUMS}: {name} no coincide con el manifiesto")
    if MANIFIESTO not in sums:
        problems.append(f"{CHECKSUMS}: falta el propio {MANIFIESTO}")
    elif sums[MANIFIESTO] != digests(manifiesto_path):
        problems.append(f"{CHECKSUMS}: el sha256 de {MANIFIESTO} no es el de este fichero")
    for name in sorted(set(sums) - set(declared) - {MANIFIESTO, NOTAS}):
        problems.append(f"{CHECKSUMS}: {name} no está en el manifiesto")
    if (dist / NOTAS).exists() and NOTAS not in sums:
        problems.append(f"{CHECKSUMS}: falta {NOTAS}")
    problems += _check_bootstrap(dist, str(manifiesto_.get("ref") or ""))
    return problems


# --- command line -----------------------------------------------------------------------


def _build(root: Path, args: argparse.Namespace) -> int:
    out = Path(args.out)
    epoch = args.epoch
    if epoch is None:
        epoch = (git(root, "log", "-1", "--format=%ct") or "").strip() or EPOCH_POR_DEFECTO
    problems = comprobar_version(root, ref=args.ref, commit=args.commit, tags=git_tags(root))
    if args.ref and problems:
        for problem in problems:
            print(f"  MAL  {problem}", file=sys.stderr)
        return 1
    construir(root, out, epoch)
    # El instalador va con la versión y fijado a ella: primero los ficheros, luego el manifiesto
    # que los describe (así los tres entran en `ficheros` sin una lista aparte que se olvide).
    escribir_bootstrap(root, out, ref=args.ref or "")
    manifiesto_ = manifiesto(root, out, ref=args.ref or "", commit=args.commit or "")
    escribir_manifiesto(manifiesto_, out)
    escribir_notas(manifiesto_, out)
    escribir_checksums(out)
    problems = verificar(out)
    if problems:
        for problem in problems:
            print(f"  MAL  {problem}", file=sys.stderr)
        return 1
    print(
        f"  {manifiesto_['version']} en {out}: {len(manifiesto_['ficheros'])} ficheros "
        "con su sha256."
    )
    return 0


def _version(root: Path, args: argparse.Namespace) -> int:
    tags = (
        git_tags(root)
        if args.tags is None
        else [item.strip() for item in args.tags.split(",") if item.strip()]
    )
    problems = comprobar_version(root, ref=args.ref, commit=args.commit, tags=tags)
    if problems:
        for problem in problems:
            print(f"  MAL  {problem}", file=sys.stderr)
        return 1
    version = version_unica(root)
    if args.quiet:
        # Sólo el número: lo que necesita un flujo para nombrar la etiqueta sin interpretar prosa.
        print(version)
        return 0
    print(
        f"  Bien: las cuatro piezas son {version}"
        + (f" y la etiqueta es {args.ref}." if args.ref else ".")
    )
    return 0


def _verificar(root: Path, args: argparse.Namespace) -> int:
    dist = Path(args.dist)
    problems = verificar(dist)
    if problems:
        for problem in problems:
            print(f"  MAL  {problem}", file=sys.stderr)
        return 1
    manifiesto_ = json.loads((dist / MANIFIESTO).read_text(encoding="utf-8"))
    print(
        f"  Bien: {len(manifiesto_['ficheros'])} ficheros de {manifiesto_.get('version')} "
        f"coinciden con {MANIFIESTO} y con {CHECKSUMS}."
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Construye y describe una versión de las cuatro piezas"
    )
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    sub = parser.add_subparsers(dest="orden", required=True)

    version = sub.add_parser("version", help="¿declaran las cuatro la misma versión y la etiqueta?")
    version.add_argument("--ref", default=None, help="La etiqueta que se va a publicar (v0.11.0)")
    version.add_argument("--commit", default=None, help="El commit comprobado (40 hex)")
    version.add_argument("--tags", default=None, help="Etiquetas existentes (coma), para pruebas")
    version.add_argument(
        "--quiet", action="store_true", help="Sólo la versión, sin explicación (para un flujo)"
    )
    version.set_defaults(func=_version)

    build = sub.add_parser("build", help="Construye los ocho ficheros, el manifiesto y los hashes")
    build.add_argument(
        "--out", default="dist", help="Carpeta de salida (nunca el dist/ de un paquete)"
    )
    build.add_argument("--ref", default=None, help="La etiqueta que se publica")
    build.add_argument("--commit", default=None, help="El commit desde el que se construye")
    build.add_argument(
        "--epoch", default=None, help="SOURCE_DATE_EPOCH (por defecto, el del commit)"
    )
    build.set_defaults(func=_build)

    verificar_orden = sub.add_parser("verificar", help="¿Coinciden los bytes con el manifiesto?")
    verificar_orden.add_argument("--dist", default="dist", help="Carpeta construida")
    verificar_orden.set_defaults(func=_verificar)

    args = parser.parse_args(argv)
    return args.func(Path(args.root), args)


if __name__ == "__main__":
    raise SystemExit(main())
