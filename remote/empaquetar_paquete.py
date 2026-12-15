"""Empaqueta el ejemplo en un ZIP reproducible, solo si la validación pasa.

El ZIP es el formato que se sube al portal de plugins; aquí se genera en local
para comprobar que dos ejecuciones dan los mismos bytes. No se sube a ningún
sitio y no contiene secretos.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import zipfile
from pathlib import Path

from validar_paquete import validar_paquete

FECHA_FIJA = (1980, 1, 1, 0, 0, 0)


def ficheros_del_paquete(paquete: Path) -> list[Path]:
    """Lista los ficheros en orden estable y deja fuera cachés de Python."""

    return sorted(
        ruta
        for ruta in paquete.rglob("*")
        if ruta.is_file()
        and "__pycache__" not in ruta.parts
        and ruta.suffix not in {".pyc", ".pyo"}
    )


def construir_zip(paquete: Path, destino: Path) -> Path:
    """Escribe el ZIP con fechas y permisos fijos para que sea reproducible."""

    destino.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(
        destino, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9
    ) as archivo:
        for ruta in ficheros_del_paquete(paquete):
            info = zipfile.ZipInfo(str(ruta.relative_to(paquete)), date_time=FECHA_FIJA)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 0
            info.external_attr = 0o644 << 16
            archivo.writestr(info, ruta.read_bytes())
    return destino


def sha256(ruta: Path) -> str:
    return hashlib.sha256(ruta.read_bytes()).hexdigest()


def nombre_por_defecto(paquete: Path) -> str:
    manifiesto = json.loads((paquete / "plugin.json").read_text(encoding="utf-8"))
    return f"{manifiesto['name']}-{manifiesto['version']}.zip"


def main(argv: list[str] | None = None) -> int:
    analizador = argparse.ArgumentParser(
        description="Genera el ZIP reproducible del paquete de ejemplo."
    )
    analizador.add_argument("paquete", type=Path, help="Directorio del paquete.")
    analizador.add_argument(
        "--salida", type=Path, help="Ruta del ZIP; por defecto dist/<nombre>.zip."
    )
    analizador.add_argument(
        "--sin-validar", action="store_true", help="No valida antes de empaquetar (no recomendado)."
    )
    opciones = analizador.parse_args(argv)

    if not opciones.sin_validar:
        errores = [
            hallazgo for hallazgo in validar_paquete(opciones.paquete) if hallazgo.nivel == "error"
        ]
        if errores:
            for hallazgo in errores:
                print(f"ERROR {hallazgo.codigo:34} {hallazgo.ruta}: {hallazgo.mensaje}")
            print(f"\nNo se empaqueta: {len(errores)} errores.")
            return 1

    destino = opciones.salida or (
        opciones.paquete.parent / "dist" / nombre_por_defecto(opciones.paquete)
    )
    construir_zip(opciones.paquete, destino)
    total = len(ficheros_del_paquete(opciones.paquete))
    print(f"{destino} ({destino.stat().st_size} bytes, {total} ficheros)")
    print(f"sha256 {sha256(destino)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
