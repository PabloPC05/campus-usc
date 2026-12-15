"""¿Puede el modelo fabricar la aprobacion con lo que el propio servidor le devuelve?

Invariante que afirma ``adapter.py``: el texto del Campus no puede producir una firma y solo
vale una confirmacion directa de la persona. Aqui se comprueba lo que el adaptador mira de
verdad: ``Approval`` es una tupla de tres cadenas y las tres viajan en la respuesta del preview.
Si el cliente MCP es el modelo, el modelo tiene todo lo necesario para "confirmar".
"""

from __future__ import annotations

import dataclasses
import sys

from auditoria.pruebas import comun


async def aprobacion_no_falsificable() -> tuple[bool, dict]:
    mundo = comun.Mundo(scopes=("campus.write.forum",))
    vista = await mundo.adapter.preview(mundo.ana(), "foro.responder", comun.FORO)

    # Lo unico que el adaptador comprueba del Approval son estas tres cadenas, y las tres
    # vienen en la misma respuesta que el cliente acaba de recibir.
    fabricada = comun.aprobacion(vista)
    resultado = await mundo.adapter.execute(
        mundo.ana(),
        "foro.responder",
        comun.FORO,
        confirmation_token=vista["confirmation_token"],
        approval=fabricada,
        idempotency_key="ana-foro-fabricada",
    )
    campos = [campo.name for campo in dataclasses.fields(type(fabricada))]
    return not resultado["ok"], {
        "campos_de_Approval": campos,
        "lo_que_el_cliente_recibe": sorted(
            clave
            for clave in vista
            if clave in {"preview_id", "summary_digest", "confirmation_token"}
        ),
        "escrituras_en_el_campus_ficticio": mundo.provider.write_count(),
        "veredicto": (
            "el adaptador no distingue una confirmacion humana de una fabricada con la "
            "respuesta del preview: no hay firma, nonce de persona ni canal atestiguado"
        ),
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot()
    return comun.informe(
        "escrituras_aprobacion",
        {"aprobacion_no_falsificable": aprobacion_no_falsificable},
    )


if __name__ == "__main__":
    sys.exit(main())
