"""Captura el cable del oráculo para las herramientas que devuelven una lista.

Los dorados del piloto guardan **un** texto por caso: el que saldría de `json.dumps` del valor
entero. Eso vale mientras la herramienta devuelva un objeto, pero FastMCP no serializa una
lista en un bloque: la reparte en **un bloque por elemento** (`_convert_to_content`, en
`mcp/server/fastmcp/utilities/func_metadata.py`). Suponerlo o medirlo no es lo mismo, así que
esto arranca el servidor del repositorio por stdio, le manda `tools/call` y guarda la respuesta
tal cual: cuántos bloques vienen y qué texto lleva cada uno.

No habla con la USC: el proceso hijo usa el mismo `GatewayFalso` de `make_golden.py` —los
fixtures sintéticos del repositorio— y el mismo reloj congelado, así que la captura es
determinista y no necesita sesión ni red.

Uso:

    python3 rust/tools/python-oracle/capturar_cable.py
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path
from typing import Any

from make_golden import AHORA

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
DESTINO = RAIZ / "fixtures" / "golden" / "cable_listas.json"
ORACULO = Path(__file__).resolve().parent
PROTOCOLO = "2025-06-18"

# El hijo es el servidor de verdad (`mcp_usc`), con dos cosas inyectadas: el gateway sintético
# y el reloj congelado. Nada de red: `create_campus_gateway` es el único punto por el que el
# servicio pide datos al Campus.
ARRANQUE = """
import sys

from campus_usc_core import service as servicio
from make_golden import GatewayFalso, RelojFalso

servicio.create_campus_gateway = lambda _settings=None: GatewayFalso()
RelojFalso(servicio).__enter__()
sys.argv = ["mcp_usc", "serve"]

from mcp_usc.cli import main

main()
"""

# (nombre, herramienta, argumentos). Los tres primeros son las dos herramientas que devuelven
# listas; `get_my_grades` va de control, porque devuelve un objeto y tiene que seguir siendo un
# solo bloque.
CASOS: tuple[tuple[str, str, dict[str, Any]], ...] = (
    ("cursos_en_curso", "list_courses", {}),
    ("cursos_con_archivados", "list_courses", {"include_archived": True}),
    ("pendientes_por_defecto", "list_pending_work", {}),
    ("pendientes_limite_uno", "list_pending_work", {"limit": 1}),
    # Una lista vacía es el caso raro: FastMCP no manda un bloque con `[]`, no manda ninguno.
    ("pendientes_sin_resultados", "list_pending_work", {"days": 1, "include_overdue": False}),
    ("notas_globales", "get_my_grades", {}),
)


def peticiones() -> list[dict[str, Any]]:
    """El diálogo mínimo: saludar y una llamada por caso, cada una con su `id`."""
    saludo: list[dict[str, Any]] = [
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOLO,
                "capabilities": {},
                "clientInfo": {"name": "captura-cable", "version": "0"},
            },
        },
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
    ]
    for numero, (_, herramienta, argumentos) in enumerate(CASOS, start=2):
        saludo.append(
            {
                "jsonrpc": "2.0",
                "id": numero,
                "method": "tools/call",
                "params": {"name": herramienta, "arguments": argumentos},
            }
        )
    return saludo


def capturar() -> dict[int, dict[str, Any]]:
    """Arranca el servidor por stdio y devuelve las respuestas indexadas por `id`."""
    entorno = {
        "PYTHONPATH": ":".join(
            str(ruta)
            for ruta in (
                REPOSITORIO / "core" / "src",
                REPOSITORIO / "src",
                REPOSITORIO / "mcp" / "src",
                ORACULO,
            )
        ),
        "PYTHONIOENCODING": "utf-8",
        "PATH": "/usr/bin:/bin",
    }
    proceso = subprocess.Popen(
        [sys.executable, "-c", ARRANQUE],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=entorno,
        cwd=str(REPOSITORIO),
    )
    assert proceso.stdin and proceso.stdout and proceso.stderr
    respuestas: dict[int, dict[str, Any]] = {}
    try:
        for peticion in peticiones():
            proceso.stdin.write(json.dumps(peticion, ensure_ascii=False).encode() + b"\n")
            proceso.stdin.flush()
            if "id" not in peticion:
                continue
            respuesta = json.loads(proceso.stdout.readline())
            if "error" in respuesta:
                raise SystemExit(f"el oráculo devolvió un error: {respuesta['error']}")
            respuestas[peticion["id"]] = respuesta["result"]
    finally:
        proceso.stdin.close()
        codigo = proceso.wait(timeout=60)
        sobrante = proceso.stderr.read().decode("utf-8", "replace")
    if codigo != 0:
        raise SystemExit(f"el servidor salió con {codigo}:\n{sobrante}")
    if len(respuestas) != len(CASOS) + 1:
        raise SystemExit(f"faltan respuestas: {sorted(respuestas)}")
    return respuestas


def main() -> int:
    respuestas = capturar()
    casos: list[dict[str, Any]] = []
    for numero, (nombre, herramienta, argumentos) in enumerate(CASOS, start=2):
        casos.append(
            {
                "nombre": nombre,
                "herramienta": herramienta,
                "argumentos": argumentos,
                # El `result` de JSON-RPC tal y como llegó por stdout: ni recortado ni reordenado.
                "resultado": respuestas[numero],
            }
        )
    dorado = {
        "oraculo": "Python campus-usc",
        "revision": subprocess.check_output(
            ["git", "-C", str(REPOSITORIO), "rev-parse", "HEAD"], text=True
        ).strip(),
        "ahora": AHORA,
        "protocolo": PROTOCOLO,
        "generado_con": "rust/tools/python-oracle/capturar_cable.py",
        "nota": (
            "Respuesta literal de tools/call del servidor Python, con el gateway sintético y el "
            "reloj congelado: un bloque por elemento cuando la herramienta devuelve una lista."
        ),
        "casos": casos,
    }
    DESTINO.parent.mkdir(parents=True, exist_ok=True)
    DESTINO.write_text(json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"escritos {len(casos)} casos en {DESTINO.relative_to(RAIZ)}")
    for caso in casos:
        print(f"  {caso['nombre']}: {len(caso['resultado'].get('content') or [])} bloque(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
