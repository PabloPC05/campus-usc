"""Pruebas del sitio de presentación.

Comprueban tres cosas:

1. que el sitio, tal como está en el repositorio, pasa las revisiones de enlaces
   y accesibilidad básica;
2. que esas revisiones no son de adorno: se rompe una copia del sitio a
   propósito y se verifica que el fallo se detecta;
3. que la construcción produce lo que dicen las instrucciones.

Se ejecutan sin dependencias, con la biblioteca estándar:

    python3 -m unittest discover -s web/pruebas
"""

from __future__ import annotations

import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

AQUI = Path(__file__).resolve().parent
WEB = AQUI.parent
SITIO = WEB / "sitio"

# Los slugs no siempre son el mismo nombre en los dos idiomas.
PAREJAS = {"privacidad/": "privacidade/", "accesibilidad/": "accesibilidade/"}
INVERSA = {gallego: castellano for castellano, gallego in PAREJAS.items()}
HERRAMIENTAS = WEB / "herramientas"
sys.path.insert(0, str(HERRAMIENTAS))

import comprobar_sitio  # noqa: E402
import construir  # noqa: E402


class CopiaDelSitio:
    """Una copia desechable del sitio, para romperla sin miedo."""

    def __enter__(self) -> Path:
        self._carpeta = tempfile.TemporaryDirectory()
        destino = Path(self._carpeta.name) / "sitio"
        shutil.copytree(SITIO, destino)
        return destino

    def __exit__(self, *_):
        self._carpeta.cleanup()
        return False


class ElSitioEstaBien(unittest.TestCase):
    def test_pasa_las_comprobaciones(self):
        problemas = comprobar_sitio.revisar(SITIO)
        self.assertEqual(problemas, [], "\n".join(problemas))

    def test_cada_pagina_tiene_su_pareja_de_idioma(self):
        paginas = {p.relative_to(SITIO).as_posix() for p in comprobar_sitio.rutas_del_sitio(SITIO)}
        for pagina in paginas:
            if pagina == "404.html":
                continue
            carpeta = pagina.rsplit("index.html", 1)[0]
            en_gallego = carpeta.startswith("gl/")
            base = carpeta[3:] if en_gallego else carpeta
            traducida = (INVERSA if en_gallego else PAREJAS).get(base, base)
            gemela = f"{'' if en_gallego else 'gl/'}{traducida}index.html"
            self.assertIn(gemela, paginas, f"falta la pareja en el otro idioma de {pagina}")

    def test_las_paginas_de_contenido_no_llevan_javascript_propio(self):
        for ruta in comprobar_sitio.rutas_del_sitio(SITIO):
            _, pagina = comprobar_sitio.leer_pagina(ruta)
            relativa = ruta.relative_to(SITIO).as_posix()
            esperado = ["pwa.js"] if relativa in {"index.html"} else None
            if relativa.endswith("app/index.html"):
                # La app necesita su lista; es la única excepción, y está avisada.
                self.assertEqual(
                    [Path(script).name for script in pagina.scripts],
                    ["lista.js", "pwa.js"],
                    relativa,
                )
                continue
            self.assertEqual([Path(s).name for s in pagina.scripts], ["pwa.js"], relativa)
            if esperado is not None:
                self.assertEqual(esperado, ["pwa.js"])

    def test_la_hoja_es_mobile_first(self):
        hoja = (SITIO / "estilos" / "estilo.css").read_text(encoding="utf-8")
        self.assertNotRegex(hoja, r"@media\s*\(\s*max-width")
        self.assertIn("@media (min-width", hoja)
        # Un dedo, no un ratón: el área de toque se declara una vez y se usa.
        self.assertIn("--toque", hoja)

    def test_el_manifiesto_y_sus_iconos_existen(self):
        import json

        manifiesto = json.loads((SITIO / "manifest.json").read_text(encoding="utf-8"))
        for icono in manifiesto["icons"]:
            ruta = SITIO / icono["src"]
            self.assertTrue(ruta.exists(), icono["src"])
            self.assertIsNotNone(comprobar_sitio.tamano_png(ruta))

    def test_el_service_worker_solo_precarga_lo_que_existe(self):
        texto = (SITIO / "sw.js").read_text(encoding="utf-8")
        for nombre in ("PAGINAS", "RECURSOS"):
            bloque = re.search(rf"const {nombre} = \[(.*?)\];", texto, re.DOTALL)
            self.assertIsNotNone(bloque, nombre)
            for entrada in re.findall(r'"([^"]*)"', bloque.group(1)):
                ruta = SITIO / entrada
                if entrada == "" or entrada.endswith("/"):
                    ruta = ruta / "index.html"
                self.assertTrue(ruta.exists(), f"{nombre}: {entrada}")


