"""Pruebas del validador: el ejemplo pasa y cada regla importante falla sola."""

from __future__ import annotations

import json
import shutil
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest
import validar_paquete as validador

PAQUETE = Path(__file__).resolve().parents[1] / "paquete-demo"


def copia(tmp_path: Path) -> Path:
    destino = tmp_path / "paquete"
    shutil.copytree(PAQUETE, destino)
    return destino


def cargar_cambiar(ruta: Path, cambio: Callable[[dict[str, Any]], None]) -> None:
    datos = json.loads(ruta.read_text(encoding="utf-8"))
    cambio(datos)
    ruta.write_text(json.dumps(datos, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def errores(paquete: Path) -> dict[str, str]:
    return {
        hallazgo.codigo: hallazgo.mensaje
        for hallazgo in validador.validar_paquete(paquete)
        if hallazgo.nivel == "error"
    }


def test_el_paquete_de_ejemplo_no_tiene_errores() -> None:
    hallazgos = validador.validar_paquete(PAQUETE)
    assert [hallazgo for hallazgo in hallazgos if hallazgo.nivel == "error"] == []


def test_detecta_un_secreto_en_un_fixture(tmp_path: Path) -> None:
    paquete = copia(tmp_path)
    (paquete / "datos" / "extra.json").write_text('{"token": "s3cr3t"}\n', encoding="utf-8")

    assert "secretos.campo" in errores(paquete)


def test_detecta_una_url_del_campus_real(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["mcpServers"]["campus-demo"]["url"] = "https://cv.usc.es/mcp"

    cargar_cambiar(paquete / "mcp.json", cambio)

    assert "dominios.usc" in errores(paquete)


def test_detecta_un_dominio_no_reservado(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["mcpServers"]["campus-demo"]["url"] = "https://mcp.acme.com/mcp"

    cargar_cambiar(paquete / "mcp.json", cambio)

    assert "dominios.no_reservado" in errores(paquete)


def test_detecta_http_sin_tls(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["mcpServers"]["campus-demo"]["url"] = "http://mcp.example.com/campus-demo"

    cargar_cambiar(paquete / "mcp.json", cambio)

    assert "dominios.https" in errores(paquete)


def test_detecta_una_herramienta_que_escribe(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["herramientas"][0]["readOnlyHint"] = False

    cargar_cambiar(paquete / "datos" / "herramientas.json", cambio)

    assert "herramientas.solo_lectura" in errores(paquete)


def test_detecta_un_parametro_de_sesion(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["herramientas"][0]["parametros"].append("cookie")

    cargar_cambiar(paquete / "datos" / "herramientas.json", cambio)

    assert "herramientas.parametro_prohibido" in errores(paquete)


def test_detecta_una_capacidad_de_escritura(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["extensions"]["com.openai"]["interface"]["capabilities"].append("Write notes")

    cargar_cambiar(paquete / "plugin.json", cambio)

    assert "manifiesto.capacidad_escritura" in errores(paquete)


def test_exige_cinco_casos_positivos(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["extensions"]["com.openai"]["review"]["test_cases"]["positive"].pop()

    cargar_cambiar(paquete / "plugin.json", cambio)

    assert "revision.casos_positivos" in errores(paquete)


def test_exige_tres_casos_negativos(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["extensions"]["com.openai"]["review"]["test_cases"]["negative"].pop()

    cargar_cambiar(paquete / "plugin.json", cambio)

    assert "revision.casos_negativos" in errores(paquete)


def test_rechaza_app_json(tmp_path: Path) -> None:
    paquete = copia(tmp_path)
    (paquete / ".app.json").write_text("{}\n", encoding="utf-8")

    assert "estructura.app_json" in errores(paquete)


def test_rechaza_un_secreto_de_cliente_oauth(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["mcpServers"]["campus-demo"]["extensions"]["com.openai"]["auth"] = {
            "type": "oauth",
            "authorizationUrl": "https://example.com/campus-demo/oauth/authorize",
            "tokenUrl": "https://example.com/campus-demo/oauth/token",
            "client_secret": "no-deberia-estar-aqui",
        }

    cargar_cambiar(paquete / "mcp.json", cambio)

    assert "mcp.secreto" in errores(paquete)


def test_detecta_un_identificador_que_no_es_de_ejemplo(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos["alumno"]["id"] = "12345678"

    cargar_cambiar(paquete / "datos" / "expediente.json", cambio)

    assert "datos.id_no_ficticio" in errores(paquete)


def test_exige_el_marcador_de_datos_ficticios(tmp_path: Path) -> None:
    paquete = copia(tmp_path)

    def cambio(datos: dict[str, Any]) -> None:
        datos.pop("ficticio")

    cargar_cambiar(paquete / "datos" / "catalogo.json", cambio)

    assert "datos.ficticio" in errores(paquete)


def test_cli_sale_con_cero_y_resume(capsys: pytest.CaptureFixture[str]) -> None:
    assert validador.main([str(PAQUETE)]) == 0
    assert "0 errores" in capsys.readouterr().out


def test_cli_json_es_parseable(capsys: pytest.CaptureFixture[str]) -> None:
    validador.main([str(PAQUETE), "--json"])
    informe = json.loads(capsys.readouterr().out)

    assert informe["errores"] == 0
    assert informe["paquete"] == str(PAQUETE)
