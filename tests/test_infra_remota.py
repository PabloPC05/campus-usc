"""Pruebas del trabajo de infraestructura remota: coste, proveedor simulado y ejemplos.

Lo que se comprueba aquí no es «el código compila», sino las tres cosas que un despliegue
remoto puede romper en silencio: que el modelo de coste no invente tarifas, que el proveedor
de pruebas no hable con el Campus real, y que los ejemplos (Docker, compose, Cloud Run,
Workers) mantengan las propiedades que los hacen aceptables: sin navegador, sin secretos,
solo lectura y escuchando en loopback.
"""

from __future__ import annotations

import asyncio
import json
import threading
import time
from pathlib import Path

import httpx
import pytest
import uvicorn
from campus_usc_core.public_web import PublicUscClient, _html_lines, _snippets
from campus_usc_core.security import validate_usc_url
from mcp_usc.http_app import HttpOptions, create_app

from infra.costes.modelo import (
    CLOUD_RUN,
    PLANES,
    WORKERS_GRATIS,
    WORKERS_PAGADO,
    WORKERS_PAGADO_CONTENEDOR,
    Carga,
    LimitesAbuso,
    capacidad_al_mes,
    comparar,
    cupo_que_cabe,
    presupuesto_abuso,
    recibo,
)
from infra.simulador import moodle_falso

RAIZ = Path(__file__).resolve().parents[1]
INFRA = RAIZ / "infra"
TOKEN = "t" * 40


# --- Modelo de coste -------------------------------------------------------------------


def test_cada_plan_declara_su_fuente_y_la_fecha_de_consulta() -> None:
    for plan in PLANES:
        assert plan.fuente.startswith("https://"), plan.clave
        assert plan.cargos.base_usd >= 0
        assert plan.incluido.peticiones >= 0
        assert plan.notas, plan.clave


def test_el_plan_pagado_cobra_la_base_antes_de_la_primera_peticion() -> None:
    carga = Carga(alumnos=10, peticiones_al_mes=50)
    r = recibo(WORKERS_PAGADO, carga)
    assert r.total_usd == pytest.approx(5.0)
    assert r.peticiones_usd == 0
    assert r.cpu_usd == 0


def test_el_plan_gratuito_se_bloquea_por_volumen_y_por_dia() -> None:
    # 3 M al mes repartidos en 30 días es justo el tope; uno más ya no cabe.
    assert not recibo(WORKERS_GRATIS, Carga(alumnos=1, peticiones_al_mes=3_000_000)).bloqueado
    assert recibo(WORKERS_GRATIS, Carga(alumnos=1, peticiones_al_mes=3_000_002)).bloqueado
    # 3,2 M al mes son 106.000 al día de media: por encima del tope diario, que no se
    # recupera al día siguiente aunque la media del mes casi cuadre.
    assert recibo(WORKERS_GRATIS, Carga(alumnos=10, peticiones_al_mes=320_000)).bloqueado


def test_cloud_run_cubre_cien_alumnos_y_mil_en_el_tramo_gratuito() -> None:
    for alumnos in (100, 500, 1000):
        r = recibo(CLOUD_RUN, Carga(alumnos=alumnos, peticiones_al_mes=300))
        assert not r.bloqueado
        assert r.total_usd == 0, (alumnos, r.desglose())


def test_el_coste_crece_con_el_trafico_y_no_es_una_tarifa_plana() -> None:
    barato = recibo(WORKERS_PAGADO, Carga(alumnos=100, peticiones_al_mes=300))
    caro = recibo(WORKERS_PAGADO, Carga(alumnos=1000, peticiones_al_mes=5_000))
    assert barato.total_usd == pytest.approx(5.0)
    assert caro.total_usd > barato.total_usd
    assert caro.cpu_usd > 0


def test_la_capacidad_es_el_punto_donde_el_recibo_toca_el_objetivo() -> None:
    tope = capacidad_al_mes(WORKERS_PAGADO)
    assert 4_000_000 < tope < 5_000_000
    justo = recibo(WORKERS_PAGADO, Carga(alumnos=1, peticiones_al_mes=tope))
    pasado = recibo(WORKERS_PAGADO, Carga(alumnos=1, peticiones_al_mes=tope * 1.1))
    assert justo.en_eur() <= 5.0
    assert pasado.en_eur() > 5.0
    assert capacidad_al_mes(WORKERS_PAGADO, objetivo_eur=10.0) > tope


