"""La variante modular no puede perder una herramienta ni saltarse una confirmación.

El banco de `benchmarks/mcp_tool_surface` mide; esto comprueba. Lo que se comprueba aquí es lo
que no se puede negociar si algún día se adopta la variante:

- paridad: cada herramienta que el servidor publica vive en exactamente una operación, y la
  variante no declara herramientas que no existan;
- identificadores estables: `modulo.operacion` es lo que un cliente recuerda, así que está
  escrito aquí; renombrar uno es romper un cliente y este test falla a propósito;
- escrituras: ninguna operación con efecto escritura puede quedarse sin su vista previa, y el
  adaptador rechaza una escritura sin `confirmation_token`;
- sin red: inventariar la superficie y construir los esquemas no abre ni un socket.

El fichero de la variante manda: los tests leen el JSON, no una copia en Python.
"""

from __future__ import annotations

import json
import socket
import sys
from pathlib import Path
from typing import Any

import pytest

RAIZ = Path(__file__).resolve().parents[2]
BANCO = RAIZ / "benchmarks" / "mcp_tool_surface"
sys.path.insert(0, str(BANCO))

import superficie  # noqa: E402
import variante  # noqa: E402

ESCRITURAS = {superficie.ESCRITURA, superficie.LECTURA_CON_EFECTO}

# Renombrar cualquiera de estos rompe a quien lo tenga apuntado: es un contrato, no un detalle.
OPERACIONES_ESPERADAS = {
    "sesion.estado",
    "sesion.perfil",
    "sesion.alumno",
    "sesion.alumno_accion",
    "cursos.listar",
    "cursos.contenido",
    "cursos.personas",
    "cursos.archivos",
    "trabajo.pendientes",
    "trabajo.detalle",
    "trabajo.entrega",
    "trabajo.entregar",
    "notas.resumen",
    "notas.avance",
    "notas.simular",
    "comunicacion.avisos",
    "comunicacion.mensajes",
    "comunicacion.foros",
    "comunicacion.eleccion",
    "estudio.cuestionarios",
    "estudio.examen",
    "planes.horarios",
    "planes.examenes",
    "agenda.calendario",
    "agenda.cambios",
    "buscar.contenido",
}


def superficie_completa() -> dict[str, dict[str, Any]]:
    """La superficie con la proyección de #18: lo que habrá cuando se fusione, medido ya."""

    return {h["name"]: h for h in superficie.registros_completos(con_18=True)}


def herramientas_vivas() -> dict[str, dict[str, Any]]:
    return {h["name"]: h for h in superficie.herramientas_vivas()}


def argumentos_minimos(herramienta: dict[str, Any]) -> dict[str, Any]:
    """Un argumento válido por cada obligatorio, mirando el tipo declarado y no adivinando."""

    esquema = herramienta.get("inputSchema") or {}
    relleno: dict[str, Any] = {}
    for nombre in esquema.get("required") or []:
        definicion = (esquema.get("properties") or {}).get(nombre) or {}
        tipo = definicion.get("type")
        if tipo == "integer":
            relleno[nombre] = 1
        elif tipo == "boolean":
            relleno[nombre] = True
        elif tipo == "array":
            relleno[nombre] = []
        else:
            relleno[nombre] = "sintetico"
    return relleno


def test_cada_herramienta_viva_vive_en_una_sola_operacion() -> None:
    vivas = superficie_completa()
    declaradas: dict[str, str] = {}
    for operacion in variante.operaciones():
        for herramienta in operacion.herramientas:
            assert herramienta not in declaradas, f"{herramienta} está dos veces: {operacion.ruta}"
            declaradas[herramienta] = operacion.ruta

    assert set(declaradas) - set(vivas) == set(), "la variante declara herramientas inexistentes"
    assert set(vivas) - set(declaradas) == set(), "hay herramientas sin operación"


def test_los_identificadores_no_se_renombran() -> None:
    assert {operacion.ruta for operacion in variante.operaciones()} == OPERACIONES_ESPERADAS


def test_cada_operacion_tiene_efecto_declarado_y_su_escritura_lleva_vista_previa() -> None:
    vivas = superficie_completa()
    for operacion in variante.operaciones():
        assert operacion.efecto in {
            superficie.LECTURA,
            superficie.VISTA_PREVIA,
            superficie.LECTURA_CON_EFECTO,
            superficie.ESCRITURA,
        }
        efectos = {
            superficie.efecto_de(vivas[h].get("annotations")) for h in operacion.herramientas
        }
        if superficie.ESCRITURA in efectos:
            assert operacion.efecto == superficie.ESCRITURA, (
                f"{operacion.ruta} contiene una escritura y no se declara escritura"
            )
        elif superficie.LECTURA_CON_EFECTO in efectos:
            assert operacion.efecto == superficie.LECTURA_CON_EFECTO, (
                f"{operacion.ruta} deja rastro y no se declara lectura_con_efecto"
            )
        if efectos & ESCRITURAS:
            assert any(h.startswith("preview_") for h in operacion.herramientas), (
                f"{operacion.ruta} escribe sin vista previa en la misma operación"
            )


