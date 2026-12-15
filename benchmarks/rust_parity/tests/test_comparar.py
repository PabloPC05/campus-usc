"""Pruebas del comparador: que detecte lo que dice detectar y que no invente diferencias.

Un arnés de paridad sin pruebas propias es una máquina de decir «igual». Aquí cada
prueba construye un par de observaciones a mano y comprueba el veredicto.
"""

from __future__ import annotations

import json
from pathlib import Path

from arnes import comparar, ejecutar, inventario, proceso, upstream

RUTA_DATOS = Path(__file__).resolve().parent.parent / "datos" / "inventario_python34.json"


def _caso_real(**campos: object) -> ejecutar.Caso:
    base = {
        "id": "prueba/caso",
        "categoria": "errores",
        "tier": 2,
        "llamadas": [{"herramienta": "list_courses", "argumentos": {}}],
        "comparacion": {
            "severidad_por_defecto": "grave",
            "severidad_por_ruta": {r"\$\.llamadas\[0\]\.texto": "informativo"},
            "efectos": "exactos",
        },
    }
    base.update(campos)
    return ejecutar.Caso.desde_dict(base)


def _observacion(clase: str = "resultado", texto: str = "contenido", **extra: object):
    llamada = {"clase": clase, "familia": None, "campo": None, "texto": texto, "vacuo": False}
    llamada.update(extra)
    return ejecutar.Observacion(disponible=True, llamadas=[llamada], efectos=[])


def test_texto_distinto_es_informativo_y_cuenta_como_igual() -> None:
    caso = _caso_real()
    izquierda = _observacion(texto="Error: no hay una sesión del Campus Virtual.")
    derecha = _observacion(texto="Inicia sesión en el Campus antes de continuar.")
    izquierda.llamadas[0]["familia"] = "sesion_requerida"
    derecha.llamadas[0]["familia"] = "sesion_requerida"
    izquierda.llamadas[0]["clase"] = "error_herramienta"
    derecha.llamadas[0]["clase"] = "error_herramienta"

    veredicto = ejecutar.comparar_caso(caso, izquierda, derecha)

    assert veredicto["estado"] == "igual", veredicto
    assert veredicto["diferencias"], "el texto distinto tiene que quedar registrado"
    assert {d["severidad"] for d in veredicto["diferencias"]} == {"informativo"}


def test_familia_distinta_es_grave() -> None:
    caso = _caso_real()
    izquierda = _observacion(clase="error_herramienta", familia="sesion_requerida", texto="igual")
    derecha = _observacion(clase="error_herramienta", familia="validacion", texto="igual")

    veredicto = ejecutar.comparar_caso(caso, izquierda, derecha)

    assert veredicto["estado"] == "con_diferencias"
    assert any(
        d["ruta"].endswith(".familia") and d["severidad"] == "grave"
        for d in veredicto["diferencias"]
    )


def test_resultado_vacio_en_ambos_lados_no_es_igual() -> None:
    caso = _caso_real()
    vacia = ejecutar.Observacion(
        disponible=True,
        llamadas=[{"clase": "resultado", "texto": "", "vacuo": True}],
        efectos=[],
    )

    veredicto = ejecutar.comparar_caso(caso, vacia, vacia)

    assert veredicto["estado"] == "vacio_en_oraculo"
    assert veredicto["diferencias"][0]["severidad"] == "grave"


def test_expectativa_incumplida_se_senala() -> None:
    caso = _caso_real(espera=[{"clase": "resultado"}])
    izquierda = _observacion(clase="error_herramienta", familia="sesion_requerida")

    veredicto = ejecutar.comparar_caso(caso, izquierda, izquierda)

    assert veredicto["estado"] == "expectativa_incumplida"
    assert "clase" in veredicto["diferencias"][0]["detalle"]


def test_sin_piloto_no_se_declara_paridad() -> None:
    caso = _caso_real()

    veredicto = ejecutar.comparar_caso(caso, _observacion(), None)
    assert veredicto["estado"] == "no_medido_sin_piloto"

    veredicto = ejecutar.comparar_caso(
        caso, _observacion(), ejecutar.Observacion(disponible=False, motivo="no hay binario")
    )
    assert veredicto["estado"] == "no_medido_sin_piloto"


