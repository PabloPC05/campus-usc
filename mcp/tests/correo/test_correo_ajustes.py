"""Ajustes del correo: aplicación propia, tenant explícito y ámbitos mínimos por vía.

Lo que estas pruebas fijan es la regla que evita el atajo peligroso: no hay identificador de
cliente por defecto y no se acepta el de otro programa, porque su consentimiento vale para ese
programa y no para este.
"""

from __future__ import annotations

import pytest
from arnes_correo import CLIENT_ID_PROPIO
from arnes_correo import CLIENTE_THUNDERBIRD as THUNDERBIRD
from campus_usc_core.correo.ajustes import (
    AjustesCorreo,
    AjustesInvalidos,
    ambitos,
    correo_habilitado,
    validar_client_id,
    validar_tenant,
)


def test_sin_client_id_propio_el_modulo_no_arranca(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("MCP_USC_CORREO_CLIENT_ID", raising=False)

    with pytest.raises(AjustesInvalidos, match="MCP_USC_CORREO_CLIENT_ID"):
        AjustesCorreo.from_env()


def test_el_cliente_de_thunderbird_se_rechaza_con_el_motivo() -> None:
    with pytest.raises(AjustesInvalidos, match="otro programa"):
        validar_client_id(THUNDERBIRD)


@pytest.mark.parametrize(
    "valor",
    [
        "",
        "no-es-un-guid",
        "https://login.microsoftonline.com/x",
        "12345678-1234-1234-1234-12345678901",
    ],
)
def test_solo_un_guid_propio_vale_como_client_id(valor: str) -> None:
    with pytest.raises(AjustesInvalidos):
        validar_client_id(valor)


@pytest.mark.parametrize(
    "valor", ["organizations", "COMMON", "usc.es", "8f0d452c-b7a4-4964-b810-8c397374477b"]
)
def test_los_tenants_que_valen(valor: str) -> None:
    assert validar_tenant(valor)


@pytest.mark.parametrize(
    "valor", ["", "usc.es/../otro", "https://login.microsoftonline.com", "con espacio"]
)
def test_los_tenants_que_no_valen(valor: str) -> None:
    with pytest.raises(AjustesInvalidos):
        validar_tenant(valor)


def test_la_vuelta_del_navegador_no_sale_del_equipo() -> None:
    with pytest.raises(AjustesInvalidos, match="local"):
        AjustesCorreo(client_id=CLIENT_ID_PROPIO, host_vuelta="mal.example.com")


def test_por_imap_el_alcance_de_lectura_pide_solo_imap() -> None:
    """Solo el permiso del buzón: ``offline_access`` lo añade MSAL y lo rechaza si se lo pasas."""

    assert ambitos("imap", "lectura") == ("https://outlook.office365.com/IMAP.AccessAsUser.All",)


def test_por_imap_el_alcance_de_envio_añade_smtp_y_no_toca_el_de_lectura() -> None:
    lectura = set(ambitos("imap", "lectura"))
    envio = set(ambitos("imap", "envio"))

    assert lectura < envio
    assert "https://outlook.office365.com/SMTP.Send" in envio


def test_por_graph_lectura_pide_solo_mail_read() -> None:
    pedidos = ambitos("graph", "lectura")

    assert pedidos == ("https://graph.microsoft.com/Mail.Read",)


def test_el_envio_no_trae_escritura_del_buzon() -> None:
    """Enviar y poder modificar el buzón son permisos distintos: no se piden juntos."""

    envio = ambitos("graph", "envio")

    assert "https://graph.microsoft.com/Mail.Send" in envio
    assert "https://graph.microsoft.com/Mail.ReadWrite" not in envio


def test_no_hay_alcance_que_pida_escribir_en_el_buzon() -> None:
    """Sin motor no hay nada que escribir: pedir `Mail.ReadWrite` sería pedir permiso de más."""

    with pytest.raises(AjustesInvalidos, match="alcance desconocido"):
        ambitos("graph", "escritura")

    for via in ("imap", "graph"):
        for alcance in ("lectura", "envio"):
            assert not any(ambito.endswith("Mail.ReadWrite") for ambito in ambitos(via, alcance))


def test_nunca_se_piden_permisos_de_aplicacion() -> None:
    """Un permiso de aplicación se pide con ``.default``: aquí no aparece en ninguna combinación."""

    permitidos = {
        "https://outlook.office365.com/IMAP.AccessAsUser.All",
        "https://outlook.office365.com/SMTP.Send",
        "https://graph.microsoft.com/Mail.Read",
        "https://graph.microsoft.com/Mail.Send",
    }
    reservados = {"offline_access", "openid", "profile"}

    for via in ("imap", "graph"):
        for alcance in ("lectura", "envio"):
            pedidos = ambitos(via, alcance)
            assert set(pedidos) <= permitidos
            assert not set(pedidos) & reservados, "MSAL rechaza los ámbitos reservados"
            assert not any(ambito.endswith(".default") for ambito in pedidos)


def test_un_alcance_desconocido_no_se_adivina() -> None:
    with pytest.raises(AjustesInvalidos):
        ambitos("imap", "todo")


def test_el_modulo_esta_apagado_salvo_que_se_pida(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("MCP_USC_CORREO", raising=False)
    assert correo_habilitado() is False

    monkeypatch.setenv("MCP_USC_CORREO", "1")
    assert correo_habilitado() is True


def test_la_autoridad_es_siempre_la_de_microsoft(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("MCP_USC_CORREO_CLIENT_ID", CLIENT_ID_PROPIO)
    monkeypatch.setenv("MCP_USC_CORREO_TENANT", "usc.es")

    ajustes = AjustesCorreo.from_env()

    assert ajustes.autoridad == "https://login.microsoftonline.com/usc.es"
    assert "el de otro programa" not in repr(ajustes)
