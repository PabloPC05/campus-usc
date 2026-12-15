"""El flujo de acceso: estado comprobado, cuenta comprobada y ni un token de salida.

Todo con un motor falso y una vuelta sintética. Lo que se comprueba aquí es lo que separa un
acceso delegado honesto de un atajo: que la respuesta del navegador se valide contra el ``state``
que pedimos, que la cuenta que entró sea la que se pidió, que un error de consentimiento se cuente
con su código, y que ni el resultado de una herramienta ni el registro lleven un token.
"""

from __future__ import annotations

import json
import sys

import pytest
from arnes_correo import (
    CLIENT_ID_PROPIO,
    TOKEN_QUE_NO_PUEDE_SALIR,
    EscuchaFalsa,
    MotorFalso,
    resultado_bueno,
)
from campus_usc_core.correo import AjustesCorreo
from campus_usc_core.correo.boveda import BovedaTokens
from campus_usc_core.correo.loopback import RespuestaVuelta
from campus_usc_core.correo.sesion import (
    AccesoRechazado,
    CuentaNoCoincide,
    SesionCorreo,
    SinMotor,
)


def _sesion(
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    motor: MotorFalso,
    escucha: EscuchaFalsa,
    abiertas: list[str],
) -> SesionCorreo:
    return SesionCorreo(
        ajustes,
        boveda=boveda,
        motor=motor,
        abrir_navegador=abiertas.append,
        escucha=lambda: escucha,
    )


def test_conectar_guarda_el_permiso_y_no_devuelve_el_token(
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    escucha: EscuchaFalsa,
    navegador_abierto: list[str],
    resultado_ok: dict,
) -> None:
    motor = MotorFalso(resultado=resultado_ok)

    resumen = _sesion(ajustes, boveda, motor, escucha, navegador_abierto).conectar(
        cuenta_esperada="alumno@usc.es"
    )

    assert resumen["cuenta"] == "alumno@usc.es"
    assert resumen["guardado_en"] == "llavero del sistema"
    assert resumen["ambitos_concedidos"] == [
        "https://outlook.office365.com/IMAP.AccessAsUser.All",
        "offline_access",
    ]
    assert TOKEN_QUE_NO_PUEDE_SALIR not in json.dumps(resumen)
    assert json.loads(boveda.leer_tokens() or "{}") == json.loads(motor.serializacion)
    assert boveda.cuenta_elegida() == "alumno@usc.es"
    assert navegador_abierto and navegador_abierto[0].startswith(
        "https://login.microsoftonline.com/"
    )
    assert escucha.cerrada is True


def test_el_puerto_local_es_el_que_se_registra_en_el_flujo(
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    escucha: EscuchaFalsa,
    navegador_abierto: list[str],
    resultado_ok: dict,
) -> None:
    motor = MotorFalso(resultado=resultado_ok)

    _sesion(ajustes, boveda, motor, escucha, navegador_abierto).conectar()

    assert motor.iniciados == ["http://localhost:53682"]


def test_un_estado_que_no_coincide_no_guarda_nada(
    ajustes: AjustesCorreo, boveda: BovedaTokens, navegador_abierto: list[str]
) -> None:
    """Sin esta comprobación, una respuesta de otro sitio entraría en nuestra sesión."""

    ajeno = EscuchaFalsa(vuelta=RespuestaVuelta(code="codigo", state="otro-estado"))
    motor = MotorFalso(resultado=resultado_bueno())

    with pytest.raises(AccesoRechazado) as capturado:
        _sesion(ajustes, boveda, motor, ajeno, navegador_abierto).conectar()

    assert capturado.value.codigo == "state_invalido"
    assert boveda.leer_tokens() is None
    assert motor.completados == []


def test_sin_state_en_la_peticion_no_se_completa_nada(
    ajustes: AjustesCorreo, boveda: BovedaTokens, navegador_abierto: list[str]
) -> None:
    """Antes se comprobaba solo si venía; si no venía, se seguía adelante."""

    class _SinEstado(MotorFalso):
        def iniciar(self, redirect_uri: str) -> dict:
            flujo = super().iniciar(redirect_uri)
            flujo.pop("state")
            return flujo

    motor = _SinEstado(resultado=resultado_bueno())
    escucha = EscuchaFalsa(vuelta=RespuestaVuelta(code="codigo", state=""))

    with pytest.raises(AccesoRechazado) as capturado:
        _sesion(ajustes, boveda, motor, escucha, navegador_abierto).conectar()

    assert capturado.value.codigo == "state_ausente"
    assert boveda.leer_tokens() is None


def test_si_no_hay_navegador_se_dice_en_vez_de_esperar(
    ajustes: AjustesCorreo, boveda: BovedaTokens, escucha: EscuchaFalsa
) -> None:
    motor = MotorFalso(resultado=resultado_bueno())
    sesion = SesionCorreo(
        ajustes,
        boveda=boveda,
        motor=motor,
        abrir_navegador=lambda _url: False,
        escucha=lambda: escucha,
    )

    with pytest.raises(AccesoRechazado) as capturado:
        sesion.conectar()

    assert capturado.value.codigo == "sin_navegador"
    assert boveda.leer_tokens() is None


