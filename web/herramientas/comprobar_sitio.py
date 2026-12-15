"""Comprueba el sitio de presentación: enlaces, accesibilidad básica y reglas del proyecto.

Se usa desde tres sitios:

- `python3 web/herramientas/comprobar.py`, a mano, antes de publicar;
- `web/pruebas/test_sitio.py`, con las pruebas del repositorio;
- `python3 web/herramientas/construir.py`, que no construye nada si esto falla.

No necesita red ni dependencias: solo la biblioteca estándar. Los enlaces
externos no se visitan; se comparan con `enlaces-permitidos.txt`, para que una
dirección inventada no pase desapercibida.
"""

from __future__ import annotations

import json
import re
import struct
from html.parser import HTMLParser
from pathlib import Path

AQUI = Path(__file__).resolve().parent
SITIO = AQUI.parent / "sitio"
PERMITIDOS = AQUI / "enlaces-permitidos.txt"

# Lo que nunca debe aparecer en una página publicada.
PROHIBIDO = (
    "lorem ipsum",
    "todo:",
    "example.com",
    "campus.ejemplo",
)

# Servicios de analítica y rastreo: si aparece alguno, es un fallo.
RASTREADORES = (
    "gtag(",
    "google-analytics",
    "googletagmanager",
    "plausible.io",
    "matomo",
    "hotjar",
    "connect.facebook",
    "segment.com",
    "amplitude",
)

# Extensiones que solo tendría sentido enlazar si hubiera una versión publicada.
# Nada de credenciales: ni campos de contraseña, ni de sesión, ni de tokens.
SOSPECHOSOS = (
    "contrasinal",
    "contraseña",
    "contrasena",
    "password",
    "cookie",
    "sesion",
    "sesión",
    "session",
    "token",
    "credencial",
)

# Frases que serían mentira mientras no haya un mecanismo autorizado de acceso.
AFIRMACIONES_PROHIBIDAS = (
    "ya puedes conectar",
    "acceso ya disponible",
    "login usc operativo",
    "conecta tu campus en un clic",
)

ARTEFACTOS = re.compile(r"\.(zip|whl|dmg|exe|msi|tar\.gz|tgz|pkg|deb|rpm)$", re.IGNORECASE)

INTERESANTES = {"title", "h1", "h2", "h3", "h4", "h5", "h6", "button", "footer", "caption"}

VACIOS = {
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta",
    "param", "source", "track", "wbr",
}


