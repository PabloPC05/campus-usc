"""El icono del bundle, dibujado con la biblioteca estándar.

El manifiesto pide un PNG: ``mcpb validate`` comprueba la firma del fichero y avisa si no mide
512×512. Se genera aquí en vez de guardarlo en el repositorio por dos razones: no hay un binario
opaco que nadie revisa, y el build no depende de que alguien recuerde el tamaño.

El dibujo es una marca simple y plana —un libro abierto sobre fondo azul— sin tipografías ni
antialias, para que el mismo código dé exactamente los mismos bytes en cualquier máquina.
"""

from __future__ import annotations

import struct
import zlib

SIZE = 512
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

# Azul oscuro del fondo, blanco del libro y un gris azulado para la sombra del lomo.
BACKGROUND = (16, 36, 66, 255)
PAPER = (250, 250, 252, 255)
INK = (16, 36, 66, 255)
SHADOW = (30, 58, 100, 255)


def _blank(width: int, height: int, colour: tuple[int, int, int, int]) -> list[list[tuple]]:
    return [[colour for _ in range(width)] for _ in range(height)]


def _rect(
    pixels: list[list[tuple]],
    x0: int,
    y0: int,
    x1: int,
    y1: int,
    colour: tuple[int, int, int, int],
) -> None:
    height = len(pixels)
    width = len(pixels[0])
    for y in range(max(0, y0), min(height, y1)):
        row = pixels[y]
        for x in range(max(0, x0), min(width, x1)):
            row[x] = colour


def _rounded_mask(width: int, height: int, radius: int) -> list[list[bool]]:
    """Una máscara de cuadrado redondeado, para que el icono no acabe en esquinas duras."""

    mask = [[False] * width for _ in range(height)]
    limit = radius * radius
    for y in range(height):
        for x in range(width):
            near_x = x < radius or x >= width - radius
            near_y = y < radius or y >= height - radius
            if not (near_x and near_y):
                mask[y][x] = True
                continue
            cx = radius if x < radius else width - 1 - radius
            cy = radius if y < radius else height - 1 - radius
            mask[y][x] = (x - cx) ** 2 + (y - cy) ** 2 <= limit
    return mask


def render(size: int = SIZE) -> bytes:
    """Los bytes de un PNG RGBA de ``size``×``size``, siempre los mismos."""

    radius = size // 5
    pixels = _blank(size, size, (0, 0, 0, 0))
    _rect(pixels, 0, 0, size, size, BACKGROUND)

    # El libro: dos páginas que se abren desde un lomo central.
    margin = size // 8
    top = size // 4
    bottom = size - margin
    middle = size // 2
    gutter = max(2, size // 64)

    _rect(pixels, middle - gutter, top, middle + gutter, bottom, SHADOW)
    _rect(pixels, margin, top, middle - gutter, bottom, PAPER)
    _rect(pixels, middle + gutter, top, size - margin, bottom, PAPER)

    # El texto sugerido: tres renglones por página, sin tipografía.
    line_height = max(2, size // 48)
    gap = max(3, size // 26)
    for index in range(3):
        y0 = top + gap + index * (line_height + gap)
        y1 = y0 + line_height
        _rect(pixels, margin + gap, y0, middle - gutter - gap, y1, INK)
        _rect(pixels, middle + gutter + gap, y0, size - margin - gap, y1, INK)

    mask = _rounded_mask(size, size, radius)
    for y in range(size):
        row = pixels[y]
        keep = mask[y]
        for x in range(size):
            if not keep[x]:
                row[x] = (0, 0, 0, 0)

    raw = bytearray()
    for y in range(size):
        raw.append(0)  # filtro "None" de cada scanline
        for pixel in pixels[y]:
            raw.extend(pixel)
    return (
        PNG_SIGNATURE
        + _chunk(b"IHDR", _ihdr(size))
        + _chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + _chunk(b"IEND", b"")
    )


def _ihdr(size: int) -> bytes:
    # ancho, alto, 8 bits por canal, color type 6 (RGBA), compresión 0, filtro 0, sin entrelazar
    return struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)


def _chunk(kind: bytes, payload: bytes) -> bytes:
    return (
        struct.pack(">I", len(payload))
        + kind
        + payload
        + struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)
    )


def png_size(data: bytes) -> tuple[int, int]:
    """Las dimensiones de un PNG, leyendo el IHDR. Sirve para comprobarlo sin Pillow."""

    if not data.startswith(PNG_SIGNATURE):
        raise ValueError("no es un PNG")
    width, height = struct.unpack(">II", data[16:24])
    return width, height