def test_la_cache_guardada_no_lleva_tokens_de_acceso() -> None:
    """Se guarda lo que renueva; un token de acceso caduca en una hora y ocupa el llavero."""

    from campus_usc_core.correo.sesion import cache_minima

    serializada = json.dumps(
        {
            "AccessToken.uno": {"secret": "caduca"},
            "RefreshToken.uno": {"secret": "vale"},
            "Account.uno": {"username": "alumno@usc.test"},
        }
    )

    limpia = json.loads(cache_minima(serializada))

    assert list(limpia) == ["RefreshToken.uno", "Account.uno"]
    assert cache_minima("no es json") == "no es json"


def test_si_el_navegador_se_cancela_se_cuenta_el_error(
    ajustes: AjustesCorreo, boveda: BovedaTokens, navegador_abierto: list[str]
) -> None:
    cancelada = EscuchaFalsa(
        vuelta=RespuestaVuelta(
            code="", state="", error="access_denied", error_description="El usuario canceló"
        )
    )
    motor = MotorFalso()

    with pytest.raises(AccesoRechazado) as capturado:
        _sesion(ajustes, boveda, motor, cancelada, navegador_abierto).conectar()

    assert capturado.value.codigo == "access_denied"
    assert boveda.leer_tokens() is None


def test_sin_consentimiento_se_enseña_el_codigo_y_se_explica(
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    escucha: EscuchaFalsa,
    navegador_abierto: list[str],
) -> None:
    motor = MotorFalso(
        resultado={
            "error": "invalid_grant",
            "error_description": (
                "AADSTS65001: The user or administrator has not consented to use the application "
                "with ID 'inventado' named 'correo'. Send an interactive authorization request."
            ),
        }
    )

    with pytest.raises(AccesoRechazado) as capturado:
        _sesion(ajustes, boveda, motor, escucha, navegador_abierto).conectar()

    mensaje = str(capturado.value)
    assert capturado.value.codigo == "AADSTS65001"
    assert "consentimiento" in mensaje
    assert "administra" in mensaje
    assert boveda.leer_tokens() is None


def test_una_cuenta_distinta_de_la_pedida_no_se_queda(
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    escucha: EscuchaFalsa,
    navegador_abierto: list[str],
) -> None:
    """La cuenta se elige a mano: si el navegador entró con otra, no se guarda y se retira."""

    motor = MotorFalso(resultado=resultado_bueno("otra@usc.es"))

    with pytest.raises(CuentaNoCoincide) as capturado:
        _sesion(ajustes, boveda, motor, escucha, navegador_abierto).conectar(
            cuenta_esperada="alumno@usc.es"
        )

    assert "otra@usc.es" in str(capturado.value)
    assert "no se ha guardado" in str(capturado.value)
    assert boveda.leer_tokens() is None
    assert motor.quitadas == ["otra@usc.es"]


def test_sin_token_de_acceso_el_acceso_falla(
    ajustes: AjustesCorreo,
    boveda: BovedaTokens,
    escucha: EscuchaFalsa,
    navegador_abierto: list[str],
) -> None:
    motor = MotorFalso(resultado={"error": "interaction_required"})

    with pytest.raises(AccesoRechazado) as capturado:
        _sesion(ajustes, boveda, motor, escucha, navegador_abierto).conectar()

    assert capturado.value.codigo == "interaction_required"
    assert boveda.leer_tokens() is None


def test_el_estado_no_cuenta_secretos_y_dice_lo_que_falta(
    ajustes: AjustesCorreo, boveda: BovedaTokens
) -> None:
    motor = MotorFalso(cuentas_iniciales=[{"username": "alumno@usc.es", "environment": "usc.es"}])
    boveda.elegir_cuenta("alumno@usc.es")

    estado = _sesion(
        ajustes, boveda, motor, EscuchaFalsa(vuelta=RespuestaVuelta("", "")), []
    ).estado()

    assert estado["secretos_expuestos"] is False
    assert estado["cuenta_elegida"] == "alumno@usc.es"
    assert estado["cuentas"] == [{"cuenta": "alumno@usc.es", "tenant": "usc.es", "elegida": True}]
    assert estado["lectura_de_mensajes"]["disponible"] is False
    assert estado["escritura_de_mensajes"]["disponible"] is False
    assert estado["vias"]["ambitos_solicitados"] == [
        "https://outlook.office365.com/IMAP.AccessAsUser.All"
    ]
    serializado = json.dumps(estado)
    assert "access_token" not in serializado
    assert "refresh_token" not in serializado
    assert TOKEN_QUE_NO_PUEDE_SALIR not in serializado