class Pagina(HTMLParser):
    """Lo que hace falta saber de una página para revisarla."""

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.lang = None
        self.descripcion = None
        self.viewport = None
        self.enlaces: list[dict] = []
        self.imagenes: list[dict] = []
        self.scripts: list[str] = []
        self.etiquetas_script: list[dict] = []
        self.hojas: list[str] = []
        self.manifiestos: list[str] = []
        self.iconos: list[str] = []
        self.ids: set[str] = set()
        self.encabezados: list[int] = []
        self.mains: list[dict] = []
        self.regiones: list[dict] = []
        self.tablas: list[dict] = []
        self.campos: list[dict] = []
        self.textos: dict[str, list[str]] = {}
        self._pila: list[str] = []
        self._navs: list[str] = []
        self.nav_etiquetas: list[str] = []
        self._capturas: list[dict] = []
        self._tabla: dict | None = None

    # -- recorrido -----------------------------------------------------

    def handle_starttag(self, etiqueta, atributos):
        attrs = {clave: (valor if valor is not None else "") for clave, valor in atributos}
        if etiqueta not in VACIOS:
            self._pila.append(etiqueta)

        if attrs.get("id"):
            self.ids.add(attrs["id"])

        if etiqueta == "html":
            self.lang = attrs.get("lang")
        elif etiqueta == "meta":
            nombre = (attrs.get("name") or "").lower()
            if nombre == "description":
                self.descripcion = attrs.get("content", "")
            elif nombre == "viewport":
                self.viewport = attrs.get("content", "")
        elif etiqueta == "link":
            relacion = (attrs.get("rel") or "").lower()
            if relacion == "stylesheet":
                self.hojas.append(attrs.get("href", ""))
            elif relacion == "manifest":
                self.manifiestos.append(attrs.get("href", ""))
            elif relacion in {"icon", "apple-touch-icon"}:
                self.iconos.append(attrs.get("href", ""))
        elif etiqueta == "a":
            self.enlaces.append({**attrs, "nav": self._navs[-1] if self._navs else ""})
        elif etiqueta == "img":
            self.imagenes.append(attrs)
        elif etiqueta == "script":
            self.scripts.append(attrs.get("src", ""))
            self.etiquetas_script.append(attrs)
        elif etiqueta == "nav":
            etiqueta_nav = attrs.get("aria-label", "")
            self._navs.append(etiqueta_nav)
            if etiqueta_nav:
                self.nav_etiquetas.append(etiqueta_nav)
            self.regiones.append({"etiqueta": "nav", **attrs})
        elif etiqueta in {"header", "footer", "aside", "section"}:
            self.regiones.append({"etiqueta": etiqueta, **attrs})
        elif etiqueta == "main":
            self.mains.append(attrs)
        elif re.fullmatch(r"h[1-6]", etiqueta):
            self.encabezados.append(int(etiqueta[1]))
        elif etiqueta == "table":
            self._tabla = {"caption": False, "th_sin_scope": 0}
        elif etiqueta == "caption" and self._tabla is not None:
            self._tabla["caption"] = True
        elif etiqueta == "th" and self._tabla is not None:
            if not attrs.get("scope"):
                self._tabla["th_sin_scope"] += 1
        elif etiqueta in {"input", "select", "textarea"}:
            self.campos.append(attrs)

        if etiqueta in INTERESANTES or (etiqueta == "span" and "estado" in attrs.get("class", "").split()):
            tipo = "estado" if etiqueta == "span" else etiqueta
            self._capturas.append({"tipo": tipo, "nivel": len(self._pila), "texto": ""})

        if etiqueta == "footer":
            self._capturas.append({"tipo": "pie", "nivel": len(self._pila), "texto": ""})

    def handle_endtag(self, etiqueta):
        while self._pila:
            salida = self._pila.pop()
            if salida == etiqueta:
                break
        if etiqueta == "nav" and self._navs:
            self._navs.pop()
        if etiqueta == "table" and self._tabla is not None:
            self.tablas.append(self._tabla)
            self._tabla = None
        self._cerrar_capturas()

    def handle_data(self, datos):
        for captura in self._capturas:
            captura["texto"] += datos

    def _cerrar_capturas(self):
        nivel = len(self._pila)
        siguientes = []
        for captura in self._capturas:
            if captura["nivel"] > nivel:
                texto = " ".join(captura["texto"].split())
                self.textos.setdefault(captura["tipo"], []).append(texto)
            else:
                siguientes.append(captura)
        self._capturas = siguientes

    def close(self):
        super().close()
        self._pila.clear()
        self._cerrar_capturas()

    # -- consultas -----------------------------------------------------

    def texto(self, tipo: str) -> str:
        return self.textos.get(tipo, [""])[0] if self.textos.get(tipo) else ""

    def textos_de(self, tipo: str) -> list[str]:
        return list(self.textos.get(tipo, []))

    def nav_principal(self) -> str:
        return self.nav_etiquetas[0] if self.nav_etiquetas else ""

    def enlaces_de_nav(self, etiqueta: str) -> list[dict]:
        return [enlace for enlace in self.enlaces if enlace.get("nav") == etiqueta]


def leer_pagina(ruta: Path) -> tuple[str, Pagina]:
    crudo = ruta.read_text(encoding="utf-8")
    pagina = Pagina()
    pagina.feed(crudo)
    pagina.close()
    return crudo, pagina


