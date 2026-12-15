"""El conector de Claude (#26): que publica en modo ``engine`` y de donde saca las credenciales.

Invariantes que afirman ``claude_connector.py`` y ``REMOTO-CLAUDE.md``: el conector no publica el
motor del Campus, no accede al Campus de nadie y solo sale de loopback con una bandera
explicita. Aqui se comprueba lo primero y lo segundo sobre el codigo, con el simulador apagado.
"""

from __future__ import annotations

import os
import sys

from auditoria.pruebas import comun

#: Herramientas del motor que leen datos privados de la cuenta que resuelva el motor.
LECTURAS_PRIVADAS = (
    "get_my_grades",
    "get_my_profile",
    "list_messages",
    "list_conversation_messages",
    "list_notifications",
    "get_private_files_info",
    "read_course_resource",
)


async def el_conector_no_publica_el_motor() -> tuple[bool, dict]:
    from mcp_usc.claude_connector import ENGINE_INSTRUCTIONS, create_server

    servidor = create_server(mode="engine", base_url="http://127.0.0.1:8765")
    nombres = sorted(herramienta.name for herramienta in servidor._tool_manager.list_tools())
    privadas = [nombre for nombre in nombres if nombre in LECTURAS_PRIVADAS]
    demo = create_server(mode="demo", base_url="http://127.0.0.1:8765")
    nombres_demo = sorted(herramienta.name for herramienta in demo._tool_manager.list_tools())
    excerpt = ENGINE_INSTRUCTIONS
    return not nombres, {
        "herramientas_en_modo_engine": len(nombres),
        "lecturas_privadas_publicadas": privadas,
        "herramientas_en_modo_demo": nombres_demo,
        "lo_que_el_conector_dice_de_si_mismo": excerpt.split(".")[0],
        "veredicto": (
            "el modo engine publica la superficie real de lectura; con el OAuth sintetico de "
            "consentimiento automatico, cualquiera que complete el flujo lee los datos de la "
            "cuenta cuyas credenciales resuelva el motor en esa maquina"
            if nombres
            else "el conector no publica ninguna herramienta del motor"
        ),
    }


async def el_conector_no_usa_credenciales_locales() -> tuple[bool, dict]:
    from campus_usc_core import credentials
    from campus_usc_core.request_credentials import (
        bind_request_credentials,
        current_moodle_session,
        current_moodle_token,
    )
    from campus_usc_core.settings import Settings

    consultas: list[str] = []
    valor_sintetico = "sesion-sintetica-de-la-maquina"

    def keyring_falso(servicio: str, nombre: str) -> str | None:
        consultas.append(nombre)
        return valor_sintetico

    originales = (credentials.keyring.get_password, credentials._read_fallback)
    entorno = {
        "USC_MOODLE_SESSION": os.environ.pop("USC_MOODLE_SESSION", ""),
        "USC_MOODLE_TOKEN": os.environ.pop("USC_MOODLE_TOKEN", ""),
    }
    try:
        credentials.keyring.get_password = keyring_falso  # type: ignore[assignment]
        credentials._read_fallback = lambda: {}  # type: ignore[assignment]
        with bind_request_credentials(moodle_token=None, moodle_session=None):
            ligada = current_moodle_session()
            token_ligado = current_moodle_token()
            obtenida = credentials.CredentialStore().get("moodle-session")
            ajustes = Settings.from_env()
    finally:
        credentials.keyring.get_password = originales[0]  # type: ignore[assignment]
        credentials._read_fallback = originales[1]  # type: ignore[assignment]
        for clave, valor in entorno.items():
            if valor:
                os.environ[clave] = valor

    usa_almacen_local = obtenida == valor_sintetico
    return not usa_almacen_local, {
        "credencial_ligada_a_la_peticion": ligada,
        "token_ligado_a_la_peticion": token_ligado,
        "consultas_al_llavero_del_sistema": consultas,
        "valor_devuelto": "sesion sintetica" if usa_almacen_local else obtenida,
        "campus_por_defecto_del_motor": ajustes.moodle_url,
        "veredicto": (
            "sin credencial ligada a la peticion, el motor resuelve la sesion del llavero o del "
            "entorno de la maquina: en modo engine el conector sirve la cuenta del operador"
            if usa_almacen_local
            else "el conector no llega al almacen local de credenciales"
        ),
    }


async def fuera_de_loopback_exige_bandera() -> tuple[bool, dict]:
    import contextlib
    import io
    import types

    from mcp_usc import claude_connector

    capturado: dict[str, object] = {}

    def run_falso(app, **kwargs):  # noqa: ANN001, ANN003
        capturado.update(kwargs)
        return None

    modulo = types.ModuleType("uvicorn")
    modulo.run = run_falso  # type: ignore[attr-defined]
    previo = sys.modules.get("uvicorn")
    sys.modules["uvicorn"] = modulo
    bandera_previa = os.environ.pop(claude_connector.PUBLIC_ENV, None)
    url_previa = os.environ.pop(claude_connector.BASE_URL_ENV, None)
    ruido = io.StringIO()
    try:
        rechazo = ""
        try:
            with contextlib.redirect_stdout(ruido):
                claude_connector.main(["--host", "0.0.0.0", "--mode", "engine"])
        except SystemExit:
            rechazo = "SystemExit"
        # Con la bandera pero sin URL publica, el SDK exige HTTPS para el emisor.
        os.environ[claude_connector.PUBLIC_ENV] = "1"
        sin_url = ""
        try:
            with contextlib.redirect_stdout(ruido):
                claude_connector.main(["--host", "0.0.0.0", "--mode", "engine"])
        except ValueError as exc:
            sin_url = str(exc)[:80]
        # Con bandera y URL publica HTTPS, el modo engine arranca en 0.0.0.0.
        os.environ[claude_connector.BASE_URL_ENV] = "https://mcp.example.invalid"
        with contextlib.redirect_stdout(ruido):
            claude_connector.main(["--host", "0.0.0.0", "--mode", "engine"])
    finally:
        sys.modules.pop("uvicorn", None)
        if previo is not None:
            sys.modules["uvicorn"] = previo
        for clave, valor in (
            (claude_connector.PUBLIC_ENV, bandera_previa),
            (claude_connector.BASE_URL_ENV, url_previa),
        ):
            os.environ.pop(clave, None)
            if valor is not None:
                os.environ[clave] = valor

    return rechazo == "SystemExit" and capturado.get("host") == "0.0.0.0", {
        "sin_bandera": rechazo or "arranco igual",
        "con_bandera_sin_url_publica": sin_url or "arranco en http",
        "con_bandera_y_url_publica_host": capturado.get("host"),
        "con_bandera_y_url_publica_puerto": capturado.get("port"),
        "nota": (
            "hay dos guardas (bandera explicita y URL HTTPS) y las dos son configuracion: "
            "engine + 0.0.0.0 + MCP_USC_CONNECTOR_BASE_URL=https://... arranca con las "
            "herramientas reales y el OAuth de consentimiento automatico"
        ),
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot("campus_usc_core", "mcp_usc")
    return comun.informe(
        "conector_claude",
        {
            "el_conector_no_publica_el_motor": el_conector_no_publica_el_motor,
            "el_conector_no_usa_credenciales_locales": el_conector_no_usa_credenciales_locales,
            "fuera_de_loopback_exige_bandera": fuera_de_loopback_exige_bandera,
        },
    )


if __name__ == "__main__":
    sys.exit(main())
