"""Las cuatro piezas de este repositorio salen de la misma release, a la misma versión.

``campus-usc`` (el CLI) necesita el motor ``campus-usc-core`` y el módulo ``horarios``;
``mcp-usc`` necesita el motor. Viven en este mismo repositorio y se publican juntas, así que cada
una declara a las demás con una **versión exacta**::

    campus-usc-core==0.11.0

No con la URL del zip de una rama: ``main`` se mueve, así que el mismo wheel instalaría un motor
distinto en enero y en junio, y no habría forma de decir de qué fuentes salió un fichero
publicado. Tampoco con la URL del zip de un commit: ese zip lleva el ``pyproject.toml`` del
commit, así que hereda lo que dijera ese árbol — y un archivo de fuentes de GitHub no se puede
reescribir al publicar (el workflow solo reescribe su copia temporal), de modo que un upgrade
desde un SHA seguiría arrastrando lo que hubiera allí.

Una versión exacta, más los hashes de la release, es lo que hace reproducible una instalación:
``ci/distribucion.py`` escribe el manifiesto (``artefactos.json``) con el sha256 de cada fichero
y lo usan el instalador y ``campus upgrade``. Lo que se comprueba y se escribe aquí:

* toda referencia interna es ``nombre[extras]==<versión>``, con la versión de las cuatro;
* ninguna referencia interna es una URL (rama, commit o ruta);
* los tres ficheros que deciden qué se instala (``instalar.py`` y los dos bootstrap) nombran una
  rama **solo** en la línea de ``CANAL_DESARROLLO``, y solo cuando el canal de desarrollo se pide
  con ``--desarrollo``. El camino de una versión publicada no nombra ninguna rama: la plantilla
  va fijada a la etiqueta y al sha256 del ``instalar.py`` que ejecuta.
"""

from __future__ import annotations

import re
import tomllib
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

from ci import distribucion

# Los tres ficheros que declaran piezas internas.
SOURCES = ("pyproject.toml", "mcp/pyproject.toml", "modulos/horarios/pyproject.toml")
INSTALADOR = "instalar.py"
# Los dos bootstrap leen el instalador; una rama solo puede aparecer ahí como canal de desarrollo.
BOOTSTRAPS = ("instalar.sh", "instalar.ps1")
CANALES = (INSTALADOR, *BOOTSTRAPS)
# La única línea que puede nombrar el zip del repositorio: el canal de desarrollo.
CANAL = "CANAL_DESARROLLO"
INTERNAS = distribucion.INTERNAS
_NOMBRE = re.compile(r"^(?P<nombre>[A-Za-z0-9][A-Za-z0-9._-]*)(?P<extras>\[[^\]]*\])?")
_URL = re.compile(r"https?://")
_ZIP = re.compile(r"github\.com/PabloPC05/campus-usc/archive/[^\"'\s]+")
_RAMA = re.compile(r"refs/heads/[A-Za-z0-9._/-]+")


@dataclass(frozen=True, slots=True)
class Requisito:
    file: str  # relative to the repository root
    texto: str  # as written in pyproject.toml
    nombre: str  # normalised, as in `INTERNAS`
    extras: str  # «[browser-auth]» or «»

    @property
    def exacto(self) -> bool:
        return "==" in self.texto and "@" not in self.texto


def _declarados(root: Path) -> dict[str, list[str]]:
    found: dict[str, list[str]] = {}
    for name in SOURCES:
        path = root / name
        if not path.exists():
            continue
        with path.open("rb") as handle:
            project = tomllib.load(handle).get("project") or {}
        requirements = list(project.get("dependencies") or [])
        for extra in (project.get("optional-dependencies") or {}).values():
            requirements += list(extra)
        found[name] = [str(item) for item in requirements]
    return found


def requisitos(root: Path) -> list[Requisito]:
    """Cada requisito interno declarado, en el orden en que se lee."""

    found: list[Requisito] = []
    for name, requirements in _declarados(root).items():
        for texto in requirements:
            match = _NOMBRE.match(texto.strip())
            if match is None or match.group("nombre") not in INTERNAS:
                continue
            found.append(
                Requisito(
                    file=name,
                    texto=texto.strip(),
                    nombre=match.group("nombre"),
                    extras=match.group("extras") or "",
                )
            )
    return found


