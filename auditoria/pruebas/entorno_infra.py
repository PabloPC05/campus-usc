"""El entorno sintetico de #27: que dice el compose que hace y que acepta el motor.

Tres invariantes de ``INFRA_REMOTO.md`` y ``infra/compose.yaml``: el entorno local lee del
simulador y no del Campus, el simulador puede hacer de Campus en ese entorno, y la imagen se
construye sobre una base fijada. Todo se comprueba sobre el texto de los ficheros del snapshot,
sin construir imagenes ni arrancar contenedores.
"""

from __future__ import annotations

import sys
from pathlib import Path

from auditoria.pruebas import comun

SNAPSHOT = Path(__file__).resolve().parents[2]


def _raiz_infra() -> Path:
    import campus_usc_core

    return Path(campus_usc_core.__file__).resolve().parents[3]


def _servicio_compose(texto: str, nombre: str) -> list[str]:
    """Las lineas del bloque de ``nombre`` dentro de ``services:``, sin dependencias de YAML."""

    lineas = texto.splitlines()
    dentro = False
    sangria = 0
    bloque: list[str] = []
    for linea in lineas:
        if linea.strip() in {f"{nombre}:", f'"{nombre}":'} and linea.startswith("  "):
            dentro = True
            sangria = len(linea) - len(linea.lstrip())
            continue
        if dentro:
            actual = len(linea) - len(linea.lstrip())
            if linea.strip() and actual <= sangria:
                break
            bloque.append(linea)
    return bloque


async def compose_apunta_al_simulador() -> tuple[bool, dict]:
    compose = _raiz_infra() / "infra" / "compose.yaml"
    texto = compose.read_text(encoding="utf-8")
    bloque = _servicio_compose(texto, "mcp")
    url = [linea.strip() for linea in bloque if "USC_MOODLE_URL" in linea]
    simulador = [linea.strip() for linea in bloque if "simulador" in linea]
    return bool(url), {
        "fichero": "infra/compose.yaml",
        "USC_MOODLE_URL_en_el_servicio_mcp": url,
        "menciones_al_simulador": simulador,
        "veredicto": (
            "el servicio mcp no fija USC_MOODLE_URL: el motor usa su valor por defecto y el "
            "depends_on del simulador no cambia a que host se llama"
            if not url
            else "el compose conecta el motor con el simulador"
        ),
    }


async def el_motor_acepta_el_simulador() -> tuple[bool, dict]:
    from campus_usc_core.security import UnsafeUrlError, validate_usc_url

    candidatas = (
        "http://simulador:8081/",
        "http://127.0.0.1:8081/paginas/cursos",
        "https://simulador:443/",
    )
    aceptadas: list[str] = []
    rechazos: dict[str, str] = {}
    for candidata in candidatas:
        try:
            validate_usc_url(candidata)
            aceptadas.append(candidata)
        except UnsafeUrlError as exc:
            rechazos[candidata] = str(exc)
    return bool(aceptadas), {
        "aceptadas": aceptadas,
        "rechazadas": rechazos,
        "veredicto": (
            "la politica de destinos exige https, puerto 443 y host de usc.es/usc.gal, asi que "
            "el simulador no puede ser el Campus del entorno aunque se configure"
            if not aceptadas
            else "hay una URL de simulador aceptada por la politica"
        ),
    }


async def imagen_base_fijada_por_digest() -> tuple[bool, dict]:
    dockerfile = _raiz_infra() / "infra" / "Dockerfile"
    lineas = [
        linea.strip()
        for linea in dockerfile.read_text(encoding="utf-8").splitlines()
        if linea.strip().upper().startswith("FROM ")
    ]
    flotantes = [linea for linea in lineas if "@sha256:" not in linea]
    return not flotantes, {
        "fichero": "infra/Dockerfile",
        "from": lineas,
        "sin_digest": flotantes,
        "nota": "un tag como python:3.13-slim se mueve: la imagen no es reproducible",
    }


def main(argv: list[str] | None = None) -> int:
    comun.comprobar_snapshot()
    return comun.informe(
        "entorno_infra",
        {
            "compose_apunta_al_simulador": compose_apunta_al_simulador,
            "el_motor_acepta_el_simulador": el_motor_acepta_el_simulador,
            "imagen_base_fijada_por_digest": imagen_base_fijada_por_digest,
        },
    )


if __name__ == "__main__":
    sys.exit(main())
