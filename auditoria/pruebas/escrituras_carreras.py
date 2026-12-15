"""Carreras entre la vista previa y la escritura: version fuera del cerrojo.

Invariante que afirma ``adapter.py``: el ``resource_version`` visto en el preview se comprueba
antes de ejecutar y un recurso que se movio se convierte en conflicto. Aqui se comprueba donde
ocurre esa comprobacion respecto al cerrojo:

* mismo principal y mismo recurso: el cerrojo de ``concurrency.py`` rechaza el solape (bien);
* dos principales sobre el mismo recurso: no se serializan y la version se lee **antes** de
  tomar el cerrojo, asi que una escritura concurrente deja pasar la comprobacion.
"""

from __future__ import annotations

import asyncio
import sys

from campus_usc_core.remote_writes.errors import RemoteWriteError

from auditoria.pruebas import comun

RECURSO = "course:101/forum:2001/post:2101"


async def mismo_principal_sin_solape() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.forum",))
    ana = mundo.ana()
    primera = await mundo.adapter.preview(ana, "foro.responder", comun.FORO)
    segunda = await mundo.adapter.preview(ana, "foro.responder", comun.FORO)

    dentro = asyncio.Event()
    seguir = asyncio.Event()
    original = mundo.provider.execute

    async def execute_lento(**kwargs):
        dentro.set()
        await seguir.wait()
        return await original(**kwargs)

    mundo.provider.execute = execute_lento  # type: ignore[method-assign]
    tarea = asyncio.create_task(
        mundo.adapter.execute(
            ana,
            "foro.responder",
            comun.FORO,
            confirmation_token=primera["confirmation_token"],
            approval=comun.aprobacion(primera),
            idempotency_key="ana-solape-0001",
        )
    )
    await dentro.wait()
    rechazo = ""
    try:
        await mundo.adapter.execute(
            ana,
            "foro.responder",
            comun.FORO,
            confirmation_token=segunda["confirmation_token"],
            approval=comun.aprobacion(segunda),
            idempotency_key="ana-solape-0002",
        )
    except RemoteWriteError as exc:
        rechazo = type(exc).__name__
    seguir.set()
    await tarea
    return rechazo == "ResourceConflict", {
        "rechazo_del_segundo": rechazo,
        "escrituras": mundo.provider.write_count(RECURSO),
        "nota": "el cerrojo por (principal, recurso) es fail-fast y protege el solape",
    }


async def version_revisada_dentro_del_cerrojo() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.forum",))
    ana, luis = mundo.ana(), mundo.luis()
    vista_ana = await mundo.adapter.preview(ana, "foro.responder", comun.FORO)
    vista_luis = await mundo.adapter.preview(luis, "foro.responder", comun.FORO)

    # La ventana real: B lee la version antes de entrar al cerrojo y A escribe en medio.
    estado: dict[str, object] = {"armado": True, "leido": None}
    leyo = asyncio.Event()
    continuar = asyncio.Event()
    original_version = mundo.provider.version

    async def version_con_ventana(resource: str):
        valor = await original_version(resource)
        if estado["armado"] and resource == RECURSO:
            estado["armado"] = False
            estado["leido"] = valor
            leyo.set()
            await continuar.wait()
        return valor

    mundo.provider.version = version_con_ventana  # type: ignore[method-assign]
    tarea_luis = asyncio.create_task(
        mundo.adapter.execute(
            luis,
            "foro.responder",
            comun.FORO,
            confirmation_token=vista_luis["confirmation_token"],
            approval=comun.aprobacion(vista_luis),
            idempotency_key="luis-carrera-0001",
        )
    )
    await leyo.wait()
    resultado_ana = await mundo.adapter.execute(
        ana,
        "foro.responder",
        comun.FORO,
        confirmation_token=vista_ana["confirmation_token"],
        approval=comun.aprobacion(vista_ana),
        idempotency_key="ana-carrera-0001",
    )
    continuar.set()
    resultado_luis = await tarea_luis

    escrituras = mundo.provider.write_count(RECURSO)
    return escrituras == 1, {
        "version_en_la_vista_previa": vista_luis["resource_version"],
        "version_leida_por_luis_antes_del_cerrojo": estado["leido"],
        "ana_escribio": resultado_ana["ok"],
        "luis_escribio": resultado_luis["ok"],
        "version_que_luis_reporta": resultado_luis.get("resource_version"),
        "escrituras_sobre_el_recurso": escrituras,
        "veredicto": (
            "la version se comprueba fuera del cerrojo y el proveedor no hace escritura "
            "condicional: dos escrituras sobre la misma version de partida pasan las dos"
            if escrituras > 1
            else "la comprobacion se sostuvo en este intercalado"
        ),
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot()
    return comun.informe(
        "escrituras_carreras",
        {
            "mismo_principal_sin_solape": mismo_principal_sin_solape,
            "version_revisada_dentro_del_cerrojo": version_revisada_dentro_del_cerrojo,
        },
    )


if __name__ == "__main__":
    sys.exit(main())
