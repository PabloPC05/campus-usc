"""Los mensajes de mientras ocurre y de cuando falla, con el contrato de la fase 2."""

from __future__ import annotations

import pytest
from campus_sesion import fallo, opciones, resumen, texto_de_evento

RESULTADO = {
    "authenticated": True,
    "method": "browser_window",
    "user_id": 4242,
    "user_name": "Ana Proba",
    "site_name": "Campus Virtual",
    "identity_known": True,
    "credential": "keyring",
    "generation": {"value": 7},
    "renewed": False,
    "headless": False,
}


def test_los_cuatro_momentos_del_contrato_tienen_frase() -> None:
    for evento in ("renewing", "safari", "safari_failed", "window"):
        assert texto_de_evento(evento)
    assert "sin abrir ventana" in texto_de_evento("renewing")
    assert "web oficial" in texto_de_evento("window")


def test_un_evento_nuevo_se_dice_en_vez_de_ignorarse() -> None:
    assert texto_de_evento("paso_raro") == "Paso: paso_raro"
    assert texto_de_evento("window", "id=3") == f"{texto_de_evento('window')} (id=3)"


def test_las_opciones_no_activan_por_su_cuenta_lo_que_necesita_permiso() -> None:
    base = opciones()
    assert base == {"interactive": True, "minutes": 15, "headless": False, "safari": False}
    assert opciones(safari=True)["safari"] is True
    assert opciones(hay_persona=False)["interactive"] is False


@pytest.mark.parametrize("minutos", [0, 121, -1])
def test_los_minutos_fuera_de_rango_se_rechazan(minutos: int) -> None:
    with pytest.raises(ValueError, match="minutos"):
        opciones(minutos=minutos)


@pytest.mark.parametrize("minutos", [True, "15", 15.0])
def test_los_minutos_que_no_son_enteros_se_rechazan(minutos: object) -> None:
    with pytest.raises(ValueError, match="entero"):
        opciones(minutos=minutos)  # type: ignore[arg-type]


def test_el_resumen_dice_quien_entro_y_como() -> None:
    dicho = resumen(RESULTADO)
    assert dicho["titulo"] == "Sesión iniciada: Ana Proba"
    assert "ventana del navegador" in dicho["detalle"]
    assert dicho["credencial"] == "keyring"
    assert dicho["generacion"] == {"value": 7}


def test_sin_identidad_se_dice_sesion_iniciada_y_nada_mas() -> None:
    dicho = resumen({**RESULTADO, "identity_known": False, "user_name": ""})
    assert dicho["titulo"] == "Sesión iniciada"
    assert "consultar el estado" in dicho["detalle"]
    assert dicho["identidad_conocida"] is False


def test_el_resumen_no_copia_nada_fuera_de_su_lista() -> None:
    """Si algún día el resultado trae de más, aquí no se repite."""
    sucio = {**RESULTADO, "cookie": "MoodleSession=abc", "sesskey": "xyz", "password": "nope"}
    dicho = resumen(sucio)
    texto = str(dicho)
    assert "MoodleSession" not in texto and "xyz" not in texto and "nope" not in texto
    assert set(dicho) == {
        "titulo",
        "detalle",
        "metodo",
        "credencial",
        "identidad_conocida",
        "renovada",
        "generacion",
    }


def test_solo_la_falta_de_navegador_propone_descargar_algo() -> None:
    assert fallo("no_browser")["arreglo"] == "descargar_navegador"
    for codigo in ("no_screen", "needs_person", "timed_out", "window_failed", "cancelled"):
        assert fallo(codigo)["arreglo"] != "descargar_navegador", codigo


def test_los_fallos_de_safari_se_reconocen_por_su_prefijo() -> None:
    for codigo in ("safari_failed", "safari_not_running", "safari_denied"):
        dicho = fallo(codigo)
        assert dicho["arreglo"] == "abrir_ventana"
        assert "No se ha guardado nada" in dicho["explicacion"]


def test_un_codigo_desconocido_se_ensena_tal_cual_sin_tragarselo() -> None:
    dicho = fallo("algo_nuevo")
    assert dicho["codigo"] == "algo_nuevo"
    assert "no sabe explicar" in dicho["explicacion"]


def test_cancelar_no_es_un_error() -> None:
    dicho = fallo("cancelled")
    assert dicho["titulo"] == "Acceso cancelado"
    assert "No se guardó ninguna sesión" in dicho["explicacion"]
