"""Pruebas de la auditoría: que mida lo que dice y que no se apruebe a sí misma.

Ninguna de estas pruebas habla con la USC ni abre red fuera de 127.0.0.1. Las que necesitan
el binario se saltan si no está compilado, y lo dicen: un `skip` no es un aprobado.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest
from auditoria import adaptador, campus, declaradas, diferencial, fixtures, superficie

RAIZ_REPO = Path(__file__).resolve().parents[3]
BINARIO = RAIZ_REPO / "rust" / "target" / "release" / "campus-mcp-rs"


# --- adaptador -------------------------------------------------------------------


def test_rechaza_un_guion_de_python(tmp_path: Path) -> None:
    falso = tmp_path / "pilot-core"
    falso.write_text("#!/usr/bin/env python3\nprint('paridad falsa')\n", encoding="utf-8")
    falso.chmod(0o755)
    assert adaptador.es_ejecutable_nativo(falso) is False


def test_acepta_una_cabecera_de_ejecutable(tmp_path: Path) -> None:
    for magico in (b"\xcf\xfa\xed\xfe", b"\x7fELF", b"MZ"):
        falso = tmp_path / f"bin-{magico.hex()}"
        falso.write_bytes(magico + b"\x00" * 16)
        assert adaptador.es_ejecutable_nativo(falso) is True


def test_la_ruta_relativa_se_resuelve(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    """Regresión: el arnés documenta una ruta relativa y su `abrir()` cambia de directorio.

    Con la ruta sin resolver, `subprocess` busca el binario en el directorio del binario y no
    lo encuentra (`FileNotFoundError`). Aquí se exige que el adaptador la resuelva.
    """

    falso = tmp_path / "bin" / "campus-mcp-rs"
    falso.parent.mkdir()
    falso.write_bytes(b"\x7fELF" + b"\x00" * 16)
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("PARIDAD_RUST_PILOTO", "bin/campus-mcp-rs")
    descubierto = adaptador.Binario.descubrir(tmp_path)
    assert descubierto.disponible, descubierto.motivo
    assert descubierto.ruta is not None and descubierto.ruta.is_absolute()


def test_el_comando_no_lleva_banderas(tmp_path: Path) -> None:
    """El piloto arranca el servidor sin argumentos; inventar banderas fue el fallo original.

    La ruta se construye con `tmp_path` y no con `/bin/true`: en Windows, `Path("/bin/true")`
    es `\bin\true`, y una prueba que fija una ruta POSIX falla allí por el separador.
    """

    ruta = tmp_path / "campus-mcp-rs"
    ruta.write_bytes(b"\x7fELF" + b"\x00" * 16)
    binario = adaptador.Binario(ruta)
    assert binario.comando() == [str(ruta)]


def test_sin_binario_no_hay_medida(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("PARIDAD_RUST_PILOTO", str(tmp_path / "no-existe"))
    binario = adaptador.Binario.descubrir(tmp_path)
    assert binario.disponible is False
    assert "no existe" in binario.motivo or "no es un fichero" in binario.motivo


# --- campus sintético ------------------------------------------------------------


def test_el_campus_contesta_por_clasificacion() -> None:
    with campus.CampusSintetico(RAIZ_REPO / "rust" / "fixtures" / "synthetic") as sintetico:

        def pedir(clasificacion: str) -> list[str]:
            import urllib.parse
            import urllib.request

            datos = urllib.parse.urlencode(
                {
                    "wstoken": "fixture-token-piloto-0001",
                    "wsfunction": "core_course_get_enrolled_courses_by_timeline_classification",
                    "moodlewsrestformat": "json",
                    "classification": clasificacion,
                }
            ).encode()
            with urllib.request.urlopen(  # noqa: S310 - 127.0.0.1 del propio fixture
                f"{sintetico.base}/webservice/rest/server.php", data=datos
            ) as respuesta:
                cuerpo = json.loads(respuesta.read())
            return [str(curso["id"]) for curso in cuerpo["courses"]]

        assert pedir("inprogress") != pedir("hidden")
        assert pedir("inprogress") != pedir("all")


def test_el_campus_rechaza_un_token_desconocido() -> None:
    with campus.CampusSintetico(RAIZ_REPO / "rust" / "fixtures" / "synthetic") as sintetico:
        import urllib.parse
        import urllib.request

        datos = urllib.parse.urlencode(
            {"wstoken": "de-mentira", "wsfunction": "core_webservice_get_site_info"}
        ).encode()
        with urllib.request.urlopen(  # noqa: S310
            f"{sintetico.base}/webservice/rest/server.php", data=datos
        ) as respuesta:
            cuerpo = json.loads(respuesta.read())
        assert cuerpo["errorcode"] == "invalidtoken"


def test_el_campus_pagina_con_aftereventid() -> None:
    with campus.CampusSintetico(RAIZ_REPO / "rust" / "fixtures" / "synthetic") as sintetico:
        import urllib.parse
        import urllib.request

        def pagina(despues: int, limite: int = 1) -> list[int]:
            datos = urllib.parse.urlencode(
                {
                    "wstoken": "fixture-token-piloto-0001",
                    "wsfunction": "core_calendar_get_action_events_by_timesort",
                    "timesortfrom": 0,
                    "timesortto": 2**40,
                    "aftereventid": despues,
                    "limitnum": limite,
                }
            ).encode()
            with urllib.request.urlopen(  # noqa: S310
                f"{sintetico.base}/webservice/rest/server.php", data=datos
            ) as respuesta:
                cuerpo = json.loads(respuesta.read())
            return [int(evento["id"]) for evento in cuerpo["events"]]

        primera = pagina(0)
        assert len(primera) == 1
        segunda = pagina(primera[0])
        assert segunda and segunda != primera


# --- contenido frente a empaquetado -----------------------------------------------


def test_el_contenido_iguala_array_y_bloques() -> None:
    en_bloques = {
        "content": [
            {"type": "text", "text": json.dumps({"id": 1})},
            {"type": "text", "text": json.dumps({"id": 2})},
        ]
    }
    en_array = {"content": [{"type": "text", "text": json.dumps([{"id": 1}, {"id": 2}])}]}
    assert diferencial._contenido(en_bloques) == diferencial._contenido(en_array)  # noqa: SLF001


def test_el_contenido_detecta_un_dato_distinto() -> None:
    izquierda = {"content": [{"type": "text", "text": json.dumps([{"id": 1}])}]}
    derecha = {"content": [{"type": "text", "text": json.dumps([{"id": 2}])}]}
    assert diferencial._contenido(izquierda) != diferencial._contenido(derecha)  # noqa: SLF001


# --- clasificación de severidad ---------------------------------------------------


def _observacion(contenido: list[object], bloques: int = 1, texto: str = "x") -> object:
    return diferencial.ejecutar.Observacion(
        disponible=True,
        llamadas=[
            {"clase": "resultado", "contenido": contenido, "bloques": bloques, "texto": texto}
        ],
        efectos=[{"funcion": "core_webservice_get_site_info", "token": "abc"}],
    )


def _caso(nombre: str) -> object:
    return diferencial.ejecutar.Caso(
        id=f"c/{nombre}",
        categoria="resultados",
        llamadas=[{"herramienta": nombre, "argumentos": {}}],
    )


def test_el_texto_distinto_con_el_mismo_contenido_es_aviso() -> None:
    caso = _caso("list_courses")
    oraculo = _observacion([{"id": 1}], bloques=2)
    piloto = _observacion([{"id": 1}], bloques=1)
    veredicto = {
        "caso": "c/list_courses",
        "categoria": "resultados",
        "diferencias": [
            {"ruta": "$.llamadas[0].texto", "tipo": "valor", "esperado": "a", "obtenido": "b"}
        ],
    }
    diferencial._refinar(  # noqa: SLF001
        veredicto, caso, oraculo, piloto, con_esquema_de_salida={"list_courses"}
    )
    assert veredicto["diferencias"][0]["severidad"] == "aviso"
    assert veredicto["estado"] == "igual_con_avisos"


def test_el_contenido_distinto_sigue_siendo_grave() -> None:
    caso = _caso("list_courses")
    oraculo = _observacion([{"id": 1}])
    piloto = _observacion([{"id": 2}])
    veredicto = {
        "caso": "c/list_courses",
        "categoria": "resultados",
        "diferencias": [
            {"ruta": "$.llamadas[0].texto", "tipo": "valor", "esperado": "a", "obtenido": "b"}
        ],
    }
    diferencial._refinar(  # noqa: SLF001
        veredicto, caso, oraculo, piloto, con_esquema_de_salida={"list_courses"}
    )
    assert veredicto["diferencias"][0]["severidad"] == "grave"
    assert veredicto["estado"] == "con_diferencias"


@pytest.mark.parametrize(
    ("herramienta", "con_esquema", "esperado"),
    [
        ("list_courses", {"list_courses"}, "grave"),
        ("get_my_grades", {"list_courses"}, "grave"),
    ],
)
def test_structured_content_es_grave(herramienta, con_esquema, esperado) -> None:
    """Falta `structuredContent`: grave siempre, y el motivo cambia según el contrato."""

    caso = _caso(herramienta)
    oraculo = _observacion([{"id": 1}])
    piloto = _observacion([{"id": 1}])
    veredicto = {
        "caso": f"c/{herramienta}",
        "categoria": "resultados",
        "diferencias": [
            {
                "ruta": "$.llamadas[0].estructurado",
                "tipo": "tipo",
                "esperado": "dict",
                "obtenido": "NoneType",
            }
        ],
    }
    diferencial._refinar(  # noqa: SLF001
        veredicto, caso, oraculo, piloto, con_esquema_de_salida=con_esquema
    )
    diferencia = veredicto["diferencias"][0]
    assert diferencia["severidad"] == esperado
    if herramienta in con_esquema:
        assert "outputSchema" in diferencia.get("motivo", "")


def test_las_declaradas_cubren_la_validacion_de_simulate_grade() -> None:
    encontrada = declaradas.buscar("simulate_grade", "$.llamadas[0].familia")
    assert encontrada is not None
    assert "PARITY-LEDGER" in encontrada["fuente"]
    assert declaradas.buscar("list_courses", "$.llamadas[0].familia") is None


# --- superficie -------------------------------------------------------------------


def _entrada(nombre: str, esquema: dict | None = None) -> dict:
    return {
        "name": nombre,
        "description": f"descripción de {nombre}",
        "inputSchema": esquema or {"type": "object", "properties": {}},
        "annotations": {"readOnlyHint": True},
    }


def test_la_cobertura_cuenta_lo_publicado_y_no_lo_que_falta() -> None:
    esperado = {
        "herramientas": [_entrada(f"t{i}") for i in range(100)],
        "recursos": [{"uri": f"usc://r{i}", "name": str(i)} for i in range(4)],
        "prompts": [{"name": f"p{i}"} for i in range(4)],
        "bytes_tools_list": 60926,
    }
    actual = {
        "herramientas": [_entrada(f"t{i}") for i in range(4)],
        "recursos": [],
        "prompts": [],
        "bytes_tools_list": 1000,
    }
    resultado = superficie.comparar_superficie(esperado, actual, [f"t{i}" for i in range(4)])
    assert resultado["herramientas_del_oraculo"] == 100
    assert resultado["herramientas_publicadas"] == 4
    assert resultado["cobertura"] == pytest.approx(0.04)
    assert len(resultado["fuera_de_alcance"]) == 96
    assert resultado["deriva_grave"] == 0
    assert len(resultado["recursos_faltantes"]) == 4
    assert len(resultado["prompts_faltantes"]) == 4


def test_un_esquema_distinto_en_lo_publicado_es_deriva_grave() -> None:
    esperado = {"herramientas": [_entrada("t", {"type": "object", "properties": {"a": {}}})]}
    actual = {"herramientas": [_entrada("t", {"type": "object", "properties": {}})]}
    resultado = superficie.comparar_superficie(esperado, actual, ["t"])
    assert resultado["deriva_grave"] == 1
    assert resultado["deriva_de_contrato"][0]["tipo"] == "esquema_entrada"


def test_una_herramienta_no_declarada_es_sobrante() -> None:
    esperado = {"herramientas": [_entrada("t")]}
    actual = {"herramientas": [_entrada("t"), _entrada("otra")]}
    resultado = superficie.comparar_superficie(esperado, actual, ["t"])
    assert resultado["sobrantes"] == ["otra"]
    assert resultado["no_declaradas"] == ["otra"]


# --- fixtures ---------------------------------------------------------------------


def _payloads(destino: Path, eventos: list[dict], cursos: dict[str, list]) -> Path:
    destino.mkdir(parents=True, exist_ok=True)
    (destino / "events.json").write_text(json.dumps({"events": eventos}), encoding="utf-8")
    (destino / "courses.json").write_text(json.dumps({"courses": cursos["in"]}), encoding="utf-8")
    (destino / "courses_all.json").write_text(
        json.dumps({"courses": cursos["all"]}), encoding="utf-8"
    )
    (destino / "courses_hidden.json").write_text(
        json.dumps({"courses": cursos["hidden"]}), encoding="utf-8"
    )
    (destino / "site_info.json").write_text(json.dumps({"userid": 4242}), encoding="utf-8")
    (destino / "grades_overview.json").write_text(
        json.dumps({"grades": [{"courseid": 1}]}), encoding="utf-8"
    )
    (destino / "grades_course.json").write_text(
        json.dumps({"usergrades": [{"courseid": 1}]}), encoding="utf-8"
    )
    return destino.parent


def test_el_timeline_desordenado_se_detecta(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    raiz = tmp_path
    eventos = [
        {"id": 2, "timesort": 200},
        {"id": 1, "timesort": 100},
    ]
    _payloads(
        raiz / "rust" / "fixtures" / "synthetic",
        eventos,
        {
            "in": [{"id": 1}],
            "all": [{"id": 1}],
            "hidden": [],
        },
    )
    (raiz / "benchmarks" / "rust_parity" / "fixtures").mkdir(parents=True)
    (raiz / "benchmarks" / "rust_parity" / "fixtures" / "sesion_ada.json").write_text(
        json.dumps({"funciones": {}}), encoding="utf-8"
    )
    documento = fixtures.revisar(raiz)
    tipos = [hallazgo["tipo"] for hallazgo in documento["hallazgos"]]
    assert "timeline_sin_ordenar" in tipos


def test_los_identificadores_que_no_crecen_con_el_tiempo_se_denuncian(tmp_path: Path) -> None:
    # El fichero va ordenado por `timesort`, pero el evento más antiguo lleva el id mayor: la
    # segunda página del timeline (`aftereventid`) sale vacía y se pierde el resto sin error.
    eventos = [{"id": 4, "timesort": 100}, {"id": 1, "timesort": 200}]
    _payloads(
        tmp_path / "rust" / "fixtures" / "synthetic",
        eventos,
        {
            "in": [{"id": 1}],
            "all": [{"id": 1}],
            "hidden": [],
        },
    )
    (tmp_path / "benchmarks" / "rust_parity" / "fixtures").mkdir(parents=True)
    (tmp_path / "benchmarks" / "rust_parity" / "fixtures" / "sesion_ada.json").write_text(
        json.dumps({"funciones": {}}), encoding="utf-8"
    )
    documento = fixtures.revisar(tmp_path)
    tipos = [hallazgo["tipo"] for hallazgo in documento["hallazgos"]]
    assert "identificadores_no_crecen_con_el_tiempo" in tipos
    assert "timeline_sin_ordenar" not in tipos


def test_el_timeline_ordenado_no_se_denuncia(tmp_path: Path) -> None:
    eventos = [{"id": 1, "timesort": 100}, {"id": 2, "timesort": 200}]
    _payloads(
        tmp_path / "rust" / "fixtures" / "synthetic",
        eventos,
        {
            "in": [{"id": 1}],
            "all": [{"id": 1}, {"id": 2}],
            "hidden": [],
        },
    )
    (tmp_path / "benchmarks" / "rust_parity" / "fixtures").mkdir(parents=True)
    (tmp_path / "benchmarks" / "rust_parity" / "fixtures" / "sesion_ada.json").write_text(
        json.dumps(
            {
                "funciones": {
                    "core_webservice_get_site_info": {},
                    "core_course_get_enrolled_courses_by_timeline_classification": {},
                    "core_calendar_get_action_events_by_timesort": {},
                    "core_calendar_get_calendar_event_by_id": {},
                    "gradereport_overview_get_course_grades": {},
                    "gradereport_user_get_grade_items": {},
                }
            }
        ),
        encoding="utf-8",
    )
    documento = fixtures.revisar(tmp_path)
    assert "timeline_sin_ordenar" not in [h["tipo"] for h in documento["hallazgos"]]


# --- criterios --------------------------------------------------------------------


def test_sin_binario_no_se_aprueba_nada() -> None:
    criterios = __import__("auditoria.cli", fromlist=["criterios"]).criterios(
        capacidades={"binario": {"disponible": False, "motivo": "no hay"}},
        superficie_doc={"veredicto": "no_medido", "motivo": "no hay"},
        diferencial_doc={"veredicto": "no_medido", "motivo": "no hay"},
    )
    assert criterios["decision"] == "no-go"
    assert criterios["fase_2_puede_empezar"] is False


def test_con_diferencias_graves_no_se_aprueba() -> None:
    criterios = __import__("auditoria.cli", fromlist=["criterios"]).criterios(
        capacidades={"binario": {"disponible": True}},
        superficie_doc={
            "veredicto": "igual_en_lo_publicado",
            "superficie": {
                "deriva_grave": 0,
                "sobrantes": [],
                "recursos_faltantes": [],
                "prompts_faltantes": [],
                "herramientas_publicadas": 4,
                "herramientas_del_oraculo": 100,
            },
            "copias_estaticas": [],
        },
        diferencial_doc={
            "veredicto": "diferencias",
            "resumen": {"diferencias_graves": 3, "casos": 19, "avisos": 0, "estados": {}},
        },
    )
    assert criterios["decision"] == "no-go"


def test_limpio_deja_condiciones_escritas() -> None:
    criterios = __import__("auditoria.cli", fromlist=["criterios"]).criterios(
        capacidades={"binario": {"disponible": True}},
        superficie_doc={
            "veredicto": "igual_en_lo_publicado",
            "superficie": {
                "deriva_grave": 0,
                "sobrantes": [],
                "recursos_faltantes": ["a", "b", "c", "d"],
                "prompts_faltantes": ["x"],
                "herramientas_publicadas": 4,
                "herramientas_del_oraculo": 100,
            },
            "copias_estaticas": [],
        },
        diferencial_doc={
            "veredicto": "igual_con_avisos",
            "resumen": {
                "diferencias_graves": 0,
                "casos": 19,
                "avisos": 2,
                "estados": {"igual": 17, "igual_con_avisos": 2},
            },
        },
    )
    assert criterios["decision"] == "go con condiciones"
    assert criterios["fase_2_puede_empezar"] is True
    assert any("recursos" in item for item in criterios["condiciones"])
    assert any("efectos" in item for item in criterios["condiciones"])


# --- contra el binario real (se salta si no está compilado) ----------------------


@pytest.mark.skipif(not BINARIO.is_file(), reason="el piloto no está compilado en esta máquina")
def test_el_binario_real_se_arranca_y_contesta() -> None:
    binario = adaptador.Binario.descubrir(RAIZ_REPO)
    assert binario.disponible, binario.motivo
    identidad = binario.identidad()
    assert identidad["bytes"] > 0
    assert identidad["version"]
    capacidades = binario.capacidades()
    assert capacidades["pruebas"]["manifest"]["herramientas"] == 4
    # El contrato de #44 pide `--transport stdio`; este binario no lo entiende, y eso es un
    # hallazgo, no un detalle: si algún día lo entiende, esta prueba obliga a actualizar el
    # informe en vez de dejarlo desfasado en silencio.
    assert capacidades["cumple_contrato_de_44"] is False