class NoSePrometeLoQueNoHay(unittest.TestCase):
    """Las páginas que podrían exagerar se leen y se comprueban."""

    def leer(self, ruta: str) -> str:
        """El HTML con los espacios normalizados, para buscar frases sin depender del salto de línea."""
        crudo = (SITIO / ruta).read_text(encoding="utf-8")
        return " ".join(crudo.split())

    def test_descargas_no_inventa_archivos(self):
        texto = self.leer("descargas/index.html")
        self.assertIn("Sin publicar", texto)
        self.assertIsNone(re.search(r'href="[^"]*\.(zip|whl|dmg|exe|msi)"', texto, re.IGNORECASE))
        self.assertNotIn("download>", texto)
        self.assertNotIn("download=", texto)

    def test_movil_dice_que_no_puede_leer_el_campus(self):
        texto = self.leer("movil/index.html")
        self.assertIn("Ninguna otra web", texto)
        self.assertIn("puede leerla", texto)
        self.assertIn("no se puede hacer desde una web", texto)

    def test_claude_remoto_sigue_sin_estar_desplegado(self):
        texto = self.leer("claude/index.html")
        self.assertIn("no está desplegada", texto)
        self.assertIn("No hay fecha", texto)
        self.assertIn("no se promete", texto)
        self.assertIn("estado--futuro", texto)
        # Ni un botón que prometa conectarlo.
        self.assertNotIn("conectar ahora", texto.lower())

    def test_index_ensena_el_movil_antes_que_la_terminal(self):
        texto = self.leer("index.html")
        self.assertLess(texto.index('href="movil/"'), texto.index('href="cli/"'))

    def test_no_hay_enlaces_de_descarga_en_ninguna_pagina(self):
        for ruta in comprobar_sitio.rutas_del_sitio(SITIO):
            texto = ruta.read_text(encoding="utf-8")
            self.assertIsNone(
                re.search(r'href="[^"]*\.(zip|whl|dmg|exe|msi|tar\.gz)"', texto, re.IGNORECASE),
                ruta.relative_to(SITIO).as_posix(),
            )


class LasComprobacionesDetectanFallos(unittest.TestCase):
    """Si estas pruebas fallan, las de arriba no valen nada."""

    def assertDetecta(self, destino: Path, fragmento: str):
        problemas = comprobar_sitio.revisar(destino)
        self.assertTrue(
            any(fragmento in problema for problema in problemas),
            f"no se detectó «{fragmento}»:\n" + "\n".join(problemas),
        )

    def test_enlace_roto(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace('href="../beta/"', 'href="../no-existe/"', 1),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "enlace roto")

    def test_enlace_externo_inventado(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace(
                    "</main>", '<p><a href="https://descargas-inventadas.example/">aquí</a></p></main>'
                ),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "enlace externo no permitido")

    def test_rastreador(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace(
                    "</body>", '<script src="https://www.googletagmanager.com/gtag/js"></script></body>'
                ),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "script externo")

    def test_dos_h1(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace("</main>", "<h1>Otra</h1></main>"),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "2 h1")

    def test_sin_aviso_de_proyecto_no_oficial(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            texto = ruta.read_text(encoding="utf-8")
            self.assertIn("no oficial", texto.lower())
            ruta.write_text(texto.replace("no oficial", "independiente"), encoding="utf-8")
            self.assertDetecta(destino, "no dice que el proyecto no es oficial")

    def test_imagen_sin_alt(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace(
                    "</main>", '<p><img src="../favicon.svg"></p></main>'
                ),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "imagen sin alt")

    def test_tabla_sin_titulo(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace(
                    "</main>", "<table><tr><td>x</td></tr></table></main>"
                ),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "tabla sin <caption>")

    def test_idioma_equivocado(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "gl" / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace('<html lang="gl">', '<html lang="es">', 1),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "no coincide con la carpeta")

    def test_service_worker_que_precarga_algo_inexistente(self):
        with CopiaDelSitio() as destino:
            ruta = destino / "sw.js"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace(
                    '"favicon.svg",', '"favicon.svg",\n  "no-existe.html",', 1
                ),
                encoding="utf-8",
            )
            self.assertDetecta(destino, "se precarga algo que no existe")

    def test_icono_del_manifiesto_que_no_existe(self):
        with CopiaDelSitio() as destino:
            (destino / "iconos" / "icono-512.png").unlink()
            self.assertDetecta(destino, "icono que no existe")


class LaConstruccionFunciona(unittest.TestCase):
    def test_construye_sin_direccion_publica(self):
        with tempfile.TemporaryDirectory() as carpeta:
            destino = Path(carpeta) / "dist"
            self.assertEqual(construir.construir(destino, None), 0)
            self.assertTrue((destino / "index.html").exists())
            self.assertTrue((destino / ".nojekyll").exists())
            self.assertTrue((destino / "_headers").exists())
            self.assertFalse((destino / "sitemap.xml").exists())
            self.assertEqual(comprobar_sitio.revisar(destino), [])

    def test_construye_con_direccion_publica(self):
        with tempfile.TemporaryDirectory() as carpeta:
            destino = Path(carpeta) / "dist"
            base = "https://campus.example.org"
            self.assertEqual(construir.construir(destino, base), 0)
            sitemap = (destino / "sitemap.xml").read_text(encoding="utf-8")
            self.assertIn("<loc>https://campus.example.org/movil/</loc>", sitemap)
            self.assertIn("<loc>https://campus.example.org/gl/movil/</loc>", sitemap)
            self.assertNotIn("404.html", sitemap)

            movil = (destino / "movil" / "index.html").read_text(encoding="utf-8")
            self.assertIn('<link rel="canonical" href="https://campus.example.org/movil/">', movil)
            self.assertIn('hreflang="gl" href="https://campus.example.org/gl/movil/"', movil)

            gl = (destino / "gl" / "movil" / "index.html").read_text(encoding="utf-8")
            self.assertIn('hreflang="es" href="https://campus.example.org/movil/"', gl)
            self.assertEqual(comprobar_sitio.revisar(destino), [])

    def test_no_construye_si_el_sitio_esta_roto(self):
        with CopiaDelSitio() as copia, tempfile.TemporaryDirectory() as carpeta:
            ruta = copia / "faq" / "index.html"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace('href="../beta/"', 'href="../nada/"', 1),
                encoding="utf-8",
            )
            original = construir.SITIO
            construir.SITIO = copia
            try:
                destino = Path(carpeta) / "dist"
                self.assertEqual(construir.construir(destino, None), 1)
                self.assertFalse(destino.exists())
            finally:
                construir.SITIO = original


if __name__ == "__main__":
    unittest.main()
