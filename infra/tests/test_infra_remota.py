"""Pruebas de la parte de infraestructura y coste del gateway remoto único (PR #35).

Lo que se comprueba aquí no es «el código compila», sino las cuatro cosas que un despliegue
remoto puede romper en silencio:

1. que el modelo de coste no invente tarifas **ni tablas**: cada tabla de `INFRA_REMOTO.md` se
   imprime desde `infra/costes/modelo.py` y se compara aquí con el documento (arreglo de D-01,
   cuyo defecto era exactamente ese: dos celdas escritas a mano que no salían del modelo);
2. que el contenedor encendido todo el mes lleve su CPU en el recibo (arreglo de D-02, cuyo
   defecto era una cifra de 6,71 USD sin función que la respaldase y sin la CPU);
3. que lo que se sirve sea **el** gateway del PR #35 y no un segundo servidor: se arranca el
   app ASGI en proceso (sin sockets) y se comprueba `/healthz`, el 401 de `/mcp` sin token y
   que el modo motor se rechaza;
4. que los ejemplos de contenedor, Cloud Run y Workers mantengan las propiedades que los hacen
   aceptables —sin navegador, sin secretos, solo lectura, loopback— y que declaren lo que **no**
   está validado, en vez de afirmar una compatibilidad que nadie ha medido.
"""

from __future__ import annotations

import asyncio
import json
from pathlib import Path

import httpx
import pytest
from campus_usc_remote.app import create_app
from campus_usc_remote.config import ConfigError, RemoteConfig, reject_engine_environment
from campus_usc_remote.state import SqliteStateStore, open_state

from infra.costes.modelo import (
    CAMBIO_USD_EUR,
    CLOUD_RUN,
    CUOTAS_DE_ABUSO,
    HORAS_MES,
    PLANES,
    WORKERS_GRATIS,
    WORKERS_PAGADO,
    Carga,
    capacidad_al_mes,
    comparar,
    coste_arranque_frio,
    cupo_que_cabe,
    horas_incluidas,
    limites_de_cuota,
    presupuesto_abuso,
    recibo,
    recibo_contenedor_247,
    tablas,
    veredictos,
)

# Este fichero vive en `infra/tests/`, así que la raíz del repositorio está dos niveles
# arriba. Antes estaba en `tests/` y esa era la razón de que un `parents[1]` bastara.
RAIZ = Path(__file__).resolve().parents[2]
INFRA = RAIZ / "infra"
DOCUMENTO = RAIZ / "INFRA_REMOTO.md"

#: El entorno mínimo con el que el gateway arranca en local: un origen de loopback, identidades
#: ficticias y cero escrituras. Coincide con lo que documenta `infra/compose.yaml`.
ENTORNO_LOCAL = {
    "REMOTE_ISSUER_URL": "http://127.0.0.1:8000",
    "REMOTE_RESOURCE_URL": "http://127.0.0.1:8000/mcp",
    "REMOTE_ALLOW_SIMULATED_IDENTITIES": "true",
    "REMOTE_WRITES_ENABLED": "false",
    "REMOTE_STATE_URL": "memory://",
}


# --- Modelo de coste: precios con fuente -------------------------------------------------


def test_cada_plan_declara_su_fuente_y_la_fecha_de_consulta() -> None:
    from infra.costes.modelo import CONSULTADO

    assert CONSULTADO
    for plan in PLANES:
        assert plan.fuente.startswith("https://"), plan.clave
        # Precio, URL de la fuente y fecha de consulta, por plan: sin las tres, no es un dato.
        assert plan.consultado == CONSULTADO, plan.clave
        assert plan.cargos.base_usd >= 0
        assert plan.incluido.peticiones >= 0
        assert plan.notas, plan.clave


def test_el_plan_pagado_cobra_la_base_antes_de_la_primera_peticion() -> None:
    r = recibo(WORKERS_PAGADO, Carga(alumnos=10, peticiones_al_mes=50))
    assert r.total_usd == pytest.approx(5.0)
    assert r.peticiones_usd == 0
    assert r.cpu_usd == 0


def test_el_plan_gratuito_se_bloquea_por_volumen_y_por_dia() -> None:
    # 3 M al mes repartidos en 30 días es justo el tope; uno más ya no cabe.
    assert not recibo(WORKERS_GRATIS, Carga(alumnos=1, peticiones_al_mes=3_000_000)).bloqueado
    assert recibo(WORKERS_GRATIS, Carga(alumnos=1, peticiones_al_mes=3_000_002)).bloqueado
    # 3,2 M al mes son 106.000 al día de media: por encima del tope diario, que no se recupera
    # al día siguiente aunque la media del mes casi cuadre.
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