def test_efectos_distintos_son_graves() -> None:
    caso = _caso_real()
    izquierda = ejecutar.Observacion(
        disponible=True,
        llamadas=[{"clase": "resultado", "texto": "x", "vacuo": False}],
        efectos=[{"funcion": "core_course_get_contents", "token": "a", "metodo": "POST"}],
    )
    derecha = ejecutar.Observacion(
        disponible=True,
        llamadas=[{"clase": "resultado", "texto": "x", "vacuo": False}],
        efectos=[
            {"funcion": "core_course_get_contents", "token": "a", "metodo": "POST"},
            {"funcion": "core_webservice_get_site_info", "token": "a", "metodo": "POST"},
        ],
    )

    veredicto = ejecutar.comparar_caso(caso, izquierda, derecha)

    assert veredicto["estado"] == "con_diferencias"
    assert any(d["ruta"] == "$.efectos" for d in veredicto["diferencias"])


def test_normalizar_enmascara_lo_volatil_y_conserva_las_fechas() -> None:
    documento = {
        "ruta": "/tmp/paridad-rust-abc/inicio/x",
        "url": "http://127.0.0.1:53121/webservice/rest/server.php",
        "instante": "2026-12-15T15:24:51+00:00",
        "fecha": "2026-09-01",
    }

    suave = comparar.normalizar(documento, raiz_temporal="/tmp/paridad-rust-abc", puerto=53121)
    assert suave["ruta"] == "<caja>/inicio/x"
    assert suave["url"] == "http://127.0.0.1:<puerto>/webservice/rest/server.php"
    assert suave["instante"] == "2026-12-15T15:24:51+00:00"
    assert suave["fecha"] == "2026-09-01"

    fuerte = comparar.normalizar(
        documento, raiz_temporal="/tmp/paridad-rust-abc", puerto=53121, mascara_fechas=True
    )
    assert fuerte["instante"] == "<instante>"
    assert fuerte["fecha"] == "2026-09-01", "una fecha sin hora no es un instante"


def test_diferencias_profundas_dan_la_ruta() -> None:
    diferencias = comparar.diferencias_profundas(
        {"a": [1, 2, {"b": True}]}, {"a": [1, 3, {"b": True}]}
    )

    assert len(diferencias) == 1
    assert diferencias[0]["ruta"] == "$.a[1]"
    assert diferencias[0]["esperado"] == 2


def test_inventario_detecta_herramienta_que_falta() -> None:
    congelado = inventario.cargar(RUTA_DATOS)
    mutado = json.loads(json.dumps(congelado))
    quitada = mutado["herramientas"].pop(0)["name"]
    mutado["cuentas"]["herramientas"] -= 1

    diferencias = inventario.diferencias(congelado, mutado)

    faltantes = [d for d in diferencias if d["tipo"] == "herramienta_faltante"]
    assert [d["nombre"] for d in faltantes] == [quitada]
    assert faltantes[0]["severidad"] == "grave"


def test_inventario_detecta_anotacion_cambiada() -> None:
    congelado = inventario.cargar(RUTA_DATOS)
    mutado = json.loads(json.dumps(congelado))
    herramienta = next(h for h in mutado["herramientas"] if h.get("annotations"))
    herramienta["annotations"]["readOnlyHint"] = not herramienta["annotations"].get("readOnlyHint")

    diferencias = inventario.diferencias(congelado, mutado)

    anotaciones = [d for d in diferencias if d["tipo"] == "anotaciones"]
    assert anotaciones and anotaciones[0]["severidad"] == "grave"
    assert anotaciones[0]["nombre"] == herramienta["name"]


def test_inventario_detecta_descripcion_distinta_pero_no_es_grave() -> None:
    congelado = inventario.cargar(RUTA_DATOS)
    mutado = json.loads(json.dumps(congelado))
    mutado["herramientas"][0]["description"] = "otra redacción"

    diferencias = inventario.diferencias(congelado, mutado)

    descripciones = [d for d in diferencias if d["tipo"] == "descripcion"]
    assert descripciones and descripciones[0]["severidad"] == "aviso"


