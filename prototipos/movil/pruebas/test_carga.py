"""La carga que la hoja de compartir entregaría al asistente."""

from __future__ import annotations

from datetime import UTC, datetime

import pytest
from campus_export import ArchivoCompartido, CargaInvalida, SecretoEnLaCarga
from campus_export.carga import (
    MAX_ARCHIVOS,
    MAX_CARACTERES_POR_ARCHIVO,
    construir_carga,
    resumen_para_pegar,
)

AHORA = datetime(2026, 12, 15, 10, 30, 0, tzinfo=UTC)
HTML = """<html><head><style>p{color:red}</style><script>var s = "ruido"</script>
</head><body><h1>Tema 3</h1><p>La célula eucariota.</p><script>secreto()</script>
<div>Mitocondrias <b>y</b> cloroplastos.</div></body></html>"""


def test_una_carga_declara_de_donde_viene_y_que_no_ha_tocado() -> None:
    carga = construir_carga(
        [ArchivoCompartido("tema-3.html", "html", HTML)],
        curso="2026/27",
        asignatura="Bioloxía Celular",
        ahora=AHORA,
    )
    assert carga["esquema"] == "campus-compartido/1"
    assert carga["creado_en"] == "2026-12-15T10:30:00+00:00"
    assert carga["procedencia"] == {
        "via": "compartido-por-la-persona",
        "red": False,
        "sesion": False,
        "credenciales": False,
    }
    assert carga["curso"] == "2026/27"
    assert carga["asignatura"] == "Bioloxía Celular"


def test_el_texto_llega_limpio_y_sin_el_contenido_de_script_ni_style() -> None:
    carga = construir_carga([ArchivoCompartido("tema-3.html", "html", HTML)], ahora=AHORA)
    texto = str(carga["texto"])
    assert "Tema 3" in texto and "La célula eucariota." in texto
    assert "Mitocondrias y cloroplastos." in texto
    assert "color:red" not in texto and "secreto()" not in texto
    assert "<" not in texto and ">" not in texto


def test_la_misma_entrada_produce_la_misma_carga() -> None:
    archivos = [ArchivoCompartido("apuntes.md", "markdown", "# Tema\n\nTexto.")]
    primera = construir_carga(archivos, ahora=AHORA)
    segunda = construir_carga(archivos, ahora=AHORA)
    assert primera == segunda
    assert primera["archivos"][0]["sha256"] == segunda["archivos"][0]["sha256"]


def test_una_sesion_dentro_de_lo_compartido_rompe_la_carga_sin_repetirla() -> None:
    guardado = (
        "<html><body><p>Apuntes</p>"
        "<p>Cookie: MoodleSession=abc123secreto; PHPSESSID=otro</p></body></html>"
    )
    with pytest.raises(SecretoEnLaCarga) as fallo:
        construir_carga([ArchivoCompartido("pagina.html", "html", guardado)], ahora=AHORA)
    mensaje = str(fallo.value)
    assert "abc123secreto" not in mensaje and "otro" not in mensaje
    assert "cookie de Moodle" in mensaje and "cookie de PHP" in mensaje


def test_los_enlaces_se_guardan_sin_abrirlos_y_solo_por_https() -> None:
    carga = construir_carga(
        [ArchivoCompartido("material", "url", "https://campus.usc.gal/mod/resource/view.php?id=9")],
        ahora=AHORA,
    )
    assert carga["enlaces"] == ["https://campus.usc.gal/mod/resource/view.php?id=9"]
    assert carga["texto"] == ""
    for malo in (
        "http://campus.usc.gal/x",
        "https://usuario:clave@campus.usc.gal/x",
        "campus.usc.gal/x",
    ):
        with pytest.raises(CargaInvalida):
            construir_carga([ArchivoCompartido("enlace", "url", malo)], ahora=AHORA)


def test_los_limites_y_los_nombres_se_comprueban_antes_de_preparar_nada() -> None:
    with pytest.raises(CargaInvalida):
        construir_carga([], ahora=AHORA)
    with pytest.raises(CargaInvalida):
        construir_carga(
            [ArchivoCompartido(f"a{n}.txt", "texto", "x") for n in range(MAX_ARCHIVOS + 1)],
            ahora=AHORA,
        )
    with pytest.raises(CargaInvalida):
        construir_carga(
            [ArchivoCompartido("grande.txt", "texto", "x" * (MAX_CARACTERES_POR_ARCHIVO + 1))],
            ahora=AHORA,
        )
    with pytest.raises(CargaInvalida):
        ArchivoCompartido("../../sudoers", "texto", "x")
    with pytest.raises(CargaInvalida):
        ArchivoCompartido("notas.txt", "texto", "   ")
    with pytest.raises(CargaInvalida):
        ArchivoCompartido("notas.pdf", "pdf", "x")
    with pytest.raises(CargaInvalida):
        construir_carga(
            [ArchivoCompartido("n.txt", "texto", "x")], intencion="publicar", ahora=AHORA
        )


def test_el_resumen_enseña_que_se_comparte_y_no_lleva_el_texto_entero() -> None:
    carga = construir_carga(
        [ArchivoCompartido("tema-3.html", "html", HTML)],
        asignatura="Bioloxía Celular",
        ahora=AHORA,
    )
    resumen = resumen_para_pegar(carga)
    assert "tema-3.html" in resumen
    assert "No se envía la sesión del Campus" in resumen
    assert "La célula eucariota" not in resumen
    assert len(resumen) <= 600
