"""Las guardas del flujo real: curso, asignatura y aprobación humana, sin tocar el Campus.

Estas pruebas son la parte que sí se puede demostrar hoy: que el protocolo **no deja** pasar una
acción del curso en vigor, que no completa un identificador que no conoce preguntando al Campus,
y que ninguna acción con efecto avanza sin una aprobación humana exacta, de una sola vez y de
una persona. Ninguna abre red, sesión ni llavero.
"""

from __future__ import annotations

import pytest
from auditoria import guardas


def _asignatura(identificador: str = "G2021V01", curso: str = "2025/2026") -> guardas.Asignatura:
    return guardas.Asignatura(identificador=identificador, nombre="Software", curso=curso)


def _catalogo() -> guardas.Catalogo:
    return guardas.Catalogo((_asignatura(), _asignatura("G2021V02")))


def _accion(efecto: str = "lectura_propia", **extra: object) -> guardas.Accion:
    datos = {
        "efecto": efecto,
        "asignatura": _asignatura(),
        "descripcion": "leer los materiales propios del curso pasado",
        "reversion": "no cambia nada en el Campus",
        "objetivo": "materiales de G2021V01",
    }
    datos.update(extra)
    return guardas.Accion(**datos)  # type: ignore[arg-type]


# --- curso académico --------------------------------------------------------------


def test_el_curso_pasado_se_acepta_en_las_dos_formas_que_escribe_la_gente() -> None:
    assert guardas.curso_academico("2025/2026") == "2025/2026"
    assert guardas.curso_academico(" 2025-2026 ") == "2025/2026"


@pytest.mark.parametrize("curso", ["2026/2027", "2026-2027", "2026/2027 "])
def test_el_curso_en_vigor_no_se_abre_ni_para_leer(curso: str) -> None:
    with pytest.raises(guardas.CursoNoAutorizado, match="fuera de alcance"):
        guardas.curso_academico(curso)


@pytest.mark.parametrize("curso", ["", "2025", "2025/2028", "curso pasado", "2025-26"])
def test_un_curso_que_no_se_puede_comprobar_aborta(curso: str) -> None:
    with pytest.raises(guardas.CursoNoAutorizado):
        guardas.curso_academico(curso)


def test_una_asignatura_del_curso_en_vigor_no_se_puede_ni_construir() -> None:
    with pytest.raises(guardas.CursoNoAutorizado):
        _asignatura(curso="2026/2027")


def test_una_asignatura_sin_identificador_no_se_puede_comprobar() -> None:
    with pytest.raises(guardas.AsignaturaNoAutorizada):
        guardas.Asignatura(identificador="  ", nombre="Software", curso="2025/2026")


# --- catálogo autorizado ----------------------------------------------------------


def test_solo_se_mira_el_catalogo_que_dio_pablo() -> None:
    catalogo = _catalogo()
    assert catalogo.por_identificador("G2021V01").identificador == "G2021V01"


def test_un_identificador_desconocido_no_se_busca_en_el_campus() -> None:
    with pytest.raises(guardas.AsignaturaNoAutorizada, match="se pide a Pablo"):
        _catalogo().por_identificador("G9999V99")


def test_si_una_no_esta_no_se_pide_ninguna() -> None:
    # Comprobar la lista entera antes de pedir contenido evita leer medio curso y abortar
    # después: el listado global es justo lo que no se consulta.
    with pytest.raises(guardas.AsignaturaNoAutorizada):
        guardas.exigir_todas(_catalogo(), ["G2021V01", "G2021V02", "G9999V99"])


def test_un_catalogo_vacio_o_ilegible_aborta() -> None:
    with pytest.raises(guardas.AsignaturaNoAutorizada):
        guardas.catalogo_de({"asignaturas": []})
    with pytest.raises(guardas.Bloqueo):
        guardas.catalogo_de({"asignaturas": [{"identificador": "G1"}]})


def test_el_catalogo_autorizado_se_lee_de_su_documento() -> None:
    catalogo = guardas.catalogo_de(
        {"asignaturas": [{"identificador": "G2021V01", "nombre": "Software", "curso": "2025/2026"}]}
    )
    assert [asignatura.identificador for asignatura in catalogo.todas()] == ["G2021V01"]


# --- efectos prohibidos -----------------------------------------------------------


@pytest.mark.parametrize(
    "efecto",
    ["mensaje_a_terceros", "publicar_foro", "calendario", "evaluacion_calificada", "borrado"],
)
def test_los_efectos_prohibidos_no_se_construyen_ni_con_aprobacion(efecto: str) -> None:
    assert guardas.efecto_prohibido(efecto)
    with pytest.raises(guardas.AccionProhibida):
        _accion(efecto=efecto)


def test_un_efecto_que_no_esta_declarado_se_aborta_en_vez_de_estrenarse() -> None:
    with pytest.raises(guardas.AccionProhibida, match="no está declarado"):
        _accion(efecto="lo_que_sea")


