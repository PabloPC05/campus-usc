"""Las dos capas del empaquetado se importan planas, como `ci/`.

`packaging` no puede ser un paquete importable: ese nombre ya lo ocupa la biblioteca `packaging`
de PyPI, que está instalada porque la usan hatchling y otras herramientas. Si se añadiera la
raíz del repositorio a `sys.path` e intentara `from packaging.claude import ...`, Python
resolvería la biblioteca instalada y no este directorio. Por eso los módulos se llaman por su
nombre suelto (`targets`, `manifest`, `protocol`…), con el directorio de cada capa en el camino.
"""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
MOTOR = HERE.parent / "motor"
CLAUDE = HERE.parent / "claude"
ROOT = HERE.parent.parent

for entry in (str(MOTOR), str(CLAUDE), str(ROOT)):
    if entry not in sys.path:
        sys.path.insert(0, entry)


@pytest.fixture(scope="session")
def version() -> str:
    from ci import distribucion

    return distribucion.version_unica(ROOT)


@pytest.fixture(scope="session")
def targets():
    import targets as t

    return t


@pytest.fixture(scope="session")
def manifest_module():
    import manifest

    return manifest
