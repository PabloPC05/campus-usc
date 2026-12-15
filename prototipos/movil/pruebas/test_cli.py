"""El flujo completo, tal y como lo vería una prueba manual en el simulador."""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[1]


def _ejecutar(*argumentos: str) -> subprocess.CompletedProcess[str]:
    entorno = dict(os.environ)
    entorno["PYTHONPATH"] = str(RAIZ)
    return subprocess.run(
        [sys.executable, "-m", "campus_export", *argumentos],
        capture_output=True,
        text=True,
        timeout=60,
        cwd=RAIZ,
        env=entorno,
        check=False,
    )


def test_el_flujo_imprime_el_resumen_y_la_carga(tmp_path: Path) -> None:
    documento = tmp_path / "tema-3.md"
    documento.write_text("# Tema 3\n\nLa célula eucariota.\n", encoding="utf-8")
    resultado = _ejecutar(
        "--archivo",
        str(documento),
        "--tipo",
        "markdown",
        "--asignatura",
        "Bioloxía Celular",
    )
    assert resultado.returncode == 0, resultado.stderr
    assert "Voy a compartir con el asistente un contenido que he elegido yo" in resultado.stdout
    assert "No se envía la sesión del Campus" in resultado.stdout
    carga = json.loads(resultado.stdout.split("\n\n", 1)[1])
    assert carga["esquema"] == "campus-compartido/1"
    assert carga["asignatura"] == "Bioloxía Celular"
    assert carga["procedencia"]["red"] is False
    assert "La célula eucariota." in carga["texto"]


def test_una_pagina_guardada_con_sesion_se_rechaza_sin_repetir_el_valor(tmp_path: Path) -> None:
    guardada = tmp_path / "pagina.html"
    guardada.write_text(
        "<html><body><p>Apuntes</p><p>MoodleSession=NO_DEBE_SALIR</p></body></html>",
        encoding="utf-8",
    )
    resultado = _ejecutar("--archivo", str(guardada), "--tipo", "html")
    assert resultado.returncode == 2
    assert "NO_DEBE_SALIR" not in resultado.stdout + resultado.stderr
    assert "cookie de Moodle" in resultado.stderr


def test_un_pdf_no_se_lee_todavia_y_se_explica(tmp_path: Path) -> None:
    falso = tmp_path / "tema.pdf"
    falso.write_bytes(b"%PDF-1.4\xff\xfe")
    resultado = _ejecutar("--archivo", str(falso), "--tipo", "texto")
    assert resultado.returncode == 2
    assert "no lee PDF todavía" in resultado.stderr


def test_un_enlace_se_guarda_sin_abrirlo() -> None:
    resultado = _ejecutar("--archivo", "https://campus.usc.gal/x", "--tipo", "url", "--json")
    assert resultado.returncode == 0, resultado.stderr
    carga = json.loads(resultado.stdout)
    assert carga["enlaces"] == ["https://campus.usc.gal/x"]
    assert carga["procedencia"]["red"] is False
