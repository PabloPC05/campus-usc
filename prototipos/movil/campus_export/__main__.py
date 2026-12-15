"""Demostración de la exportación explícita desde la línea de órdenes.

Imita lo que hará la hoja de compartir: se le pasan los archivos que la persona eligió y
devuelve la carga para el asistente, sin abrir nada ni conectarse a ningún sitio.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from .carga import ArchivoCompartido, CargaInvalida, construir_carga, resumen_para_pegar
from .limpieza import SecretoEnLaCarga

TIPOS = ("texto", "markdown", "html", "url")
INTENCIONES = ("resumir", "explicar", "comparar", "guardar")


def _argumentos(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="campus-export",
        description="Convierte lo que compartes del Campus en una carga limpia para tu asistente.",
    )
    parser.add_argument("--archivo", action="append", default=[], metavar="RUTA")
    parser.add_argument("--tipo", choices=TIPOS, default="texto")
    parser.add_argument("--intencion", choices=INTENCIONES, default="resumir")
    parser.add_argument("--curso", default=None)
    parser.add_argument("--asignatura", default=None)
    parser.add_argument("--json", action="store_true", help="imprime solo la carga, sin el resumen")
    return parser.parse_args(argv)


def _leer(ruta: str, tipo: str) -> ArchivoCompartido:
    if tipo == "url":
        return ArchivoCompartido(nombre=Path(ruta).name or "enlace", tipo="url", contenido=ruta)
    archivo = Path(ruta)
    if not archivo.is_file():
        raise CargaInvalida(f"no existe el archivo: {archivo.name}")
    try:
        contenido = archivo.read_text(encoding="utf-8")
    except UnicodeDecodeError as exc:
        raise CargaInvalida(
            f"«{archivo.name}» no es texto UTF-8; el prototipo no lee PDF todavía"
        ) from exc
    return ArchivoCompartido(nombre=archivo.name, tipo=tipo, contenido=contenido)


def main(argv: list[str] | None = None) -> int:
    args = _argumentos(argv)
    try:
        archivos = [_leer(ruta, args.tipo) for ruta in args.archivo]
        carga = construir_carga(
            archivos,
            intencion=args.intencion,
            curso=args.curso,
            asignatura=args.asignatura,
        )
    except (CargaInvalida, SecretoEnLaCarga) as exc:
        print(str(exc), file=sys.stderr)
        return 2
    if not args.json:
        print(resumen_para_pegar(carga))
        print()
    print(json.dumps(carga, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
