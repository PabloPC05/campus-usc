"""Utilidades comunes de los controladores: mundo sintetico, resultados y comprobaciones."""

from __future__ import annotations

import json
from collections.abc import Awaitable, Callable, Mapping, Sequence
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from campus_usc_core.remote_writes import Principal


def comprobar_snapshot(*modulos: str, raiz_repo: str | None = None) -> dict[str, str]:
    """Falla si lo importado no viene de las raices de snapshot que declara ``lote.py``.

    Un ``PYTHONPATH`` mal puesto resuelve al checkout editable y la auditoria acaba midiendo
    otro arbol sin avisar. Por eso la comprobacion es positiva: la ruta tiene que empezar por
    una de las raices auditadas, no basta con que no sea el arbol de trabajo.
    """

    import importlib
    import os

    raices = [ruta for ruta in os.getenv("AUDITORIA_SNAPSHOTS", "").split(os.pathsep) if ruta]
    if not raices:
        raise SystemExit(
            "Falta AUDITORIA_SNAPSHOTS: ejecuta el controlador desde auditoria/lote.py para que "
            "se audite el SHA fijado y no lo que haya instalado."
        )
    resueltos: dict[str, str] = {}
    for nombre in modulos or ("campus_usc_core",):
        modulo = importlib.import_module(nombre)
        ruta = getattr(modulo, "__file__", "") or ""
        if not any(ruta.startswith(raiz) for raiz in raices):
            raise SystemExit(
                f"{nombre} se resolvio en {ruta!r}, fuera de los snapshots auditados "
                f"({raices}); revisa PYTHONPATH antes de creer cualquier resultado."
            )
        if raiz_repo and ruta.startswith(raiz_repo):
            raise SystemExit(f"{nombre} viene del arbol de trabajo ({ruta!r})")
        resueltos[nombre] = ruta
    return resueltos


class Mundo:
    """Un adaptador de escrituras con dos estudiantes ficticios y un campus en memoria."""

    def __init__(
        self,
        *,
        scopes: Sequence[str] = (),
        prefijo: str = "",
        quota: Any | None = None,
    ) -> None:
        from campus_usc_core.remote_writes import (
            AuthorizationService,
            Principal,
            RemoteWriteAdapter,
            SimulatedWriteProvider,
        )

        self.provider = SimulatedWriteProvider()
        self.authorizer = AuthorizationService()
        self.adapter = RemoteWriteAdapter(self.provider, authorizer=self.authorizer, quota=quota)
        self._scopes = tuple(scopes)
        self._prefijo = prefijo
        self.principals = {
            "ana": Principal("sim", "ana"),
            "luis": Principal("sim", "luis"),
        }
        for scope in self._scopes:
            for quien in self.principals.values():
                self.authorizer.grant(quien, scope, self._prefijo)

    def ana(self) -> Principal:
        return self.principals["ana"]

    def luis(self) -> Principal:
        return self.principals["luis"]


FORO = {
    "course_id": 101,
    "forum_id": 2001,
    "parent_post_id": 2101,
    "message": "Respuesta sintetica: TEXTO-QUE-NO-DEBE-SALIR-EN-LA-AUDITORIA.",
    "subject": None,
    "group_id": 0,
}

ENTREGA_4001 = {"assignment_id": 4001, "course_module_id": None}
ENTREGA_4501 = {"assignment_id": None, "course_module_id": 4501}


def aprobacion(vista: Mapping[str, Any]) -> Any:
    """La aprobacion que la superficie construye con lo que el preview devuelve."""

    from campus_usc_core.remote_writes import Approval

    return Approval("user_direct", vista["preview_id"], vista["summary_digest"])


#: Prefijo de la linea que ``lote.py`` busca: lo que imprima el codigo auditado no la rompe.
MARCA = "AUDITORIA_JSON "

Comprobacion = Callable[[], Awaitable[tuple[bool, dict[str, Any]]]]


def informe(nombre: str, comprobaciones: Mapping[str, Comprobacion]) -> int:
    """Ejecuta las comprobaciones, imprime el JSON y devuelve 0 solo si todas se sostienen."""

    import asyncio

    resultados = []
    for identificador, funcion in comprobaciones.items():
        try:
            ok, evidencia = asyncio.run(funcion())
        except Exception as exc:  # noqa: BLE001 - el controlador informa, no revienta
            ok, evidencia = False, {"error": type(exc).__name__, "detalle": str(exc)[:400]}
        resultados.append({"id": identificador, "ok": bool(ok), "evidencia": evidencia})
    print(MARCA + json.dumps({"controlador": nombre, "comprobaciones": resultados}))
    return 0 if all(item["ok"] for item in resultados) else 1