def test_congelado_cuadra_con_el_repositorio() -> None:
    congelado = inventario.cargar(RUTA_DATOS)
    resumen = inventario.resumen(congelado)

    assert resumen["herramientas"] == 100
    assert resumen["recursos"] == 4
    assert resumen["prompts"] == 4
    assert resumen["bytes_tools_list"] > 0
    assert len(resumen["huella"]) == 64


def test_superficie_deriva_un_caso_por_herramienta() -> None:
    congelado = inventario.cargar(RUTA_DATOS)
    casos = ejecutar.casos_de_superficie(congelado)

    nombres = {h["name"] for h in congelado["herramientas"]}
    tocados = {llamada["herramienta"] for caso in casos for llamada in caso.llamadas}
    assert tocados == nombres, "cada herramienta tiene que aparecer al menos una vez"
    assert len({caso.id for caso in casos}) == len(casos), "ids repetidos"


def test_corpus_cargado_es_coherente() -> None:
    raiz = Path(__file__).resolve().parent.parent
    casos = ejecutar.cargar_casos(raiz)

    assert casos, "el corpus no puede estar vacío"
    assert len({caso.id for caso in casos}) == len(casos)
    for caso in casos:
        if caso.fixture:
            assert (raiz / "fixtures" / caso.fixture).exists(), caso.fixture
        if caso.sonda:
            from arnes import protocolo

            assert caso.sonda in protocolo.SONDAS, caso.sonda


def test_piloto_en_python_se_rechaza(tmp_path: Path) -> None:
    falso = tmp_path / "pilot-core"
    falso.write_text("#!/usr/bin/env python3\nprint('{}')\n", encoding="utf-8")

    from arnes import piloto as piloto_mod

    problema = piloto_mod._comprobar_ejecutable(falso)  # noqa: SLF001 - es la regla a probar
    assert problema is not None
    assert "no es un ejecutable nativo" in problema


def test_servidor_sintetico_responde_y_registra() -> None:
    fixture = upstream.Fixture.cargar(
        Path(__file__).resolve().parent.parent / "fixtures" / "sesion_ada.json"
    )
    import httpx

    with upstream.ServidorSintetico(fixture) as sintetico:
        buena = httpx.post(
            f"{sintetico.base}/webservice/rest/server.php",
            data={
                "wstoken": "fixture-token-ada-0001",
                "wsfunction": "core_webservice_get_site_info",
                "moodlewsrestformat": "json",
            },
            timeout=20,
        )
        mala = httpx.post(
            f"{sintetico.base}/webservice/rest/server.php",
            data={
                "wstoken": "otro",
                "wsfunction": "core_webservice_get_site_info",
                "moodlewsrestformat": "json",
            },
            timeout=20,
        )
        registro = sintetico.peticiones

    assert buena.json()["userid"] == 101
    assert mala.json()["errorcode"] == "invalidtoken"
    assert [p["funcion"] for p in registro] == [
        "core_webservice_get_site_info",
        "core_webservice_get_site_info",
    ]
    assert all(p["token"] and len(p["token"]) == 12 for p in registro), "el token va como huella"


def test_entorno_limpio_no_hereda_sesion_ni_llavin(monkeypatch) -> None:  # noqa: ANN001
    monkeypatch.setenv("USC_MOODLE_TOKEN", "token-real-jamas")
    monkeypatch.setenv("USC_MOODLE_SESSION", "cookie-real-jamas")
    caja = proceso.caja_temporal()
    try:
        entorno = proceso.entorno_limpio(caja)
        assert "USC_MOODLE_TOKEN" not in entorno
        assert "USC_MOODLE_SESSION" not in entorno
        assert entorno["PYTHON_KEYRING_BACKEND"] == "keyring.backends.null.Keyring"
        assert entorno["USC_CREDENTIALS_FILE"] == str(caja.credenciales)
        assert caja.credenciales.read_text(encoding="utf-8") == "{}"
    finally:
        caja.limpiar()
