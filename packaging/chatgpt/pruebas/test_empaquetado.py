"""El ZIP: qué lleva, qué no lleva y que dos builds den los mismos bytes."""

from __future__ import annotations

import hashlib
import json
import shutil
import tempfile
import unittest
import zipfile
from pathlib import Path

import ayuda
import empaquetar

RAIZ = ayuda.RAIZ

IMPRESCINDIBLES = (
    "plugin.json",
    "mcp.json",
    "mcp.windows.json",
    "runtime/arranque.py",
    "runtime/proxy.py",
    "assets/INSTALACION.md",
    "assets/marketplace-personal.json",
    "skills/campus/SKILL.md",
    "skills/configuracion/SKILL.md",
)

NO_VIAJAN = ("pruebas/", "validar.py", "empaquetar.py", "dist/", "__pycache__")


class Empaquetado(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls._tmp = tempfile.TemporaryDirectory()
        cls.tmp = Path(cls._tmp.name)
        cls.zip_ruta, cls.sha = empaquetar.construir(RAIZ, cls.tmp / "uno")
        with zipfile.ZipFile(cls.zip_ruta) as zipf:
            cls.nombres = zipf.namelist()
            cls.infos = {info.filename: info for info in zipf.infolist()}
            cls.contenido = {
                nombre: zipf.read(nombre).decode("utf-8")
                for nombre in cls.nombres
                if nombre.endswith((".json", ".md", ".py"))
            }

    @classmethod
    def tearDownClass(cls) -> None:
        cls._tmp.cleanup()

    def test_dos_builds_dan_el_mismo_sha256(self) -> None:
        _, segundo = empaquetar.construir(RAIZ, self.tmp / "dos")
        self.assertEqual(segundo, self.sha)

    def test_el_sha256_es_el_del_fichero(self) -> None:
        self.assertEqual(hashlib.sha256(self.zip_ruta.read_bytes()).hexdigest(), self.sha)

    def test_lleva_lo_imprescindible(self) -> None:
        for nombre in IMPRESCINDIBLES:
            self.assertIn(nombre, self.nombres)

    def test_no_lleva_pruebas_ni_herramientas(self) -> None:
        for nombre in self.nombres:
            for prohibido in NO_VIAJAN:
                self.assertNotIn(prohibido, nombre, f"{nombre} no debería viajar")

    def test_permisos_y_fechas_son_fijos(self) -> None:
        for nombre, info in self.infos.items():
            self.assertEqual(info.date_time, (1980, 1, 1, 0, 0, 0), nombre)
            self.assertEqual(info.create_system, 3, nombre)
            esperado = 0o755 if nombre == "runtime/arranque.py" else 0o644
            self.assertEqual(info.external_attr >> 16, esperado, nombre)

    def test_ninguna_entrada_se_comprime(self) -> None:
        """Sin deflate no hay zlib en el camino, y el hash no depende del sistema.

        Medido en la CI de la PR #38: con `ZIP_DEFLATED` el mismo árbol daba `ac71baa…` en
        macOS y `9054be6…` en Windows. Guardado sin comprimir, las cabeceras las escribe
        Python y el contenido es el del árbol, así que son los mismos bytes en cualquier
        sistema. Son 34 KB: no hay nada que ganar comprimiendo.
        """

        for nombre, info in self.infos.items():
            self.assertEqual(info.compress_type, zipfile.ZIP_STORED, nombre)

    def test_un_checkout_con_crlf_da_el_mismo_zip(self) -> None:
        """El checkout de Windows trae CRLF; el ZIP no puede cambiar por eso.

        Medido en la CI de la PR #38: el mismo commit daba `f48635c3…` en macOS y `f556eace…`
        en Windows, y convertir un árbol a CRLF a mano reproducía exactamente `f556eace…`. Ahora
        los ficheros de texto viajan con LF y el hash no depende de cómo se hizo el checkout.
        """

        destino = self.tmp / "crlf"
        copia = destino / "pkg"
        shutil.copytree(RAIZ, copia, ignore=shutil.ignore_patterns("dist", "__pycache__"))
        for ruta in copia.rglob("*"):
            if ruta.is_file() and ruta.suffix in {".py", ".json", ".md", ".txt", ".toml"}:
                crudo = ruta.read_bytes().replace(b"\r\n", b"\n")
                ruta.write_bytes(crudo.replace(b"\n", b"\r\n"))
        _, sha_con_crlf = empaquetar.construir(copia, destino / "salida")
        self.assertEqual(sha_con_crlf, self.sha)

    def test_ningun_fichero_de_texto_viaja_con_crlf(self) -> None:
        for nombre, texto in self.contenido.items():
            if not self.infos[nombre].filename.endswith((".py", ".json", ".md", ".txt", ".toml")):
                continue
            self.assertNotIn("\r\n", texto, nombre)

    def test_el_zip_se_valida_solo(self) -> None:
        """Lo que viaja pasa el validador otra vez, ya fuera del árbol de trabajo."""

        import validar

        extraido = self.tmp / "extraido"
        with zipfile.ZipFile(self.zip_ruta) as zipf:
            zipf.extractall(extraido)
        fallos = {r.id: r.detalle for r in validar.revisar(extraido) if not r.ok}
        # El manifiesto de dentro no tiene al lado el pyproject.toml del repositorio: la
        # única comprobación que no puede hacerse fuera de él es esa comparación de versión.
        self.assertEqual(set(fallos), set(), fallos)

    def test_los_manifiestos_de_dentro_siguen_diciendo_lo_mismo(self) -> None:
        plugin = json.loads(self.contenido["plugin.json"])
        mcp = json.loads(self.contenido["mcp.json"])
        self.assertEqual(plugin["name"], "campus-usc")
        self.assertEqual(next(iter(mcp["mcpServers"].values()))["type"], "stdio")


if __name__ == "__main__":
    unittest.main()