def rutas_del_sitio(sitio: Path) -> list[Path]:
    return sorted(p for p in sitio.rglob("*.html"))


def idioma_de(ruta: Path, sitio: Path) -> str:
    return "gl" if ruta.relative_to(sitio).parts[0] == "gl" else "es"


def resolver(base: Path, href: str, sitio: Path) -> Path | None:
    """Archivo al que apunta un enlace interno, o None si se sale del sitio."""
    limpio = href.split("#", 1)[0].split("?", 1)[0]
    if limpio == "":
        return base
    destino = (base.parent / limpio).resolve()
    raiz = sitio.resolve()
    if destino != raiz and raiz not in destino.parents:
        return None
    if limpio.endswith("/") or destino.is_dir():
        return destino / "index.html"
    return destino


def relativa(destino: Path, sitio: Path) -> str:
    try:
        return str(destino.resolve().relative_to(sitio.resolve()))
    except ValueError:
        return "?"


def es_externo(href: str) -> bool:
    return href.startswith(("http://", "https://", "mailto:", "tel:"))


def leer_permitidos(permitidos: Path = PERMITIDOS) -> set[str]:
    if not permitidos.exists():
        return set()
    return {
        linea.strip()
        for linea in permitidos.read_text(encoding="utf-8").splitlines()
        if linea.strip() and not linea.strip().startswith("#")
    }


def tamano_png(ruta: Path) -> tuple[int, int] | None:
    datos = ruta.read_bytes()[:33]
    if len(datos) < 24 or not datos.startswith(b"\x89PNG"):
        return None
    return struct.unpack(">II", datos[16:24])


