"""El instalador que se publica va fijado: una etiqueta que no se mueve y un sha256.

La regla que se comprueba aquí es la que hacía falta: los wheels se verifican contra el manifiesto,
pero el `instalar.py` que verifica era el de `main`, así que quien podía cambiar lo que se instala
era justo la pieza que nadie miraba. Una release publica su instalador, la plantilla que lo lee
nombra la etiqueta de la que sale y el sha256 que tiene que dar, y `verificar` se niega a dar por
buena una carpeta donde eso no está.
"""

from __future__ import annotations

import hashlib
import shutil
import subprocess
from pathlib import Path

import pytest

from ci import distribucion

ROOT = Path(__file__).resolve().parent.parent
SH = shutil.which("sh")


def _plantillas() -> dict[str, str]:
    return {name: (ROOT / name).read_text(encoding="utf-8") for name in distribucion.BOOTSTRAPS}


# --- la copia del repositorio -------------------------------------------------------------


def test_la_copia_del_repositorio_no_esta_fijada():
    """Sin versión ni sha256: no puede instalar nada por su cuenta, y lo dice."""

    for name, text in _plantillas().items():
        assert "VERSION=''" in text or "$VERSION = ''" in text, name


def test_el_repositorio_solo_nombra_una_rama_en_el_canal_de_desarrollo():
    for name, text in _plantillas().items():
        for line in text.splitlines():
            if "refs/heads/" in line:
                assert line.lstrip().lstrip("$").startswith("CANAL_DESARROLLO"), (name, line)


def test_el_instalador_no_baja_el_zip_de_una_rama():
    for name, text in _plantillas().items():
        assert "/archive/" not in text, name


# --- una release --------------------------------------------------------------------------


def test_una_release_fija_la_etiqueta_y_el_sha256(tmp_path):
    escritos = distribucion.escribir_bootstrap(ROOT, tmp_path, "v0.11.0")
    assert {path.name for path in escritos} == {distribucion.INSTALADOR, *distribucion.BOOTSTRAPS}

    sha = hashlib.sha256((ROOT / "instalar.py").read_bytes()).hexdigest()
    sh = (tmp_path / "instalar.sh").read_text(encoding="utf-8")
    ps1 = (tmp_path / "instalar.ps1").read_text(encoding="utf-8")

    assert "VERSION='0.11.0'" in sh
    assert f"INSTALAR_PY_SHA256='{sha}'" in sh
    assert "$VERSION = '0.11.0'" in ps1
    assert f"$INSTALAR_PY_SHA256 = '{sha}'" in ps1
    # La etiqueta de la que se lee es la de la versión: una etiqueta no se mueve. La rama sigue
    # nombrada, pero solo en la línea del canal de desarrollo, al que hay que entrar a mano.
    assert 'REF="refs/tags/v$VERSION"' in sh
    assert '"refs/tags/v$VERSION"' in ps1
    for text in (sh, ps1):
        for line in text.splitlines():
            if "refs/heads/" in line:
                assert line.lstrip().lstrip("$").startswith("CANAL_DESARROLLO"), line


def test_sin_etiqueta_no_hay_nada_a_lo_que_fijarse(tmp_path):
    """Una carpeta de desarrollo no finge ser una release: la plantilla va tal cual."""

    distribucion.escribir_bootstrap(ROOT, tmp_path, "")
    assert "VERSION=''" in (tmp_path / "instalar.sh").read_text(encoding="utf-8")


def test_una_ref_que_no_es_una_etiqueta_se_rechaza(tmp_path):
    with pytest.raises(SystemExit):
        distribucion.escribir_bootstrap(ROOT, tmp_path, "main")


def test_el_hash_fijado_es_el_del_instalar_py_que_se_publica(tmp_path):
    distribucion.escribir_bootstrap(ROOT, tmp_path, "v0.11.0")
    published = (tmp_path / distribucion.INSTALADOR).read_bytes()
    assert published == (ROOT / "instalar.py").read_bytes()
    assert hashlib.sha256(published).hexdigest() in (tmp_path / "instalar.sh").read_text(
        encoding="utf-8"
    )


