"""Con el motor de verdad del checkout, cuando lo hay: paridad de superficie, sin Campus.

Esta prueba **no** habla con la USC: solo llama a herramientas que el motor resuelve en
local (`describe_mcp_usc`, y las dos propias del paquete). No abre sesión, no pide
credenciales y no consulta ninguna asignatura.

Si no hay motor instalado (el caso de un `python3` pelado), se salta con un motivo claro:
un fallo por entorno no es un fallo del paquete. En CI se ejecuta porque el workflow instala
`campus-usc-core` y `mcp-usc` del propio árbol, los del build verificado.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import unittest

import ayuda

PROPIAS = ["campus_plugin_estado", "campus_plugin_instrucciones"]
MINIMO_HERRAMIENTAS = 100


def _motor_disponible() -> str | None:
    for candidato in (os.environ.get("CAMPUS_USC_MOTOR"), sys.executable):
        if not candidato:
            continue
        try:
            sonda = subprocess.run(  # noqa: S603
                [candidato, "-c", "import mcp_usc, campus_usc_core"],
                capture_output=True,
                timeout=120,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            continue
        if sonda.returncode == 0:
            return candidato
    return None


class MotorReal(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        interprete = _motor_disponible()
        if interprete is None:
            raise unittest.SkipTest(
                "sin motor instalado: instala campus-usc-core y mcp-usc del árbol, o apunta "
                "CAMPUS_USC_MOTOR al intérprete que los tenga"
            )
        cls.entorno = ayuda.entorno_sin_motor()
        cls.entorno["CAMPUS_USC_MOTOR"] = interprete
        cls.respuestas, cls.proceso = ayuda.hablar(
            [
                ayuda.inicializar(1),
                {"jsonrpc": "2.0", "method": "notifications/initialized"},
                ayuda.listar(2),
                ayuda.llamar("describe_mcp_usc", 3),
                ayuda.llamar("campus_plugin_estado", 4),
            ],
            cls.entorno,
        )

    def test_initialize_lo_contesta_el_motor_no_el_paquete(self) -> None:
        servidor = ayuda.por_id(self.respuestas, 1)["result"]["serverInfo"]
        self.assertNotEqual(servidor["name"], "campus-usc", "el paquete no debe suplantar al motor")

    def test_la_superficie_del_motor_llega_entera_y_se_le_añaden_dos(self) -> None:
        nombres = ayuda.nombres(ayuda.por_id(self.respuestas, 2))
        propias = [nombre for nombre in nombres if nombre in PROPIAS]
        heredadas = [nombre for nombre in nombres if nombre not in PROPIAS]
        self.assertEqual(propias, PROPIAS, "las dos propias van al final, en orden")
        self.assertGreaterEqual(
            len(heredadas),
            MINIMO_HERRAMIENTAS,
            f"el motor publica {MINIMO_HERRAMIENTAS} o más; llegaron {len(heredadas)}",
        )
        self.assertEqual(len(nombres), len(set(nombres)), "sin nombres duplicados")

    def test_una_herramienta_del_motor_responde_sin_red(self) -> None:
        respuesta = ayuda.por_id(self.respuestas, 3)
        self.assertIn("result", respuesta, respuesta)
        self.assertFalse(respuesta["result"].get("isError"))
        self.assertIn("usc", ayuda.texto(respuesta).lower())

    def test_el_estado_ve_la_version_del_motor_instalado(self) -> None:
        datos = json.loads(ayuda.texto(ayuda.por_id(self.respuestas, 4)))
        self.assertTrue(datos["motor"]["disponible"])
        self.assertRegex(datos["motor"]["version"], r"^\d+\.\d+\.\d+")
        self.assertEqual(datos["paquete"]["nombre"], "campus-usc")

    def test_el_proceso_termina_limpio(self) -> None:
        self.assertEqual(self.proceso.returncode, 0)
        for linea in self.proceso.stdout.splitlines():
            if linea.strip():
                json.loads(linea)


if __name__ == "__main__":
    unittest.main()
