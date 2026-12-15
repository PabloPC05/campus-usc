"""El paquete de ejemplo, medido contra el gateway único.

Estas pruebas no necesitan servidor: comprueban que los manifiestos que se distribuirían
describen **el** gateway del repositorio y no otro. Cada una corresponde a una forma concreta de
romper la unidad del gateway, y las negativas construyen el paquete roto a propósito para
verificar que el validador lo caza con un código estable.
"""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import pytest

from empaquetar_paquete import construir_zip, ficheros_del_paquete, sha256
from validar_paquete import cargar_contrato, validar_conector, validar_paquete

from .conftest import CANAL_CLAUDE, CONTRATO, PAQUETE, Manifiesto


def _codigos(hallazgos) -> set[str]:
    return {hallazgo.codigo for hallazgo in hallazgos if hallazgo.nivel == "error"}


def _copiar(destino: Path) -> Path:
    shutil.copytree(PAQUETE, destino)
    return destino


def _servidor(datos: dict) -> dict:
    return datos["mcpServers"]["campus-remoto"]


def _auth(datos: dict) -> dict:
    return _servidor(datos)["extensions"]["com.openai"]["auth"]


def _editar_json(ruta: Path, cambio) -> None:
    datos = json.loads(ruta.read_text(encoding="utf-8"))
    cambio(datos)
    ruta.write_text(json.dumps(datos, ensure_ascii=False, indent=2), encoding="utf-8")


def test_el_paquete_de_ejemplo_valida_sin_errores() -> None:
    assert _codigos(validar_paquete(PAQUETE)) == set()


def test_el_canal_de_claude_valida_sin_errores() -> None:
    assert _codigos(validar_conector(CANAL_CLAUDE)) == set()


def test_el_paquete_declara_un_solo_servidor_y_es_el_del_contrato(manifiesto: Manifiesto) -> None:
    servidores = manifiesto.mcp["mcpServers"]
    assert len(servidores) == 1, "dos servidores son dos superficies de identidad"
    assert manifiesto.resource == manifiesto.contrato["mcp_url"]


def test_el_paquete_usa_oauth_y_nunca_none(manifiesto: Manifiesto) -> None:
    autenticacion = manifiesto.autenticacion
    assert autenticacion["type"] == "oauth"
    assert autenticacion["pkce"] == "S256"
    # Los cuatro endpoints que el cliente va a llamar son los del contrato, uno a uno.
    auth = manifiesto.contrato["auth"]
    assert autenticacion["authorizationUrl"] == auth["authorization_endpoint"]
    assert autenticacion["tokenUrl"] == auth["token_endpoint"]
    assert autenticacion["registrationUrl"] == auth["registration_endpoint"]
    assert autenticacion["resourceMetadataUrl"] == auth["protected_resource_metadata"]


def test_el_paquete_solo_pide_scopes_que_el_gateway_concede(manifiesto: Manifiesto) -> None:
    concedidos = set(manifiesto.contrato["auth"]["scopes"])
    assert set(manifiesto.scopes) <= concedidos
    assert set(manifiesto.scopes) == {"campus.lectura"}, "el ejemplo pide mínimo privilegio"


def test_los_casos_de_revision_solo_disparan_herramientas_del_catalogo(
    manifiesto: Manifiesto,
) -> None:
    casos = manifiesto.paquete["extensions"]["com.openai"]["review"]["test_cases"]
    usadas = {
        caso["tools_triggered"]
        for grupo in ("positive", "negative")
        for caso in casos[grupo]
        if caso.get("tools_triggered")
    }
    assert usadas, "ningún caso dispara una herramienta: la revisión no probaría nada"
    assert usadas <= manifiesto.catalogo


def test_aprobar_no_es_una_herramienta_en_ninguna_parte(manifiesto: Manifiesto) -> None:
    prohibidas = set(manifiesto.contrato["not_tools"])
    assert "aprobar" in prohibidas
    assert not (prohibidas & manifiesto.catalogo)
    # Y el paquete no introduce una por su cuenta.
    texto = json.dumps(manifiesto.paquete, ensure_ascii=False).casefold()
    for nombre in ("aprobar", "approve", "grant", "pegar_sesion"):
        assert f'"{nombre}"' not in texto


def test_el_canal_no_duplica_el_contrato_y_solo_anade_lo_suyo() -> None:
    canal = json.loads((CANAL_CLAUDE / "connector.json").read_text(encoding="utf-8"))
    contrato = cargar_contrato(CONTRATO)
    # Lo del gateway se hereda, no se repite.
    for repetido in ("tools", "not_tools", "costs", "budget_eur_per_month"):
        assert repetido not in canal, f"{repetido} se repite en el canal"
    assert canal["mcp_url"] == contrato.mcp_url
    assert canal["public_url"] is None
    assert set(canal["requested_scopes"]) <= set(contrato.scopes)
    # Y lo propio del canal está donde debe.
    assert canal["canal"] == "claude"
    assert canal["auth"]["claude_callback"].startswith("https://claude.ai/")
    assert canal["limits"]["anthropic_outbound_ranges"]


