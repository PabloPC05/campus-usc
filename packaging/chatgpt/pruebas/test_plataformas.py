"""Los seis destinos: un artefacto, tres sistemas, dos arquitecturas cada uno.

Lo que se exige: que la tabla de `plataformas.json` no sea una lista de deseos. Cada destino
tiene que apuntar a un `mcp.json` real, con el intérprete que la tabla declara, y a un runner de
CI que exista en el workflow. Linux no es un extra opcional: es una fila más, con sus dos
arquitecturas, igual que macOS y Windows.
"""

from __future__ import annotations

import json
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

import ayuda
import conformidad
import validar

RAIZ = ayuda.RAIZ
REPO = ayuda.REPO
WORKFLOW = REPO / ".github" / "workflows" / "plugin-chatgpt.yml"
PLATAFORMAS = ("darwin", "win32", "linux")
ARQUITECTURAS = ("arm64", "x86_64")


def _tabla() -> dict:
    return json.loads((RAIZ / "plataformas.json").read_text(encoding="utf-8"))


class TablaDeDestinos(unittest.TestCase):
    def test_tres_sistemas_con_dos_arquitecturas_cada_uno(self) -> None:
        destinos = _tabla()["destinos"]
        pares = {(d["platform"], d["machine"]) for d in destinos}
        esperado = {
            (plataforma, maquina) for plataforma in PLATAFORMAS for maquina in ARQUITECTURAS
        }
        self.assertEqual(pares, esperado)

    def test_cada_destino_corresponde_con_un_mcp_json_real(self) -> None:
        tabla = _tabla()
        entrada = "${PLUGIN_ROOT}/" + tabla["motor"]["entrada"]
        for destino in tabla["destinos"]:
            with self.subTest(destino["id"]):
                mcp = json.loads((RAIZ / destino["mcp"]).read_text(encoding="utf-8"))
                servidor = next(iter(mcp["mcpServers"].values()))
                self.assertEqual(servidor["type"], "stdio")
                self.assertEqual(servidor["args"][-1], entrada)
                clave = "intérprete_windows" if destino["platform"] == "win32" else "intérprete"
                esperado = tabla["motor"][clave]
                self.assertEqual(
                    [servidor["command"], *servidor["args"][:-1]], esperado, destino["id"]
                )

    def test_el_motor_es_stdio_estandar_y_no_depende_del_cliente(self) -> None:
        motor = _tabla()["motor"]
        self.assertEqual(motor["transporte"], "stdio")
        self.assertFalse(motor["runtime_vendorizado"])
        self.assertIn("Python 3.11", motor["requisito"])

    def test_cada_destino_tiene_su_runner_en_el_workflow(self) -> None:
        """La tabla lo dice y el workflow lo cumple: si no, es publicidad."""

        texto = WORKFLOW.read_text(encoding="utf-8")
        for destino in _tabla()["destinos"]:
            self.assertIn(destino["ci"], texto, f"{destino['id']} sin runner en CI")

    def test_linux_no_es_una_nota_al_pie(self) -> None:
        clientes = {c["id"]: c for c in _tabla()["clientes"]}
        chatgpt = clientes["chatgpt-desktop"]
        self.assertTrue(any("Linux" in sistema for sistema in chatgpt["sistemas"]))
        limites = " ".join(chatgpt["limites_documentados"])
        self.assertIn("preview", limites.lower())
        self.assertIn("Ubuntu", limites)
        self.assertIn("Computer Use", limites)

    def test_el_paquete_no_lleva_ningun_interprete_dentro(self) -> None:
        for ruta in RAIZ.rglob("*"):
            if ruta.is_dir() and ruta.name in {"python", "python3", "cpython"}:
                self.fail(f"hay un intérprete vendorizado en {ruta.relative_to(RAIZ)}")

    def test_un_solo_zip_sirve_para_los_seis_destinos(self) -> None:
        """Lo que se prueba: el artefacto es el mismo. Nada de un bundle por arquitectura."""

        import empaquetar

        with tempfile.TemporaryDirectory() as tmp:
            zip_ruta, _ = empaquetar.construir(RAIZ, Path(tmp))
            import zipfile

            with zipfile.ZipFile(zip_ruta) as zipf:
                nombres = zipf.namelist()
        self.assertIn("mcp.json", nombres)
        self.assertIn("mcp.windows.json", nombres)
        self.assertFalse([n for n in nombres if n.startswith(("python/", "runtime/python/"))])


