"""El validador, probado en verde y en rojo.

Un validador que solo dice «ok» no vale nada: aquí se rompe el paquete a propósito, una
cosa por caso, y se exige que la comprobación concreta se ponga en rojo.
"""

from __future__ import annotations

import json
import shutil
import tempfile
import unittest
from pathlib import Path

import ayuda
import validar

RAIZ = ayuda.RAIZ
REPO = ayuda.REPO


def _copia(destino: Path) -> Path:
    paquete = destino / "chatgpt"
    shutil.copytree(RAIZ, paquete)
    return paquete


def _fallos(paquete: Path) -> dict[str, str]:
    return {r.id: r.detalle for r in validar.revisar(paquete) if not r.ok}


def _reescribir_json(ruta: Path, cambio) -> None:
    datos = json.loads(ruta.read_text(encoding="utf-8"))
    cambio(datos)
    ruta.write_text(json.dumps(datos, ensure_ascii=False, indent=2), encoding="utf-8")


class PaqueteEnVerde(unittest.TestCase):
    def test_todo_lo_que_se_comprueba_pasa_y_hay_bastantes_comprobaciones(self) -> None:
        resultados = validar.revisar(RAIZ)
        fallos = [r.linea() for r in resultados if not r.ok]
        self.assertEqual(fallos, [], "el paquete real tiene que estar limpio")
        self.assertGreaterEqual(len(resultados), 25)

    def test_la_version_del_paquete_es_la_del_repositorio(self) -> None:
        manifiesto = json.loads((RAIZ / "plugin.json").read_text(encoding="utf-8"))
        pyproject = (REPO / "pyproject.toml").read_text(encoding="utf-8")
        self.assertIn(f'version = "{manifiesto["version"]}"', pyproject)

    def test_el_paquete_declara_un_servidor_local(self) -> None:
        mcp = json.loads((RAIZ / "mcp.json").read_text(encoding="utf-8"))
        entrada = next(iter(mcp["mcpServers"].values()))
        self.assertEqual(entrada["type"], "stdio")
        self.assertEqual(entrada["cwd"], "${PLUGIN_ROOT}")

    def test_las_herramientas_propias_no_chocan_con_el_motor(self) -> None:
        fuente = (REPO / "mcp" / "src" / "mcp_usc" / "server.py").read_text(encoding="utf-8")
        propias = ("campus_plugin_estado", "campus_plugin_instrucciones")
        for nombre in propias:
            self.assertNotIn(nombre, fuente, f"{nombre} ya existe en el motor")

    def test_el_runtime_no_pide_credenciales(self) -> None:
        for fichero in (RAIZ / "runtime").glob("*.py"):
            texto = fichero.read_text(encoding="utf-8")
            for prohibido in ("getpass", "input(", "MoodleSession"):
                self.assertNotIn(prohibido, texto, f"{fichero.name} contiene {prohibido}")


class PaqueteEnRojo(unittest.TestCase):
    """Cada rotura deliberada tiene que encender su comprobación."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name)

    def comprobar(self, romper, esperado: set[str]) -> None:
        paquete = _copia(self.tmp)
        romper(paquete)
        fallos = _fallos(paquete)
        self.assertTrue(
            esperado & set(fallos), f"se esperaba rojo en {esperado}; rojo real: {fallos}"
        )

    def test_version_que_no_cuadra_con_el_repositorio(self) -> None:
        paquete = _copia(self.tmp)
        # Un pyproject.toml junto a la copia: el validador compara contra la versión que
        # publica el repositorio, no solo contra que sea semver.
        (self.tmp / "pyproject.toml").write_text(
            '[project]\nname = "campus-usc"\nversion = "0.11.0"\n', encoding="utf-8"
        )
        _reescribir_json(paquete / "plugin.json", lambda d: d.__setitem__("version", "9.9.9"))
        fallos = _fallos(paquete)
        self.assertIn("manifiesto.version", fallos)
        self.assertIn("0.11.0", fallos["manifiesto.version"])

    def test_esquema_que_no_es_el_vigente(self) -> None:
        def romper(paquete: Path) -> None:
            _reescribir_json(
                paquete / "plugin.json",
                lambda d: d.__setitem__(
                    "$schema", "https://agent-plugins.org/schemas/0.9.0/plugin.schema.json"
                ),
            )

        self.comprobar(romper, {"manifiesto.esquema"})

    def test_ruta_absoluta_en_los_argumentos(self) -> None:
        def romper(paquete: Path) -> None:
            _reescribir_json(
                paquete / "mcp.json",
                lambda d: d["mcpServers"]["campus-usc"].__setitem__(
                    "args", ["/Users/alguien/arranque.py"]
                ),
            )

        self.comprobar(romper, {"mcp.args"})

    def test_cwd_que_no_es_el_placeholder(self) -> None:
        def romper(paquete: Path) -> None:
            _reescribir_json(
                paquete / "mcp.json",
                lambda d: d["mcpServers"]["campus-usc"].__setitem__("cwd", "."),
            )

        self.comprobar(romper, {"mcp.cwd"})

    def test_skill_sin_frontmatter(self) -> None:
        def romper(paquete: Path) -> None:
            (paquete / "skills" / "configuracion" / "SKILL.md").unlink()

        self.comprobar(romper, {"skills.frontmatter"})

    def test_onboarding_que_apunta_a_la_nada(self) -> None:
        def romper(paquete: Path) -> None:
            _reescribir_json(
                paquete / "plugin.json",
                lambda d: d["extensions"]["com.openai"].__setitem__(
                    "onboardingSkill", "./skills/inexistente/SKILL.md"
                ),
            )

        self.comprobar(romper, {"openai.rutas"})

    def test_una_cookie_pegada_en_los_assets(self) -> None:
        def romper(paquete: Path) -> None:
            with (paquete / "assets" / "INSTALACION.md").open("a", encoding="utf-8") as fichero:
                fichero.write("\nMoodleSession=0123456789abcdef\n")

        self.comprobar(romper, {"paquete.sin_secretos"})

    def test_dependencia_de_terceros_en_el_runtime(self) -> None:
        def romper(paquete: Path) -> None:
            with (paquete / "runtime" / "motor.py").open("a", encoding="utf-8") as fichero:
                fichero.write("\nimport requests\n")

        self.comprobar(romper, {"runtime.autocontenido", "runtime.sin_red"})

    def test_variante_de_windows_que_ya_no_es_variante(self) -> None:
        def romper(paquete: Path) -> None:
            shutil.copyfile(paquete / "mcp.json", paquete / "mcp.windows.json")

        self.comprobar(romper, {"windows.variante"})

    def test_catalogo_con_ruta_que_no_es_relativa(self) -> None:
        def romper(paquete: Path) -> None:
            _reescribir_json(
                paquete / "assets" / "marketplace-personal.json",
                lambda d: d["plugins"][0]["source"].__setitem__("path", "/Users/alguien/plugins"),
            )

        self.comprobar(romper, {"catalogo.presente"})

    def test_instrucciones_sin_el_acceso_oficial(self) -> None:
        def romper(paquete: Path) -> None:
            ruta = paquete / "assets" / "INSTALACION.md"
            ruta.write_text(
                ruta.read_text(encoding="utf-8").replace("campus login", "login"), encoding="utf-8"
            )

        self.comprobar(romper, {"instrucciones.presentes"})

    def test_sin_manifiesto_no_revienta(self) -> None:
        paquete = _copia(self.tmp)
        (paquete / "plugin.json").unlink()
        fallos = _fallos(paquete)
        self.assertIn("manifiesto.presente", fallos)


if __name__ == "__main__":
    unittest.main()