def test_el_canal_de_escritorio_apunta_a_un_servidor_que_existe() -> None:
    escritorio = json.loads(
        (CANAL_CLAUDE / "desktop-mcpb.example.json").read_text(encoding="utf-8")
    )
    entry_point = (CANAL_CLAUDE / escritorio["server"]["entry_point"]).resolve()
    assert entry_point.is_file(), f"el MCPB apunta a {entry_point}, que no existe"
    # Es stdio: otro proceso, no el gateway. No debe confundirse con el remoto.
    assert escritorio["server"]["mcp_config"]["command"] == "python"


def test_el_zips_es_reproducible(tmp_path: Path) -> None:
    primero = construir_zip(PAQUETE, tmp_path / "a.zip")
    segundo = construir_zip(PAQUETE, tmp_path / "b.zip")
    assert sha256(primero) == sha256(segundo)
    assert len(ficheros_del_paquete(PAQUETE)) == 3, "plugin.json, mcp.json y LEEME.md"


# --------------------------------------------------------------------------------------------
# Controles negativos: el validador tiene que cazar cada forma de romper la unidad del gateway.
# --------------------------------------------------------------------------------------------


def test_rechaza_auth_none_sobre_un_recurso_protegido(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")
    _editar_json(roto / "mcp.json", lambda datos: _auth(datos).update({"type": "none"}))
    assert "mcp.auth_none" in _codigos(validar_paquete(roto))


def test_rechaza_un_segundo_gateway(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")
    _editar_json(
        roto / "mcp.json",
        lambda datos: _servidor(datos).update({"url": "https://otro.example.invalid/mcp"}),
    )
    assert "mcp.gateway_distinto" in _codigos(validar_paquete(roto))


def test_rechaza_dos_servidores(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")

    def anadir(datos: dict) -> None:
        copia = json.dumps(_servidor(datos))
        datos["mcpServers"]["segundo"] = json.loads(copia)

    _editar_json(roto / "mcp.json", anadir)
    assert "mcp.varios" in _codigos(validar_paquete(roto))


def test_rechaza_un_scope_que_el_gateway_no_concede(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")
    _editar_json(roto / "mcp.json", lambda datos: _auth(datos).update({"scopes": ["campus.leer"]}))
    assert "mcp.scope_desconocido" in _codigos(validar_paquete(roto))


def test_rechaza_una_herramienta_de_aprobacion(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")

    def meter_aprobar(datos: dict) -> None:
        casos = datos["extensions"]["com.openai"]["review"]["test_cases"]
        casos["positive"][0]["tools_triggered"] = "aprobar"

    _editar_json(roto / "plugin.json", meter_aprobar)
    assert "herramientas.es_aprobacion" in _codigos(validar_paquete(roto))


def test_rechaza_una_herramienta_que_no_existe(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")

    def meter_inventada(datos: dict) -> None:
        casos = datos["extensions"]["com.openai"]["review"]["test_cases"]
        casos["positive"][0]["tools_triggered"] = "campus_demo_catalogo"

    _editar_json(roto / "plugin.json", meter_inventada)
    assert "herramientas.desconocida" in _codigos(validar_paquete(roto))


def test_rechaza_datos_duplicados_en_el_paquete(tmp_path: Path) -> None:
    roto = _copiar(tmp_path / "paquete")
    (roto / "datos").mkdir()
    (roto / "datos" / "catalogo.json").write_text('{"ficticio": true}', encoding="utf-8")
    assert "datos.duplicado" in _codigos(validar_paquete(roto))


def test_rechaza_un_canal_que_repite_el_contrato(tmp_path: Path) -> None:
    canal = tmp_path / "canal"
    shutil.copytree(CANAL_CLAUDE, canal)
    _editar_json(canal / "connector.json", lambda datos: datos.update({"tools": []}))
    assert "canal.duplica_contrato" in _codigos(validar_conector(canal))


def test_rechaza_un_canal_publicado(tmp_path: Path) -> None:
    canal = tmp_path / "canal"
    shutil.copytree(CANAL_CLAUDE, canal)
    _editar_json(
        canal / "connector.json",
        lambda datos: datos.update({"public_url": "https://gateway.example.invalid/mcp"}),
    )
    assert "canal.publicado" in _codigos(validar_conector(canal))


@pytest.mark.parametrize("host", ["cv.usc.es", "usc.es", "moodle.usc.gal"])
def test_ninguna_url_del_paquete_puede_ser_del_campus(tmp_path: Path, host: str) -> None:
    roto = _copiar(tmp_path / "paquete")
    _editar_json(
        roto / "mcp.json", lambda datos: _servidor(datos).update({"url": f"https://{host}/mcp"})
    )
    codigos = _codigos(validar_paquete(roto))
    assert "dominios.usc" in codigos
