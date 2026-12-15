"""Monta el motor: un intérprete, las dependencias y el punto de entrada, sin cliente ninguno.

Este módulo produce un **directorio de motor** que sirve para cualquier cliente MCP:

    server/python/      intérprete relativo y autocontenido (de python-build-standalone)
    server/site/        mcp_usc, campus_usc_core y sus dependencias, instaladas del lock
    server/entry.py     arranca `mcp-usc serve` por stdio
    server/run.sh|cmd   lanzador para un cliente que solo sepa ejecutar un comando

Encima de eso, `packaging/claude/` mete lo mismo en un `.mcpb` y le pone un manifiesto. Es la
separación que importa: el motor no sabe de Claude Desktop, y Claude Desktop no sabe de Python.

Decisiones que se notan en el tamaño y en el arranque:

* **Nada de navegador.** El bundle no instala Playwright ni Chromium: el acceso se hace con el
  Chrome/Edge/Brave que la persona ya tiene, o con el flujo que el motor ya trae. Se comprueba
  con `_assert_no_browser` y falla el build si aparece.
* **Nada de daemon.** Lo que se entrega es un proceso que el cliente arranca y que muere al
  cerrar stdin. No hay servicio, ni puerto, ni sondeo en reposo.
* **Un intérprete por paquete, no dos.** Cada paquete lleva exactamente el suyo, y el caché de
  runtimes se comparte entre builds por sha256, así que construir seis destinos descarga seis
  ficheros y no cuarenta y dos.
* **Se recorta lo que no se usa** (Tk, IDLE, tests, pip), y se quitan los enlaces simbólicos:
  el `.mcpb` es un ZIP y los enlaces dentro de un ZIP son ambiguos entre herramientas. El
  intérprete real (`bin/python3.12` o `python.exe`) es el que se usa en el manifiesto, así que
  los alias no hacen falta.
"""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tarfile
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path

import targets as t

# Lo que se quita del intérprete. Se nombra uno a uno, con motivo, en vez de «todo lo que
# parezca raro»: un módulo de la biblioteca estándar que falte se descubre tarde y mal.
_RECORTE = (
    # Interfaces gráficas: el motor no las abre nunca.
    "lib/python3.12/tkinter",
    "lib/python3.12/turtledemo",
    "lib/python3.12/idlelib",
    "lib/python3.12/curses",
    # Herramientas del intérprete, no del motor.
    "lib/python3.12/test",
    "lib/python3.12/ensurepip",
    "lib/python3.12/venv",
    "lib/python3.12/lib2to3",
    "lib/python3.12/pydoc_data",
    # pip del intérprete: las dependencias ya vienen instaladas en server/site.
    "lib/python3.12/site-packages",
    # Cabeceras y datos de desarrollo.
    "include",
    "share",
    "lib/pkgconfig",
)
# Los binarios de esas interfaces gráficas, que en macOS/Linux viven aparte.
_RECORTE_BIN = (
    "bin/2to3",
    "bin/2to3-3.12",
    "bin/idle3",
    "bin/idle3.12",
    "bin/pip",
    "bin/pip3",
    "bin/pip3.12",
    "bin/pydoc3",
    "bin/pydoc3.12",
    "bin/python3-config",
    "bin/python3.12-config",
)
# Bibliotecas de Tcl/Tk que arrastra el intérprete aunque no se usen.
_RECORTE_GLOB = (
    "lib/tcl*",
    "lib/tk*",
    "lib/itcl*",
    "lib/thread*",
    "lib/tdbc*",
    "lib/libtcl*",
    "lib/libtk*",
    "lib-dynload/_tkinter*",
    "lib-dynload/_curses*",
    "lib-dynload/_curses_panel*",
)

# Un bundle de escritorio no lleva navegador dentro: multiplicaría el tamaño y repetiría un
# Chrome que la persona ya tiene. Si alguna vez aparece, el build falla.
_PROHIBIDO = ("playwright", "pyppeteer", "chromium", "selenium", "seleniumbase")


class PayloadError(RuntimeError):
    """El motor no se pudo montar. Siempre dice qué paso falló y con qué comando."""