def revisar(sitio: Path = SITIO) -> list[str]:
    """Lista de problemas. Vacía quiere decir que está bien."""

    problemas: list[str] = []
    # Resuelto una vez: en macOS una carpeta temporal es /var y también /private/var,
    # y comparar rutas sin resolver rompería las cuentas relativas.
    sitio = Path(sitio).resolve()
    if not sitio.is_dir():
        return [f"no existe el sitio en {sitio}"]

    permitidos = leer_permitidos()

    paginas = rutas_del_sitio(sitio)
    if not paginas:
        return [f"no hay ninguna página en {sitio}"]

    datos: dict[Path, Pagina] = {}
    pares: dict[Path, Path] = {}
    nav_de: dict[str, set[str]] = {}
    pie_de: dict[str, str] = {}

    for ruta in paginas:
        crudo, pagina = leer_pagina(ruta)
        datos[ruta] = pagina
        nombre = relativa(ruta, sitio)
        idioma = idioma_de(ruta, sitio)

        def fallo(mensaje: str, nombre: str = nombre) -> None:
            problemas.append(f"{nombre}: {mensaje}")

        # Estructura mínima y metadatos.
        if not crudo.lstrip().lower().startswith("<!doctype html>"):
            fallo("no empieza por <!doctype html>")
        if pagina.lang != idioma:
            fallo(f"lang={pagina.lang!r} no coincide con la carpeta ({idioma})")
        titulo = pagina.texto("title")
        if not titulo:
            fallo("sin <title>")
        elif len(titulo) > 78:
            fallo(f"título de {len(titulo)} caracteres")
        if not pagina.descripcion:
            fallo("sin meta description")
        elif len(pagina.descripcion) > 200:
            fallo(f"description de {len(pagina.descripcion)} caracteres")
        if not pagina.viewport or "width=device-width" not in pagina.viewport:
            fallo("sin viewport para móvil")
        if pagina.encabezados.count(1) != 1:
            fallo(f"{pagina.encabezados.count(1)} h1 (debe haber uno)")
        if len(pagina.mains) != 1:
            fallo(f"{len(pagina.mains)} main (debe haber uno)")
        elif pagina.mains[0].get("id") != "contenido":
            fallo('el main no tiene id="contenido"')
        if not pagina.regiones or not any(
            region["etiqueta"] == "header" for region in pagina.regiones
        ):
            fallo("sin <header>")
        if not any(region["etiqueta"] == "footer" for region in pagina.regiones):
            fallo("sin <footer>")
        if pagina.nav_principal() == "":
            fallo("falta la navegación principal con aria-label")
        if not pagina.manifiestos:
            fallo("sin enlace al manifiesto de la aplicación web")
        if not pagina.iconos:
            fallo("sin icono")

        # Saltar al contenido: primer enlace del documento.
        if not pagina.enlaces:
            fallo("sin enlaces")
        elif pagina.enlaces[0].get("class") != "salto" or pagina.enlaces[0].get("href") != "#contenido":
            fallo("el primer enlace no es el de saltar al contenido")

        # Imágenes y tablas.
        for imagen in pagina.imagenes:
            if "alt" not in imagen:
                fallo(f"imagen sin alt: {imagen.get('src', '?')}")
        for tabla in pagina.tablas:
            if not tabla["caption"]:
                fallo("tabla sin <caption>")
            if tabla["th_sin_scope"]:
                fallo(f"tabla con {tabla['th_sin_scope']} encabezados sin scope")

        # Jerarquía de encabezados sin saltos.
        anterior = 0
        for nivel in pagina.encabezados:
            if anterior and nivel > anterior + 1:
                fallo(f"salto de h{anterior} a h{nivel}")
            anterior = nivel

        # Estados con su palabra, no solo con su color.
        for estado in pagina.textos_de("estado"):
            if not estado:
                fallo("hay un estado sin texto")

        # Botones con nombre accesible y campos con etiqueta.
        for texto_boton in pagina.textos_de("button"):
            if not texto_boton:
                fallo("botón sin texto ni aria-label")
        identificadores = {campo.get("id") for campo in pagina.campos if campo.get("id")}
        for campo in pagina.campos:
            if campo.get("type") in {"hidden", "submit", "checkbox"}:
                continue
            if campo.get("aria-label"):
                continue
            if campo.get("id") not in identificadores:
                fallo("campo de formulario sin id ni aria-label")

        # El sitio no recoge credenciales: ni contraseñas, ni sesiones, ni tokens.
        for campo in pagina.campos:
            tipo = (campo.get("type") or "").lower()
            if tipo == "password":
                fallo("campo de contraseña: este sitio no recoge credenciales")
                continue
            huella = " ".join(
                campo.get(clave, "") for clave in ("name", "id", "autocomplete", "placeholder")
            ).lower()
            for sospechoso in SOSPECHOSOS:
                if sospechoso in huella:
                    fallo(f"campo que parece pedir «{sospechoso}»: no se admiten credenciales")
                    break

        # Las pantallas de demostración se identifican una a una, y dicen de qué son.
        pantallas = crudo.count('class="demo__pantalla"')
        if pantallas:
            insignias = len(re.findall(r'class="demo__insignia">[^<]*Demostraci', crudo))
            if insignias != pantallas:
                fallo(
                    f"{pantallas} pantallas de demostración y {insignias} con su insignia: "
                    "toda pantalla falsa tiene que identificarse"
                )
            if "fictici" not in crudo.lower():
                fallo("la demostración no dice que el proveedor es ficticio")

        for afirmacion in AFIRMACIONES_PROHIBIDAS:
            if afirmacion in crudo.lower():
                fallo(f"afirma «{afirmacion}», que hoy no es cierto")

        # Marcas de plantilla y rastreadores.
        minusculas = crudo.lower()
        for marca in PROHIBIDO:
            if marca in minusculas:
                fallo(f"contiene «{marca}», que es texto de plantilla")
        for rastreador in RASTREADORES:
            if rastreador in minusculas:
                fallo(f"contiene {rastreador}: no se admiten rastreadores")
        if "no oficial" not in minusculas and "non oficial" not in minusculas:
            fallo("no dice que el proyecto no es oficial")

        # Nada se carga de otro servidor.
        for hoja in pagina.hojas:
            if es_externo(hoja) or hoja.startswith("//"):
                fallo(f"hoja de estilo externa: {hoja}")
        for script in pagina.scripts:
            if es_externo(script) or script.startswith("//"):
                fallo(f"script externo: {script}")

        # Enlaces: internos resueltos, externos permitidos, nada descargable.
        for enlace in pagina.enlaces:
            href = enlace.get("href", "")
            if not href:
                fallo("enlace sin href")
                continue
            if es_externo(href):
                if href not in permitidos:
                    fallo(f"enlace externo no permitido: {href}")
                continue
            if href.startswith("/"):
                fallo(f"ruta absoluta, que rompe en GitHub Pages: {href}")
                continue
            if ARTEFACTOS.search(href):
                fallo(f"enlace a descarga sin versión publicada: {href}")
            destino = resolver(ruta, href, sitio)
            if destino is None:
                fallo(f"el enlace sale del sitio: {href}")
                continue
            if not destino.exists():
                fallo(f"enlace roto: {href}")
                continue
            if "#" in href:
                ancla = href.split("#", 1)[1]
                if ancla:
                    objetivo = datos.get(destino)
                    if objetivo is None:
                        objetivo = leer_pagina(destino)[1]
                    if ancla not in objetivo.ids:
                        fallo(f"ancla inexistente: {href}")

        for recurso in pagina.hojas + pagina.iconos + pagina.manifiestos:
            if es_externo(recurso):
                continue
            if not (ruta.parent / recurso).resolve().exists():
                fallo(f"recurso que no existe: {recurso}")
        for script in pagina.scripts:
            if es_externo(script):
                continue
            if not (ruta.parent / script).resolve().exists():
                fallo(f"script que no existe: {script}")
        for etiqueta in pagina.etiquetas_script:
            ruta_sw = etiqueta.get("data-sw")
            if ruta_sw and not (ruta.parent / ruta_sw).resolve().exists():
                fallo(f"service worker que no existe: {ruta_sw}")

        # Navegación y pie, por idioma, resueltos para poder compararlos.
        navs = [enlace for enlace in pagina.enlaces if enlace.get("nav")]
        if not navs:
            fallo("sin enlaces de navegación")
        etiquetas = {enlace["nav"] for enlace in navs}
        if len(etiquetas) < 2:
            fallo("falta la navegación de idioma")
        principal = pagina.nav_principal()
        destinos_nav = set()
        for enlace in pagina.enlaces_de_nav(principal):
            destino = resolver(ruta, enlace.get("href", ""), sitio)
            if destino is not None:
                destinos_nav.add(relativa(destino, sitio))
        # El 404 es una isla a propósito: no manda sobre la navegación del resto.
        if destinos_nav and ruta.name != "404.html":
            nav_de.setdefault(idioma, destinos_nav)
        pie = pagina.texto("pie")
        if pie and ruta.name != "404.html":
            pie_de.setdefault(idioma, pie)

        # Par de idiomas: cada página apunta a su gemela.
        if ruta.name == "404.html":
            continue
        # El enlace marcado como actual es el de este idioma; la gemela es el otro.
        idiomas = [e for e in pagina.enlaces if e.get("hreflang")]
        actual = [e for e in idiomas if e.get("aria-current") == "true"]
        if len(actual) != 1:
            fallo("no hay exactamente un enlace de idioma marcado como actual")
            continue
        if actual[0].get("hreflang") != idioma:
            fallo("el enlace marcado como actual no es el del idioma de la página")
        gemelas = [e for e in idiomas if e.get("hreflang") != idioma]
        if len(gemelas) != 1:
            fallo(f"{len(gemelas)} enlaces al otro idioma (debe haber uno)")
            continue
        destino = resolver(ruta, gemelas[0].get("href", ""), sitio)
        if destino is None or not destino.exists():
            fallo(f"el enlace al otro idioma no existe: {gemelas[0].get('href')}")
        else:
            pares[ruta] = destino

    # La navegación y el pie tienen que ser iguales en todas las páginas de un idioma.
    for ruta in paginas:
        if ruta.name == "404.html":
            continue
        pagina = datos[ruta]
        idioma = idioma_de(ruta, sitio)
        principal = pagina.nav_principal()
        destinos = {
            relativa(resolver(ruta, enlace.get("href", ""), sitio) or ruta, sitio)
            for enlace in pagina.enlaces_de_nav(principal)
        }
        referencia = nav_de.get(idioma)
        if referencia and destinos != referencia:
            faltan = referencia - destinos
            sobran = destinos - referencia
            problemas.append(
                f"{relativa(ruta, sitio)}: la navegación no coincide con la del resto "
                f"(faltan {sorted(faltan)}, sobran {sorted(sobran)})"
            )
        pie = pagina.texto("pie")
        if referencia_pie := pie_de.get(idioma):
            if pie and pie != referencia_pie:
                problemas.append(f"{relativa(ruta, sitio)}: el pie no coincide con el del resto")

    for ruta, gemela in pares.items():
        if pares.get(gemela) != ruta:
            problemas.append(
                f"{relativa(ruta, sitio)}: el par de idioma no es recíproco con "
                f"{relativa(gemela, sitio)}"
            )
        if idioma_de(ruta, sitio) == idioma_de(gemela, sitio):
            problemas.append(f"{relativa(ruta, sitio)}: el par de idioma es del mismo idioma")

    problemas.extend(_revisar_alcanzables(datos, sitio))
    problemas.extend(_revisar_manifiesto(sitio))
    problemas.extend(_revisar_service_worker(sitio))
    problemas.extend(_revisar_hoja(sitio))
    problemas.extend(_revisar_404(sitio))
    return problemas


