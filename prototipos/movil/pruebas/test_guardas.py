"""Guardas del prototipo: ni red, ni credenciales, ni sesiones en lo que se comparte."""

from __future__ import annotations

import os
import subprocess
import sys
from datetime import UTC, datetime
from pathlib import Path

from campus_export import ArchivoCompartido, construir_carga
from campus_export.limpieza import detectar_secretos

RAIZ = Path(__file__).resolve().parents[1]
AHORA = datetime(2026, 12, 15, 10, 30, 0, tzinfo=UTC)

# Módulos que un prototipo de exportación explícita no debería cargar nunca: si aparecen,
# algo intentó hablar por la red en lugar de trabajar con el archivo compartido.
MODULOS_PROHIBIDOS = ("socket", "ssl", "http.client", "urllib.request", "ftplib", "smtplib")


def _python(codigo: str) -> subprocess.CompletedProcess[str]:
    entorno = dict(os.environ)
    entorno["PYTHONPATH"] = str(RAIZ)
    entorno.pop("PYTHONSTARTUP", None)
    return subprocess.run(
        [sys.executable, "-c", codigo],
        capture_output=True,
        text=True,
        timeout=60,
        cwd=RAIZ,
        env=entorno,
        check=False,
    )


def test_importar_y_usar_el_paquete_no_carga_ningun_modulo_de_red() -> None:
    codigo = (
        "import json, sys\n"
        "from campus_export import ArchivoCompartido, construir_carga\n"
        "carga = construir_carga([ArchivoCompartido('n.txt', 'texto', 'hola')])\n"
        "assert carga['procedencia']['red'] is False\n"
        f"print(json.dumps([m for m in {list(MODULOS_PROHIBIDOS)!r} if m in sys.modules]))\n"
    )
    resultado = _python(codigo)
    assert resultado.returncode == 0, resultado.stderr
    assert resultado.stdout.strip() == "[]"


def test_un_secreto_compartido_por_error_no_se_escribe_en_la_salida_de_errores() -> None:
    codigo = (
        "from campus_export import ArchivoCompartido, construir_carga\n"
        "try:\n"
        "    construir_carga([ArchivoCompartido('p.html', 'html',\n"
        "        '<p>MoodleSession=VALORQUENOAPARECE12345</p>')])\n"
        "except Exception as exc:\n"
        "    raise SystemExit(str(exc))\n"
    )
    resultado = _python(codigo)
    assert resultado.returncode != 0
    assert "VALORQUENOAPARECE12345" not in resultado.stdout
    assert "VALORQUENOAPARECE12345" not in resultado.stderr
    assert "cookie de Moodle" in resultado.stderr


def test_las_guardas_reconocen_las_formas_habituales_de_sesion() -> None:
    casos = {
        "cookie de Moodle": "MoodleSession=abc",
        "cookie de SimpleSAML": "SimpleSAMLSessionID=abc",
        "cookie de PHP": "PHPSESSID=abc",
        "sesión de la USC": "SESSID=abcdefgh12",
        "cabecera de autorización": "Authorization: Basic dXNlcjpwYXNz",
        "token de portador": "Authorization: Bearer abcdefghijklmnopqrstuvwxyz",
        "token JWT": "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJh",
        "contraseña en claro": "password: hunter2",
    }
    for clase, muestra in casos.items():
        assert clase in detectar_secretos(muestra), clase


def test_un_texto_normal_no_dispara_la_guarda() -> None:
    texto = (
        "# Tema 3\n\nLa célula eucariota tiene mitocondrias.\n\n"
        "Entrega antes del 20 de diciembre. Autorización del departamento pendiente."
    )
    assert detectar_secretos(texto) == []
    carga = construir_carga([ArchivoCompartido("tema-3.md", "markdown", texto)], ahora=AHORA)
    assert carga["limites"]["caracteres"] > 0


def test_la_carga_no_guarda_nada_en_disco() -> None:
    antes = {ruta.name for ruta in RAIZ.iterdir()}
    construir_carga([ArchivoCompartido("n.txt", "texto", "hola")], ahora=AHORA)
    despues = {ruta.name for ruta in RAIZ.iterdir()}
    assert antes == despues
