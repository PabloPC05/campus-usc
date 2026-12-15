"""El reenvío por stdio, medido con procesos de verdad y un motor de juguete.

Lo que se comprueba: que el paquete habla MCP aunque no haya motor, que cuando lo hay
reenvía en vez de reimplementar, que fusiona solo su propia lista y que nunca ensucia
stdout con nada que no sea protocolo.
"""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

import ayuda

PROPIAS = {"campus_plugin_estado", "campus_plugin_instrucciones"}


class SinMotor(unittest.TestCase):
    """Sin `mcp_usc` instalado el paquete sigue cargando, y lo dice."""

    @classmethod
    def setUpClass(cls) -> None:
        cls.entorno = ayuda.entorno_sin_motor()
        cls.respuestas, cls.proceso = ayuda.hablar(
            [
                ayuda.inicializar(1),
                ayuda.listar(2),
                ayuda.llamar("list_courses", 3),
                {"jsonrpc": "2.0", "id": 4, "method": "resources/list", "params": {}},
            ],
            cls.entorno,
        )

    def test_initialize_responde_aunque_no_haya_motor(self) -> None:
        respuesta = ayuda.por_id(self.respuestas, 1)
        self.assertEqual(respuesta["result"]["serverInfo"]["name"], "campus-usc")
        self.assertEqual(respuesta["result"]["protocolVersion"], "2025-06-18")
        self.assertIn("tools", respuesta["result"]["capabilities"])

    def test_tools_list_solo_ofrece_las_dos_propias(self) -> None:
        self.assertEqual(set(ayuda.nombres(ayuda.por_id(self.respuestas, 2))), PROPIAS)

    def test_llamada_al_motor_falla_con_motivo_y_sin_traza(self) -> None:
        respuesta = ayuda.por_id(self.respuestas, 3)
        error = respuesta["error"]
        self.assertEqual(error["code"], -32000)
        self.assertIn("motor local", error["message"].lower())
        self.assertTrue(error["data"]["motivo"].startswith("motor_no_disponible"))
        self.assertEqual(error["data"]["herramienta"], "list_courses")
        self.assertNotIn("Traceback", json.dumps(respuesta))

    def test_metodo_desconocido_no_revienta(self) -> None:
        respuesta = ayuda.por_id(self.respuestas, 4)
        self.assertEqual(respuesta["error"]["code"], -32601)

    def test_stdout_es_solo_protocolo_y_el_codigo_es_cero(self) -> None:
        self.assertEqual(self.proceso.returncode, 0)
        for linea in self.proceso.stdout.splitlines():
            if linea.strip():
                self.assertIsInstance(json.loads(linea), dict)

    def test_sin_peticiones_no_habla_y_no_escribe_en_stderr(self) -> None:
        respuestas, proceso = ayuda.hablar([], self.entorno)
        self.assertEqual(respuestas, [])
        self.assertEqual(proceso.returncode, 0)
        self.assertEqual(proceso.stderr.strip(), "")


