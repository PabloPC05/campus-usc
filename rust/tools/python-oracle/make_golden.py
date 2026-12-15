"""Genera los dorados del piloto desde el oráculo Python.

Este script es de desarrollo, no de ejecución: habla con el código Python del repositorio, no
con la USC, y deja en `rust/fixtures/` el JSON exacto que el servidor Rust tiene que reproducir.
Los dorados se commitean, así que las pruebas de Rust no necesitan Python para correr.

Qué hace:

1. Copia de `mcp_usc.server.mcp.list_tools()` las cuatro herramientas implementadas, con su
   descripción, su esquema y sus anotaciones, tal cual.
2. Llama a las cuatro herramientas a través de `FastMCP.call_tool` —el mismo camino que
   construye la respuesta del cable— con un gateway falso que devuelve los payloads
   sintéticos, y guarda los bloques de `content` y el `structuredContent` tal cual.
3. Comprueba que lo generado es exactamente lo que el servidor real escribe: arranca el
   servidor por stdio con `simulate_grade`, que no necesita sesión, y compara bloques y
   `structuredContent`. Las listas las comprueba la auditoría diferencial, que sí puede darle
   al oráculo el Campus sintético entero.

Uso (con el entorno fijado por `constraints.txt`):

    PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_golden.py
"""

from __future__ import annotations

import asyncio
import json
import os
import subprocess
import sys
from datetime import datetime
from pathlib import Path
from typing import Any

RAIZ = Path(__file__).resolve().parents[2]
REPOSITORIO = RAIZ.parent
DESTINO = RAIZ / "fixtures"
AHORA = 1_765_000_000  # 2025-12-06T05:46:40Z (06:46:40 en Madrid), dentro del curso 2025-26
IMPLEMENTADAS = ("simulate_grade", "list_courses", "list_pending_work", "get_my_grades")


def texto_de(resultado: Any) -> str:
    """El texto serializado del valor, el que compara el dorado del producto (`texto`).

    No es lo que va en `content[0].text` cuando la herramienta devuelve una lista —ahí FastMCP
    reparte un bloque por elemento, y eso lo guarda `paquete_de`—, sino el valor entero tal cual,
    que es lo que deja escrito `fixtures/golden/pilot_cases.json`.
    """
    return json.dumps(resultado, indent=2, ensure_ascii=False)


def paquete_de(resultado: Any) -> tuple[list[str], dict[str, Any] | None]:
    """Lo que FastMCP pone en el cable: bloques y `structuredContent`.

    `FastMCP.call_tool` devuelve una secuencia de bloques cuando la herramienta no declara
    esquema de salida, y `(bloques, estructurado)` cuando sí. Es la fuente de verdad del
    empaquetado: un bloque por elemento en las listas, `{"result": [...]}` en `structuredContent`.
    """
    if isinstance(resultado, tuple):
        contenido, estructurado = resultado
        return [bloque.text for bloque in contenido], estructurado
    return [bloque.text for bloque in resultado], None


def cargar_payload(nombre: str) -> Any:
    return json.loads((DESTINO / "synthetic" / nombre).read_text(encoding="utf-8"))


class GatewayFalso:
    """El Campus sintético, con las mismas respuestas que `campus-auth::sintetico`."""

    def __init__(self) -> None:
        self._cursos = cargar_payload("courses.json")["courses"]
        self._todos = cargar_payload("courses_all.json")["courses"]
        self._ocultos = cargar_payload("courses_hidden.json")["courses"]
        self._eventos = cargar_payload("events.json")["events"]
        self._notas_globales = cargar_payload("grades_overview.json")
        self._notas_curso = cargar_payload("grades_course.json")
        self._sitio = cargar_payload("site_info.json")

    async def status(self) -> dict[str, Any]:
        return {"user_id": 4242, "username": "alumno.sintetico"}

    async def list_courses(self, include_archived: bool = False) -> list[dict[str, Any]]:
        if include_archived:
            from campus_usc_core.campus import _merge_course_lists

            return _merge_course_lists(self._todos, self._ocultos)
        return list(self._cursos)

    async def action_events(self, start: int, end: int, limit: int) -> list[dict[str, Any]]:
        from campus_usc_core.campus import _paged_action_events

        async def call(funcion: str, argumentos: dict[str, Any]) -> Any:
            return await self.invoke(funcion, argumentos)

        return await _paged_action_events(call, start, end, limit)

    async def invoke(self, funcion: str, argumentos: dict[str, Any]) -> Any:
        assert funcion != "core_webservice_get_site_info" or True
        if funcion == "core_webservice_get_site_info":
            return self._sitio
        if funcion == "core_course_get_enrolled_courses_by_timeline_classification":
            clasificacion = argumentos.get("classification", "inprogress")
            if clasificacion == "all":
                return {"courses": self._todos}
            if clasificacion == "hidden":
                return {"courses": self._ocultos}
            return {"courses": self._cursos}
        if funcion == "core_calendar_get_action_events_by_timesort":
            desde = argumentos.get("timesortfrom", 0)
            hasta = argumentos.get("timesortto", 2**63 - 1)
            despues = argumentos.get("aftereventid", 0)
            limite = argumentos.get("limitnum", 50)
            salida = [
                evento
                for evento in self._eventos
                if desde <= evento.get("timesort", 0) <= hasta
                and evento.get("id", 0) > despues
            ]
            return {"events": salida[:limite]}
        if funcion == "gradereport_overview_get_course_grades":
            return self._notas_globales
        if funcion == "gradereport_user_get_grade_items":
            return self._notas_curso
        raise AssertionError(f"función no esperada: {funcion}")


