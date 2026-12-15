"""Herramientas ``correo_usc_*``: apagadas por defecto, con confirmación y sin tokens de salida.

El inventario del servidor está congelado en cien herramientas: sin ``MCP_USC_CORREO=1`` esta
prueba exige que el correo no añada ni una. Con el módulo encendido añade exactamente cinco, todas
con el prefijo pedido, y ninguna devuelve un token.
"""

from __future__ import annotations

import asyncio
import json

import pytest
from arnes_correo import (
    CLIENT_ID_PROPIO,
    TOKEN_QUE_NO_PUEDE_SALIR,
    EscuchaFalsa,
    MotorFalso,
    resultado_bueno,
)
from campus_usc_core.correo import AjustesCorreo, SesionCorreo
from campus_usc_core.correo.boveda import BovedaTokens
from mcp.server.fastmcp import FastMCP

from mcp_usc import correo


class _SesionFalsa:
    """Lo que las herramientas usan de la sesión, sin llavero, sin navegador y sin Microsoft."""

    def __init__(self) -> None:
        self.conectadas: list[str | None] = []
        self.desconectadas: list[str] = []

    def estado(self) -> dict:
        return {
            "modulo": "correo_usc",
            "disponible": True,
            "cuentas": [],
            "secretos_expuestos": False,
        }

    def conectar(self, cuenta_esperada: str | None = None) -> dict:
        self.conectadas.append(cuenta_esperada)
        return {"cuenta": cuenta_esperada, "guardado_en": "llavero del sistema"}

    def elegir_cuenta(self, cuenta: str) -> dict:
        return {"cuenta": cuenta, "elegida": True}

    def desconectar(self, cuenta: str) -> dict:
        self.desconectadas.append(cuenta)
        return {"cuenta": cuenta, "desconectada": True, "sesion_del_campus_intacta": True}


def _json(respuesta: list) -> dict:
    return json.loads(respuesta[0].text)


def _servidor(monkeypatch: pytest.MonkeyPatch, sesion: _SesionFalsa | None = None) -> FastMCP:
    monkeypatch.setenv("MCP_USC_CORREO", "1")
    monkeypatch.setenv("MCP_USC_CORREO_CLIENT_ID", CLIENT_ID_PROPIO)
    if sesion is not None:
        monkeypatch.setattr(correo, "_sesion", lambda alcance=None: sesion)
    servidor = FastMCP("prueba")
    correo.registrar(servidor)
    return servidor