def _revisar_alcanzables(datos: dict[Path, "Pagina"], sitio: Path) -> list[str]:
    """Ninguna página puede quedar sin camino desde la portada."""

    inicio = sitio / "index.html"
    if inicio not in datos:
        return ["no hay portada: no se puede comprobar el alcance"]

    vistos = {inicio}
    pendientes = [inicio]
    while pendientes:
        actual = pendientes.pop()
        for enlace in datos[actual].enlaces:
            href = enlace.get("href", "")
            if not href or es_externo(href):
                continue
            destino = resolver(actual, href, sitio)
            if destino is None or not destino.exists() or destino in vistos:
                continue
            if destino.suffix != ".html":
                continue
            vistos.add(destino)
            pendientes.append(destino)

    problemas = []
    for ruta in datos:
        if ruta.name == "404.html" or ruta in vistos:
            continue
        problemas.append(f"{relativa(ruta, sitio)}: no se llega a esta página desde la portada")
    return problemas


def _revisar_manifiesto(sitio: Path) -> list[str]:
    problemas: list[str] = []
    ruta = sitio / "manifest.json"
    if not ruta.exists():
        return ["no existe manifest.json"]
    try:
        datos = json.loads(ruta.read_text(encoding="utf-8"))
    except json.JSONDecodeError as error:
        return [f"manifest.json no es JSON válido: {error}"]

    for clave in ("name", "short_name", "start_url", "scope", "display", "icons"):
        if clave not in datos:
            problemas.append(f"manifest.json sin «{clave}»")
    if datos.get("display") != "standalone":
        problemas.append("manifest.json: display distinto de standalone")
    for clave in ("start_url", "scope"):
        if str(datos.get(clave, "")).startswith("/"):
            problemas.append(f"manifest.json: «{clave}» absoluta, que rompe en GitHub Pages")
    for icono in datos.get("icons", []):
        archivo = sitio / str(icono.get("src", ""))
        if not archivo.exists():
            problemas.append(f"manifest.json: icono que no existe: {icono.get('src')}")
            continue
        medida = tamano_png(archivo)
        if medida and str(icono.get("sizes", "")) != f"{medida[0]}x{medida[1]}":
            problemas.append(
                f"manifest.json: «{icono.get('src')}» mide {medida[0]}x{medida[1]} "
                f"y declara {icono.get('sizes')}"
            )
    return problemas


