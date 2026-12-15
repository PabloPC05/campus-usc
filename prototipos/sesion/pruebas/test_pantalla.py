"""Qué botón enseña la pantalla de acceso, según lo que el equipo puede hacer de verdad."""

from __future__ import annotations

from typing import Any

from campus_sesion import pantalla


def _capacidades(**cambios: Any) -> dict[str, Any]:
    """Lo que devolvería `capabilities()` en un portátil normal (sin red, sin abrir nada)."""

    base: dict[str, Any] = {
        "window": True,
        "system_browser": "chrome",
        "bundled_browser": False,
        "screen": True,
        "headless": True,
        "safari_exporter": False,
        "safari_allowed": False,
        "profile_remembers": False,
        "silent_retry_pending": False,
        "window_unavailable": "",
        "methods": ["moodle_http_session", "browser_window", "silent_renewal"],
        "session": {"present": False, "credential": "none", "generation": {"value": 0}},
    }
    base.update(cambios)
    return base


def test_un_equipo_normal_ofrece_entrar_y_dice_donde_va_la_contrasena() -> None:
    vista = pantalla(_capacidades())
    assert vista["estado"] == "listo"
    assert vista["boton_principal"] == {"accion": "entrar", "texto": "Entrar en el Campus"}
    assert "web oficial de la USC" in vista["explicacion"]
    assert "contraseña" in vista["explicacion"] and "nunca aquí" in vista["explicacion"]


def test_la_pantalla_nunca_ofrece_pegar_una_cookie() -> None:
    vista = pantalla(_capacidades())
    acciones = [boton["accion"] for boton in vista["botones_secundarios"]]
    assert "pegar_sesion" not in acciones
    # Aunque el contrato diga que el método existe, la extensión no lo pone en la mano.
    assert "moodle_http_session" in vista["metodos"]


def test_pegar_una_sesion_solo_se_ofrece_si_alguien_lo_pide() -> None:
    vista = pantalla(_capacidades(), permitir_pegar_sesion=True)
    acciones = [boton["accion"] for boton in vista["botones_secundarios"]]
    assert "pegar_sesion" in acciones


def test_sin_navegador_el_unico_boton_es_descargar_el_de_acceso() -> None:
    vista = pantalla(
        _capacidades(window=False, system_browser=None, window_unavailable="no_browser")
    )
    assert vista["estado"] == "sin_navegador"
    assert vista["boton_principal"] == {
        "accion": "descargar_navegador",
        "texto": "Descargar el navegador de acceso",
    }
    assert "160 MB" in " ".join(vista["avisos"])


def test_sin_pantalla_no_se_ofrece_descargar_nada() -> None:
    vista = pantalla(_capacidades(screen=False, window_unavailable="no_screen"))
    assert vista["estado"] == "sin_pantalla"
    assert vista["boton_principal"] is None
    assert "no tiene pantalla" in " ".join(vista["avisos"])


def test_sin_navegador_y_sin_pantalla_gana_la_pantalla() -> None:
    """Descargar un navegador no arregla un equipo sin pantalla: no se ofrece."""
    vista = pantalla(_capacidades(window=False, screen=False, window_unavailable="no_browser"))
    assert vista["estado"] == "sin_pantalla"
    assert vista["boton_principal"] is None


def test_la_cuenta_recordada_se_explica_antes_de_intentar_nada() -> None:
    vista = pantalla(_capacidades(profile_remembers=True))
    assert any("primero se prueba sin abrir ventana" in aviso for aviso in vista["avisos"])
    otra = pantalla(_capacidades(profile_remembers=False))
    assert any("La primera vez siempre abre la ventana" in aviso for aviso in otra["avisos"])


def test_un_intento_silencioso_reciente_se_cuenta() -> None:
    vista = pantalla(_capacidades(profile_remembers=True, silent_retry_pending=True))
    assert any("falló hace poco" in aviso for aviso in vista["avisos"])


def test_safari_solo_aparece_si_esta_permitido_y_funciona() -> None:
    permitido = pantalla(_capacidades(safari_exporter=True, safari_allowed=True))
    assert [b["accion"] for b in permitido["botones_secundarios"]] == ["usar_safari"]

    apagado = pantalla(_capacidades(safari_exporter=True, safari_allowed=False))
    assert apagado["botones_secundarios"] == []


def test_la_sesion_guardada_se_resume_sin_decir_donde_esta_el_secreto() -> None:
    vista = pantalla(
        _capacidades(session={"present": True, "credential": "keyring", "generation": {"v": 4}})
    )
    assert vista["sesion"] == {"present": True, "credential": "keyring", "generation": {"v": 4}}
    assert any("Ya hay una sesión guardada" in aviso for aviso in vista["avisos"])


def test_una_capacidad_desconocida_no_se_cuela_en_la_pantalla() -> None:
    """Si el contrato crece, aquí no aparece nada que no se haya decidido enseñar."""
    vista = pantalla(
        _capacidades(
            session={
                "present": True,
                "credential": "cookie_dump",
                "generation": {},
                "secret": "NO_DEBE_APARECER",
            },
            methods=["browser_window", "metodo_inventado"],
        )
    )
    assert vista["sesion"]["credential"] == "none"
    assert vista["metodos"] == ["browser_window"]
    assert "NO_DEBE_APARECER" not in str(vista)