def test_la_tabla_comparativa_cubre_las_tres_cohortes_y_todos_los_planes() -> None:
    filas = comparar()
    assert len(filas) == len(PLANES) * 3
    assert {f["alumnos"] for f in filas} == {100, 500, 1000}
    assert {f["plan"] for f in filas} == {p.clave for p in PLANES}


# --- D-01: la tabla de abuso sale del modelo -------------------------------------------


def test_d01_las_peticiones_del_peor_caso_salen_del_modelo() -> None:
    """2.592.000 a 60/min sin tope diario y 259.200.000 a 6.000/min. No 25.920.000."""

    sesenta = presupuesto_abuso(WORKERS_PAGADO, limites_de_cuota(60))
    seis_mil = presupuesto_abuso(WORKERS_PAGADO, limites_de_cuota(6_000))
    assert sesenta["peticiones_peor_caso"] == 60 * 60 * 24 * 30 == 2_592_000
    assert seis_mil["peticiones_peor_caso"] == 6_000 * 60 * 24 * 30 == 259_200_000
    # El número que traía el documento era diez veces menor: el error de D-01.
    assert seis_mil["peticiones_peor_caso"] != 25_920_000


def test_d01_cloud_run_con_sesenta_por_minuto_cuesta_lo_que_dice_el_modelo() -> None:
    """0,2368 USD ≈ 0,218 EUR, no los 4,29 EUR de la fila. Aquel 4,29 era de 120/min."""

    sesenta = presupuesto_abuso(CLOUD_RUN, limites_de_cuota(60))
    assert sesenta["total_usd"] == pytest.approx(0.2368, abs=1e-6)
    assert sesenta["total_eur"] == pytest.approx(0.218, abs=5e-4)
    ciento_veinte = presupuesto_abuso(CLOUD_RUN, limites_de_cuota(120))
    assert ciento_veinte["total_eur"] == pytest.approx(4.29, abs=5e-3)


def test_d01_la_tabla_de_abuso_del_documento_es_la_del_modelo() -> None:
    tabla = tablas()["abuso"]
    assert tabla in DOCUMENTO.read_text(encoding="utf-8")
    for _, _, etiqueta in CUOTAS_DE_ABUSO:
        assert etiqueta in tabla


def test_d01_todas_las_tablas_del_documento_se_imprimen_desde_el_modelo() -> None:
    """Si alguien edita una tabla a mano, esto falla: es el arreglo de D-01."""

    texto = DOCUMENTO.read_text(encoding="utf-8")
    for nombre, tabla in tablas().items():
        assert tabla in texto, f"la tabla «{nombre}» del documento no sale del modelo"


# --- D-02: el contenedor 24/7, con CPU --------------------------------------------------


def test_d02_el_contenedor_encendido_incluye_la_cpu_y_no_cabe_en_el_objetivo() -> None:
    con_cpu = recibo_contenedor_247()
    sin_cpu = recibo_contenedor_247(incluir_cpu=False)
    # Lo que decía el documento (6,71 USD) era el recibo sin la CPU: mismo modelo, una línea
    # menos. Con la CPU, el peor caso son 9,57 USD.
    assert sin_cpu.total_usd == pytest.approx(6.735, abs=1e-3)
    assert sin_cpu.total_usd == pytest.approx(6.71, abs=0.05)
    assert con_cpu.cpu_usd > 0
    assert con_cpu.total_usd == pytest.approx(9.570, abs=1e-3)
    assert con_cpu.total_usd > sin_cpu.total_usd
    # Y por tanto no cabe: 9,57 USD ≈ 8,80 EUR frente al objetivo de 5 EUR.
    assert con_cpu.total_usd * CAMBIO_USD_EUR == pytest.approx(8.804, abs=1e-3)
    assert con_cpu.total_usd > 5.0
    assert not con_cpu.cabe_en(5.0)


def test_d02_los_tramos_incluidos_dan_cien_horas_y_por_eso_el_mes_paga_seiscientas_treinta() -> (
    None
):
    incluido = horas_incluidas()
    assert incluido["memoria"] == pytest.approx(100.0)
    assert incluido["disco"] == pytest.approx(100.0)
    assert incluido["cpu"] == pytest.approx(100.0)
    # 730 h de mes menos 100 h incluidas: 630 h de memoria, disco y CPU facturadas.
    assert HORAS_MES - incluido["cpu"] == pytest.approx(630.0)
    memoria = recibo_contenedor_247().memoria_usd
    assert memoria == pytest.approx(630 * 3_600 * 0.25 * 0.0000025, rel=1e-6)