# --- la carpeta de la release ------------------------------------------------------------


def _release(tmp_path: Path, *, fijada: bool = True) -> tuple[Path, dict]:
    """Una carpeta como la que deja `build`: las cuatro piezas y el instalador."""

    version = distribucion.version_unica(ROOT)
    dist = tmp_path / "dist"
    dist.mkdir()
    for nombre in sorted(distribucion.INTERNAS):
        stem = nombre.replace("-", "_")
        (dist / f"{stem}-{version}-py3-none-any.whl").write_bytes(f"wheel {nombre}".encode())
        (dist / f"{nombre}-{version}.tar.gz").write_bytes(f"sdist {nombre}".encode())
    (dist / "constraints.txt").write_text("httpx==0.29.0\n", encoding="utf-8")
    distribucion.escribir_bootstrap(ROOT, dist, f"v{version}" if fijada else "")
    manifiesto = distribucion.manifiesto(ROOT, dist, ref=f"v{version}", commit="0" * 40)
    distribucion.escribir_manifiesto(manifiesto, dist)
    distribucion.escribir_checksums(dist)
    return dist, manifiesto


def test_la_release_incluye_y_describe_su_instalador(tmp_path):
    dist, manifiesto = _release(tmp_path)
    assert distribucion.verificar(dist) == []
    assert {distribucion.INSTALADOR, *distribucion.BOOTSTRAPS} <= set(manifiesto["ficheros"])
    assert len(manifiesto["ficheros"]) == 12  # 4 wheels + 4 sdists + constraints + los tres


def test_una_release_con_el_instalador_sin_fijar_no_se_da_por_buena(tmp_path):
    dist, _ = _release(tmp_path)
    # Se vuelve a poner la marca y se rehacen los hashes: así lo único que falla es el anclaje.
    sh = dist / "instalar.sh"
    text = sh.read_text(encoding="utf-8")
    sha = hashlib.sha256((dist / distribucion.INSTALADOR).read_bytes()).hexdigest()
    sh.write_text(text.replace(sha, "0" * 64), encoding="utf-8")
    manifiesto = distribucion.manifiesto(
        ROOT, dist, ref=f"v{distribucion.version_unica(ROOT)}", commit="0" * 40
    )
    distribucion.escribir_manifiesto(manifiesto, dist)
    distribucion.escribir_checksums(dist)

    problems = distribucion.verificar(dist)
    assert any("no lleva el sha256" in problem for problem in problems), problems


def test_un_instalador_sin_fijar_en_la_release_se_detecta(tmp_path):
    dist, _ = _release(tmp_path, fijada=False)
    problems = distribucion.verificar(dist)
    assert problems, "una carpeta de release con el instalador sin fijar no puede verificar"
    assert all("instalar" in problem for problem in problems)


# --- ejecutarlo de verdad -----------------------------------------------------------------


@pytest.mark.skipif(SH is None, reason="sin sh")
def test_el_bootstrap_es_un_script_de_sh_valido():
    subprocess.run([SH, "-n", str(ROOT / "instalar.sh")], check=True)


@pytest.mark.skipif(SH is None, reason="sin sh")
def test_sin_version_y_sin_pedirlo_se_niega_antes_de_tocar_la_red():
    # `encoding="utf-8"` y no `text=True` a secas: el script escribe UTF-8 pero `text=True`
    # decodifica con la codificación preferida del sistema, que en los runners de Windows es
    # cp1252. Ahí «no está fijado» llegaba como «no est\uFFFD fijado» y la prueba fallaba por la
    # decodificación, no por el mensaje. Es la misma trampa del Tab con `asyncio`.
    resultado = subprocess.run(
        [SH, str(ROOT / "instalar.sh")],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=60,
    )
    assert resultado.returncode == 1
    assert "no está fijado" in resultado.stdout + resultado.stderr
    assert "--desarrollo" in resultado.stdout + resultado.stderr
