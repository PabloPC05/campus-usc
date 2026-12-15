"""La simulación de notas: una media ponderada simple, con Decimal y sin adivinar nada.

Estas pruebas no tocan el CLI ni la caché: solo la cuenta. Los pesos y las notas son inventados.
"""

from __future__ import annotations

import json
from decimal import Decimal

import pytest
from campus_usc_core import grade_simulation as simulacion
from campus_usc_core.grade_simulation import Parte, SimulacionError

D = Decimal


def _partes(
    *pares: tuple[str, str],
    notas: dict[str, str] | None = None,
    minimos: dict[str, str] | None = None,
    escala: str = "10",
) -> tuple[Parte, ...]:
    pesos = [f"{nombre}={peso}" for nombre, peso in pares]
    return simulacion.construir(
        pesos,
        [f"{nombre}={nota}" for nombre, nota in (notas or {}).items()],
        [f"{nombre}={minimo}" for nombre, minimo in (minimos or {}).items()],
        escala=D(escala),
    )


# --- leer lo que se escribe -------------------------------------------------------------


@pytest.mark.parametrize(
    ("texto", "esperado"),
    [("7,5", D("7.5")), ("7.5", D("7.5")), (" 8 ", D(8)), ("0", D(0)), ("10", D(10)), (7, D(7))],
)
def test_a_number_is_read_with_comma_or_dot(texto, esperado):
    assert simulacion.numero(texto, que="--nota") == esperado


@pytest.mark.parametrize("texto", ["", "  ", "ocho", "7,5,5", "NaN", "Infinity", "-Infinity", None])
def test_what_is_not_a_number_is_rejected(texto):
    with pytest.raises(SimulacionError):
        simulacion.numero(texto, que="--nota")


def test_a_pair_is_name_and_value():
    assert simulacion.par("Exame final=40", que="--peso") == ("Exame final", D(40))


@pytest.mark.parametrize("texto", ["Exame", "=40", " = 40 ", ""])
def test_a_pair_without_name_or_value_is_rejected(texto):
    with pytest.raises(SimulacionError):
        simulacion.par(texto, que="--peso")


def test_names_compare_without_case_accents_or_extra_spaces():
    assert simulacion.clave("Prácticas  de Aula") == simulacion.clave("practicas de aula")


# --- las partes -------------------------------------------------------------------------


def test_parts_keep_the_order_the_weights_were_typed_in():
    partes = _partes(("Exame", "60"), ("Prácticas", "40"), notas={"Exame": "4"})
    assert [parte.nombre for parte in partes] == ["Exame", "Prácticas"]
    assert partes[0].nota == D(4) and partes[1].nota is None


def test_a_part_without_a_note_is_pending_and_adds_nothing():
    partes = _partes(("A", "50"), ("B", "50"))
    assert partes[0].aporta() is None and partes[1].pendiente


def test_the_same_part_twice_is_an_error_even_with_another_spelling():
    with pytest.raises(SimulacionError, match="dos veces"):
        _partes(("Prácticas", "30"), ("practicas", "70"))


def test_a_note_for_a_part_without_weight_says_which_weights_you_gave():
    with pytest.raises(SimulacionError, match="no tiene peso"):
        simulacion.construir(["A=100"], ["B=7"], escala=D(10))


def test_a_note_outside_the_scale_is_rejected():
    with pytest.raises(SimulacionError, match="escala"):
        _partes(("A", "100"), notas={"A": "11"})


def test_a_minimum_must_be_above_zero_and_within_the_scale():
    for minimo in ("0", "11"):
        with pytest.raises(SimulacionError, match="mínimo"):
            _partes(("A", "100"), minimos={"A": minimo})


def test_a_scale_has_to_be_positive():
    with pytest.raises(SimulacionError, match="escala"):
        simulacion.construir(["A=100"], escala=D(0))


# --- la cuenta --------------------------------------------------------------------------


def test_the_weights_must_add_up_to_one_hundred_and_it_says_what_they_add_up_to():
    with pytest.raises(SimulacionError, match="60"):
        simulacion.simular(_partes(("A", "60")))


def test_decimals_do_not_drift_where_floats_would():
    partes = simulacion.construir(
        ["A=33,33", "B=33,33", "C=33,34"],
        ["A=7", "B=8", "C=9"],
        escala=D(10),
    )
    report = simulacion.simular(partes, objetivo=D(5), decimales=2)
    assert report.media == D("8.0001")
    assert simulacion.texto(report.media) == "8,00"
    assert report.to_dict()["media"] == 8.0


def test_without_pending_parts_the_mean_is_the_grade_and_the_objective_is_a_plain_comparison():
    report = simulacion.simular(
        _partes(("A", "50"), ("B", "50"), notas={"A": "7", "B": "8"}), objetivo=D(5)
    )
    assert report.estado == "sin_pendientes" and report.media == D("7.5")
    assert report.alcanza_objetivo is True and report.exigida() is None
    assert (
        simulacion.simular(_partes(("A", "100"), notas={"A": "4"}), objetivo=D(5)).alcanza_objetivo
        is False
    )


def test_one_pending_part_needs_the_target_minus_what_is_already_earned():
    report = simulacion.simular(_partes(("A", "80"), ("B", "20"), notas={"A": "5"}))
    assert report.puntos == D(4) and report.peso_pendiente == D(20)
    assert report.necesaria == D(5) and report.exigida() == D("5.00")
    assert report.estado == "alcanzable" and report.alcanza_objetivo is None