def test_d02_el_veredicto_dice_que_el_contenedor_247_no_es_la_opcion_recomendada() -> None:
    filas = {str(f["opcion"]): f for f in veredictos()}
    encendido = filas["Workers Paid + contenedor 24/7 (con CPU)"]
    dormido = filas["Workers Paid + contenedor dormido"]
    assert encendido["cabe"] is False
    assert dormido["cabe"] is True
    assert float(str(encendido["eur"])) > 5.0 > float(str(dormido["eur"]))
    assert "no cabe" in str(encendido["nota"])


def test_el_objetivo_lo_decide_el_cambio_de_moneda_y_esta_declarado() -> None:
    """La base de Workers Paid son 5 USD: con un cambio de 1,00 está justo y por encima no cabe."""

    assert pytest.approx(0.92) == CAMBIO_USD_EUR
    base = recibo(WORKERS_PAGADO, Carga(alumnos=1, peticiones_al_mes=300)).total_usd
    assert base == pytest.approx(5.0)
    assert base * 0.92 <= 5.0
    assert base * 1.02 > 5.0


# --- Arranque en frío y cuota recomendada -----------------------------------------------


def test_el_arranque_en_frio_cuesta_dinero_pero_cabe_en_el_tramo_gratuito() -> None:
    datos = coste_arranque_frio()
    assert datos["por_arranque_usd"] == pytest.approx(3.8e-5, rel=0.05)
    assert datos["arranques_incluidos"] == 120_000
    assert datos["arranques_al_mes"] == 30_000
    assert datos["coste_mes_usd"] == 0
    assert datos["cpu_ms_al_mes"] < datos["cpu_ms_incluidos"]


def test_la_cuota_recomendada_es_la_que_cabe_y_la_absurda_no() -> None:
    for plan in (WORKERS_PAGADO, CLOUD_RUN):
        cupo = cupo_que_cabe(plan)
        assert cupo is not None
        abuso = presupuesto_abuso(plan, limites_de_cuota(cupo))
        assert abuso["cabe_en_objetivo"] is True, abuso
        assert abuso["peticiones_peor_caso"] >= 1_000_000
    # 60/min con tope diario de 2.000 es la recomendación del documento, y cabe en los dos.
    for plan in (WORKERS_PAGADO, CLOUD_RUN):
        assert presupuesto_abuso(plan, limites_de_cuota(60, 2_000))["cabe_en_objetivo"] is True


# --- El gateway: el único servidor, en proceso ------------------------------------------


def _app_local(**overrides: object):
    entorno = dict(ENTORNO_LOCAL)
    entorno.update({k: str(v) for k, v in overrides.items()})
    config = RemoteConfig.from_environment(entorno).validated()
    return create_app(config=config, check_environment=False)


def _respuestas(app, peticiones: list[tuple[str, str]]) -> list[httpx.Response]:
    async def correr() -> list[httpx.Response]:
        transporte = httpx.ASGITransport(app=app)
        async with httpx.AsyncClient(
            transport=transporte, base_url="http://127.0.0.1:8000", follow_redirects=False
        ) as cliente:
            return [await cliente.request(metodo, ruta) for metodo, ruta in peticiones]

    return asyncio.run(correr())


def test_healthz_no_dice_ni_version_ni_modo() -> None:
    (salud,) = _respuestas(_app_local(), [("GET", "/healthz")])
    assert salud.status_code == 200
    cuerpo = salud.json()
    assert set(cuerpo) == {"status", "surface", "writes", "state"}
    assert "version" not in salud.text.lower()
    assert "mode" not in salud.text.lower()
    assert "token" not in salud.text.lower()


def test_la_raiz_no_publica_version_ni_modo_y_no_sirve_mcp_anonimo() -> None:
    raiz, sin_token, con_cabecera = _respuestas(
        _app_local(),
        [
            ("GET", "/"),
            ("POST", "/mcp"),
            ("POST", "/mcp"),
        ],
    )
    assert raiz.status_code == 404
    assert "version" not in raiz.text.lower() and "mode" not in raiz.text.lower()
    assert sin_token.status_code == 401
    assert sin_token.headers["www-authenticate"].startswith("Bearer")
    assert con_cabecera.status_code == 401