def test_una_accion_sin_reversion_escrita_no_se_ejecuta() -> None:
    with pytest.raises(guardas.Bloqueo, match="no se puede deshacer"):
        _accion(reversion="irreversible")
    with pytest.raises(guardas.Bloqueo, match="no se puede deshacer"):
        _accion(reversion="")


def test_una_accion_sin_descripcion_exacta_no_se_puede_aprobar() -> None:
    with pytest.raises(guardas.Bloqueo, match="sin descripción exacta"):
        _accion(descripcion="   ")


# --- aprobación humana por acción -------------------------------------------------


def test_sin_aprobacion_no_se_ejecuta_y_la_peticion_queda_pendiente() -> None:
    registro = guardas.AprobacionHumana()
    peticion = registro.solicitar(_accion())
    with pytest.raises(guardas.AprobacionRequerida):
        registro.exigir(peticion)
    assert registro.pendientes() == (peticion,)


def test_una_aprobacion_sin_persona_no_es_una_aprobacion() -> None:
    registro = guardas.AprobacionHumana()
    peticion = registro.solicitar(_accion())
    with pytest.raises(guardas.AprobacionRequerida, match="sin persona"):
        registro.aprobar(peticion, aprobador="   ", huella_vista=peticion.huella)


def test_aprobar_otra_cosa_no_aprueba_esta() -> None:
    registro = guardas.AprobacionHumana()
    peticion = registro.solicitar(_accion())
    with pytest.raises(guardas.AprobacionNoCoincide):
        registro.aprobar(peticion, aprobador="Pablo", huella_vista="0" * 32)
    assert peticion.intentos == 1
    assert registro.pendientes() == (peticion,)


def test_la_huella_cambia_si_cambia_la_accion() -> None:
    # Es lo que impide aprobar «una entrega» y ejecutar otra: la huella ata la aprobación al
    # contenido exacto, incluido el objetivo y la reversión.
    una = _accion(objetivo="actividad 1")
    otra = _accion(objetivo="actividad 2")
    assert una.huella() != otra.huella()
    assert "actividad 1" in una.ficha()


def test_una_aprobacion_vale_para_una_accion_y_una_vez() -> None:
    registro = guardas.AprobacionHumana()
    peticion = registro.solicitar(_accion())
    registro.aprobar(peticion, aprobador="Pablo", huella_vista=peticion.huella)
    assert registro.exigir(peticion) == peticion.accion
    with pytest.raises(guardas.AprobacionRequerida):
        registro.exigir(peticion)
    assert registro.consumidas() == (peticion,)


def test_sin_canal_humano_no_se_aprueba_nada_y_queda_pendiente() -> None:
    registro = guardas.AprobacionHumana(disponible=False)
    peticion = registro.solicitar(_accion())
    with pytest.raises(guardas.AprobacionRequerida, match="canal humano"):
        registro.aprobar(peticion, aprobador="Pablo", huella_vista=peticion.huella)
    assert registro.pendientes() == (peticion,)
    with pytest.raises(guardas.AprobacionRequerida):
        registro.exigir(peticion)


def test_el_flujo_completo_para_donde_hay_que_parar() -> None:
    # Catálogo → acción → aprobación → ejecución. Con 2026/2027 no se llega ni a la acción.
    catalogo = _catalogo()
    asignatura = catalogo.por_identificador("G2021V01")
    registro = guardas.AprobacionHumana()
    peticion = registro.solicitar(
        guardas.Accion(
            efecto="entrega_test",
            asignatura=asignatura,
            descripcion="subir un fichero de prueba inocuo a una actividad pasada con entrega",
            reversion="borrar el fichero de prueba antes de cerrar la actividad",
            objetivo="actividad pasada con entrega abierta",
        )
    )
    registro.aprobar(peticion, aprobador="Pablo", huella_vista=peticion.huella, notas="visto")
    assert registro.exigir(peticion).efecto == "entrega_test"

    with pytest.raises(guardas.CursoNoAutorizado):
        guardas.Accion(
            efecto="lectura_propia",
            asignatura=guardas.Asignatura(
                identificador="G2026V01", nombre="Software", curso="2026/2027"
            ),
            descripcion="leer algo del curso en vigor",
            reversion="no cambia nada",
        )


def test_el_resumen_publicable_no_lleva_nada_personal() -> None:
    documento = guardas.resumen(_catalogo())
    asignaturas = documento["asignaturas"]
    assert isinstance(asignaturas, list)
    assert asignaturas[0]["identificador"] == "G2021V01"
    assert documento["curso"] == "2025/2026"
    # De cada asignatura solo sale lo que no identifica a nadie: ni nombre, ni correo, ni DNI.
    for entrada in asignaturas:
        assert set(entrada) == {"identificador", "curso", "origen"}