def test_the_needed_grade_rounds_up_so_it_never_understates_it():
    # (5 − 4,9) / 30 % = 0,333…: hacia arriba es 0,34; el redondeo normal diría 0,33.
    report = simulacion.simular(_partes(("A", "70"), ("B", "30"), notas={"A": "7"}))
    assert D("0.33") < report.necesaria < D("0.34")
    assert report.exigida() == D("0.34")


def test_the_displayed_mean_rounds_half_up():
    report = simulacion.simular(_partes(("A", "50"), ("B", "50"), notas={"A": "5", "B": "5,01"}))
    assert report.media == D("5.005")
    assert simulacion.texto(report.media) == "5,01"


def test_with_several_pending_parts_the_number_is_the_same_grade_in_all_of_them():
    report = simulacion.simular(_partes(("A", "40"), ("B", "30"), ("C", "30"), notas={"A": "5"}))
    assert len(report.pendientes) == 2 and report.peso_pendiente == D(60)
    assert report.necesaria == D(5)  # (5 − 2) / 60 %: la misma nota en B y en C


def test_a_target_out_of_reach_says_impossible_instead_of_inventing_a_grade():
    report = simulacion.simular(_partes(("A", "10"), ("B", "90"), notas={"A": "0"}), objetivo=D(10))
    assert report.estado == "imposible"
    assert report.maxima == D(9) and report.exigida() > D(10)


def test_a_target_already_secured_needs_nothing_from_the_pending_part():
    report = simulacion.simular(_partes(("A", "80"), ("B", "20"), notas={"A": "9"}))
    assert report.estado == "asegurado" and report.necesaria < 0
    assert report.exigida() == D(0)


def test_a_declared_minimum_can_demand_more_than_the_mean_would():
    report = simulacion.simular(
        _partes(("A", "70"), ("B", "30"), notas={"A": "6"}, minimos={"B": "4,5"})
    )
    assert report.necesaria < D("4.5") == report.necesaria_con_minimos
    assert report.exigida() == D("4.50") and report.exigida_por_la_media() == D("2.67")
    assert report.minimo_que_manda is not None
    assert report.minimo_que_manda.nombre == "B"


def test_a_grade_below_its_minimum_is_flagged_and_never_hidden():
    report = simulacion.simular(_partes(("A", "100"), notas={"A": "7"}, minimos={"A": "8"}))
    assert report.media == D(7) and report.alcanza_objetivo is True
    assert [parte.nombre for parte in report.minimos_incumplidos] == ["A"]
    assert report.to_dict()["partes"][0]["cumple_minimo"] is False


def test_another_scale_and_other_decimals():
    report = simulacion.simular(
        _partes(("A", "50"), ("B", "50"), notas={"A": "14"}, escala="20"),
        objetivo=D(10),
        escala=D(20),
        decimales=1,
    )
    assert report.puntos == D(7) and report.exigida() == D("6.0")
    assert simulacion.texto(report.puntos, 1) == "7,0"


@pytest.mark.parametrize(
    ("cambios", "mensaje"),
    [
        ({"escala": D(0)}, "escala"),
        ({"objetivo": D(0)}, "objetivo"),
        ({"objetivo": D(11)}, "objetivo"),
        ({"decimales": -1}, "decimales"),
        ({"decimales": 5}, "decimales"),
    ],
)
def test_impossible_parameters_are_explained(cambios, mensaje):
    argumentos = {"objetivo": D(5), "escala": D(10), "decimales": 2, **cambios}
    with pytest.raises(SimulacionError, match=mensaje):
        simulacion.simular(_partes(("A", "100")), **argumentos)


def test_no_parts_at_all_is_an_error_with_an_example():
    with pytest.raises(SimulacionError, match="--peso"):
        simulacion.simular(())


def test_parts_built_by_hand_are_checked_too():
    with pytest.raises(SimulacionError, match="peso"):
        simulacion.simular((Parte("A", D(0)),))
    with pytest.raises(SimulacionError, match="dos veces"):
        simulacion.simular((Parte("A", D(50)), Parte("a", D(50))))


# --- lo que se enseña -------------------------------------------------------------------


def test_the_json_payload_is_plain_json_with_the_assumptions_and_the_sources():
    report = simulacion.simular(
        _partes(("A", "70"), ("B", "30"), notas={"A": "6"}, minimos={"B": "4"})
    )
    payload = report.to_dict()
    assert json.loads(json.dumps(payload)) == payload  # no Decimal, no datetime
    assert payload["estado"] == "alcanzable" and payload["necesaria"] == 4.0
    assert payload["supuestos"] and payload["fuentes"] and payload["limites"]
    assert payload["aviso"].startswith("media ponderada simple")
    assert set(payload) >= {"partes", "minimos_incumplidos", "alcanza_objetivo"}


def test_the_states_are_the_ones_documented():
    assert set(simulacion.ESTADOS) == {
        "sin_pendientes",
        "asegurado",
        "alcanzable",
        "imposible",
    }


@pytest.mark.parametrize(
    ("valor", "decimales", "esperado"),
    [
        (None, 2, "–"),
        (D("2.4"), 2, "2,40"),
        (D(5), 0, "5"),
        (D("0.005"), 2, "0,01"),
        (D("0.004"), 2, "0,00"),
        (D("7.125"), 2, "7,13"),
    ],
)
def test_numbers_are_displayed_with_a_comma_and_normal_rounding(valor, decimales, esperado):
    assert simulacion.texto(valor, decimales) == esperado


@pytest.mark.parametrize(
    ("valor", "esperado"),
    [(D("30.00"), "30"), (D("33.33"), "33,33"), (D("2.5"), "2,5"), (D(100), "100")],
)
def test_weights_lose_the_trailing_zeros(valor, esperado):
    assert simulacion.porcentaje(valor) == esperado