def test_el_modo_motor_se_rechaza_antes_de_arrancar() -> None:
    """D-03: la garantía ya no es una frase del documento, es una comprobación de arranque."""

    for variable in ("USC_MOODLE_SESSION", "USC_CREDENTIALS_FILE", "MCP_USC_STATE_SECRET"):
        with pytest.raises(ConfigError) as error:
            reject_engine_environment({variable: "ficticio"})
        assert "no arranca" in str(error.value)
    with pytest.raises(ConfigError):
        reject_engine_environment({"REMOTE_ALLOW_ENGINE": "1"})


def test_el_gateway_no_arranca_sin_asercion_de_identidad_real() -> None:
    """Lo que el manifiesto de Cloud Run declara: sin identidades ficticias, se niega."""

    config = RemoteConfig.from_environment(
        {**ENTORNO_LOCAL, "REMOTE_ALLOW_SIMULATED_IDENTITIES": "false"}
    ).validated()
    with pytest.raises(ConfigError):
        create_app(config=config, check_environment=False)


def test_el_modulo_no_sirve_nada_y_lo_dice() -> None:
    """`python -m campus_usc_remote` es una autocomprobación: no hay `--serve` (y se verifica)."""

    from campus_usc_remote.__main__ import main

    assert main(["--serve"]) == 2
    assert main(["--desplegar"]) == 2


def test_el_estado_sqlite_es_de_un_nodo_y_sobrevive_al_proceso(tmp_path: Path) -> None:
    ruta = tmp_path / "estado.sqlite3"
    almacen = open_state(f"sqlite:///{ruta}")
    assert isinstance(almacen, SqliteStateStore)
    with almacen.transaction() as transaccion:
        transaccion.put("prueba", "clave", {"valor": 1})
    # Otra instancia sobre el mismo fichero ve el dato: es persistencia de *un* nodo, no
    # coordinación. Dos máquinas no comparten este fichero, y eso limita a maxScale 1.
    otro = SqliteStateStore(ruta)
    with otro.transaction() as transaccion:
        assert transaccion.get("prueba", "clave") == {"valor": 1}
    assert "sqlite" in almacen.describe()["backend"]


def test_no_queda_un_segundo_servidor_que_finja_ser_moodle() -> None:
    """El PR #27 traía `infra/simulador/moodle_falso.py`; el #35 sirve datos en proceso."""

    assert not (INFRA / "simulador").exists()
    # Se revisa el código de infraestructura, no estas pruebas: si no, el propio guardián se
    # encuentra a sí mismo (esta prueba nombra justo los términos que prohíbe) y la suite se
    # rompe por haberse mudado de directorio, que no es un defecto del producto.
    for fichero in INFRA.rglob("*.py"):
        if "tests" in fichero.parts:
            continue
        texto = fichero.read_text(encoding="utf-8")
        for prohibido in ("HTTPServer", "serve_forever", "http.server", "mock de Moodle"):
            assert prohibido not in texto, f"{fichero}: {prohibido}"


def test_el_compose_es_un_solo_servicio_y_solo_escucha_en_loopback() -> None:
    compose = (INFRA / "compose.yaml").read_text(encoding="utf-8")
    # Un solo servicio: el gateway, con el proveedor de datos en proceso.
    assert compose.count("\n  gateway:") == 1
    assert "simulador" not in compose
    assert '"127.0.0.1:8000:8000"' in compose
    assert "0.0.0.0:8000" not in compose
    assert "network_mode" not in compose
    assert 'REMOTE_WRITES_ENABLED: "false"' in compose
    assert "read_only: true" in compose
    # Sin secretos: el escenario local es de solo lectura y no pide ninguno.
    for prohibido in ("MCP_AUTH_TOKEN", "SECRET:", "PASSWORD:", "TICKET_SECRET:"):
        assert prohibido not in compose, prohibido


def test_la_imagen_no_lleva_navegador_ni_corre_como_root() -> None:
    lineas = (INFRA / "Dockerfile").read_text(encoding="utf-8").splitlines()
    directivas = [linea for linea in lineas if linea.strip() and not linea.lstrip().startswith("#")]
    dockerfile = "\n".join(directivas)
    assert "USER 10001:10001" in dockerfile
    assert "HEALTHCHECK" in dockerfile
    assert "/healthz" in dockerfile
    assert "campus_usc_remote.app:create_app" in dockerfile
    assert ":latest" not in dockerfile
    # El servidor del PR #27 no entra en la imagen: este diseño sirve otro gateway.
    assert "mcp_usc" not in dockerfile
    # Sin HOST explícito no escucha en una interfaz de red; el compose lo sube a la del contenedor.
    assert "HOST=127.0.0.1" in dockerfile
    for prohibido in ("playwright", "chromium", "google-chrome", "xvfb", "--privileged"):
        assert prohibido not in dockerfile.lower(), prohibido