def test_sin_msal_el_estado_lo_dice_en_vez_de_reventar(
    ajustes: AjustesCorreo, boveda: BovedaTokens, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setitem(sys.modules, "msal", None)
    sesion = SesionCorreo(ajustes, boveda=boveda)

    estado = sesion.estado()

    assert estado["disponible"] is False
    assert "msal" in estado["motivo"]

    with pytest.raises(SinMotor):
        sesion.conectar()


def test_elegir_una_cuenta_que_no_esta_no_se_adivina(
    ajustes: AjustesCorreo, boveda: BovedaTokens
) -> None:
    motor = MotorFalso(cuentas_iniciales=[{"username": "alumno@usc.es"}])
    sesion = _sesion(ajustes, boveda, motor, EscuchaFalsa(vuelta=RespuestaVuelta("", "")), [])

    with pytest.raises(AccesoRechazado):
        sesion.elegir_cuenta("otro@usc.es")


def test_elegir_una_cuenta_la_fija(ajustes: AjustesCorreo, boveda: BovedaTokens) -> None:
    motor = MotorFalso(cuentas_iniciales=[{"username": "alumno@usc.es"}])
    sesion = _sesion(ajustes, boveda, motor, EscuchaFalsa(vuelta=RespuestaVuelta("", "")), [])

    assert sesion.elegir_cuenta("Alumno@USC.es")["elegida"] is True
    assert boveda.cuenta_elegida() == "Alumno@USC.es"


def test_desconectar_una_cuenta_deja_las_demas(
    ajustes: AjustesCorreo, boveda: BovedaTokens
) -> None:
    motor = MotorFalso(
        cuentas_iniciales=[
            {"username": "alumno@usc.es"},
            {"username": "otra@usc.es"},
        ]
    )
    boveda.guardar_tokens(motor.serializacion)
    boveda.elegir_cuenta("alumno@usc.es")
    sesion = _sesion(ajustes, boveda, motor, EscuchaFalsa(vuelta=RespuestaVuelta("", "")), [])

    resultado = sesion.desconectar("alumno@usc.es")

    assert resultado["desconectada"] is True
    assert resultado["quedan"] == ["otra@usc.es"]
    assert resultado["sesion_del_campus_intacta"] is True
    assert json.loads(boveda.leer_tokens() or "{}") == json.loads(motor.serializacion)
    assert boveda.cuenta_elegida() is None


def test_desconectar_la_ultima_borra_la_entrada_del_llavero(
    ajustes: AjustesCorreo, boveda: BovedaTokens
) -> None:
    motor = MotorFalso(cuentas_iniciales=[{"username": "alumno@usc.es"}])
    boveda.guardar_tokens(motor.serializacion)
    boveda.elegir_cuenta("alumno@usc.es")
    sesion = _sesion(ajustes, boveda, motor, EscuchaFalsa(vuelta=RespuestaVuelta("", "")), [])

    resultado = sesion.desconectar("alumno@usc.es")

    assert resultado["quedan"] == []
    assert boveda.leer_tokens() is None
    assert boveda.cuenta_elegida() is None


def test_desconectar_algo_que_no_esta_no_toca_los_tokens_de_otra(
    ajustes: AjustesCorreo, boveda: BovedaTokens
) -> None:
    motor = MotorFalso(cuentas_iniciales=[{"username": "otra@usc.es"}])
    boveda.guardar_tokens(motor.serializacion)
    sesion = _sesion(ajustes, boveda, motor, EscuchaFalsa(vuelta=RespuestaVuelta("", "")), [])

    resultado = sesion.desconectar("alumno@usc.es")

    assert resultado["desconectada"] is False
    assert json.loads(boveda.leer_tokens() or "{}") == json.loads(motor.serializacion)


def test_los_ajustes_no_dependen_del_cliente_de_nadie() -> None:
    ajustes = AjustesCorreo(
        client_id=CLIENT_ID_PROPIO, tenant="usc.es", via="graph", alcance="envio"
    )

    assert "https://graph.microsoft.com/Mail.Send" in ajustes.ambitos
    assert "https://graph.microsoft.com/Mail.ReadWrite" not in ajustes.ambitos


def test_msal_de_verdad_acepta_los_ambitos_y_genera_pkce(
    ajustes: AjustesCorreo,
) -> None:
    """Sin red: se construye la dirección de acceso y se mira lo que lleva dentro.

    Esta prueba existe por un fallo real que el motor falso no podía ver: pedir ``offline_access``
    hace que MSAL lance ``ValueError`` («You cannot use any scope value that is reserved»). Aquí se
    comprueba con la biblioteca instalada que los ámbitos valen, que el PKCE va en S256, que el
    ``state`` viaja y que no hay ningún secreto de cliente en la URL.
    """

    pytest.importorskip("msal", reason="sin MSAL no hay flujo que comprobar; CI lo instala")
    from campus_usc_core.correo.sesion import MsalTokens

    for via in ("imap", "graph"):
        for alcance in ("lectura", "envio"):
            con_alcance = AjustesCorreo(client_id=CLIENT_ID_PROPIO, via=via, alcance=alcance)
            flujo = MsalTokens(con_alcance).iniciar("http://localhost:8731")
            url = flujo["auth_uri"]

            assert url.startswith("https://login.microsoftonline.com/")
            assert "code_challenge_method=S256" in url
            assert "code_challenge=" in url
            assert "response_mode=form_post" in url
            assert flujo["state"]
            assert "client_secret" not in url