def test_sin_la_variable_el_correo_no_aparece(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("MCP_USC_CORREO", raising=False)
    servidor = FastMCP("prueba")

    assert correo.registrar(servidor) is False
    assert [t.name for t in servidor._tool_manager.list_tools()] == []  # noqa: SLF001


def test_encendido_añade_exactamente_cinco_herramientas(monkeypatch: pytest.MonkeyPatch) -> None:
    servidor = _servidor(monkeypatch)
    nombres = {t.name for t in servidor._tool_manager.list_tools()}  # noqa: SLF001

    assert nombres == {
        "correo_usc_estado",
        "correo_usc_conectar_cuenta",
        "correo_usc_elegir_cuenta",
        "correo_usc_previsualizar_desconexion",
        "correo_usc_desconectar_cuenta",
    }


def test_las_anotaciones_dicen_lo_que_cada_cosa_hace(monkeypatch: pytest.MonkeyPatch) -> None:
    servidor = _servidor(monkeypatch)
    por_nombre = {t.name: t for t in servidor._tool_manager.list_tools()}  # noqa: SLF001

    assert por_nombre["correo_usc_estado"].annotations.readOnlyHint is True
    assert por_nombre["correo_usc_previsualizar_desconexion"].annotations.readOnlyHint is True
    for nombre in (
        "correo_usc_conectar_cuenta",
        "correo_usc_elegir_cuenta",
        "correo_usc_desconectar_cuenta",
    ):
        assert por_nombre[nombre].annotations.readOnlyHint is False
        assert por_nombre[nombre].annotations.destructiveHint is False


def test_el_estado_sin_aplicacion_propia_explica_que_falta(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setenv("MCP_USC_CORREO", "1")
    monkeypatch.delenv("MCP_USC_CORREO_CLIENT_ID", raising=False)
    servidor = FastMCP("prueba")
    correo.registrar(servidor)

    estado = _json(asyncio.run(servidor.call_tool("correo_usc_estado", {})))

    assert estado["disponible"] is False
    assert "MCP_USC_CORREO_CLIENT_ID" in estado["motivo"]
    assert estado["secretos_expuestos"] is False


def test_desconectar_exige_la_confirmacion_de_su_previsualizacion(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    sesion = _SesionFalsa()
    servidor = _servidor(monkeypatch, sesion)

    sin_token = _json(
        asyncio.run(
            servidor.call_tool(
                "correo_usc_desconectar_cuenta",
                {"cuenta": "alumno@usc.es", "confirmation_token": "inventado"},
            )
        )
    )
    assert sin_token["error"] == "confirmacion_invalida"
    assert sesion.desconectadas == []

    preview = _json(
        asyncio.run(
            servidor.call_tool("correo_usc_previsualizar_desconexion", {"cuenta": "alumno@usc.es"})
        )
    )
    assert preview["efecto"] and preview["no_efecto"]
    assert sesion.desconectadas == [], "previsualizar no puede desconectar nada"

    hecho = _json(
        asyncio.run(
            servidor.call_tool(
                "correo_usc_desconectar_cuenta",
                {"cuenta": "alumno@usc.es", "confirmation_token": preview["confirmation_token"]},
            )
        )
    )
    assert hecho["desconectada"] is True
    assert sesion.desconectadas == ["alumno@usc.es"]


def test_el_token_de_una_cuenta_no_sirve_para_otra(monkeypatch: pytest.MonkeyPatch) -> None:
    sesion = _SesionFalsa()
    servidor = _servidor(monkeypatch, sesion)

    preview = _json(
        asyncio.run(
            servidor.call_tool("correo_usc_previsualizar_desconexion", {"cuenta": "alumno@usc.es"})
        )
    )
    cambiado = _json(
        asyncio.run(
            servidor.call_tool(
                "correo_usc_desconectar_cuenta",
                {"cuenta": "otra@usc.es", "confirmation_token": preview["confirmation_token"]},
            )
        )
    )

    assert cambiado["error"] == "confirmacion_invalida"
    assert sesion.desconectadas == []


def test_conectar_comprueba_la_cuenta_pedida(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    sesion = _SesionFalsa()
    servidor = _servidor(monkeypatch, sesion)

    hecho = _json(
        asyncio.run(servidor.call_tool("correo_usc_conectar_cuenta", {"cuenta": "alumno@usc.es"}))
    )

    assert hecho["cuenta"] == "alumno@usc.es"
    assert sesion.conectadas == ["alumno@usc.es"]


def test_conectar_por_la_herramienta_no_devuelve_el_token(
    monkeypatch: pytest.MonkeyPatch,
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    escucha: EscuchaFalsa,
    navegador_abierto: list[str],
) -> None:
    """Con la sesión de verdad y un motor falso: lo que sale de la herramienta, no un doble."""

    real = SesionCorreo(
        ajustes,
        boveda=boveda,
        motor=MotorFalso(resultado=resultado_bueno()),
        abrir_navegador=navegador_abierto.append,
        escucha=lambda: escucha,
    )
    monkeypatch.setattr(correo, "_sesion", lambda alcance=None: real)
    servidor = _servidor(monkeypatch)

    hecho = _json(
        asyncio.run(servidor.call_tool("correo_usc_conectar_cuenta", {"cuenta": "alumno@usc.es"}))
    )

    assert hecho["cuenta"] == "alumno@usc.es"
    serializado = json.dumps(hecho)
    assert TOKEN_QUE_NO_PUEDE_SALIR not in serializado
    assert "access_token" not in serializado
    assert "refresh_token" not in serializado
    assert boveda.leer_tokens() is not None


def test_un_alcance_inventado_se_rechaza(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("MCP_USC_CORREO_CLIENT_ID", CLIENT_ID_PROPIO)

    with pytest.raises(correo.AjustesInvalidos, match="alcance"):
        correo._sesion("todo")  # noqa: SLF001
