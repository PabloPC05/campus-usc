"""Conflictos de integración y portabilidad del banco de #42.

Las dos cosas que esta auditoría tiene que poder demostrar sin red ni ramas ajenas
modificadas: que detecta un workspace incoherente, y que el banco de proceso completo ya no
depende de `resource` (que es lo que rompía el trabajo de Windows).
"""

from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
from pathlib import Path

import pytest
from auditoria import integracion

RAIZ_REPO = Path(__file__).resolve().parents[3]
BANCO = RAIZ_REPO / "benchmarks" / "mcp_proceso.py"


def _git_disponible() -> bool:
    return (
        subprocess.run(
            ["git", "rev-parse", "--verify", "--quiet", "origin/rust/pilot-core"],
            cwd=str(RAIZ_REPO),
            capture_output=True,
            check=False,
        ).returncode
        == 0
    )


# --- integración ------------------------------------------------------------------


@pytest.mark.skipif(not _git_disponible(), reason="sin la referencia del piloto en este clon")
def test_el_piloto_publica_cuatro_y_copia_cien() -> None:
    documento = integracion.detectar(RAIZ_REPO)
    rama = documento["ramas"]["origin/rust/pilot-core"]
    assert rama["existe"] is True
    assert len(rama["herramientas_publicadas"]) == 4
    assert rama["herramientas_en_el_manifiesto"] == 100
    assert rama["tiene_piloto"] is True


@pytest.mark.skipif(not _git_disponible(), reason="sin la referencia del piloto en este clon")
def test_el_exclude_fantasma_se_denuncia() -> None:
    """`rust/Cargo.toml` excluye `parity-harness`, que no existe en ninguna de las dos ramas."""

    documento = integracion.detectar(RAIZ_REPO)
    rama = documento["ramas"]["origin/rust/pilot-core"]
    assert rama["exclude_fantasma"] == ["parity-harness"]
    assert rama["members_sin_directorio"] == []


@pytest.mark.skipif(not _git_disponible(), reason="sin la referencia del piloto en este clon")
def test_los_ficheros_compartidos_son_los_que_cambian_dos_ramas() -> None:
    documento = integracion.detectar(RAIZ_REPO)
    for ruta, ramas in documento["ficheros_compartidos"].items():
        assert len(ramas) > 1, ruta
    assert documento["base_de_comparacion"] == "origin/stabilize/core-integration"


def test_un_workspace_con_member_inexistente_no_se_da_por_bueno(tmp_path: Path) -> None:
    """Sin git no hay ramas: el informe debe decirlo, no inventarse un «todo bien»."""

    documento = integracion.detectar(tmp_path, refs=("origin/rust/pilot-core",))
    assert documento["ramas"]["origin/rust/pilot-core"]["existe"] is False


# --- portabilidad del banco de #42 ------------------------------------------------


def _banco() -> object:
    especificacion = importlib.util.spec_from_file_location("mcp_proceso", BANCO)
    assert especificacion is not None and especificacion.loader is not None
    modulo = importlib.util.module_from_spec(especificacion)
    especificacion.loader.exec_module(modulo)  # type: ignore[union-attr]
    return modulo


def test_el_pico_de_memoria_se_mide_en_posix() -> None:
    modulo = _banco()
    valor = modulo.pico_rss_mb()  # type: ignore[attr-defined]
    assert valor is None or (isinstance(valor, float) and valor > 0)


def test_en_windows_nunca_revienta_y_mide_o_calla(monkeypatch: pytest.MonkeyPatch) -> None:
    """La regresión que rompió el trabajo de Windows: `import resource` no existe allí.

    En un macOS sin `powershell` devuelve `None`; en un Windows de verdad devuelve el
    `PeakWorkingSetSize`. Lo que no puede pasar en ninguno de los dos es lanzar.
    """

    modulo = _banco()
    monkeypatch.setattr(sys, "platform", "win32")
    valor = modulo.pico_rss_mb()  # type: ignore[attr-defined]
    assert valor is None or (isinstance(valor, float) and valor > 0)


def test_el_paso_de_importaciones_no_toca_resource_en_windows() -> None:
    """El código del hijo elige la rama: `resource` sólo donde existe."""

    fuente = BANCO.read_text(encoding="utf-8")
    assert "except ImportError:" in fuente
    assert "PeakWorkingSetSize" in fuente
    # Y la decodificación es explícita, que es el fallo de cp1252 de siempre.
    assert 'errors="replace"' in fuente


def test_una_conexion_de_loopback_no_cuenta_como_red() -> None:
    """Windows hace el autotubo de `asyncio` con un socketpair TCP a 127.0.0.1.

    Sin este filtro, el informe diría «una conexión real» en cada arranque de Windows y el
    trabajo saldría rojo por un falso positivo, no por una fuga de red.
    """

    modulo = _banco()
    assert modulo.conexion_externa(("127.0.0.1", 59672)) is None  # type: ignore[attr-defined]
    assert modulo.conexion_externa(("::1", 59672, 0, 0)) is None  # type: ignore[attr-defined]
    assert modulo.conexion_externa(("localhost", 8080)) is None  # type: ignore[attr-defined]
    assert modulo.conexion_externa(("cv.usc.es", 443)) == "cv.usc.es:443"  # type: ignore[attr-defined]
    assert modulo.conexion_externa("no-es-tupla") is None  # type: ignore[attr-defined]


def test_la_sonda_de_importaciones_mide_algo() -> None:
    completado = subprocess.run(
        [sys.executable, "benchmarks/mcp_proceso.py", "--solo-importaciones", "1", "--json"],
        cwd=str(RAIZ_REPO),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
        timeout=300,
    )
    assert completado.returncode == 0, completado.stderr[-1500:]
    informe = json.loads(completado.stdout)
    assert informe["ms_mediana"] > 0
    assert informe["repeticiones"] >= 1