def _revisar_service_worker(sitio: Path) -> list[str]:
    problemas: list[str] = []
    ruta = sitio / "sw.js"
    if not ruta.exists():
        return ["no existe sw.js"]
    texto = ruta.read_text(encoding="utf-8")
    for nombre in ("PAGINAS", "RECURSOS"):
        coincidencia = re.search(rf"const {nombre} = \[(.*?)\];", texto, re.DOTALL)
        if not coincidencia:
            problemas.append(f"sw.js: no se encuentra la lista {nombre}")
            continue
        entradas = re.findall(r'"([^"]*)"', coincidencia.group(1))
        if not entradas:
            problemas.append(f"sw.js: la lista {nombre} está vacía")
        for entrada in entradas:
            destino = (sitio / entrada).resolve()
            if entrada == "" or entrada.endswith("/"):
                destino = destino / "index.html"
            if not destino.exists():
                problemas.append(f"sw.js: se precarga algo que no existe: {entrada!r}")
    return problemas


def _revisar_hoja(sitio: Path) -> list[str]:
    problemas: list[str] = []
    ruta = sitio / "estilos" / "estilo.css"
    if not ruta.exists():
        return ["no existe la hoja de estilo"]
    texto = ruta.read_text(encoding="utf-8")
    if "@import" in texto:
        problemas.append("la hoja de estilo usa @import")
    if re.search(r"url\(\s*['\"]?https?:", texto):
        problemas.append("la hoja de estilo carga algo de otro servidor")
    sin_espacios = re.sub(r"\s+", "", texto)
    if "@media(max-width" in sin_espacios:
        problemas.append("la hoja usa max-width: no es mobile-first")
    if "min-width" not in texto:
        problemas.append("la hoja no tiene ningún min-width: no parece mobile-first")
    cuerpo = re.search(r"\nbody \{(.*?)\n\}", texto, re.DOTALL)
    if cuerpo and re.search(r"font-size:\s*\d+px", cuerpo.group(1)):
        problemas.append("el tamaño de letra del cuerpo está en píxeles fijos")
    return problemas