class RelojFalso:
    """`datetime.now(MADRID)` congelado en AHORA, para que el dorado sea determinista."""

    def __init__(self, modulo: Any) -> None:
        self._modulo = modulo
        self._real = modulo.datetime

    def __enter__(self) -> None:
        real = self._real
        fijo = datetime.fromtimestamp(AHORA, tz=real.now().astimezone().tzinfo)

        class Congelado(real):  # type: ignore[misc, valid-type]
            @classmethod
            def now(cls, tz=None):  # noqa: ANN001, ANN206
                return fijo.astimezone(tz) if tz else fijo

        self._modulo.datetime = Congelado

    def __exit__(self, *_excinfo: object) -> None:
        self._modulo.datetime = self._real


def casos_de_simulacion() -> list[dict[str, Any]]:
    return [
        {"nombre": "pendiente_una_parte", "argumentos": {
            "parts": [
                {"name": "Prácticas", "weight": 30, "grade": 7.5, "minimum": 4},
                {"name": "Examen", "weight": 70},
            ]
        }},
        {"nombre": "todo_calificado", "argumentos": {
            "parts": [
                {"name": "Teoría", "weight": 60, "grade": 6.5},
                {"name": "Prácticas", "weight": 40, "grade": 8},
            ]
        }},
        {"nombre": "nombre_duplicado_con_tilde", "argumentos": {
            "parts": [
                {"name": "Prácticas", "weight": 50},
                {"name": "practicas", "weight": 50},
            ]
        }},
        {"nombre": "pesos_que_no_suman_cien", "argumentos": {
            "parts": [{"name": "Única", "weight": 50}]
        }},
        {"nombre": "peso_cero", "argumentos": {
            "parts": [{"name": "A", "weight": 0}, {"name": "B", "weight": 100}]
        }},
        {"nombre": "nota_fuera_de_escala", "argumentos": {
            "parts": [{"name": "A", "weight": 100, "grade": 12}]
        }},
        {"nombre": "demasiados_decimales", "argumentos": {
            "parts": [{"name": "A", "weight": 100}], "decimals": 9
        }},
        {"nombre": "sin_partes", "argumentos": {"parts": [], "scale": 10}},
        {"nombre": "objetivo_fuera_de_escala", "argumentos": {
            "parts": [{"name": "A", "weight": 100}], "target": 11
        }},
        {"nombre": "cero_decimales", "argumentos": {
            "parts": [{"name": "A", "weight": 40, "grade": 6}, {"name": "B", "weight": 60}],
            "decimals": 0,
        }},
        {"nombre": "un_decimal", "argumentos": {
            "parts": [{"name": "A", "weight": 40, "grade": 6}, {"name": "B", "weight": 60}],
            "decimals": 1,
        }},
        {"nombre": "cuatro_decimales", "argumentos": {
            "parts": [
                {"name": "A", "weight": 33.33, "grade": 6.1234},
                {"name": "B", "weight": 66.67},
            ],
            "decimals": 4,
        }},
        {"nombre": "coma_decimal_en_texto", "argumentos": {
            "parts": [{"name": "A", "weight": "30", "grade": "7,5"}, {"name": "B", "weight": 70}]
        }},
        {"nombre": "tercios_exactos", "argumentos": {
            "parts": [
                {"name": "A", "weight": 33.33, "grade": 5},
                {"name": "B", "weight": 33.33, "grade": 6},
                {"name": "C", "weight": 33.34, "grade": 7},
            ]
        }},
        {"nombre": "decimas_que_no_son_binarias", "argumentos": {
            "parts": [
                {"name": "A", "weight": 10, "grade": 0.1},
                {"name": "B", "weight": 90, "grade": 0.2},
            ]
        }},
        {"nombre": "minimo_que_manda", "argumentos": {
            "parts": [
                {"name": "Prácticas", "weight": 20, "grade": 9},
                {"name": "Examen", "weight": 80, "minimum": 6},
            ]
        }},
        {"nombre": "minimo_incumplido", "argumentos": {
            "parts": [
                {"name": "Prácticas", "weight": 30, "grade": 2, "minimum": 4},
                {"name": "Examen", "weight": 70},
            ]
        }},
        {"nombre": "imposible", "argumentos": {
            "parts": [
                {"name": "Prácticas", "weight": 10, "grade": 0},
                {"name": "Examen", "weight": 90},
            ],
            "target": 9,
        }},
        {"nombre": "asegurado", "argumentos": {
            "parts": [
                {"name": "Prácticas", "weight": 80, "grade": 9.5},
                {"name": "Examen", "weight": 20},
            ],
            "target": 5,
        }},
        {"nombre": "todo_pendiente", "argumentos": {
            "parts": [{"name": "Prácticas", "weight": 50}, {"name": "Examen", "weight": 50}]
        }},
        {"nombre": "nota_como_entero", "argumentos": {
            "parts": [{"name": "A", "weight": 100, "grade": "7"}]
        }},
        {"nombre": "nombre_con_espacios_de_mas", "argumentos": {
            "parts": [{"name": "  Prácticas   de   laboratorio ", "weight": 100}]
        }},
        {"nombre": "escala_de_cien", "argumentos": {
            "parts": [
                {"name": "A", "weight": 50, "grade": 45},
                {"name": "B", "weight": 50},
            ],
            "target": 90,
            "scale": 100,
        }},
        {"nombre": "una_sola_parte_calificada", "argumentos": {
            "parts": [{"name": "Única", "weight": 100, "grade": 6.75}]
        }},
        {"nombre": "minimo_fuera_de_escala", "argumentos": {
            "parts": [{"name": "A", "weight": 100, "minimum": 11}]
        }},
    ]