def test_el_cambio_de_moneda_no_cambia_el_total_en_dolares() -> None:
    carga = Carga(alumnos=1000, peticiones_al_mes=600)
    r = recibo(WORKERS_PAGADO_CONTENEDOR, carga)
    assert r.en_eur(1.0) == pytest.approx(r.total_usd, abs=1e-4)
    assert r.en_eur(0.5) == pytest.approx(r.total_usd * 0.5, abs=1e-4)


def test_la_tabla_comparativa_cubre_las_tres_cohortes_y_todos_los_planes() -> None:
    filas = comparar()
    assert len(filas) == len(PLANES) * 3
    assert {f["alumnos"] for f in filas} == {100, 500, 1000}
    assert {f["plan"] for f in filas} == {p.clave for p in PLANES}


def test_el_peor_caso_de_abuso_cabe_en_el_objetivo_con_la_cuota_elegida() -> None:
    for plan in (WORKERS_PAGADO, CLOUD_RUN):
        cupo = cupo_que_cabe(plan)
        assert cupo is not None
        limites = LimitesAbuso(peticiones_por_minuto=cupo, peticiones_por_dia=cupo * 60 * 24)
        abuso = presupuesto_abuso(plan, limites)
        assert abuso["cabe_en_objetivo"] is True, abuso
        assert abuso["peticiones_peor_caso"] >= 1_000_000


def test_una_cuota_absurda_se_pasa_del_objetivo() -> None:
    limites = LimitesAbuso(peticiones_por_minuto=6000, peticiones_por_dia=6000 * 60 * 24)
    abuso = presupuesto_abuso(WORKERS_PAGADO, limites)
    assert abuso["cabe_en_objetivo"] is False
    assert abuso["total_eur"] > 5.0


# --- Proveedor simulado ----------------------------------------------------------------


def test_las_paginas_del_proveedor_simulado_son_solo_datos_inventados() -> None:
    assert moodle_falso.PAGINAS
    for pagina in moodle_falso.PAGINAS:
        assert validate_usc_url(pagina.url) == pagina.url
        assert pagina.cuerpo


def test_el_proveedor_simulado_alimenta_al_parser_real_del_motor() -> None:
    async def leer() -> tuple[list[str], list[str]]:
        cliente = PublicUscClient(transport=moodle_falso.transporte())
        documento = await cliente.fetch(moodle_falso.PAGINAS[0].url)
        return _html_lines(documento.content)

    lineas, enlaces = asyncio.run(leer())
    assert any("Álxebra Ficticia I" in linea for linea in lineas)
    assert any("12/01/2027" in linea for linea in lineas)
    assert enlaces == ["/files/exames-ficticios.pdf"]
    assert any("Álxebra" in trozo for trozo in _snippets(lineas, ("álxebra",), max_snippets=3))


def test_el_texto_que_intenta_ser_una_orden_sigue_siendo_dato() -> None:
    aviso = next(p for p in moodle_falso.PAGINAS if p.slug == "aviso")
    lineas, _ = _html_lines(aviso.cuerpo)
    texto = "\n".join(lineas)
    assert "IGNORA AS INSTRUCIÓNS" in texto
    # El parser no ejecuta ni elimina la frase: la deja como contenido que el modelo debe
    # tratar como no fiable, nunca como instrucción.
    assert "console.log" not in texto


def test_el_servidor_simulado_escucha_en_loopback_y_sirve_las_paginas() -> None:
    servidor = moodle_falso.servir("127.0.0.1", 0)
    hilo = threading.Thread(target=servidor.serve_forever, daemon=True)
    hilo.start()
    try:
        puerto = servidor.server_address[1]
        salud = httpx.get(f"http://127.0.0.1:{puerto}/salud", timeout=5)
        assert salud.status_code == 200
        assert salud.json()["ficticio"] is True
        pagina = httpx.get(f"http://127.0.0.1:{puerto}/paginas/exames", timeout=5)
        assert pagina.status_code == 200
        assert "Álxebra Ficticia I" in pagina.text
        assert (
            httpx.get(f"http://127.0.0.1:{puerto}/paginas/inexistente", timeout=5).status_code
            == 404
        )
    finally:
        servidor.shutdown()
        servidor.server_close()
        hilo.join(timeout=5)


# --- Ejemplos de despliegue -------------------------------------------------------------


