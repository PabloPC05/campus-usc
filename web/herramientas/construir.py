"""Construye el sitio publicable en `web/dist`.

Uso:

    python3 web/herramientas/construir.py
    python3 web/herramientas/construir.py --base-url https://ejemplo.example

Sin `--base-url` el resultado funciona en cualquier carpeta, que es lo que hace
falta para revisarlo en local o en un proyecto de GitHub Pages. Con
`--base-url` se añaden las direcciones absolutas que piden `canonical` y
`hreflang`, y se generan `sitemap.xml` y `robots.txt`.

No publica nada: escribe una carpeta y termina. El despliegue es otra decisión,
y no está tomada.
"""

from __future__ import annotations

import argparse
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import comprobar_sitio  # noqa: E402

AQUI = Path(__file__).resolve().parent
SITIO = AQUI.parent / "sitio"
DESTINO = AQUI.parent / "dist"

# Cabeceras para Cloudflare Pages. GitHub Pages no las aplica: se documenta.
CABECERAS = """/*
  X-Content-Type-Options: nosniff
  Referrer-Policy: no-referrer
  Permissions-Policy: geolocation=(), camera=(), microphone=(), payment=()
  Cross-Origin-Opener-Policy: same-origin
  Content-Security-Policy: default-src 'none'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'
"""


def paginas_publicables(sitio: Path) -> list[Path]:
    """Todas las páginas menos el 404, que no va en el mapa del sitio."""
    return [p for p in comprobar_sitio.rutas_del_sitio(sitio) if p.name != "404.html"]


def direccion_publica(base: str, ruta: Path, sitio: Path) -> str:
    relativa = ruta.relative_to(sitio).as_posix()
    if relativa == "index.html":
        return base + "/"
    if relativa.endswith("/index.html"):
        return f"{base}/{relativa[: -len('index.html')]}"
    return f"{base}/{relativa}"


def anadir_direcciones(destino: Path, base: str) -> None:
    """Inserta canonical y las alternativas de idioma en cada página."""
    sitio = destino
    for ruta in paginas_publicables(sitio):
        texto = ruta.read_text(encoding="utf-8")
        if 'rel="canonical"' in texto:
            continue
        propia = direccion_publica(base, ruta, sitio)

        relativa = ruta.relative_to(sitio)
        if relativa.parts[0] == "gl":
            gemela_relativa = Path(*relativa.parts[1:])
        else:
            gemela_relativa = Path("gl") / relativa
        if not (sitio / gemela_relativa).exists():
            gemela_relativa = relativa
        gemela = direccion_publica(base, sitio / gemela_relativa, sitio)

        es = propia if relativa.parts[0] != "gl" else gemela
        gl = gemela if relativa.parts[0] != "gl" else propia

        etiquetas = (
            f'<link rel="canonical" href="{propia}">\n'
            f'<link rel="alternate" hreflang="es" href="{es}">\n'
            f'<link rel="alternate" hreflang="gl" href="{gl}">\n'
            f'<link rel="alternate" hreflang="x-default" href="{es}">\n'
        )
        marcador = '<link rel="stylesheet"'
        posicion = texto.find(marcador)
        if posicion == -1:
            raise SystemExit(f"{ruta}: no se encuentra la hoja de estilo para insertar las direcciones")
        ruta.write_text(texto[:posicion] + etiquetas + texto[posicion:], encoding="utf-8")


def escribir_sitemap(destino: Path, base: str) -> None:
    lineas = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
    ]
    for ruta in paginas_publicables(destino):
        lineas.append(f"  <url><loc>{direccion_publica(base, ruta, destino)}</loc></url>")
    lineas.append("</urlset>")
    (destino / "sitemap.xml").write_text("\n".join(lineas) + "\n", encoding="utf-8")
    (destino / "robots.txt").write_text(
        "User-agent: *\nAllow: /\nSitemap: " + base + "/sitemap.xml\n", encoding="utf-8"
    )


def construir(destino: Path, base: str | None) -> int:
    problemas = comprobar_sitio.revisar(SITIO)
    if problemas:
        print(f"El sitio no pasa la comprobación: {len(problemas)} problemas.")
        for problema in problemas:
            print(f"  - {problema}")
        return 1

    if destino.exists():
        shutil.rmtree(destino)
    shutil.copytree(SITIO, destino)

    # GitHub Pages publica lo que hay, sin más: `.nojekyll` evita que interprete
    # las rutas como un sitio de Jekyll y se coma carpetas que empiezan por «_».
    (destino / ".nojekyll").write_text("", encoding="utf-8")
    # Cloudflare Pages lee `_headers`.
    (destino / "_headers").write_text(CABECERAS, encoding="utf-8")

    if base:
        base = base.rstrip("/")
        anadir_direcciones(destino, base)
        escribir_sitemap(destino, base)

    # Lo construido se vuelve a comprobar, por si el propio build rompió algo.
    problemas = comprobar_sitio.revisar(destino)
    if problemas:
        print(f"Lo construido no pasa la comprobación: {len(problemas)} problemas.")
        for problema in problemas:
            print(f"  - {problema}")
        return 1

    archivos = [p for p in destino.rglob("*") if p.is_file()]
    tamano = sum(p.stat().st_size for p in archivos)
    print(
        f"Construido en {destino}: {len(archivos)} archivos, {tamano / 1024:.0f} kB, "
        f"{comprobar_sitio.resumen(destino)['paginas']} páginas."
    )
    print("No se ha publicado nada: eso es otra decisión.")
    return 0


def main() -> int:
    analizador = argparse.ArgumentParser(description="Construye el sitio publicable en web/dist.")
    analizador.add_argument(
        "--base-url",
        default=None,
        help="Dirección pública del sitio, para canonical, hreflang, sitemap y robots.",
    )
    analizador.add_argument(
        "--destino",
        default=str(DESTINO),
        help="Carpeta de salida (por defecto, web/dist, que está en .gitignore).",
    )
    argumentos = analizador.parse_args()
    return construir(Path(argumentos.destino), argumentos.base_url)


if __name__ == "__main__":
    raise SystemExit(main())