def casos_de_listado() -> list[dict[str, Any]]:
    return [
        {"nombre": "cursos_en_curso", "herramienta": "list_courses", "argumentos": {}},
        {"nombre": "cursos_con_archivados", "herramienta": "list_courses",
         "argumentos": {"include_archived": True}},
        {"nombre": "pendientes_por_defecto", "herramienta": "list_pending_work", "argumentos": {}},
        {"nombre": "pendientes_sin_retrasadas", "herramienta": "list_pending_work",
         "argumentos": {"include_overdue": False}},
        {"nombre": "pendientes_de_un_curso", "herramienta": "list_pending_work",
         "argumentos": {"course_ids": [101]}},
        {"nombre": "pendientes_limite_uno", "herramienta": "list_pending_work",
         "argumentos": {"limit": 1}},
        {"nombre": "pendientes_dias_invalidos", "herramienta": "list_pending_work",
         "argumentos": {"days": 0}},
        {"nombre": "pendientes_limite_invalido", "herramienta": "list_pending_work",
         "argumentos": {"limit": 900}},
        {"nombre": "notas_globales", "herramienta": "get_my_grades", "argumentos": {}},
        {"nombre": "notas_de_un_curso", "herramienta": "get_my_grades",
         "argumentos": {"course_id": 101}},
        {"nombre": "notas_curso_invalido", "herramienta": "get_my_grades",
         "argumentos": {"course_id": 0}},
    ]


