"""Herramientas ``correo_usc_*``: el módulo opcional de correo del servidor MCP local.

Se registran **solo** si el módulo está encendido (``MCP_USC_CORREO=1``). Sin esa variable el
servidor publica exactamente el mismo inventario de antes: el correo no cambia nada del Campus ni
aparece por sorpresa en un cliente que no lo ha pedido.

Lo que estas herramientas hacen es pequeño a propósito: conectar la cuenta universitaria con una
aplicación registrada por el alumno (permiso delegado, navegador del sistema, vuelta a un puerto
local), elegir la cuenta explícitamente y desconectarla. Aquí no se lee ni se envía correo: no hay
motor que reutilizar que se pueda redistribuir, y el informe ``docs/CORREO-REUTILIZACION.md`` lo
deja por escrito con rutas y commits.

Ninguna herramienta devuelve un token, ni lo escribe en un registro. La lista de tokens vive en el
llavero del sistema; sin llavero, estas herramientas fallan cerradas.
"""

from __future__ import annotations

from dataclasses import replace
from typing import Any

from campus_usc_core.confirmations import ActionConfirmationStore
from campus_usc_core.correo import (
    ALCANCES,
    AjustesCorreo,
    AjustesInvalidos,
    SesionCorreo,
    correo_habilitado,
    dependencias_faltantes,
)
from campus_usc_core.correo.boveda import BovedaError, estado_llavero
from campus_usc_core.correo.sesion import AccesoRechazado, SinMotor
from mcp.server.fastmcp import FastMCP
from mcp.types import ToolAnnotations

# Confirmaciones propias: un token de una escritura del Campus no vale aquí, ni al contrario.
CORREO_CONFIRMATIONS = ActionConfirmationStore()

# Conectar abre el navegador y guarda el permiso en el llavero; no destruye nada.
LOCAL_SESSION = ToolAnnotations(
    readOnlyHint=False,
    destructiveHint=False,
    idempotentHint=False,
    openWorldHint=True,
)
READ_ONLY = ToolAnnotations(
    readOnlyHint=True,
    destructiveHint=False,
    idempotentHint=True,
    openWorldHint=True,
)
PREVIEW = ToolAnnotations(
    readOnlyHint=True,
    destructiveHint=False,
    idempotentHint=False,
    openWorldHint=True,
)

ACCION_DESCONECTAR = "correo_usc_desconectar_cuenta"

FALTA_CONFIGURACION = (
    "El módulo de correo necesita una aplicación registrada por ti en Microsoft Entra: pon su "
    "identificador en MCP_USC_CORREO_CLIENT_ID. No se usa el cliente de ningún otro programa."
)


def habilitado() -> bool:
    return correo_habilitado()


def _error(mensaje: str, codigo: str) -> dict[str, Any]:
    return {"error": codigo, "motivo": mensaje, "secretos_expuestos": False}


def _estado_sin_configuracion(motivo: str) -> dict[str, Any]:
    """El estado cuando todavía no hay aplicación propia, sin inventar cuentas ni permisos."""

    faltan = dependencias_faltantes()
    return {
        "modulo": "correo_usc",
        "disponible": False,
        "motivo": motivo,
        "faltan_dependencias": faltan,
        "aplicacion_propia": True,
        "client_id_configurado": False,
        "servidor_propio": False,
        "cuentas": [],
        "cuenta_elegida": None,
        "tokens_en": "llavero del sistema",
        "llavero": estado_llavero(),
        "lectura_de_mensajes": {"disponible": False, "motivo": "no hay motor de correo aquí"},
        "escritura_de_mensajes": {"disponible": False, "motivo": "no implementada"},
        "secretos_expuestos": False,
    }


def _ajustes() -> AjustesCorreo:
    return AjustesCorreo.from_env()


def _sesion(alcance: str | None = None) -> SesionCorreo:
    """La sesión con el alcance de esta llamada, sin tocar el entorno del proceso."""

    ajustes = _ajustes()
    if alcance is not None and alcance.strip():
        elegido = alcance.strip().casefold()
        if elegido not in ALCANCES:
            raise AjustesInvalidos(
                f"alcance desconocido: {alcance}. Usa lectura, envio o escritura."
            )
        ajustes = replace(ajustes, alcance=elegido)
    return SesionCorreo(ajustes)


def registrar(servidor: FastMCP) -> bool:
    """Registra las herramientas si el módulo está encendido. Devuelve si lo hizo."""

    if not habilitado():
        return False
    _registrar_herramientas(servidor)
    return True


