"""El coste de este paquete, medido: nada en reposo, un proceso cuando hace falta.

Lo que se exige aquí, que es la prioridad de esta rama:

- **Sin mensajes, cero procesos hijos.** Arrancar el proxy no arranca el motor ni sondea nada.
- **Un solo intérprete del motor por sesión.** Diez llamadas no son diez procesos.
- **Sin sondeo de arranque.** El motor falso deja marca al importarse: si el arranque sondead,
  habría un `importacion` con `-c` antes de tiempo.
- **Un motor roto no se reintenta.** Cinco llamadas con el motor ausente no son cinco intentos.

La medición de RSS, CPU en reposo y sockets vive en `medir.py`, que necesita mirar procesos del
sistema; aquí se prueba lo que se puede probar sin depender de la plataforma.
"""

from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

import ayuda
import motor as motor_mod
import proxy as proxy_mod

# Un proceso lanzado con `-c` es un sondeo; el motor se lanza con `-m mcp_usc serve`.
SONDEO = "-c"


def _importaciones(registro: Path) -> list[dict]:
    return [evento for evento in ayuda.registro(registro) if evento["evento"] == "importacion"]


class EnReposo(unittest.TestCase):
    def test_sin_mensajes_no_arranca_el_motor(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            registro = Path(tmp) / "registro.jsonl"
            entorno = ayuda.entorno_con_motor(registro)
            respuestas, proceso = ayuda.hablar([], entorno)
            self.assertEqual(respuestas, [])
            self.assertEqual(proceso.returncode, 0)
            self.assertFalse(registro.exists(), "sin mensajes no debe existir motor")
            self.assertEqual(proceso.stderr.strip(), "")

    def test_arrancar_el_proxy_no_tarda_y_no_deja_nada_corriendo(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            entorno = ayuda.entorno_con_motor(Path(tmp) / "registro.jsonl")
            inicio = time.monotonic()
            ayuda.hablar([], entorno)
            transcurrido = time.monotonic() - inicio
            # Umbral ancho a propósito: solo caza un arranque que se ponga a hacer trabajo.
            self.assertLess(transcurrido, 10.0, f"{transcurrido:.2f}s en arrancar y salir")


class UnSoloMotor(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.registro = Path(self._tmp.name) / "registro.jsonl"
        self.entorno = ayuda.entorno_con_motor(self.registro)

    def test_el_detector_de_sondeos_detecta_de_verdad(self) -> None:
        """Primero se comprueba el termómetro: el sondeo a mano **sí** deja marca."""

        subprocess.run(  # noqa: S603 - el mismo sondeo que hacía el arranque
            [sys.executable, "-c", "import campus_usc_core"],
            capture_output=True,
            env=self.entorno,
            check=False,
        )
        sondeos = [e for e in _importaciones(self.registro) if SONDEO in e["argv"]]
        self.assertEqual(len(sondeos), 1, "el marcador de importación no funciona")

    def test_no_se_sondea_al_arrancar(self) -> None:
        ayuda.hablar([ayuda.inicializar(1), ayuda.listar(2)], self.entorno)
        sondeos = [e for e in _importaciones(self.registro) if SONDEO in e["argv"]]
        self.assertEqual(sondeos, [], "el arranque no debe sondear el motor con -c")

    def test_diez_llamadas_son_un_proceso(self) -> None:
        mensajes = [ayuda.llamar("falsa_eco", ident, {"n": ident}) for ident in range(1, 11)]
        respuestas, _ = ayuda.hablar(mensajes, self.entorno)
        self.assertEqual(len(respuestas), 10)
        arranques = [e for e in ayuda.registro(self.registro) if e["evento"] == "arranque"]
        self.assertEqual(len(arranques), 1, arranques)

    def test_el_estado_no_arranca_el_motor_para_contestar(self) -> None:
        _, proceso = ayuda.hablar([ayuda.llamar("campus_plugin_estado", 1)], self.entorno)
        self.assertEqual(proceso.returncode, 0)
        self.assertEqual(ayuda.registro(self.registro), [])


class MotorRoto(unittest.TestCase):
    def test_sin_motor_no_se_reintenta_en_cada_mensaje(self) -> None:
        entorno = ayuda.entorno_sin_motor()
        mensajes = [ayuda.llamar("list_courses", ident) for ident in range(1, 6)]
        inicio = time.monotonic()
        respuestas, proceso = ayuda.hablar(mensajes, entorno)
        transcurrido = time.monotonic() - inicio
        self.assertEqual(proceso.returncode, 0)
        self.assertEqual(len(respuestas), 5)
        for respuesta in respuestas:
            error = respuesta["error"]
            self.assertEqual(error["code"], -32000)
            self.assertTrue(
                error["data"]["motivo"].startswith("motor_no_disponible"),
                error["data"]["motivo"],
            )
        # Cinco intentos fallidos con un proceso cada uno se notarían en el reloj.
        self.assertLess(transcurrido, 20.0, f"{transcurrido:.2f}s para cinco llamadas")

    def test_el_estado_dice_que_no_y_por_que(self) -> None:
        entorno = ayuda.entorno_sin_motor()
        respuestas, _ = ayuda.hablar(
            [ayuda.llamar("list_courses", 1), ayuda.llamar("campus_plugin_estado", 2)], entorno
        )
        datos = json.loads(ayuda.texto(ayuda.por_id(respuestas, 2)))
        self.assertFalse(datos["motor"]["disponible"])
        self.assertFalse(datos["motor"]["arrancado"])
        self.assertIn("pudo arrancar", datos["siguiente_paso"])


class _ProcesoSordo:
    """Imita al hijo de Windows: `poll()` lo ve vivo, pero su tubería ya no acepta nada.

    No es una hipótesis: la CI de la PR #38 lo enseñó con `OSError(22, Invalid argument)` en
    `windows-x64` y `windows-arm64`, después de que el hijo hubiera muerto al importar.
    """

    def __init__(self) -> None:
        self.stdin = self
        self.stdout = None

    def write(self, datos: str) -> int:
        raise OSError(22, "Invalid argument")

    def flush(self) -> None:
        pass

    def poll(self) -> None:
        return None

    def close(self) -> None:
        pass


class TuberiaRota(unittest.TestCase):
    """Lo que Windows enseñó, fijado en todas las plataformas."""

    def _proxy(self) -> proxy_mod.Proxy:
        motor = motor_mod.Motor((sys.executable, "-m", "mcp_usc", "serve"), "prueba")
        proxy = proxy_mod.Proxy(motor, io.StringIO(), io.StringIO(), version="0.11.0")
        proxy._proceso = _ProcesoSordo()
        return proxy

    def test_una_tuberia_rota_sigue_siendo_motor_no_disponible(self) -> None:
        proxy = self._proxy()
        proxy._degradar(f"{proxy_mod.SIN_MOTOR}: el motor no llegó a responder")
        self.assertFalse(proxy._enviar_al_motor({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
        self.assertTrue(
            proxy.motor.motivo.startswith(proxy_mod.SIN_MOTOR),
            proxy.motor.motivo,
        )
        self.assertIn("no llegó a responder", proxy.motor.motivo)

    def test_el_primer_motivo_es_el_que_se_conserva(self) -> None:
        proxy = self._proxy()
        proxy._degradar(f"{proxy_mod.SIN_MOTOR}: cerró nada más arrancar")
        proxy._degradar(f"{proxy_mod.SIN_RESPUESTA}: síntoma posterior")
        self.assertIn("cerró nada más arrancar", proxy.motor.motivo)

    def test_proceso_vivo_sin_respuestas_no_es_motor_arrancado(self) -> None:
        proxy = self._proxy()
        self.assertFalse(proxy.esta_arrancado(), "sin una respuesta buena no está arrancado")
        proxy._respuestas_ok = 1
        self.assertTrue(proxy.esta_arrancado(), "con respuesta buena y proceso vivo, sí")


if __name__ == "__main__":
    os.environ.setdefault("PYTHONIOENCODING", "utf-8")
    unittest.main()
