#!/usr/bin/env python3
"""El contrato del motor MCP, ejecutado contra el comando que sea.

No comprueba Python: comprueba el protocolo. Sirve para el runtime de este paquete, para el
binario nativo del piloto de Rust y para cualquier otra implementación, porque un cliente no ve
más que líneas JSON por stdio.

Lo que se exige, y por qué:

| comprobación | por qué importa |
|---|---|
| `initialize` contesta JSON-RPC 2.0 con el `id` pedido | es el primer mensaje del cliente |
| `serverInfo.name` no está vacío | el cliente lo enseña y distingue servidores |
| `tools/list` publica `name` e `inputSchema` objeto | sin esquema no hay llamada posible |
| los nombres no se repiten | dos iguales y el cliente llama a una cualquiera |
| una llamada a herramienta devuelve `content` o `isError` | es la forma del resultado |
| **stdout solo lleva protocolo** | una línea de más (un log, un aviso) rompe el cliente |
| al cerrar la entrada, termina solo y con código 0 | si no, la app no cierra la sesión |
| sin sockets abiertos en reposo | el paquete no habla con nadie por su cuenta |

    python3 packaging/chatgpt/conformidad.py
    python3 packaging/chatgpt/conformidad.py --json
    python3 packaging/chatgpt/conformidad.py --comando /ruta/al/binario --herramienta nombre

Sale con 1 si algo no se cumple. También con 1 si no se puede arrancar: un contrato que no se
puede probar no está cumplido.
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path

AQUI = Path(__file__).resolve().parent
ARRANQUE = AQUI / "runtime" / "arranque.py"
HERRAMIENTA_POR_DEFECTO = "campus_plugin_estado"
ESPERA = 60.0
ESPERA_CIERRE = 20.0
TIENE_LSOF = shutil.which("lsof") is not None


@dataclass(frozen=True)
class Resultado:
    id: str
    ok: bool
    detalle: str


class Hablante:
    """Un proceso del que se duda: se le escribe JSON y se le lee JSON, nada más."""

    def __init__(self, comando: list[str]) -> None:
        self.proceso = subprocess.Popen(  # noqa: S603 - comando explícito, sin shell
            comando,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            bufsize=1,
        )
        assert self.proceso.stdout is not None
        self._lineas: list[str] = []
        self._cola: list[str] = []
        self.ruido: list[str] = []
        threading.Thread(target=self._leer, daemon=True).start()

    def _leer(self) -> None:
        assert self.proceso.stdout is not None
        for linea in self.proceso.stdout:
            self._cola.append(linea)

    def pedir(self, mensaje: dict, espera: float = ESPERA) -> dict | None:
        assert self.proceso.stdin is not None
        self.proceso.stdin.write(json.dumps(mensaje, ensure_ascii=False) + "\n")
        self.proceso.stdin.flush()
        limite = time.monotonic() + espera
        while time.monotonic() < limite:
            if not self._cola:
                if self.proceso.poll() is not None:
                    # Murió sin contestar: esperar los sesenta segundos no aporta nada.
                    return None
                time.sleep(0.01)
                continue
            linea = self._cola.pop(0)
            self._lineas.append(linea)
            try:
                respuesta = json.loads(linea)
            except ValueError:
                # Un cliente de verdad se rompe aquí; el contrato lo apunta y sigue esperando,
                # para poder contar todo el ruido de la sesión en vez de solo el primero.
                self.ruido.append(linea)
                continue
            if isinstance(respuesta, dict) and respuesta.get("id") == mensaje.get("id"):
                return respuesta
        return None

    def cerrar(self) -> int | None:
        try:
            if self.proceso.stdin is not None:
                self.proceso.stdin.close()
            self.proceso.wait(timeout=ESPERA_CIERRE)
        except (OSError, subprocess.SubprocessError):
            self.proceso.kill()
            return None
        return self.proceso.returncode


def _initialize(ident: int = 1) -> dict:
    return {
        "jsonrpc": "2.0",
        "id": ident,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "conformidad", "version": "0"},
        },
    }


def comprobar(comando: list[str], herramienta: str | None) -> list[Resultado]:
    resultados: list[Resultado] = []
    try:
        hablante = Hablante(comando)
    except OSError as exc:
        return [Resultado("arranque", False, f"no se pudo ejecutar {comando[0]}: {exc}")]

    try:
        inicial = hablante.pedir(_initialize())
    except (OSError, ValueError) as exc:
        return [Resultado("arranque", False, f"la tubería se rompió: {exc}")]

    if inicial is None:
        detalle = "sin respuesta a initialize"
        if hablante.ruido:
            detalle += f"; y {len(hablante.ruido)} líneas fuera del protocolo"
        return [Resultado("initialize", False, detalle)]

    resultado = inicial.get("result") or {}
    resultados.append(
        Resultado(
            "initialize",
            inicial.get("jsonrpc") == "2.0" and isinstance(resultado, dict),
            f"jsonrpc={inicial.get('jsonrpc')!r}, id={inicial.get('id')!r}",
        )
    )
    servidor = (resultado.get("serverInfo") or {}) if isinstance(resultado, dict) else {}
    resultados.append(
        Resultado(
            "serverInfo",
            bool(servidor.get("name")),
            f"name={servidor.get('name')!r} version={servidor.get('version')!r}",
        )
    )

    lista = hablante.pedir({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
    herramientas = []
    if lista is None:
        resultados.append(Resultado("tools/list", False, "sin respuesta"))
    else:
        herramientas = (lista.get("result") or {}).get("tools") or []
        nombres = [h.get("name") for h in herramientas if isinstance(h, dict)]
        bien_formadas = all(
            isinstance(h, dict) and h.get("name") and isinstance(h.get("inputSchema"), dict)
            for h in herramientas
        )
        resultados.append(
            Resultado(
                "tools/list",
                bool(herramientas) and bien_formadas and len(nombres) == len(set(nombres)),
                f"{len(herramientas)} herramientas, con esquema y sin repetir={bien_formadas}",
            )
        )

    elegida = herramienta
    if elegida is None:
        nombres_disponibles = [
            h["name"] for h in herramientas if isinstance(h, dict) and h.get("name")
        ]
        elegida = (
            HERRAMIENTA_POR_DEFECTO
            if HERRAMIENTA_POR_DEFECTO in nombres_disponibles
            else (nombres_disponibles[0] if nombres_disponibles else None)
        )
    if elegida is None:
        resultados.append(Resultado("tools/call", False, "no hay ninguna herramienta que llamar"))
    else:
        llamada = hablante.pedir(
            {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": elegida, "arguments": {}},
            }
        )
        if llamada is None:
            resultados.append(Resultado("tools/call", False, f"sin respuesta para {elegida}"))
        else:
            cuerpo = llamada.get("result") or {}
            bien = isinstance(cuerpo.get("content"), list) or cuerpo.get("isError") is True
            resultados.append(
                Resultado(
                    "tools/call",
                    bien,
                    f"{elegida}: content/isError presente={bien}",
                )
            )

    sockets = None
    if TIENE_LSOF:
        salida = subprocess.run(  # noqa: S603 - `lsof` del sistema, sin shell
            ["lsof", "-nP", "-a", "-p", str(hablante.proceso.pid), "-i"],
            capture_output=True,
            text=True,
            check=False,
        ).stdout
        sockets = [linea for linea in salida.splitlines()[1:] if linea.strip()]
        resultados.append(Resultado("sin_red", not sockets, f"{len(sockets)} sockets abiertos"))

    codigo = hablante.cerrar()
    resultados.append(
        Resultado(
            "cierre_limpio",
            codigo == 0,
            f"código de salida={codigo} (None = hubo que matarlo)",
        )
    )

    basura = list(hablante.ruido)
    resultados.append(
        Resultado(
            "stdout_limpio",
            not basura,
            f"{len(basura)} líneas fuera del protocolo"
            + (f": {basura[0].strip()[:80]!r}" if basura else ""),
        )
    )
    return resultados


def _es_json(linea: str) -> bool:
    if not linea.strip():
        return True
    try:
        json.loads(linea)
    except ValueError:
        return False
    return True


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Comprueba el contrato MCP por stdio.")
    parser.add_argument(
        "--comando", nargs="+", help="el comando a probar (por defecto, el nuestro)"
    )
    parser.add_argument("--herramienta", help="qué herramienta llamar para probar tools/call")
    parser.add_argument("--json", action="store_true")
    argumentos = parser.parse_args(argv)

    comando = argumentos.comando or [sys.executable, str(ARRANQUE)]
    resultados = comprobar(comando, argumentos.herramienta)
    fallos = [resultado for resultado in resultados if not resultado.ok]

    if argumentos.json:
        print(
            json.dumps(
                {
                    "comando": comando,
                    "total": len(resultados),
                    "fallos": len(fallos),
                    "resultados": [
                        {"id": r.id, "ok": r.ok, "detalle": r.detalle} for r in resultados
                    ],
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    else:
        print(f"comando: {' '.join(comando)}")
        for resultado in resultados:
            print(f"{'ok   ' if resultado.ok else 'FALLA'} {resultado.id}: {resultado.detalle}")
        print()
        print(
            f"{len(resultados) - len(fallos)}/{len(resultados)} en verde"
            + ("; el contrato no se cumple" if fallos else "; contrato cumplido")
        )
    return 1 if fallos else 0


if __name__ == "__main__":
    raise SystemExit(main())
