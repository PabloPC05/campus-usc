"""El `site/` del paquete tiene que comportarse como un directorio de sitio.

El fallo que atrapan estas pruebas: Python **no** procesa los ficheros ``.pth`` de un directorio
que solo está en ``PYTHONPATH``. `pywin32` necesita el suyo para poner ``win32`` en el camino y
encontrar ``win32job``; sin eso, en Windows el servidor no arranca. Se comprueba el mecanismo de
verdad, lanzando un intérprete, no solo que el fichero exista.
"""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

import payload


def test_write_sitecustomize_creates_the_hook(tmp_path):
    site = tmp_path / "site"
    site.mkdir()
    payload.write_sitecustomize(site)

    hook = site / "sitecustomize.py"
    assert hook.is_file()
    text = hook.read_text(encoding="utf-8")
    assert "site.addsitedir" in text
    assert "__file__" in text


def test_a_pth_in_site_is_honoured_because_of_the_hook(tmp_path):
    """El mecanismo, de punta a punta: un `.pth` que añade una carpeta con un módulo dentro."""

    site = tmp_path / "site"
    extra = site / "extra"
    extra.mkdir(parents=True)
    (extra / "modulo_de_prueba.py").write_text("VALOR = 42\n", encoding="utf-8")
    (site / "prueba.pth").write_text("extra\n", encoding="utf-8")
    payload.write_sitecustomize(site)

    script = "import modulo_de_prueba; print(modulo_de_prueba.VALOR)"
    result = subprocess.run(
        [sys.executable, "-c", script],
        capture_output=True,
        text=True,
        check=False,
        env={"PYTHONPATH": str(site), "PATH": "/usr/bin:/bin"},
    )

    assert result.returncode == 0, result.stderr
    assert result.stdout.strip() == "42"


def test_without_the_hook_the_pth_is_ignored(tmp_path):
    """La prueba anterior solo vale si esto falla: si no, no estaría probando nada."""

    site = tmp_path / "site"
    extra = site / "extra"
    extra.mkdir(parents=True)
    (extra / "modulo_de_prueba.py").write_text("VALOR = 42\n", encoding="utf-8")
    (site / "prueba.pth").write_text("extra\n", encoding="utf-8")

    script = "import modulo_de_prueba; print(modulo_de_prueba.VALOR)"
    result = subprocess.run(
        [sys.executable, "-c", script],
        capture_output=True,
        text=True,
        check=False,
        env={"PYTHONPATH": str(site), "PATH": "/usr/bin:/bin"},
    )

    assert result.returncode != 0
    assert "modulo_de_prueba" in result.stderr


def test_install_site_wires_the_hook(tmp_path, monkeypatch):
    """`install_site` deja el gancho puesto sin que haya que acordarse."""

    calls: list[Path] = []
    monkeypatch.setattr(payload, "_assert_no_browser", lambda site: None)
    monkeypatch.setattr(payload, "write_sitecustomize", lambda site: calls.append(site))

    site = tmp_path / "site"
    site.mkdir()
    (site / "algo-1.0.dist-info").mkdir()
    monkeypatch.setattr(payload, "_run", lambda *args, **kwargs: "")
    monkeypatch.setattr(payload, "installed_versions", lambda path: {})

    payload.install_site(
        payload.t.target("win32-x64"),
        tmp_path,
        {"mcp-usc": tmp_path / "mcp_usc-0.11.0-py3-none-any.whl"},
        "3.12.16",
    )

    assert calls == [site]
