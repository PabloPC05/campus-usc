"""Contrato entre la base multiusuario (#24) y el adaptador de escrituras (#25).

Tres invariantes que las dos ramas afirman por separado:

* el contrato de escritura que publica #24 (``WriteProvider.apply``) es el que #25 implementa;
* el servidor multiusuario lee con el motor que ya existe, no con una copia;
* el aislamiento por principal se sostiene en la capa que #24 si trae.
"""

from __future__ import annotations

import inspect
import sys
from pathlib import Path

from auditoria.pruebas import comun


def _firma(funcion: object) -> dict:
    firma = inspect.signature(funcion)  # type: ignore[arg-type]
    return {
        "corrutina": inspect.iscoroutinefunction(funcion),
        "parametros": list(firma.parameters),
    }


async def contrato_de_escritura_compatible() -> tuple[bool, dict]:
    from campus_usc_core.remote_writes import RemoteWriteAdapter
    from campus_usc_remote.contract import WriteIntent, WriteProvider

    previsto = _firma(WriteProvider.apply)
    real_preview = _firma(RemoteWriteAdapter.preview)
    real_execute = _firma(RemoteWriteAdapter.execute)
    faltan = {
        "adjuntos": "attachments" in previsto["parametros"],
        "clave_de_idempotencia": "idempotency_key" in previsto["parametros"],
        "aprobacion": "approval" in previsto["parametros"],
        "caducidad": any("token" in nombre for nombre in previsto["parametros"]),
    }
    compatible = previsto["corrutina"] == real_execute["corrutina"] and not any(faltan.values())
    return compatible, {
        "#24 WriteProvider.apply": previsto,
        "#25 preview": real_preview,
        "#25 execute": real_execute,
        "#24 escribe el intent": sorted(
            campo for campo in getattr(WriteIntent, "__dataclass_fields__", {})
        ),
        "lo_que_el_contrato_de_#24_no_tiene": faltan,
        "veredicto": (
            "las dos ramas declaran contratos distintos: una funcion sincrona sin adjuntos, "
            "idempotencia ni caducidad frente a preview/execute asincronos con ticket, "
            "aprobacion y huella de permisos"
            if not compatible
            else "el contrato de #24 puede implementarse con #25 tal cual"
        ),
    }


async def servidor_multiusuario_reutiliza_el_motor() -> tuple[bool, dict]:
    import campus_usc_remote

    raiz = Path(campus_usc_remote.__file__).parent
    importaciones: list[str] = []
    for fichero in sorted(raiz.glob("*.py")):
        for numero, linea in enumerate(fichero.read_text(encoding="utf-8").splitlines(), 1):
            limpia = linea.strip()
            if "campus_usc_core" in limpia and (
                limpia.startswith("from ") or limpia.startswith("import ")
            ):
                importaciones.append(f"{fichero.name}:{numero}: {limpia}")
    solo_dominio = all("campus_usc_core.domain" in linea for linea in importaciones)
    return not solo_dominio, {
        "importaciones_del_motor": importaciones,
        "ficheros_del_servidor": sorted(fichero.name for fichero in raiz.glob("*.py")),
        "veredicto": (
            "el servidor multiusuario no lee con el motor: define su propio contrato de lectura "
            "y lo alimenta con fixtures, asi que integrarlo exige o duplicar la lectura o "
            "convertir el motor a ese contrato"
            if solo_dominio
            else "hay una ruta de lectura del servidor que usa el motor"
        ),
    }


async def aislamiento_entre_principales() -> tuple[bool, dict]:
    from campus_usc_remote.contract import Principal, PrincipalNotFound, ResourceNotFound
    from campus_usc_remote.fixtures import ALFA, BETA, PRINCIPALS
    from campus_usc_remote.isolation import PrincipalCache, PrincipalRegistry
    from campus_usc_remote.simulated import SimulatedReadProvider

    directorio = PrincipalRegistry(
        SimulatedReadProvider(),
        {
            identificador: Principal(principal_id=identificador, display_name=nombre)
            for identificador, nombre in PRINCIPALS.items()
        },
    )
    alfa = directorio.resolve(ALFA)
    beta = directorio.resolve(BETA)
    proveedor = directorio.provider_for(alfa)

    cursos_alfa = {curso["id"] for curso in proveedor.courses(alfa)}
    cursos_beta = {curso["id"] for curso in proveedor.courses(beta)}
    ajeno = next(iter(cursos_beta))
    cruzado = ""
    try:
        proveedor.course_contents(alfa, ajeno)
    except ResourceNotFound:
        cruzado = "ResourceNotFound"
    desconocido = ""
    try:
        directorio.resolve("no-existe")
    except PrincipalNotFound:
        desconocido = "PrincipalNotFound"

    cache = PrincipalCache()
    cache.put(alfa, "https://mcp.example.invalid/mcp", "list_courses", ["cursos-de-alfa"])
    visto_por_beta = cache.get(beta, "https://mcp.example.invalid/mcp", "list_courses")
    return (
        not (cursos_alfa & cursos_beta)
        and cruzado == "ResourceNotFound"
        and desconocido == "PrincipalNotFound"
        and visto_por_beta is None
    ), {
        "cursos_de_alfa": sorted(cursos_alfa),
        "cursos_de_beta": sorted(cursos_beta),
        "curso_ajeno_pedido_por_alfa": cruzado,
        "principal_desconocido": desconocido,
        "cache_de_alfa_visto_por_beta": visto_por_beta,
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot("campus_usc_core", "campus_usc_remote")
    return comun.informe(
        "contrato_multiusuario",
        {
            "contrato_de_escritura_compatible": contrato_de_escritura_compatible,
            "servidor_multiusuario_reutiliza_el_motor": servidor_multiusuario_reutiliza_el_motor,
            "aislamiento_entre_principales": aislamiento_entre_principales,
        },
    )


if __name__ == "__main__":
    sys.exit(main())