@dataclass(slots=True)
class Payload:
    """El directorio de motor ya montado, y lo que costó."""

    target: t.Target
    root: Path  # contiene server/
    python: str
    packages: dict[str, str] = field(default_factory=dict)  # nombre -> versión instalada
    wheels: dict[str, str] = field(default_factory=dict)  # fichero -> sha256
    runtime_sha256: str = ""
    removed: list[str] = field(default_factory=list)
    seconds: float = 0.0

    @property
    def server(self) -> Path:
        return self.root / "server"

    @property
    def size(self) -> int:
        return directory_size(self.root)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def directory_size(root: Path) -> int:
    """Bytes de verdad, no bloques de disco, y contando enlaces simbólicos una vez."""

    total = 0
    for path in root.rglob("*"):
        if path.is_symlink():
            continue
        if path.is_file():
            total += path.stat().st_size
    return total


def _run(command: list[str], *, cwd: Path | None = None, env: dict[str, str] | None = None) -> str:
    result = subprocess.run(
        command,
        cwd=str(cwd) if cwd else None,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise PayloadError(
            f"falló {' '.join(command)}\n"
            f"  salida: {result.stdout.strip()[:2000]}\n"
            f"  error: {result.stderr.strip()[:2000]}"
        )
    return result.stdout


def _assert_no_browser(site: Path) -> None:
    """Un navegador dentro del motor es un error, no una elección."""

    names = {entry.name.lower() for entry in site.iterdir()}
    found = sorted(name for name in names if any(bad in name for bad in _PROHIBIDO))
    if found:
        raise PayloadError(
            "el motor no puede llevar navegador dentro, y apareció: "
            + ", ".join(found)
            + ". Revisa los extras instalados (no se instala `browser-auth`)."
        )


def fetch_runtime(pin: dict, cache: Path) -> tuple[Path, str]:
    """Descarga (una vez), comprueba el sha256 y extrae el intérprete.

    El caché está indexado por el sha256, así que un build repetido o los seis destinos no
    vuelven a descargar lo que ya está. Si el fichero no coincide con el pin, se para: un
    intérprete que no es el que dice el lock no se empaqueta.
    """

    expected = pin["sha256"]
    cache.mkdir(parents=True, exist_ok=True)
    archive = cache / pin["asset"]

    if archive.exists():
        actual = sha256_file(archive)
        if actual != expected:
            archive.unlink()
    if not archive.exists():
        _download(pin["url"], archive)
        actual = sha256_file(archive)
        if actual != expected:
            archive.unlink()
            raise PayloadError(
                f"el sha256 de {pin['asset']} no coincide con runtime.lock.json.\n"
                f"  esperado: {expected}\n  obtenido: {actual}"
            )

    extracted = cache / f"extracted-{expected[:16]}"
    marker = extracted / "python" / ".complete"
    if not marker.exists():
        if extracted.exists():
            shutil.rmtree(extracted)
        extracted.mkdir(parents=True)
        _extract_tar(archive, extracted)
        if not (extracted / "python").is_dir():
            raise PayloadError(f"{pin['asset']} no trae un directorio python/ en la raíz")
        marker.write_text(expected, encoding="utf-8")
    return extracted / "python", expected


def _extract_tar(archive: Path, destination: Path) -> None:
    """Extrae el intérprete saltándose lo que se va a recortar de todas formas.

    Dos motivos, y el segundo es el que obliga:

    * ``share/terminfo``, ``include/`` y los tests no se usan, y copiarlos para borrarlos
      después es tiempo y disco;
    * ese árbol de ``terminfo`` está hecho de enlaces simbólicos que se apuntan unos a otros.
      Extraerlo con el filtro por defecto de Python 3.12+ aborta con «demasiados niveles de
      enlaces simbólicos», y extraerlo sin filtro falla igual al escribir un fichero normal
      encima de un enlace circular. Como todos los enlaces se quitan luego en `trim_runtime`,
      no se extraen: el intérprete real que usa el manifiesto no es un enlace.
    """

    skip_prefixes = ("python/share/", "python/include/", "python/lib/pkgconfig/")
    with tarfile.open(archive) as handle:
        members = []
        for member in handle.getmembers():
            if member.issym() or member.islnk():
                continue
            if any(member.name.startswith(prefix) for prefix in skip_prefixes):
                continue
            members.append(member)
        try:
            handle.extractall(destination, members=members, filter="fully_trusted")  # noqa: S202
        except TypeError:  # Python < 3.12 no conoce `filter`
            handle.extractall(destination, members=members)  # noqa: S202


def _download(url: str, destination: Path) -> None:
    partial = destination.with_suffix(destination.suffix + ".part")
    _run(["curl", "-fsSL", "--retry", "3", "-o", str(partial), url])
    partial.replace(destination)


def build_wheels(workdir: Path, epoch: str) -> dict[str, Path]:
    """Construye los dos wheels de este repositorio, con fecha fija para que sean iguales."""

    out = workdir / "wheels"
    out.mkdir(parents=True, exist_ok=True)
    env = {**os.environ, "SOURCE_DATE_EPOCH": epoch}
    built: dict[str, Path] = {}
    for name, directory in (("campus-usc-core", "core"), ("mcp-usc", "mcp")):
        _run(["uv", "build", directory, "--out-dir", str(out)], cwd=t.ROOT, env=env)
        for wheel in sorted(out.glob(f"{name.replace('-', '_')}-*.whl")):
            built[name] = wheel
    missing = {"campus-usc-core", "mcp-usc"} - set(built)
    if missing:
        raise PayloadError(f"no se construyeron los wheels: {', '.join(sorted(missing))}")
    return built


def install_site(
    one: t.Target, workdir: Path, wheels: dict[str, Path], python: str
) -> tuple[Path, dict[str, str]]:
    """Instala el cierre de dependencias del lock y, encima, los dos wheels locales.

    El lock lleva versión y sha256 de cada dependencia, y se instala con ``--require-hashes``:
    uv se niega a usar un fichero que no esté pinado. Los dos wheels del repositorio se
    instalan aparte con ``--no-deps`` porque no están en PyPI y su cierre ya viene del lock.
    """

    lock = t.lock_path(one)
    if not lock.exists():
        raise PayloadError(f"falta el lock de dependencias {lock.name}; genera los locks primero")
    site = workdir / "site"
    if site.exists():
        shutil.rmtree(site)

    common = [
        "uv",
        "pip",
        "install",
        "--target",
        str(site),
        "--python-platform",
        one.uv_platform,
        "--python-version",
        python.rsplit(".", 1)[0],
        "--no-cache",
        "--link-mode=copy",
    ]
    _run(common + ["--require-hashes", "-r", str(lock)])
    _run(common + ["--no-index", "--no-deps", *[str(path) for path in wheels.values()]])

    # Los guiones de consola que crea uv apuntan al intérprete de la máquina que construye: no
    # sirven dentro del bundle y además publican una ruta de esa máquina.
    scripts = site / "bin"
    if scripts.is_dir():
        shutil.rmtree(scripts)
    for cache in sorted(site.rglob("__pycache__")):
        shutil.rmtree(cache)
    _assert_no_browser(site)
    write_sitecustomize(site)
    return site, installed_versions(site)


_SITECUSTOMIZE = (
    "# Lo genera packaging/motor/payload.py; no editar a mano.\n"
    "#\n"
    "# `site/` viaja en PYTHONPATH y Python no procesa los .pth de un directorio que solo\n"
    "# esta en PYTHONPATH. `pywin32` necesita su .pth para encontrar win32job, asi que se\n"
    "# procesa aqui. Ver el docstring de write_sitecustomize.\n"
    "import os\n"
    "import site\n"
    "\n"
    "site.addsitedir(os.path.dirname(os.path.abspath(__file__)))\n"
)


def write_sitecustomize(site: Path) -> None:
    """Hace que `site/` se comporte como un directorio de sitio y no como una carpeta suelta.

    Python **no** procesa los ficheros ``.pth`` de un directorio que solo está en
    ``PYTHONPATH``: solo lo hace con directorios de sitio. Y `pywin32` depende de su
    ``pywin32.pth`` para añadir ``win32`` y ``win32\\lib`` al camino y ejecutar
    ``pywin32_bootstrap``. Sin eso, en Windows ``import win32job`` falla, `mcp` no se puede
    importar y el servidor no arranca — que es exactamente lo que pasó.

    ``site.addsitedir`` es la función de la biblioteca estándar que hace justo eso, incluida la
    línea ``import`` de los ``.pth``. El módulo ``site`` importa ``sitecustomize`` al arrancar,
    así que basta con dejar el fichero dentro de ``site/``.
    """

    (site / "sitecustomize.py").write_text(_SITECUSTOMIZE, encoding="utf-8")


def installed_versions(site: Path) -> dict[str, str]:
    versions: dict[str, str] = {}
    for entry in sorted(site.glob("*.dist-info")):
        name, _, version = entry.name[: -len(".dist-info")].partition("-")
        versions[name] = version
    return versions


def trim_runtime(python_dir: Path) -> list[str]:
    """Quita del intérprete lo que el motor no usa y devuelve qué se quitó, para el informe."""

    removed: list[str] = []
    for relative in _RECORTE:
        path = python_dir / relative
        if path.is_dir():
            shutil.rmtree(path)
            removed.append(relative + "/")
        elif path.is_file():
            path.unlink()
            removed.append(relative)
    for relative in _RECORTE_BIN:
        path = python_dir / relative
        if path.exists() or path.is_symlink():
            path.unlink()
            removed.append(relative)
    for pattern in _RECORTE_GLOB:
        for path in sorted(python_dir.glob(pattern)):
            if path.is_dir() and not path.is_symlink():
                shutil.rmtree(path)
            else:
                path.unlink()
            removed.append(str(path.relative_to(python_dir)))

    # Los alias del intérprete son enlaces simbólicos, y un enlace dentro de un ZIP no se
    # interpreta igual en todas las herramientas. Se quitan: el manifiesto apunta al binario
    # real, así que no hacen falta.
    for cache in sorted(python_dir.rglob("__pycache__")):
        removed.append(str(cache.relative_to(python_dir)) + "/")
        shutil.rmtree(cache)
    for path in sorted(python_dir.rglob("*.pyc")):
        removed.append(str(path.relative_to(python_dir)))
        path.unlink()
    for path in sorted(python_dir.rglob("*")):
        if path.is_symlink():
            removed.append(str(path.relative_to(python_dir)))
            path.unlink()
    return removed


def write_entry(server: Path) -> None:
    """El punto de entrada. Fuerza ``serve`` para que un argumento suelto no cambie el modo."""

    server.mkdir(parents=True, exist_ok=True)
    (server / "entry.py").write_text(
        '"""Arranca el servidor MCP de la USC por stdio. Lo genera packaging/motor/payload.py."""\n'
        "\n"
        "import sys\n"
        "\n"
        "from mcp_usc.cli import main\n"
        "\n"
        'if __name__ == "__main__":\n'
        "    # El cliente pasa la ruta del fichero como argv[0]; cualquier otra cosa sobra.\n"
        '    sys.argv = [sys.argv[0], "serve"]\n'
        "    main()\n",
        encoding="utf-8",
    )


def write_launchers(server: Path, one: t.Target, python: str) -> None:
    """Lanzadores para clientes que solo saben ejecutar «un comando».

    No son un daemon ni un envoltorio con estado: hacen `exec` del intérprete y terminan. Un
    cliente que sepa poner `command` y `args` no los necesita; existen para que la alternativa
    sin Claude Desktop no obligue a componer rutas a mano.
    """

    # `Target.interpreter` devuelve la ruta relativa a la RAÍZ del paquete
    # ("server/python/bin/python3.12"). Los lanzadores viven dentro de `server/`, así que hay
    # que quitar ese primer tramo: si no, Windows acaba pidiendo `server\server\python\...`,
    # que no existe. Pasó, y por eso hay una prueba que mira el texto generado.
    inside = one.interpreter(python).split("server/", 1)[1]
    if one.is_windows:
        (server / "run.cmd").write_text(
            "@echo off\r\n"
            "rem Servidor MCP de la USC por stdio (lo genera packaging/motor/payload.py).\r\n"
            'set "DIR=%~dp0"\r\n'
            'set "PYTHONHOME=%DIR%python"\r\n'
            'set "PYTHONPATH=%DIR%site"\r\n'
            'set "PYTHONNOUSERSITE=1"\r\n'
            'set "PYTHONDONTWRITEBYTECODE=1"\r\n'
            f'"%DIR%{inside.replace("/", chr(92))}" "%DIR%entry.py" %*\r\n',
            encoding="utf-8",
            newline="",
        )
    else:
        script = server / "run.sh"
        script.write_text(
            "#!/bin/sh\n"
            "# Ejecuta el servidor MCP de la USC por stdio. Lo genera packaging/motor/payload.py.\n"
            "set -eu\n"
            'DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)\n'
            # PYTHONHOME se fija al intérprete de al lado. Si el cliente exporta el suyo, el
            # de este paquete busca la biblioteca estándar donde no está y muere con
            # "No module named 'encodings'". Comprobado: sin esta línea, arrancar con
            # PYTHONHOME=/basura no llega ni a `initialize`.
            'PYTHONHOME="$DIR/python"\n'
            'PYTHONPATH="$DIR/site"\n'
            "PYTHONNOUSERSITE=1\n"
            "PYTHONDONTWRITEBYTECODE=1\n"
            "export PYTHONHOME PYTHONPATH PYTHONNOUSERSITE PYTHONDONTWRITEBYTECODE\n"
            f'exec "$DIR/{inside}" "$DIR/entry.py" "$@"\n',
            encoding="utf-8",
            newline="",
        )
        script.chmod(0o755)


def normalize_mtimes(root: Path, epoch: int) -> None:
    """Una sola fecha para todo: sin esto, dos builds del mismo commit no coinciden."""

    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            continue
        os.utime(path, (epoch, epoch), follow_symlinks=False)
    os.utime(root, (epoch, epoch))


def assemble(
    one: t.Target,
    workdir: Path,
    *,
    cache: Path,
    epoch: str,
) -> Payload:
    """Monta el motor completo de un destino dentro de ``workdir``."""

    started = time.monotonic()
    lock = t.read_runtime_lock()
    python = t.python_version(lock)
    pin = t.runtime_pin(lock, one)

    runtime_dir, runtime_sha = fetch_runtime(pin, cache)
    server = workdir / "server"
    if server.exists():
        shutil.rmtree(server)
    server.mkdir(parents=True)

    # El intérprete se copia del caché: extraer otra vez por destino sería tirar tiempo.
    shutil.copytree(runtime_dir, server / "python", symlinks=True)
    marker = server / "python" / ".complete"
    if marker.exists():
        marker.unlink()

    # Los wheels y el árbol de instalación se montan en un directorio aparte: si se hicieran
    # dentro de `workdir`, se empaquetarían con el motor y el artefacto llevaría basura de
    # build (ruedas, sdists y dist-info sueltos).
    with tempfile.TemporaryDirectory(prefix=f"campus-build-{one.id}-") as scratch:
        wheels = build_wheels(Path(scratch), epoch)
        # Los sha256 se calculan aquí dentro: al salir del `with` el directorio de trabajo
        # desaparece y los wheels con él.
        wheel_hashes = {path.name: sha256_file(path) for path in wheels.values()}
        site, packages = install_site(one, Path(scratch), wheels, python)
        shutil.move(str(site), str(server / "site"))

    removed = trim_runtime(server / "python")
    write_entry(server)
    write_launchers(server, one, python)

    interpreter = server / one.interpreter(python).split("server/", 1)[1]
    if not interpreter.is_file():
        raise PayloadError(
            f"el intérprete no está donde dice el manifiesto: {interpreter}. "
            "Si cambió el layout de python-build-standalone, actualiza Target.interpreter."
        )
    if not one.is_windows:
        interpreter.chmod(0o755)

    return Payload(
        target=one,
        root=workdir,
        python=python,
        packages=packages,
        wheels=wheel_hashes,
        runtime_sha256=runtime_sha,
        removed=removed,
        seconds=round(time.monotonic() - started, 1),
    )