def _registrar_herramientas(servidor: FastMCP) -> None:
    @servidor.tool(annotations=READ_ONLY)
    async def correo_usc_estado() -> dict:
        """Dice si el correo está configurado y con qué cuenta, sin red y sin devolver secretos.

        No lee mensajes ni abre nada. Si falta la aplicación propia, explica qué poner en
        MCP_USC_CORREO_CLIENT_ID y por qué no se usa el cliente de otro programa.
        """

        try:
            ajustes = _ajustes()
        except AjustesInvalidos as exc:
            return _estado_sin_configuracion(str(exc))
        try:
            estado = _sesion().estado()
        except (SinMotor, BovedaError, AjustesInvalidos) as exc:
            estado = _estado_sin_configuracion(str(exc))
        estado["aplicacion_propia"] = True
        estado["via"] = ajustes.via
        estado["alcance"] = ajustes.alcance
        return estado

    @servidor.tool(annotations=LOCAL_SESSION)
    async def correo_usc_conectar_cuenta(cuenta: str, alcance: str | None = None) -> dict:
        """Conecta la cuenta universitaria con el permiso delegado mínimo; abre tu navegador.

        ``cuenta`` es la dirección que esperas usar y se comprueba: si el navegador entra con otra,
        no se guarda nada. ``alcance`` es ``lectura`` (por defecto), ``envio`` o ``escritura``, y
        cada uno se consiente aparte. Esta herramienta no lee ni envía correo: solo deja el acceso
        guardado en el llavero del sistema.
        """

        try:
            resumen = _sesion(alcance).conectar(cuenta_esperada=cuenta)
        except AjustesInvalidos as exc:
            return _error(str(exc), "configuracion")
        except AccesoRechazado as exc:
            return _error(str(exc), "acceso_rechazado")
        except (SinMotor, BovedaError) as exc:
            return _error(str(exc), "sin_llavero_o_sin_msal")
        return resumen

    @servidor.tool(annotations=LOCAL_SESSION)
    async def correo_usc_elegir_cuenta(cuenta: str) -> dict:
        """Fija cuál de las cuentas conectadas se usa, de forma explícita.

        Nunca se elige sola la primera: mientras no se elija una, las demás herramientas no
        adivinan con qué cuenta trabajar.
        """

        try:
            return _sesion().elegir_cuenta(cuenta)
        except AjustesInvalidos as exc:
            return _error(str(exc), "configuracion")
        except AccesoRechazado as exc:
            return _error(str(exc), "acceso_rechazado")
        except (SinMotor, BovedaError) as exc:
            return _error(str(exc), "sin_llavero_o_sin_msal")

    @servidor.tool(annotations=PREVIEW)
    async def correo_usc_previsualizar_desconexion(cuenta: str) -> dict:
        """Enseña qué borra desconectar esa cuenta y devuelve el token de un solo uso.

        No borra nada todavía. La sesión del Campus no se toca: correo y Campus se desconectan por
        separado.
        """

        parametros = {"cuenta": cuenta}
        aviso = {
            "accion": ACCION_DESCONECTAR,
            "parametros": parametros,
            "efecto": (
                "borra del llavero del sistema los tokens de esa cuenta de correo y deja de "
                "tenerla elegida"
            ),
            "no_efecto": (
                "no cierra la sesión del Campus, ni toca otras cuentas, ni el correo en sí"
            ),
            "requiere_confirmacion": True,
        }
        aviso.update(CORREO_CONFIRMATIONS.issue(ACCION_DESCONECTAR, parametros))
        return aviso

    @servidor.tool(annotations=LOCAL_SESSION)
    async def correo_usc_desconectar_cuenta(cuenta: str, confirmation_token: str) -> dict:
        """Desconecta esa cuenta del correo, solo con la confirmación de su previsualización.

        Sin token válido, o con otro parámetro, no hace nada. Es independiente del Campus.
        """

        parametros = {"cuenta": cuenta}
        try:
            CORREO_CONFIRMATIONS.consume(confirmation_token, ACCION_DESCONECTAR, parametros)
        except ValueError as exc:
            return _error(str(exc), "confirmacion_invalida")
        try:
            return _sesion().desconectar(cuenta)
        except AjustesInvalidos as exc:
            return _error(str(exc), "configuracion")
        except AccesoRechazado as exc:
            return _error(str(exc), "acceso_rechazado")
        except (SinMotor, BovedaError) as exc:
            return _error(str(exc), "sin_llavero_o_sin_msal")