def test_el_ejemplo_de_cloud_run_restringe_ingress_y_no_lleva_secretos() -> None:
    servicio = (INFRA / "cloud-run" / "service.yaml").read_text(encoding="utf-8")
    assert "run.googleapis.com/ingress: internal" in servicio
    assert 'minScale: "0"' in servicio
    # Un nodo: dos réplicas serían dos verdades sobre grants y aprobaciones.
    assert 'maxScale: "1"' in servicio
    assert "containerConcurrency" in servicio
    assert "REMOTE_WRITES_ENABLED" in servicio
    assert '"false"' in servicio
    # Ningún secreto en el manifiesto, ni siquiera referenciado: cómo se sirven está pendiente.
    assert "secretKeyRef" not in servicio
    assert "MCP_AUTH_TOKEN" not in servicio
    # Sin host real: `.invalid` es un marcador reservado (RFC 2606).
    assert ".invalid" in servicio
    for real in ("usc.es", "campus.usc", "cloud.run/", "https://mcp."):
        assert real not in servicio, real


def test_el_ejemplo_de_workers_esta_etiquetado_y_no_afirma_compatibilidad() -> None:
    worker = (INFRA / "cloudflare" / "worker.py").read_text(encoding="utf-8")
    assert "NO VALIDADA" in worker or "no validada" in worker
    assert "no demuestra" in worker.lower() or "no afirma" in worker.lower()
    # No construye nada al importarse: un `Default = ...` daría a entender que está montado.
    assert "Default = asgi" not in worker
    crudo = (INFRA / "cloudflare" / "wrangler.jsonc").read_text(encoding="utf-8")
    sin_comentarios = "\n".join(
        linea for linea in crudo.splitlines() if not linea.strip().startswith("//")
    )
    config = json.loads(sin_comentarios)
    assert "python_workers" in config["compatibility_flags"]
    assert config["main"] == "worker.py"
    assert config["vars"]["REMOTE_WRITES_ENABLED"] == "false"
    assert "routes" not in config and "custom_domains" not in config
    assert ".invalid" in config["vars"]["REMOTE_ISSUER_URL"]
    assert "SECRET" not in json.dumps(config).upper()


def test_la_sonda_de_pyodide_conserva_lo_que_midio_y_dice_lo_que_no() -> None:
    datos = json.loads((INFRA / "sondas" / "pyodide-314.json").read_text(encoding="utf-8"))
    assert datos["runtime"]["asgi"]["health"] == 200
    assert datos["runtime"]["egress"]["ok"] is False
    # Lo que midió es el servidor del PR #27, no el gateway actual ni el runtime de Cloudflare.
    alcance = datos["alcance"]
    assert "mcp_usc.http_app" in alcance["que_se_medio"]
    assert any("campus_usc_remote" in item for item in alcance["que_no_demuestra"])
    assert any("Cloudflare" in item for item in alcance["que_no_demuestra"])
    assert "no" in alcance["re_ejecutada"]


# --- El documento: lo que puede y lo que no puede afirmar -------------------------------


def test_el_documento_se_apoya_en_el_rechazo_del_modo_motor_y_no_en_un_fichero_borrado() -> None:
    texto = DOCUMENTO.read_text(encoding="utf-8")
    # D-03: la afirmación «no se recibe la sesión» tiene que apoyarse en algo que exista.
    assert "reject_engine_environment" in texto
    assert "mcp_usc.http_app" not in texto
    assert "acepta la sesión" not in texto


def test_el_documento_no_afirma_una_compatibilidad_que_nadie_ha_medido() -> None:
    texto = DOCUMENTO.read_text(encoding="utf-8")
    for prohibido in (
        "funciona en Workers",
        "compatible con Workers",
        "validado en Workers",
        "probado en Workers",
    ):
        assert prohibido not in texto, prohibido
    assert "no validada" in texto.lower() or "sin validar" in texto.lower()


def test_el_documento_declara_lo_que_falta_de_verdad() -> None:
    texto = DOCUMENTO.read_text(encoding="utf-8")
    # Las cuatro cosas que el encargo pide documentar explícitamente.
    assert "ingress" in texto
    assert "cuota" in texto and "no implementad" in texto
    assert "un nodo" in texto
    assert "arranque en frío" in texto
    assert "protección" in texto or "WAF" in texto


def test_el_documento_dice_qué_herramientas_no_había() -> None:
    texto = DOCUMENTO.read_text(encoding="utf-8")
    assert "docker" in texto.lower()
    assert "wrangler" in texto.lower()