class ConMotor(unittest.TestCase):
    """Con motor falso delante: reenvía, fusiona y no toca lo que no es suyo."""

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.registro = Path(self._tmp.name) / "registro.jsonl"
        self.entorno = ayuda.entorno_con_motor(self.registro)

    def test_initialize_se_reenvia_tal_cual(self) -> None:
        respuestas, _ = ayuda.hablar([ayuda.inicializar()], self.entorno)
        resultado = ayuda.por_id(respuestas, 1)["result"]
        self.assertEqual(resultado["serverInfo"]["name"], "mcp-usc-falso")

    def test_tools_list_fusiona_las_heredadas_y_las_propias(self) -> None:
        respuestas, _ = ayuda.hablar([ayuda.listar()], self.entorno)
        nombres = ayuda.nombres(ayuda.por_id(respuestas, 2))
        self.assertEqual(nombres[0], "falsa_eco")
        self.assertEqual(set(nombres[1:]), PROPIAS)
        self.assertEqual(len(nombres), 3)

    def test_llamada_ajena_se_reenvia_con_su_id_y_sus_argumentos(self) -> None:
        respuestas, _ = ayuda.hablar(
            [ayuda.llamar("falsa_eco", 7, {"curso": "sintético"})], self.entorno
        )
        respuesta = ayuda.por_id(respuestas, 7)
        self.assertEqual(json.loads(ayuda.texto(respuesta)), {"curso": "sintético"})

    def test_la_herramienta_propia_no_arranca_el_motor(self) -> None:
        """Preguntar el estado no cuesta un proceso: si nadie lo ha usado, no se arranca."""

        respuestas, _ = ayuda.hablar([ayuda.llamar("campus_plugin_estado", 9)], self.entorno)
        datos = json.loads(ayuda.texto(ayuda.por_id(respuestas, 9)))
        self.assertFalse(datos["motor"]["arrancado"])
        self.assertIsNone(datos["motor"]["disponible"])
        self.assertIsNone(datos["motor"]["version"])
        self.assertIn("todavía no se ha usado", datos["siguiente_paso"])
        self.assertEqual(ayuda.registro(self.registro), [], "el motor no debía arrancar")
        self.assertEqual(
            [e for e in ayuda.registro(self.registro) if e.get("id") == 9],
            [],
            "el motor no debía ver la llamada propia",
        )

    def test_tras_usar_el_motor_el_estado_trae_su_version_y_no_lo_arranca_dos_veces(self) -> None:
        respuestas, _ = ayuda.hablar(
            [ayuda.llamar("falsa_eco", 1), ayuda.llamar("campus_plugin_estado", 2)], self.entorno
        )
        datos = json.loads(ayuda.texto(ayuda.por_id(respuestas, 2)))
        self.assertTrue(datos["motor"]["arrancado"])
        self.assertTrue(datos["motor"]["disponible"])
        self.assertEqual(datos["motor"]["version"], "0.11.0+fixture")
        arranques = [
            evento for evento in ayuda.registro(self.registro) if evento["evento"] == "arranque"
        ]
        self.assertEqual(len(arranques), 1, f"el motor debía arrancar una vez: {arranques}")
        self.assertIn("serve", arranques[0]["argv"])

    def test_las_notificaciones_se_reenvian(self) -> None:
        ayuda.hablar(
            [ayuda.inicializar(), {"jsonrpc": "2.0", "method": "notifications/initialized"}],
            self.entorno,
        )
        notificaciones = [
            evento["metodo"]
            for evento in ayuda.registro(self.registro)
            if evento["evento"] == "notificacion"
        ]
        self.assertIn("notifications/initialized", notificaciones)

    def test_instrucciones_llegan_desde_el_paquete(self) -> None:
        respuestas, _ = ayuda.hablar([ayuda.llamar("campus_plugin_instrucciones", 5)], self.entorno)
        texto = ayuda.texto(ayuda.por_id(respuestas, 5))
        self.assertIn("ChatGPT Desktop", texto)
        self.assertIn("campus login", texto)


class ProtocoloCrudo(unittest.TestCase):
    """Casos de borde del transporte: basura, lotes y orden de las respuestas."""

    def test_una_linea_que_no_es_json_no_corta_la_sesion(self) -> None:
        entorno = ayuda.entorno_sin_motor()
        entrada = "no soy json\n" + json.dumps({"jsonrpc": "2.0", "id": 1, "method": "ping"}) + "\n"
        import subprocess

        completado = subprocess.run(  # noqa: S603
            [sys.executable, str(ayuda.ARRANQUE)],
            input=entrada,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=180,
            env=entorno,
            check=False,
        )
        respuestas = [
            json.loads(linea) for linea in completado.stdout.splitlines() if linea.strip()
        ]
        self.assertEqual(respuestas[0]["error"]["code"], -32700)
        self.assertEqual(respuestas[1]["result"], {})
        self.assertEqual(completado.returncode, 0)

    def test_ping_responde_sin_motor(self) -> None:
        respuestas, _ = ayuda.hablar(
            [{"jsonrpc": "2.0", "id": 42, "method": "ping"}], ayuda.entorno_sin_motor()
        )
        self.assertEqual(ayuda.por_id(respuestas, 42)["result"], {})


if __name__ == "__main__":
    unittest.main()
