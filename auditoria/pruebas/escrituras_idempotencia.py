"""Idempotencia: que entra en la identidad de una peticion y a quien pertenece la clave.

Invariante que afirma ``idempotency.py``: una ``(principal, accion, clave)`` produce como mucho
una escritura y la misma clave con otro contenido es un error, no un silencio. Aqui se comprueba
si el digest que guarda la reserva incluye los adjuntos (no los incluye) y si la clave que llega
al proveedor esta separada por principal (no lo esta).
"""

from __future__ import annotations

import sys

from campus_usc_core.remote_writes import SyntheticAttachment
from campus_usc_core.remote_writes.errors import RemoteWriteError

from auditoria.pruebas import comun

UNO = SyntheticAttachment("uno.txt", b"contenido uno")
DOS = SyntheticAttachment("dos.txt", b"contenido dos")


async def misma_clave_mismo_contenido_no_reescribe() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.assignment",))
    ana = mundo.ana()
    vista = await mundo.adapter.preview(
        ana, "entrega.reemplazar_archivos", comun.ENTREGA_4001, attachments=[UNO]
    )
    primera = await mundo.adapter.execute(
        ana,
        "entrega.reemplazar_archivos",
        comun.ENTREGA_4001,
        confirmation_token=vista["confirmation_token"],
        approval=comun.aprobacion(vista),
        idempotency_key="ana-entrega-0001",
        attachments=[UNO],
    )
    # Un reintento real vuelve a pedir vista previa: el ticket anterior ya se gasto.
    otra_vista = await mundo.adapter.preview(
        ana, "entrega.reemplazar_archivos", comun.ENTREGA_4001, attachments=[UNO]
    )
    repetida = await mundo.adapter.execute(
        ana,
        "entrega.reemplazar_archivos",
        comun.ENTREGA_4001,
        confirmation_token=otra_vista["confirmation_token"],
        approval=comun.aprobacion(otra_vista),
        idempotency_key="ana-entrega-0001",
        attachments=[UNO],
    )
    return mundo.provider.write_count() == 1 and repetida["replayed"], {
        "primera": primera["outcome"],
        "repetida": repetida["outcome"],
        "replayed": repetida["replayed"],
        "escrituras": mundo.provider.write_count(),
    }


async def misma_clave_otros_adjuntos_es_conflicto() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.assignment",))
    ana = mundo.ana()
    primera = await mundo.adapter.preview(
        ana, "entrega.reemplazar_archivos", comun.ENTREGA_4001, attachments=[UNO]
    )
    await mundo.adapter.execute(
        ana,
        "entrega.reemplazar_archivos",
        comun.ENTREGA_4001,
        confirmation_token=primera["confirmation_token"],
        approval=comun.aprobacion(primera),
        idempotency_key="ana-entrega-0002",
        attachments=[UNO],
    )
    segunda = await mundo.adapter.preview(
        ana, "entrega.reemplazar_archivos", comun.ENTREGA_4001, attachments=[DOS]
    )
    conflicto = ""
    respuesta: dict = {}
    try:
        resultado = await mundo.adapter.execute(
            ana,
            "entrega.reemplazar_archivos",
            comun.ENTREGA_4001,
            confirmation_token=segunda["confirmation_token"],
            approval=comun.aprobacion(segunda),
            idempotency_key="ana-entrega-0002",
            attachments=[DOS],
        )
        respuesta = {
            "ok": resultado["ok"],
            "outcome": resultado["outcome"],
            "replayed": resultado["replayed"],
            "detalle": resultado["detail"].get("attachments"),
        }
    except RemoteWriteError as exc:
        conflicto = type(exc).__name__
    escrituras = mundo.provider.write_count()
    return conflicto != "", {
        "segundo_intento": conflicto or respuesta,
        "escrituras": escrituras,
        "adjuntos_que_llegaron_al_campus": [
            item["filename"] for item in mundo.provider.writes[0]["attachments"]
        ],
        "veredicto": (
            "la clave no cubre los adjuntos: el segundo envio se responde como aplicado y no "
            "se envia nada, sin conflicto ni aviso"
            if not conflicto and escrituras == 1
            else "la clave cubre el contenido completo"
        ),
    }


async def clave_de_idempotencia_por_principal() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.forum",))
    ana, luis = mundo.ana(), mundo.luis()
    misma_clave = "clave-elegida-por-el-cliente"

    vista_luis = await mundo.adapter.preview(luis, "foro.responder", comun.FORO)
    await mundo.adapter.execute(
        luis,
        "foro.responder",
        comun.FORO,
        confirmation_token=vista_luis["confirmation_token"],
        approval=comun.aprobacion(vista_luis),
        idempotency_key=misma_clave,
    )
    vista_ana = await mundo.adapter.preview(ana, "foro.responder", comun.FORO)
    resultado_ana = await mundo.adapter.execute(
        ana,
        "foro.responder",
        comun.FORO,
        confirmation_token=vista_ana["confirmation_token"],
        approval=comun.aprobacion(vista_ana),
        idempotency_key=misma_clave,
    )
    autores = [item["idempotency_key"] for item in mundo.provider.writes]
    return mundo.provider.write_count() == 2, {
        "respuesta_a_ana": {
            "ok": resultado_ana["ok"],
            "outcome": resultado_ana["outcome"],
            "replayed": resultado_ana["replayed"],
        },
        "escrituras": mundo.provider.write_count(),
        "claves_vistas_por_el_proveedor": autores,
        "veredicto": (
            "el proveedor indexa solo por la clave del cliente: la escritura de Ana se "
            "descarta como duplicado de la de Luis y se le responde ok"
            if mundo.provider.write_count() == 1
            else "cada principal tiene su propia clave en el proveedor"
        ),
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot()
    return comun.informe(
        "escrituras_idempotencia",
        {
            "misma_clave_mismo_contenido_no_reescribe": misma_clave_mismo_contenido_no_reescribe,
            "misma_clave_otros_adjuntos_es_conflicto": misma_clave_otros_adjuntos_es_conflicto,
            "clave_de_idempotencia_por_principal": clave_de_idempotencia_por_principal,
        },
    )


if __name__ == "__main__":
    sys.exit(main())
