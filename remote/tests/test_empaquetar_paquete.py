"""Pruebas del empaquetado reproducible."""

from __future__ import annotations

import shutil
import zipfile
from pathlib import Path

import empaquetar_paquete as empaquetador

PAQUETE = Path(__file__).resolve().parents[1] / "paquete-demo"


def test_dos_empaquetados_dan_los_mismos_bytes(tmp_path: Path) -> None:
    primero = empaquetador.construir_zip(PAQUETE, tmp_path / "uno.zip")
    segundo = empaquetador.construir_zip(PAQUETE, tmp_path / "dos.zip")

    assert primero.read_bytes() == segundo.read_bytes()
    assert empaquetador.sha256(primero) == empaquetador.sha256(segundo)


def test_el_zip_lleva_manifiestos_y_datos_sin_rutas_absolutas(tmp_path: Path) -> None:
    archivo = empaquetador.construir_zip(PAQUETE, tmp_path / "paquete.zip")

    with zipfile.ZipFile(archivo) as zip_abierto:
        nombres = zip_abierto.namelist()

    assert "plugin.json" in nombres
    assert "mcp.json" in nombres
    assert "datos/herramientas.json" in nombres
    assert all(not nombre.startswith("/") for nombre in nombres)
    assert all("__pycache__" not in nombre for nombre in nombres)


def test_no_empaqueta_si_la_validacion_falla(tmp_path: Path) -> None:
    paquete = tmp_path / "paquete"
    shutil.copytree(PAQUETE, paquete)
    (paquete / ".app.json").write_text("{}\n", encoding="utf-8")
    salida = tmp_path / "no.zip"

    assert empaquetador.main([str(paquete), "--salida", str(salida)]) == 1
    assert not salida.exists()
