#!/usr/bin/env python3
"""Construye el ZIP del paquete, byte a byte igual cada vez.

El ZIP no es el instalador: el instalador privado es una carpeta y un catálogo (ver
`assets/INSTALACION.md`). Este ZIP existe para dos usos concretos: entregar el paquete
completo en un solo fichero y, si algún día un partner aprobado lo envía al portal de
OpenAI, tener exactamente el mismo contenido que se validó.

Determinismo: entradas ordenadas, fechas fijas, permisos fijos, `create_system` a 3 (Unix) y
**sin compresión**. Lo último no es pereza: el deflate de cada sistema sale de su propia zlib y
da bytes distintos, así que con `ZIP_DEFLATED` el mismo árbol producía
`ac71baa…` en macOS y `9054be6…` en Windows (medido en la CI de la PR #38). Guardado sin
comprimir, el ZIP depende solo del contenido y de las cabeceras que escribe Python, y son 14 KB:
comparar dos builds vuelve a probar algo.

    python3 packaging/chatgpt/empaquetar.py
    python3 packaging/chatgpt/empaquetar.py --json
    python3 packaging/chatgpt/empaquetar.py --verificar     # construye dos veces y compara
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import tempfile
import zipfile
from pathlib import Path

import validar

AQUI = Path(__file__).resolve().parent
DESTINO = AQUI / "dist"
FECHA = (1980, 1, 1, 0, 0, 0)
EJECUTABLES = frozenset({"runtime/arranque.py"})


def _entradas(paquete: Path) -> list[tuple[str, Path]]:
    entradas = [
        (ruta.relative_to(paquete).as_posix(), ruta)
        for ruta in sorted(paquete.rglob("*"))
        if ruta.is_file() and validar.viaja(ruta, paquete)
    ]
    return sorted(entradas, key=lambda par: par[0])


def construir(paquete: Path, destino: Path) -> tuple[Path, str]:
    manifiesto = json.loads((paquete / "plugin.json").read_text(encoding="utf-8"))
    zip_ruta = destino / f"{manifiesto['name']}-chatgpt-{manifiesto['version']}.zip"
    destino.mkdir(parents=True, exist_ok=True)

    with zipfile.ZipFile(zip_ruta, "w", compression=zipfile.ZIP_STORED) as zipf:
        for arcname, ruta in _entradas(paquete):
            info = zipfile.ZipInfo(arcname, date_time=FECHA)
            info.create_system = 3  # Unix, para que Windows produzca los mismos bytes
            info.external_attr = (0o755 if arcname in EJECUTABLES else 0o644) << 16
            info.compress_type = zipfile.ZIP_STORED
            zipf.writestr(info, ruta.read_bytes())

    resumen = hashlib.sha256(zip_ruta.read_bytes()).hexdigest()
    return zip_ruta, resumen


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Empaqueta el paquete de ChatGPT Desktop.")
    parser.add_argument("--paquete", type=Path, default=AQUI)
    parser.add_argument("--destino", type=Path, default=DESTINO)
    parser.add_argument("--json", action="store_true")
    parser.add_argument(
        "--verificar",
        action="store_true",
        help="construye dos veces en carpetas distintas y exige el mismo sha256",
    )
    argumentos = parser.parse_args(argv)

    paquete = argumentos.paquete.resolve()
    if not paquete.is_dir():
        print(f"no existe la carpeta {paquete}", file=sys.stderr)
        return 2

    ruta, resumen = construir(paquete, argumentos.destino.resolve())
    salida = {
        "zip": str(ruta),
        "sha256": resumen,
        "bytes": ruta.stat().st_size,
        "ficheros": len(_entradas(paquete)),
        "reproducible": None,
    }

    codigo = 0
    if argumentos.verificar:
        with tempfile.TemporaryDirectory() as tmp:
            _, segundo = construir(paquete, Path(tmp))
        salida["reproducible"] = segundo == resumen
        if not salida["reproducible"]:
            print(
                f"dos builds del mismo árbol dan hashes distintos: {resumen} != {segundo}",
                file=sys.stderr,
            )
            codigo = 1

    if argumentos.json:
        print(json.dumps(salida, ensure_ascii=False, indent=2))
    else:
        print(f"zip      {ruta}")
        print(f"sha256   {resumen}")
        print(f"bytes    {salida['bytes']}")
        print(f"ficheros {salida['ficheros']}")
        if salida["reproducible"] is not None:
            print(f"repetible {'sí' if salida['reproducible'] else 'NO'}")
        if codigo:
            print(
                "El ZIP no es repetible: revisa fechas, permisos y orden de las entradas.",
                file=sys.stderr,
            )
    return codigo


if __name__ == "__main__":
    raise SystemExit(main())
