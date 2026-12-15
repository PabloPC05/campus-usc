"""Pruebas de la auditoria remota: fijan que invariantes se sostienen hoy y cuales no.

Cada comprobacion de un controlador se contrasta con lo esperado para hoy. Las que hoy se rompen
van con ``xfail(strict=True)`` y el identificador del hallazgo: la suite queda verde y, en cuanto
alguien arregle el codigo, el caso pasa a fallar como ``XPASS`` y avisa de que el informe
``INFORME-AUDITORIA-REMOTA.md`` hay que actualizarlo.
"""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

RAIZ = Path(__file__).resolve().parents[2]
if str(RAIZ) not in sys.path:
    sys.path.insert(0, str(RAIZ))

from auditoria import lote  # noqa: E402

#: (controlador, comprobacion, se sostiene hoy, hallazgo del informe)
ESPERADO: tuple[tuple[str, str, bool, str], ...] = (
    ("escrituras_aprobacion", "aprobacion_no_falsificable", False, "A-01"),
    ("escrituras_carreras", "mismo_principal_sin_solape", True, ""),
    ("escrituras_carreras", "version_revisada_dentro_del_cerrojo", False, "A-02"),
    ("escrituras_idempotencia", "misma_clave_mismo_contenido_no_reescribe", True, ""),
    ("escrituras_idempotencia", "misma_clave_otros_adjuntos_es_conflicto", False, "A-03"),
    ("escrituras_idempotencia", "clave_de_idempotencia_por_principal", False, "A-04"),
    ("escrituras_limites", "cuota_no_se_sobrepasa_en_concurrencia", False, "A-05"),
    ("escrituras_limites", "ticket_de_un_solo_uso_entre_procesos", False, "A-06"),
    ("escrituras_limites", "confirmaciones_pendientes_acotadas", True, ""),
    ("escrituras_limites", "auditoria_sin_contenido", True, ""),
    ("contrato_multiusuario", "contrato_de_escritura_compatible", False, "A-07"),
    ("contrato_multiusuario", "servidor_multiusuario_reutiliza_el_motor", False, "A-08"),
    ("contrato_multiusuario", "aislamiento_entre_principales", True, ""),
    ("conector_claude", "el_conector_no_publica_el_motor", False, "A-09"),
    ("conector_claude", "el_conector_no_usa_credenciales_locales", False, "A-09"),
    ("conector_claude", "fuera_de_loopback_exige_bandera", True, ""),
    ("entorno_infra", "compose_apunta_al_simulador", False, "A-10"),
    ("entorno_infra", "el_motor_acepta_el_simulador", False, "A-10"),
    ("entorno_infra", "imagen_base_fijada_por_digest", False, "A-11"),
)

#: Todos los casos afirman "el invariante se sostiene". Los que hoy se rompen van con
#: ``xfail(strict=True)``: hoy quedan en xfail y, el dia que el codigo se arregle, el caso pasa
#: a XPASS y la suite falla para que alguien actualice el informe.
CASOS = tuple(
    pytest.param(
        controlador,
        comprobacion,
        se,
        hallazgo,
        id=f"{controlador}.{comprobacion}",
        marks=() if se else (pytest.mark.xfail(strict=True, reason=f"hallazgo {hallazgo}"),),
    )
    for controlador, comprobacion, se, hallazgo in ESPERADO
)


@pytest.fixture(scope="session")
def informes() -> dict[str, dict]:
    """Ejecuta cada controlador una vez; si falta un snapshot, se declara, no se inventa."""

    resultados: dict[str, dict] = {}
    for controlador in sorted({nombre for nombre, _, _, _ in ESPERADO}):
        try:
            resultados[controlador] = lote.ejecutar(controlador)
        except lote.SnapshotNoDisponible as exc:
            resultados[controlador] = {"error": str(exc)}
    return resultados


def _comprobacion(informes: dict[str, dict], controlador: str, comprobacion: str) -> dict:
    informe = informes[controlador]
    if "error" in informe:
        pytest.skip(f"{controlador} no ejecutable: {informe['error']}")
    por_id = {item["id"]: item for item in informe["comprobaciones"]}
    assert comprobacion in por_id, f"{controlador} no informo de {comprobacion}"
    return por_id[comprobacion]


@pytest.mark.parametrize(("controlador", "comprobacion", "_se", "hallazgo"), CASOS)
def test_el_invariante_se_sostiene(
    informes: dict[str, dict], controlador: str, comprobacion: str, _se: bool, hallazgo: str
) -> None:
    dato = _comprobacion(informes, controlador, comprobacion)
    assert dato["ok"] is True, (
        f"{controlador}.{comprobacion} no se sostiene (hallazgo {hallazgo or 'nuevo'}); "
        f"evidencia: {dato['evidencia']}"
    )