def test_el_adaptador_no_deja_escribir_sin_confirmacion() -> None:
    vivas = superficie_completa()
    comprobadas = 0
    for operacion in variante.operaciones():
        for herramienta in operacion.herramientas:
            if superficie.efecto_de(vivas[herramienta].get("annotations")) not in ESCRITURAS:
                continue
            comprobadas += 1
            argumentos = argumentos_minimos(vivas[herramienta])
            argumentos.pop("confirmation_token", None)
            with pytest.raises(variante.ErrorDeVariante):
                variante.despachar(operacion.modulo, operacion.id, argumentos, herramienta)
            despacho = variante.despachar(
                operacion.modulo,
                operacion.id,
                {**argumentos, "confirmation_token": "sintetico"},
                herramienta,
            )
            assert despacho.exige_confirmacion is True
            assert despacho.herramienta == herramienta
    assert comprobadas == sum(
        1 for h in vivas.values() if superficie.efecto_de(h.get("annotations")) in ESCRITURAS
    )


def test_las_escrituras_de_la_variante_las_conozca_el_servidor() -> None:
    """Toda escritura se alcanza desde una operación, y solo desde la suya."""

    vivas = superficie_completa()
    escrituras = {
        nombre
        for nombre, herramienta in vivas.items()
        if superficie.efecto_de(herramienta.get("annotations")) in ESCRITURAS
    }
    alcanzables = {
        herramienta
        for operacion in variante.operaciones()
        for herramienta in operacion.herramientas
        if herramienta in escrituras
    }
    assert escrituras == alcanzables


def test_un_solo_herramienta_por_operacion_no_exige_elegir() -> None:
    despacho = variante.despachar("cursos", "listar", {})
    assert despacho.herramienta == "list_courses"
    assert despacho.exige_confirmacion is False


def test_una_operacion_que_agrupa_exige_decir_cual() -> None:
    with pytest.raises(variante.ErrorDeVariante):
        variante.despachar("cursos", "contenido", {})
    despacho = variante.despachar("cursos", "contenido", {"course_id": 1}, "list_course_contents")
    assert despacho.herramienta == "list_course_contents"


def test_los_argumentos_se_validan_contra_la_herramienta_de_destino() -> None:
    with pytest.raises(variante.ErrorDeVariante):
        variante.despachar("cursos", "listar", {"no_existe": 1})


def test_el_inventario_es_determinista_y_completo() -> None:
    primera = superficie.inventariar(con_18=True)
    segunda = superficie.inventariar(con_18=True)

    assert primera == segunda
    assert primera["conteos"]["sin_modulo"] == 0
    assert primera["conteos"]["vivas"] == 94
    assert primera["conteos"]["registros"] == 100
    assert sum(primera["conteos"]["por_efecto"].values()) == 100


def test_la_proyeccion_del_18_es_seis_y_no_pisa_la_superficie_viva() -> None:
    proyeccion = json.loads((BANCO / "nuevas_18.json").read_text(encoding="utf-8"))
    nuevas = {h["name"] for h in proyeccion["herramientas"]}
    vivas = set(herramientas_vivas())
    inventario = superficie.inventariar(con_18=True)
    registros = {r["nombre"]: r for r in inventario["registros"]}

    assert proyeccion["origen"]["pr"] == 18
    assert len(nuevas) == 6
    assert nuevas <= set(registros)
    # Antes de fusionar #18 están proyectadas; después, presentes. Nunca las dos cosas.
    for nombre in nuevas:
        if nombre in vivas:
            assert registros[nombre]["presente"] is True
        else:
            assert registros[nombre]["presente"] is False
    assert sum(1 for r in registros.values() if not r["presente"]) == len(nuevas - vivas)


def test_los_choques_de_tipo_se_declaran_y_no_se_pierden() -> None:
    """Donde dos herramientas del módulo no coinciden en el tipo, el esquema lo dice."""

    publicadas = {h["name"]: h for h in variante.herramientas_de_modulos()}
    choques = variante.choques_de_tipo()
    for modulo, parametros in choques.items():
        propiedades = publicadas[f"campus_{modulo}"]["inputSchema"]["properties"]
        for parametro in parametros:
            assert "anyOf" in propiedades[parametro], (
                f"{modulo}.{parametro} choca de tipo y el esquema no lo declara"
            )


def test_construir_la_superficie_no_abre_ningun_socket(monkeypatch: pytest.MonkeyPatch) -> None:
    def prohibido(*_: Any, **__: Any) -> None:
        raise AssertionError("la superficie se construyó contactando la red")

    monkeypatch.setattr(socket.socket, "connect", prohibido)
    monkeypatch.setattr(socket, "create_connection", prohibido)
    monkeypatch.setattr(socket.socket, "connect_ex", prohibido)
    variante._esquemas.cache_clear()

    inventario = superficie.inventariar(con_18=True)
    assert inventario["conteos"]["registros"] == 100
    assert len(variante.herramientas_de_modulos()) == 9