class MotorAlternativo(unittest.TestCase):
    """El piloto de Rust: el contrato se hereda, la promesa del cliente no se toca."""

    def test_esta_declarado_y_no_viaja_en_el_paquete(self) -> None:
        alternativo = _tabla()["motor"]["alternativo"]
        self.assertEqual(alternativo["tipo"], "binario_nativo")
        self.assertIn("piloto", alternativo["estado"])
        self.assertTrue(alternativo["contrato"])
        self.assertTrue((RAIZ / alternativo["contrato"]).is_file())
        relativo = alternativo["comando"].replace("${PLUGIN_ROOT}/", "")
        self.assertFalse((RAIZ / relativo).exists(), "un plan no es un artefacto")

    def test_dice_que_restricciones_del_cliente_siguen_igual(self) -> None:
        limitaciones = " ".join(_tabla()["motor"]["alternativo"]["que_no_cambia"]).lower()
        for sigue in ("desktop", "marketplace", "partner", "linux"):
            self.assertIn(sigue, limitaciones)

    def test_el_runtime_de_hoy_cumple_el_contrato(self) -> None:
        resultados = conformidad.comprobar(
            [sys.executable, str(RAIZ / "runtime" / "arranque.py")], None
        )
        fallos = [r.detalle for r in resultados if not r.ok]
        self.assertEqual(fallos, [], "el contrato tiene que cumplirlo el runtime actual")

    def test_el_contrato_falla_con_algo_que_no_es_mcp(self) -> None:
        resultados = conformidad.comprobar([sys.executable, "-c", "print('hola')"], None)
        self.assertTrue([r for r in resultados if not r.ok])

    def test_el_contrato_caza_a_quien_ensucia_stdout(self) -> None:
        """La cláusula más fácil de incumplir: un `print` de más y el cliente se rompe."""

        ruidoso = (
            "import json,sys\n"
            "print('aviso: esto no es protocolo', flush=True)\n"
            "for linea in sys.stdin:\n"
            "    m = json.loads(linea)\n"
            "    if 'id' not in m:\n"
            "        continue\n"
            "    print(json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'result': {\n"
            "        'protocolVersion': '2025-06-18',\n"
            "        'serverInfo': {'name': 'ruidoso'},\n"
            "        'tools': [{'name': 'x', 'inputSchema': {'type': 'object'}}]}}), flush=True)\n"
        )
        resultados = conformidad.comprobar([sys.executable, "-c", ruidoso], None)
        por_id = {r.id: r for r in resultados}
        self.assertFalse(por_id["stdout_limpio"].ok, "el ruido debería verse")
        self.assertIn("aviso", por_id["stdout_limpio"].detalle)


class LaTablaSeComprueba(unittest.TestCase):
    """Romper la tabla tiene que doler: si no, el validador no vigila nada."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.paquete = Path(self._tmp.name) / "chatgpt"
        shutil.copytree(RAIZ, self.paquete)

    def _fallos(self) -> dict[str, str]:
        return {r.id: r.detalle for r in validar.revisar(self.paquete) if not r.ok}

    def test_quitar_linux_arm64_rompe_la_cobertura(self) -> None:
        ruta = self.paquete / "plataformas.json"
        tabla = json.loads(ruta.read_text(encoding="utf-8"))
        tabla["destinos"] = [d for d in tabla["destinos"] if d["id"] != "linux-arm64"]
        ruta.write_text(json.dumps(tabla, ensure_ascii=False), encoding="utf-8")
        self.assertIn("plataformas.cobertura", self._fallos())

    def test_un_interprete_distinto_en_el_mcp_se_ve(self) -> None:
        ruta = self.paquete / "mcp.windows.json"
        mcp = json.loads(ruta.read_text(encoding="utf-8"))
        next(iter(mcp["mcpServers"].values()))["command"] = "python3"
        ruta.write_text(json.dumps(mcp, ensure_ascii=False), encoding="utf-8")
        self.assertIn("plataformas.coherente", self._fallos())

    def test_quitar_el_contrato_del_alternativo_se_ve(self) -> None:
        ruta = self.paquete / "plataformas.json"
        tabla = json.loads(ruta.read_text(encoding="utf-8"))
        tabla["motor"]["alternativo"].pop("contrato")
        ruta.write_text(json.dumps(tabla, ensure_ascii=False), encoding="utf-8")
        self.assertIn("plataformas.alternativo", self._fallos())

    def test_un_runtime_vendorizado_inesperado_se_ve(self) -> None:
        (self.paquete / "python").mkdir()
        (self.paquete / "python" / "python3").write_text("no soy un intérprete\n", encoding="utf-8")
        self.assertIn("plataformas.sin_runtime_vendorizado", self._fallos())


if __name__ == "__main__":
    unittest.main()
