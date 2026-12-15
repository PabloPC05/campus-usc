"""Genera los iconos PNG del sitio, sin dependencias ni servicios externos.

Uso:

    python3 web/herramientas/iconos.py

Escribe tres archivos en `web/sitio/iconos/`:

- `icono-192.png` y `icono-512.png`, con la marca sobre fondo redondeado y
  transparencia en las esquinas, para el manifiesto de la aplicación web;
- `apple-touch-icon.png` (180 × 180) a sangre, porque iOS pinta de negro la
  transparencia de su icono de pantalla de inicio.

La marca es propia: un signo de terminal y una línea, en verde azulado. No usa
colores, escudos ni tipografías de la USC.
"""

from __future__ import annotations

import struct
import zlib
from pathlib import Path

AQUI = Path(__file__).resolve().parent
DESTINO = AQUI.parent / "sitio" / "iconos"

VERDE = (15, 107, 98)
CLARO = (250, 249, 246)

# Geometría en coordenadas normalizadas (0..1), para que escale sin cambios.
RADIO = 0.235
GROSOR = 0.088
TRAZOS = (
    ((0.30, 0.31), (0.51, 0.50)),
    ((0.51, 0.50), (0.30, 0.69)),
    ((0.575, 0.69), (0.75, 0.69)),
)


def _distancia_al_segmento(px, py, ax, ay, bx, by):
    dx, dy = bx - ax, by - ay
    largo = dx * dx + dy * dy
    if largo == 0:
        return ((px - ax) ** 2 + (py - ay) ** 2) ** 0.5
    t = ((px - ax) * dx + (py - ay) * dy) / largo
    t = max(0.0, min(1.0, t))
    return ((px - (ax + t * dx)) ** 2 + (py - (ay + t * dy)) ** 2) ** 0.5


def _dentro_del_cuadrado(x, y):
    r = RADIO
    if not (0.0 <= x <= 1.0 and 0.0 <= y <= 1.0):
        return False
    cerca_x = x < r or x > 1.0 - r
    cerca_y = y < r or y > 1.0 - r
    if not (cerca_x and cerca_y):
        return True
    centro_x = r if x < r else 1.0 - r
    centro_y = r if y < r else 1.0 - r
    return ((x - centro_x) ** 2 + (y - centro_y) ** 2) ** 0.5 <= r


def _en_trazo(x, y):
    for (ax, ay), (bx, by) in TRAZOS:
        if _distancia_al_segmento(x, y, ax, ay, bx, by) <= GROSOR / 2:
            return True
    return False


def _pixel(x, y, redondeado, lado):
    """Color y alfa de un píxel, con 3 × 3 muestras dentro de su propio cuadrado."""
    muestras = 0
    cubiertas = 0
    rojo = verde_ = azul = 0.0
    for ix in range(3):
        for iy in range(3):
            sub_x = x + ((ix + 0.5) / 3 - 0.5) / lado
            sub_y = y + ((iy + 0.5) / 3 - 0.5) / lado
            muestras += 1
            if redondeado:
                dentro = _dentro_del_cuadrado(sub_x, sub_y)
            else:
                dentro = 0.0 <= sub_x <= 1.0 and 0.0 <= sub_y <= 1.0
            if not dentro:
                continue
            cubiertas += 1
            color = CLARO if _en_trazo(sub_x, sub_y) else VERDE
            rojo += color[0]
            verde_ += color[1]
            azul += color[2]
    if cubiertas == 0:
        return (0, 0, 0, 0)
    return (
        round(rojo / cubiertas),
        round(verde_ / cubiertas),
        round(azul / cubiertas),
        round(255 * cubiertas / muestras),
    )


def _png(lado, redondeado):
    filas = []
    for py in range(lado):
        fila = bytearray()
        for px in range(lado):
            x = (px + 0.5) / lado
            y = (py + 0.5) / lado
            fila.extend(_pixel(x, y, redondeado, lado))
        filas.append(b"\x00" + bytes(fila))
    datos = zlib.compress(b"".join(filas), 9)

    def bloque(tipo, contenido):
        return (
            struct.pack(">I", len(contenido))
            + tipo
            + contenido
            + struct.pack(">I", zlib.crc32(tipo + contenido) & 0xFFFFFFFF)
        )

    cabecera = struct.pack(">IIBBBBB", lado, lado, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + bloque(b"IHDR", cabecera) + bloque(b"IDAT", datos) + bloque(b"IEND", b"")


def main():
    DESTINO.mkdir(parents=True, exist_ok=True)
    salidas = [
        ("icono-192.png", 192, True),
        ("icono-512.png", 512, True),
        ("apple-touch-icon.png", 180, False),
    ]
    for nombre, lado, redondeado in salidas:
        ruta = DESTINO / nombre
        ruta.write_bytes(_png(lado, redondeado))
        print(f"{ruta.relative_to(AQUI.parent)} ({lado}×{lado}, {ruta.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