async def main() -> int:
    sys.path.insert(0, str(REPOSITORIO / "core" / "src"))
    sys.path.insert(0, str(REPOSITORIO / "src"))
    sys.path.insert(0, str(REPOSITORIO / "mcp" / "src"))

    from campus_usc_core import service as servicio_py
    from mcp_usc import server as servidor

    (DESTINO / "golden").mkdir(parents=True, exist_ok=True)
    (DESTINO / "protocol").mkdir(parents=True, exist_ok=True)

    # 1. Las cuatro herramientas, tal y como las anuncia el oráculo.
    herramientas = await servidor.mcp.list_tools()
    elegidas = [herramienta for herramienta in herramientas if herramienta.name in IMPLEMENTADAS]
    if len(elegidas) != len(IMPLEMENTADAS):
        raise SystemExit("el oráculo ya no anuncia las cuatro herramientas del piloto")
    for herramienta in elegidas:
        datos = herramienta.model_dump(by_alias=True, exclude_none=True)
        ruta = DESTINO / "protocol" / "tools" / f"{herramienta.name}.json"
        ruta.parent.mkdir(parents=True, exist_ok=True)
        ruta.write_text(
            json.dumps(datos, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )

    # 2. El manifiesto completo, para el ledger de paridad.
    manifiesto = [
        {
            "name": herramienta.name,
            "annotations": herramienta.model_dump(by_alias=True, exclude_none=True)["annotations"],
            "description": herramienta.description,
        }
        for herramienta in herramientas
    ]
    (DESTINO / "golden" / "tools_manifest.json").write_text(
        json.dumps(manifiesto, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )

    # 3. Los casos, ejecutando el propio servidor con el transporte sintético.
    falso = GatewayFalso()
    servicio_py.create_campus_gateway = lambda _settings=None: falso

    casos: list[dict[str, Any]] = []

    async def registrar(nombre: str, herramienta: str, argumentos: dict[str, Any]) -> None:
        try:
            with RelojFalso(servicio_py):
                resultado = await servidor.mcp.call_tool(herramienta, argumentos)
        except Exception as error:  # noqa: BLE001 - el dorado guarda el mensaje tal cual
            # `FastMCP.call_tool` levanta `ToolError` con el texto exacto del cable, prefijo
            # incluido; no se le añade otro encima.
            prefijo = f"Error executing tool {herramienta}: "
            mensaje = str(error)
            casos.append(
                {
                    "nombre": nombre,
                    "herramienta": herramienta,
                    "argumentos": argumentos,
                    "texto": mensaje if mensaje.startswith(prefijo) else f"{prefijo}{mensaje}",
                    "es_error": True,
                }
            )
            return
        bloques, estructurado = paquete_de(resultado)
        casos.append(
            {
                "nombre": nombre,
                "herramienta": herramienta,
                "argumentos": argumentos,
                "bloques": bloques,
                "estructurado": estructurado,
                "es_error": False,
            }
        )

    for caso in casos_de_simulacion():
        await registrar(caso["nombre"], "simulate_grade", caso["argumentos"])
    for caso in casos_de_listado():
        await registrar(caso["nombre"], caso["herramienta"], caso["argumentos"])

    if os.environ.get("CAMPUS_COMPROBAR_CABLE", "1") == "1":
        comprobar_cable(casos)

    dorado = {
        "oraculo": "Python campus-usc",
        "revision": subprocess.check_output(
            ["git", "-C", str(REPOSITORIO), "rev-parse", "HEAD"], text=True
        ).strip(),
        "ahora": AHORA,
        "generado_con": "rust/tools/python-oracle/make_golden.py",
        "casos": casos,
    }
    ruta = DESTINO / "golden" / "pilot_cases.json"
    ruta.write_text(json.dumps(dorado, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"escritos {len(casos)} casos en {ruta.relative_to(RAIZ)}")
    return 0


def comprobar_cable(casos: list[dict[str, Any]]) -> None:
    """Compara el texto generado con el que el servidor real escribe en stdout."""
    caso = next(
        caso
        for caso in casos
        if caso["herramienta"] == "simulate_grade" and not caso["es_error"]
    )
    entorno = dict(os.environ)
    entorno["PYTHONPATH"] = os.pathsep.join(
        [
            str(REPOSITORIO / "core" / "src"),
            str(REPOSITORIO / "src"),
            str(REPOSITORIO / "mcp" / "src"),
        ]
    )
    entorno["PYTHONIOENCODING"] = "utf-8"
    peticiones = [
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "golden", "version": "0"},
            },
        },
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": caso["herramienta"], "arguments": caso["argumentos"]},
        },
    ]
    proceso = subprocess.Popen(
        [sys.executable, "-m", "mcp_usc"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        env=entorno,
        cwd=str(REPOSITORIO),
    )
    assert proceso.stdin and proceso.stdout
    respuesta = None
    for peticion in peticiones:
        proceso.stdin.write(json.dumps(peticion, ensure_ascii=False).encode() + b"\n")
        proceso.stdin.flush()
        if "id" not in peticion:
            continue
        respuesta = json.loads(proceso.stdout.readline())
    proceso.stdin.close()
    proceso.wait(timeout=30)
    bloques_en_cable = [
        bloque["text"] for bloque in respuesta["result"]["content"] if bloque.get("type") == "text"
    ]
    if bloques_en_cable != caso["bloques"]:
        raise SystemExit(
            "los bloques del dorado no son los que el servidor escribe en el cable:\n"
            f"--- dorado ---\n{caso['bloques']}\n--- cable ---\n{bloques_en_cable}"
        )
    if respuesta["result"].get("structuredContent") != caso["estructurado"]:
        raise SystemExit("el `structuredContent` del dorado no es el del cable")
    print("bloques y structuredContent del cable comprobados contra simulate_grade")


if __name__ == "__main__":
    raise SystemExit(asyncio.run(main()))