def _revisar_404(sitio: Path) -> list[str]:
    ruta = sitio / "404.html"
    if not ruta.exists():
        return ["no existe 404.html"]
    _, pagina = leer_pagina(ruta)
    destinos = {enlace.get("href", "") for enlace in pagina.enlaces}
    problemas = []
    if "index.html" not in destinos:
        problemas.append("404.html no enlaza al inicio")
    if not any(href.startswith("gl/") for href in destinos):
        problemas.append("404.html no enlaza a la versión en gallego")
    return problemas


def resumen(sitio: Path = SITIO) -> dict:
    archivos = [p for p in sitio.rglob("*") if p.is_file()]
    return {
        "sitio": str(sitio),
        "paginas": len(rutas_del_sitio(sitio)),
        "archivos": len(archivos),
        "bytes": sum(p.stat().st_size for p in archivos),
        "problemas": revisar(sitio),
    }


def main() -> int:
    resultado = resumen()
    if resultado["problemas"]:
        print(f"{len(resultado['problemas'])} problemas:")
        for problema in resultado["problemas"]:
            print(f"  - {problema}")
        return 1
    print(
        f"Correcto: {resultado['paginas']} páginas, {resultado['archivos']} archivos, "
        f"{resultado['bytes'] / 1024:.0f} kB en total."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
