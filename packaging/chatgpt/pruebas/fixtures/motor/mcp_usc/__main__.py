"""Motor MCP falso: el mínimo para probar el reenvío sin Campus y sin red.

Se pone delante con `PYTHONPATH` y `CAMPUS_USC_MOTOR`, así que el arranque real del paquete
lo encuentra igual que encontraría al motor de verdad. Habla MCP por stdio: una línea JSON
por mensaje. Todo lo que recibe lo apunta en `FALSO_REGISTRO` si esa variable está puesta,
para poder comprobar qué se reenvió y qué no.
"""

import json
import os
import sys

REGISTRO = os.environ.get("FALSO_REGISTRO")
HERRAMIENTA = "falsa_eco"


def _apuntar(evento, **datos):
    if not REGISTRO:
        return
    with open(REGISTRO, "a", encoding="utf-8") as fichero:
        fichero.write(json.dumps({"evento": evento, **datos}, ensure_ascii=False) + "\n")


def _responder(mensaje):
    sys.stdout.write(json.dumps(mensaje, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def _atender(peticion):
    metodo = peticion.get("method")
    parametros = peticion.get("params") or {}

    if metodo == "initialize":
        return {
            "protocolVersion": parametros.get("protocolVersion") or "2025-06-18",
            "capabilities": {"tools": {"listChanged": False}},
            "serverInfo": {"name": "mcp-usc-falso", "version": "0.11.0"},
        }
    if metodo == "tools/list":
        return {
            "tools": [
                {
                    "name": HERRAMIENTA,
                    "title": "Eco sintético",
                    "description": "Devuelve lo que recibe. Existe solo en las pruebas.",
                    "inputSchema": {"type": "object", "properties": {}},
                }
            ]
        }
    if metodo == "tools/call":
        if parametros.get("name") == HERRAMIENTA:
            return {
                "content": [
                    {
                        "type": "text",
                        "text": json.dumps(parametros.get("arguments"), ensure_ascii=False),
                    }
                ],
                "isError": False,
            }
        return {"__error__": {"code": -32602, "message": "herramienta desconocida en el falso"}}
    return {"__error__": {"code": -32601, "message": f"método desconocido en el falso: {metodo}"}}


def main():
    _apuntar("arranque", argv=sys.argv[1:])
    for linea in sys.stdin:
        linea = linea.strip()
        if not linea:
            continue
        try:
            peticion = json.loads(linea)
        except ValueError:
            _apuntar("basura", linea=linea[:80])
            continue
        if "id" not in peticion:
            _apuntar("notificacion", metodo=peticion.get("method"))
            continue
        _apuntar("peticion", metodo=peticion.get("method"), id=peticion.get("id"))
        resultado = _atender(peticion)
        if "__error__" in resultado:
            _responder({"jsonrpc": "2.0", "id": peticion["id"], "error": resultado["__error__"]})
        else:
            _responder({"jsonrpc": "2.0", "id": peticion["id"], "result": resultado})
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
