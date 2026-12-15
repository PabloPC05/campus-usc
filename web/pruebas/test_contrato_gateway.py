"""El contrato de `docs/remoto` es una vista derivada del manifiesto del gateway.

La fuente única es `remote/manifiestos/connector.json`. `docs/remoto/contrato.json`
no declara scopes ni operaciones propias: los repite. Estas pruebas existen para
que eso siga siendo cierto y no vuelva a haber dos contratos que se contradicen.

Si alguien cambia el manifiesto y no la vista —o al revés— esto falla, y falla
diciendo qué fichero hay que tocar.
"""

from __future__ import annotations

import json
import unittest
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
CONTRATO = RAIZ / "docs" / "remoto" / "contrato.json"
GATEWAY = RAIZ / "remote" / "manifiestos" / "connector.json"
SITIO = RAIZ / "web" / "sitio"

# Los scopes de la propuesta anterior. El gateway no los recoge y no deben volver
# como si fueran permisos vigentes.
ALCANCES_RETIRADOS = {
    "campus.leer",
    "campus.entregar",
    "campus.retirar",
    "campus.mensaxes",
    "campus.marcar",
}


class ElContratoSeDerivaDelGateway(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.contrato = json.loads(CONTRATO.read_text(encoding="utf-8"))
        cls.gateway = json.loads(GATEWAY.read_text(encoding="utf-8"))

    # -- la procedencia se declara ---------------------------------------

    def test_declara_cual_es_la_fuente_unica(self):
        procedencia = self.contrato["procedencia"]
        self.assertEqual(Path(procedencia["fuente_unica"]).name, "connector.json")
        self.assertEqual(procedencia["relacion"], "vista derivada")
        resuelta = (CONTRATO.parent / procedencia["fuente_unica"]).resolve()
        self.assertTrue(resuelta.exists(), f"la fuente única declarada no existe: {resuelta}")
        self.assertEqual(resuelta, GATEWAY.resolve())

    # -- los alcances son los del manifiesto -----------------------------

    def test_los_alcances_son_exactamente_los_del_manifiesto(self):
        self.assertEqual(
            [alcance["id"] for alcance in self.contrato["alcances"]],
            self.gateway["auth"]["scopes"],
            "los alcances deben ser auth.scopes del manifiesto, en su orden",
        )

    def test_son_dos_y_no_cinco(self):
        self.assertEqual(len(self.contrato["alcances"]), 2)

    def test_no_sobrevive_ningun_alcance_retirado(self):
        vigentes = {alcance["id"] for alcance in self.contrato["alcances"]}
        self.assertEqual(vigentes & ALCANCES_RETIRADOS, set())

    # -- las operaciones son las herramientas ----------------------------

    def test_las_operaciones_son_exactamente_las_herramientas_del_manifiesto(self):
        self.assertEqual(
            [operacion["id"] for operacion in self.contrato["operaciones"]],
            [herramienta["name"] for herramienta in self.gateway["tools"]],
            "las operaciones deben ser tools del manifiesto, con su nombre y su orden",
        )

    def test_son_siete_y_no_nueve(self):
        self.assertEqual(len(self.contrato["operaciones"]), 7)

    def test_los_titulos_salen_del_manifiesto(self):
        titulos = {h["name"]: h["title"] for h in self.gateway["tools"]}
        for operacion in self.contrato["operaciones"]:
            self.assertEqual(operacion["titulo"], titulos[operacion["id"]], operacion["id"])

    def test_el_alcance_de_cada_operacion_sale_de_readonlyhint(self):
        solo_lectura = {h["name"]: h["readOnlyHint"] for h in self.gateway["tools"]}
        for operacion in self.contrato["operaciones"]:
            esperado = "campus.lectura" if solo_lectura[operacion["id"]] else "campus.escritura"
            self.assertEqual(operacion["alcance"], esperado, operacion["id"])

    def test_lo_que_escribe_pide_confirmacion_y_lo_que_lee_no(self):
        solo_lectura = {h["name"]: h["readOnlyHint"] for h in self.gateway["tools"]}
        for operacion in self.contrato["operaciones"]:
            esperado = "ninguna" if solo_lectura[operacion["id"]] else "previa"
            self.assertEqual(operacion["confirmacion"], esperado, operacion["id"])

    # -- aprobar no es una herramienta -----------------------------------

    def test_aprobar_no_es_una_herramienta(self):
        self.assertIn("aprobar", self.gateway["not_tools"])
        operaciones = {operacion["id"] for operacion in self.contrato["operaciones"]}
        for prohibida in self.gateway["not_tools"]:
            self.assertNotIn(prohibida, operaciones)
        self.assertTrue(self.contrato["aprobacion"]["no_es_una_herramienta"])

    def test_la_aprobacion_ocurrre_en_el_navegador_y_no_en_el_chat(self):
        aprobacion = self.contrato["aprobacion"]
        self.assertIn("/humano/aprobar", aprobacion["donde"])
        consecuencia = aprobacion["consecuencia"].lower()
        self.assertIn("navegador", consecuencia)
        self.assertIn("no en el chat", consecuencia)
        self.assertIn("400", consecuencia)

    # -- los límites que no se pueden insinuar ---------------------------

    def test_el_modo_engine_se_declara_inexistente(self):
        self.assertIn("no existe", self.contrato["limites"]["modo_engine"])

    def test_el_acceso_real_al_campus_esta_bloqueado(self):
        self.assertIn("bloqueado", self.contrato["limites"]["acceso_real_al_campus"])

    def test_el_estado_es_un_solo_nodo(self):
        self.assertIn("un nodo", self.contrato["limites"]["estado"])
        self.assertIn("multiinstancia", self.contrato["limites"]["estado"])


class ElSitioNoOfreceInstalarDesdeUnaRama(unittest.TestCase):
    """Sin etiqueta ni release no se puede ofrecer un `curl | sh` verificable.

    El bootstrap del repositorio lee `instalar.py` de `main`, así que un comando
    de esa forma no se puede comprobar de extremo a extremo. Esta prueba impide
    que vuelva a colarse.
    """

    def test_ninguna_pagina_apunta_a_la_rama_main(self):
        culpables = []
        for ruta in sorted(SITIO.rglob("*.html")):
            texto = ruta.read_text(encoding="utf-8")
            if "raw.githubusercontent.com" in texto or "refs/heads/main" in texto:
                culpables.append(ruta.relative_to(SITIO).as_posix())
        self.assertEqual(culpables, [], "páginas que aún instalan desde una rama")

    def test_descargas_explica_por_que_no_ofrece_el_comando(self):
        plano = " ".join((SITIO / "descargas" / "index.html").read_text(encoding="utf-8").split())
        self.assertIn("curl | sh", plano)
        self.assertIn("no hay ninguna versión publicada", plano)
        self.assertIn("git checkout", plano)

    def test_descargas_dice_que_la_forma_fijada_es_una_descripcion(self):
        plano = " ".join((SITIO / "descargas" / "index.html").read_text(encoding="utf-8").split())
        self.assertIn("descripción, no una oferta", plano)
        self.assertIn("sha256", plano)


if __name__ == "__main__":
    unittest.main()