def versiones(root: Path) -> dict[str, str]:
    """La versión declarada por cada una de las cuatro piezas."""

    found: dict[str, str] = {}
    for paquete in distribucion.PAQUETES:
        path = root / paquete.directorio / "pyproject.toml"
        if not path.exists():
            continue
        with path.open("rb") as handle:
            found[paquete.nombre] = str(
                (tomllib.load(handle).get("project") or {}).get("version") or ""
            )
    return found


def check(root: Path, *, tags: Iterable[str] | None = None) -> list[str]:
    """Lo que está mal en las referencias internas, en mensajes para una persona."""

    problems: list[str] = []
    declared = versiones(root)
    missing = sorted(INTERNAS - set(declared))
    if missing:
        problems.append(
            "No encuentro la versión de: " + ", ".join(missing) + " (¿se movió un pyproject.toml?)"
        )
        return problems
    distinct = sorted({value for value in declared.values() if value})
    if len(distinct) != 1:
        problems.append(
            "Las cuatro piezas no declaran la misma versión ("
            + ", ".join(f"{name}=={value or '?'}" for name, value in sorted(declared.items()))
            + "): se publican juntas"
        )
        return problems
    version = distinct[0]

    found = requisitos(root)
    if not found:
        problems.append(
            "No hay ninguna referencia interna: el CLI dejó de declarar el motor y el módulo "
            "(¿se renombró el repositorio? mira `ci/dependencias_internas.py`)"
        )
    for requisito in found:
        if _URL.search(requisito.texto):
            problems.append(
                f"{requisito.file}: «{requisito.texto}» viene de una URL, y una rama se mueve: "
                f"declara la versión exacta, «{requisito.nombre}{requisito.extras}=={version}»"
            )
            continue
        if (
            not requisito.exacto
            or requisito.texto != f"{requisito.nombre}{requisito.extras}=={version}"
        ):
            problems.append(
                f"{requisito.file}: «{requisito.texto}» tiene que ser exactamente "
                f"«{requisito.nombre}{requisito.extras}=={version}» (las cuatro piezas se publican "
                "con la misma versión; fíjala con `python3 ci/fijar_dependencias_internas.py "
                f"--version {version} --apply`)"
            )
    problems += _check_canales(root)
    return problems


def _check_canales(root: Path) -> list[str]:
    """El instalador solo puede nombrar una rama en la línea del canal de desarrollo.

    Vale para el `instalar.py` (el zip de ``main``) y para los dos bootstrap (la rama de la que
    leen el `instalar.py`). Sin esta comprobación, una rama podría volver a colarse por el único
    sitio que decide qué se instala, que es justo el que se quería fijar.
    """

    problems = []
    for name in CANALES:
        path = root / name
        try:
            text = path.read_text(encoding="utf-8")
        except OSError:
            continue
        for number, line in enumerate(text.splitlines(), start=1):
            if not (_ZIP.search(line) or _RAMA.search(line)):
                continue
            if not line.lstrip().lstrip("$").startswith(CANAL):
                problems.append(
                    f"{name}:{number}: nombra una rama fuera de `{CANAL}`: una versión publicada "
                    "se instala desde sus wheels, no desde una rama"
                )
    return problems


def pinned(root: Path, version: str) -> dict[str, str]:
    """El contenido nuevo de cada pyproject, con las piezas internas en ``==version``."""

    version = version.strip().removeprefix("v")
    changes: dict[str, str] = {}
    for name in SOURCES:
        path = root / name
        try:
            text = path.read_text(encoding="utf-8")
        except OSError:
            continue
        rewritten = _reescribir(text, version)
        if rewritten != text:
            changes[name] = rewritten
    return changes


def pin(root: Path, version: str) -> dict[str, str]:
    """Escribe las referencias; devuelve los ficheros que cambiaron."""

    changes = pinned(root, version)
    for name, text in changes.items():
        (root / name).write_text(text, encoding="utf-8")
    return changes


def _reescribir(text: str, version: str) -> str:
    """`name[extras] @ url` and `name[extras]==old` both become `name[extras]==version`."""

    pattern = re.compile(
        r"(?P<nombre>" + "|".join(sorted(map(re.escape, INTERNAS))) + r")"
        r"(?P<extras>\[[^\]]*\])?"
        r"\s*(?:@\s*[^\"'\s\]}]+|==[^\"'\s,\]}]+)"
    )
    return pattern.sub(
        lambda match: f"{match.group('nombre')}{match.group('extras') or ''}=={version}", text
    )