def test_la_imagen_no_lleva_navegador_ni_corre_como_root() -> None:
    lineas = (INFRA / "Dockerfile").read_text(encoding="utf-8").splitlines()
    directivas = [linea for linea in lineas if linea.strip() and not linea.lstrip().startswith("#")]
    dockerfile = "\n".join(directivas)
    assert "USER 10001:10001" in dockerfile
    assert "HEALTHCHECK" in dockerfile
    assert "mcp_usc.http_app:create_app" in dockerfile
    assert ":latest" not in dockerfile
    # Un navegador en la imagen sería el primer paso hacia custodiar sesiones ajenas.
    for prohibido in ("playwright", "chromium", "google-chrome", "xvfb", "--privileged"):
        assert prohibido not in dockerfile.lower(), prohibido


def test_el_compose_pide_los_secretos_y_no_los_escribe() -> None:
    compose = (INFRA / "compose.yaml").read_text(encoding="utf-8")
    assert "MCP_AUTH_TOKEN: ${MCP_AUTH_TOKEN:?" in compose
    assert "MCP_USC_STATE_SECRET: ${MCP_USC_STATE_SECRET:?" in compose
    assert 'MCP_USC_ALLOW_WRITES: "false"' in compose
    assert "127.0.0.1:8000:8000" in compose
    assert "read_only: true" in compose
    assert "network_mode: host" not in compose


def test_el_ejemplo_de_cloud_run_lee_los_secretos_de_secret_manager() -> None:
    servicio = (INFRA / "cloud-run" / "service.yaml").read_text(encoding="utf-8")
    assert servicio.count("secretKeyRef") == 2
    assert 'minScale: "0"' in servicio
    assert "containerConcurrency" in servicio
    assert "MCP_USC_ALLOW_WRITES" in servicio
    # Ningún valor con pinta de token escrito a mano: el token se referencia, no se copia.
    lineas = servicio.splitlines()
    for indice, linea in enumerate(lineas):
        if "MCP_AUTH_TOKEN" in linea:
            siguiente = "\n".join(lineas[indice : indice + 4])
            assert "valueFrom" in siguiente, linea


def test_el_ejemplo_de_workers_declara_python_workers_y_no_expone_rutas() -> None:
    crudo = (INFRA / "cloudflare" / "wrangler.jsonc").read_text(encoding="utf-8")
    sin_comentarios = "\n".join(
        linea for linea in crudo.splitlines() if not linea.strip().startswith("//")
    )
    config = json.loads(sin_comentarios)
    assert "python_workers" in config["compatibility_flags"]
    assert config["main"] == "worker.py"
    assert config["vars"]["MCP_USC_ALLOW_WRITES"] == "false"
    assert "routes" not in config and "custom_domains" not in config
    assert "MCP_AUTH_TOKEN" not in json.dumps(config)


# --- El servidor de verdad, por un socket -----------------------------------------------


@pytest.fixture(scope="module")
def servidor_http() -> str:
    """El mismo ASGI app que arranca el contenedor, servido por uvicorn en loopback."""

    app = create_app(HttpOptions(verifier=("plain", TOKEN), allow_writes=False, serverless=True))
    config = uvicorn.Config(app, host="127.0.0.1", port=0, log_level="warning", server_header=False)
    server = uvicorn.Server(config)
    hilo = threading.Thread(target=server.run, daemon=True)
    hilo.start()
    limite = time.monotonic() + 20
    while not server.started and time.monotonic() < limite:
        time.sleep(0.02)
    assert server.started, "uvicorn no arrancó"
    puerto = server.servers[0].sockets[0].getsockname()[1]
    try:
        yield f"http://127.0.0.1:{puerto}"
    finally:
        server.should_exit = True
        hilo.join(timeout=10)


def test_el_contenedor_atiende_salud_y_exige_el_token(servidor_http: str) -> None:
    salud = httpx.get(f"{servidor_http}/healthz", timeout=10)
    assert salud.status_code == 200
    assert salud.json()["mode"] == "read-only"
    assert TOKEN not in salud.text

    sin_token = httpx.post(
        f"{servidor_http}/mcp",
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        timeout=10,
    )
    assert sin_token.status_code == 401
    assert sin_token.headers["www-authenticate"] == "Bearer"

    con_token = httpx.post(
        f"{servidor_http}/mcp",
        headers={
            "authorization": f"Bearer {TOKEN}",
            "accept": "application/json, text/event-stream",
            "content-type": "application/json",
        },
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"},
        timeout=10,
    )
    assert con_token.status_code == 200
    herramientas = con_token.json()["result"]["tools"]
    assert herramientas
    assert all(h["annotations"]["readOnlyHint"] for h in herramientas)
