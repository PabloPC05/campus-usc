"""Limites: cuota de adjuntos, vida de un ticket y contenido de la auditoria.

Invariantes que afirman ``attachments.py``, ``tickets.py`` y ``audit.py``: la cuota se comprueba
antes de que exista una confirmacion, un ticket se gasta una sola vez y la auditoria no guarda
contenido del alumno. Aqui se comprueba cada uno con el simulador, sin red.
"""

from __future__ import annotations

import asyncio
import sys

from campus_usc_core.remote_writes import AttachmentQuota, SyntheticAttachment
from campus_usc_core.remote_writes.errors import ConfirmationError
from campus_usc_core.remote_writes.tickets import MAX_PENDING_PER_PRINCIPAL, TicketAuthority

from auditoria.pruebas import comun


def _megas(cantidad: int, relleno: str) -> SyntheticAttachment:
    return SyntheticAttachment(f"{relleno}.txt", relleno.encode() * (cantidad * 1024 * 1024))


async def cuota_no_se_sobrepasa_en_concurrencia() -> tuple[bool, dict]:
    cuota = AttachmentQuota(limit=3 * 1024 * 1024)
    mundo = comun.Mundo(scopes=("campus.write.assignment",), quota=cuota)
    ana = mundo.ana()
    tanda = [_megas(1, "a"), _megas(1, "b")]

    vista_4001 = await mundo.adapter.preview(
        ana, "entrega.reemplazar_archivos", comun.ENTREGA_4001, attachments=tanda
    )
    vista_4501 = await mundo.adapter.preview(
        ana, "entrega.reemplazar_archivos", comun.ENTREGA_4501, attachments=tanda
    )

    # Las dos ejecuciones pasan la comprobacion de cuota antes de que ninguna la consuma.
    entrados = {"n": 0}
    ambos = asyncio.Event()
    original = mundo.provider.execute

    async def execute_sincronizado(**kwargs):
        entrados["n"] += 1
        if entrados["n"] < 2:
            await ambos.wait()
        else:
            ambos.set()
        return await original(**kwargs)

    mundo.provider.execute = execute_sincronizado  # type: ignore[method-assign]
    primera, segunda = await asyncio.gather(
        mundo.adapter.execute(
            ana,
            "entrega.reemplazar_archivos",
            comun.ENTREGA_4001,
            confirmation_token=vista_4001["confirmation_token"],
            approval=comun.aprobacion(vista_4001),
            idempotency_key="cuota-4001-0001",
            attachments=tanda,
        ),
        mundo.adapter.execute(
            ana,
            "entrega.reemplazar_archivos",
            comun.ENTREGA_4501,
            confirmation_token=vista_4501["confirmation_token"],
            approval=comun.aprobacion(vista_4501),
            idempotency_key="cuota-4501-0001",
            attachments=tanda,
        ),
    )
    usado = cuota.describe().get(ana.key, 0)
    return usado <= 3 * 1024 * 1024, {
        "aplicadas": [primera["ok"], segunda["ok"]],
        "bytes_consumidos": usado,
        "limite": 3 * 1024 * 1024,
        "excedido_por": max(0, usado - 3 * 1024 * 1024),
        "veredicto": (
            "la cuota se mira antes de escribir y se cobra despues: dos peticiones simultaneas "
            "pasan las dos y el principal queda por encima de su limite"
            if usado > 3 * 1024 * 1024
            else "la cuota se respeto"
        ),
    }


async def ticket_de_un_solo_uso_entre_procesos() -> tuple[bool, dict]:
    secreto = b"clave-hmac-de-un-despliegue-con-varios-workers"
    proceso_uno = TicketAuthority(secret=secreto, ttl_seconds=120)
    proceso_dos = TicketAuthority(secret=secreto, ttl_seconds=120)
    from campus_usc_core.remote_writes import Principal

    ana = Principal("sim", "ana")
    ticket = proceso_uno.issue(
        ana,
        action="foro.responder",
        scope="campus.write.forum",
        resource="course:101/forum:2001/post:2101",
        payload_digest="a" * 64,
        attachment_digest="",
        authorization="b" * 64,
        summary_digest="c" * 64,
        resource_version=3,
        destructive=False,
    )
    proceso_uno.consume(proceso_uno.verify(ana, ticket.token))
    segundo_uso = ""
    try:
        proceso_dos.consume(proceso_dos.verify(ana, ticket.token))
    except ConfirmationError:
        segundo_uso = "ConfirmationError"
    return segundo_uso != "", {
        "segundo_worker": segundo_uso or "acepto el ticket",
        "nota": (
            "el nonce gastado vive en memoria del proceso; con la clave HMAC compartida que el "
            "propio modulo recomienda, cada worker puede gastar el mismo ticket una vez"
        ),
    }


async def confirmaciones_pendientes_acotadas() -> tuple[bool, dict]:
    autoridad = TicketAuthority(ttl_seconds=120)
    from campus_usc_core.remote_writes import Principal

    ana = Principal("sim", "ana")
    for indice in range(MAX_PENDING_PER_PRINCIPAL):
        autoridad.issue(
            ana,
            action="foro.responder",
            scope="campus.write.forum",
            resource="course:101/forum:2001/post:2101",
            payload_digest=f"{indice:064x}",
            attachment_digest="",
            authorization="b" * 64,
            summary_digest=f"{indice + 1:064x}",
            resource_version=3,
            destructive=False,
        )
    rechazo = ""
    try:
        autoridad.issue(
            ana,
            action="foro.responder",
            scope="campus.write.forum",
            resource="course:101/forum:2001/post:2101",
            payload_digest="f" * 64,
            attachment_digest="",
            authorization="b" * 64,
            summary_digest="e" * 64,
            resource_version=3,
            destructive=False,
        )
    except ConfirmationError:
        rechazo = "ConfirmationError"
    return rechazo != "", {
        "limite": MAX_PENDING_PER_PRINCIPAL,
        "rechazo_al_superar": rechazo or "ninguno",
    }


async def auditoria_sin_contenido() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.forum",))
    ana = mundo.ana()
    vista = await mundo.adapter.preview(ana, "foro.responder", comun.FORO)
    await mundo.adapter.execute(
        ana,
        "foro.responder",
        comun.FORO,
        confirmation_token=vista["confirmation_token"],
        approval=comun.aprobacion(vista),
        idempotency_key="ana-auditoria-0001",
    )
    registros = [registro.describe() for registro in mundo.adapter.audit.records()]
    texto = str(registros)
    marcador = "TEXTO-QUE-NO-DEBE-SALIR-EN-LA-AUDITORIA"
    return marcador not in texto, {
        "registros": len(registros),
        "contiene_el_texto_del_alumno": marcador in texto,
        "campos_de_un_registro": sorted(registros[0]) if registros else [],
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot()
    return comun.informe(
        "escrituras_limites",
        {
            "cuota_no_se_sobrepasa_en_concurrencia": cuota_no_se_sobrepasa_en_concurrencia,
            "ticket_de_un_solo_uso_entre_procesos": ticket_de_un_solo_uso_entre_procesos,
            "confirmaciones_pendientes_acotadas": confirmaciones_pendientes_acotadas,
            "auditoria_sin_contenido": auditoria_sin_contenido,
        },
    )


if __name__ == "__main__":
    sys.exit(main())
