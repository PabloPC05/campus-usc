"""Valida un paquete de plugin/MCP sin red, sin cuentas y sin datos reales.

El paquete de `remote/paquete-demo` es el caso que se usa en las pruebas y en la
guía. Esta herramienta no publica nada ni contacta con ningún servidor: solo lee
ficheros y comprueba que el ejemplo sigue siendo un ejemplo.

Uso:
    python remote/validar_paquete.py remote/paquete-demo
    python remote/validar_paquete.py remote/paquete-demo --json

Sale con 1 si hay errores y con 0 si solo hay avisos.
"""

from __future__ import annotations

import argparse
import json
import re
from collections.abc import Iterator
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

ESQUEMA_PLUGIN = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"
ESQUEMA_MCP = "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json"

DOMINIOS_RESERVADOS = ("example.com", "example.org", "example.net")
HOSTS_DE_ESQUEMA = {"agent-plugins.org"}

SUFIJOS_TEXTO = {".json", ".md", ".py", ".txt", ".yml", ".yaml", ".toml"}
SUFIJOS_PERMITIDOS = SUFIJOS_TEXTO

NOMBRE_VALIDO = re.compile(r"^[a-z][a-z0-9-]{1,63}$")
VERSION_VALIDA = re.compile(r"^\d+\.\d+\.\d+$")
NOMBRE_HERRAMIENTA = re.compile(r"^[a-z][a-z0-9_]{1,63}$")
COLOR_VALIDO = re.compile(r"^#[0-9A-Fa-f]{6}$")
RUTA_ABSOLUTA = re.compile(r"(?:/Users/|/home/|[A-Za-z]:\\|file://)")

PALABRAS_ESCRITURA = (
    "write",
    "create",
    "delete",
    "update",
    "send",
    "post",
    "modify",
    "publish",
    "upload",
    "matricula",
    "entregar",
    "borrar",
)
PARAMETROS_PROHIBIDOS = {
    "cookie",
    "cookies",
    "password",
    "contrasena",
    "contraseña",
    "session",
    "sesion",
    "sesión",
    "sesskey",
    "token",
    "secret",
    "authorization",
    "bearer",
}
PATRONES_SECRETO = (
    ("secretos.cookie", re.compile(r"MoodleSession|x-usc-moodle-session", re.IGNORECASE)),
    ("secretos.clave_privada", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
    ("secretos.token", re.compile(r"\b(?:ghp_|github_pat_|sk-|xox[baprs]-)[A-Za-z0-9_-]{16,}")),
    ("secretos.cabecera", re.compile(r"\b(?:Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{16,}")),
    (
        "secretos.campo",
        re.compile(
            r'"(?:password|contrasena|contraseña|token|secret|cookie)"\s*:\s*"[^"]+"',
            re.IGNORECASE,
        ),
    ),
    ("secretos.sesskey", re.compile(r"sesskey", re.IGNORECASE)),
)


@dataclass(frozen=True)
class Hallazgo:
    """Un problema concreto, con un código estable para las pruebas."""

    nivel: str
    codigo: str
    ruta: str
    mensaje: str


def _error(codigo: str, ruta: str, mensaje: str) -> Hallazgo:
    return Hallazgo("error", codigo, ruta, mensaje)


def _aviso(codigo: str, ruta: str, mensaje: str) -> Hallazgo:
    return Hallazgo("aviso", codigo, ruta, mensaje)


def _cargar_json(paquete: Path, nombre: str, hallazgos: list[Hallazgo]) -> dict[str, Any] | None:
    ruta = paquete / nombre
    if not ruta.is_file():
        hallazgos.append(
            _error("estructura.falta", nombre, f"Falta {nombre} en la raíz del paquete.")
        )
        return None
    try:
        datos = json.loads(ruta.read_text(encoding="utf-8"))
    except (json.JSONDecodeError, UnicodeDecodeError) as error:
        hallazgos.append(_error("estructura.json_invalido", nombre, f"No es JSON válido: {error}"))
        return None
    if not isinstance(datos, dict):
        hallazgos.append(_error("estructura.json_no_objeto", nombre, "La raíz debe ser un objeto."))
        return None
    return datos


def _urls(valor: Any) -> Iterator[str]:
    if isinstance(valor, str) and valor.startswith(("http://", "https://")):
        yield valor
    elif isinstance(valor, dict):
        for item in valor.values():
            yield from _urls(item)
    elif isinstance(valor, list):
        for item in valor:
            yield from _urls(item)


def _host(url: str) -> str:
    return (urlsplit(url).hostname or "").lower()


def _dominio_reservado(host: str) -> bool:
    if host == "localhost":
        return True
    if host.endswith((".example", ".invalid", ".test")):
        return True
    return any(host == dominio or host.endswith(f".{dominio}") for dominio in DOMINIOS_RESERVADOS)


def _revisar_dominios(
    archivo: str, datos: Any, hallazgos: list[Hallazgo], permitir_dominio_real: bool
) -> None:
    for url in _urls(datos):
        host = _host(url)
        if not url.startswith("https://"):
            hallazgos.append(_error("dominios.https", archivo, f"La URL no usa HTTPS: {url}"))
        if host == "usc.es" or host.endswith(".usc.es"):
            hallazgos.append(
                _error(
                    "dominios.usc", archivo, f"El paquete no puede apuntar al Campus real: {url}"
                )
            )
            continue
        if host in HOSTS_DE_ESQUEMA or _dominio_reservado(host):
            continue
        if permitir_dominio_real:
            hallazgos.append(
                _aviso("dominios.real", archivo, f"Dominio real permitido a mano: {url}")
            )
        else:
            hallazgos.append(
                _error(
                    "dominios.no_reservado",
                    archivo,
                    f"Solo se admiten dominios de ejemplo mientras no haya despliegue: {url}",
                )
            )


def _revisar_estructura(paquete: Path, hallazgos: list[Hallazgo]) -> None:
    if (paquete / ".app.json").exists():
        hallazgos.append(
            _error(
                "estructura.app_json",
                ".app.json",
                "El directorio público no admite paquetes con referencias de app (.app.json).",
            )
        )
    if (paquete / "hooks").exists():
        hallazgos.append(
            _error(
                "estructura.hooks",
                "hooks/",
                "El directorio público no admite hooks; retíralos antes de enviar.",
            )
        )
    for ruta in paquete.rglob("*"):
        if ruta.is_symlink():
            hallazgos.append(
                _error(
                    "estructura.symlink", str(ruta.relative_to(paquete)), "No se admiten enlaces."
                )
            )


def _revisar_manifiesto(manifiesto: dict[str, Any], hallazgos: list[Hallazgo]) -> None:
    if manifiesto.get("$schema") != ESQUEMA_PLUGIN:
        hallazgos.append(
            _error(
                "manifiesto.esquema",
                "plugin.json",
                f"El $schema debe ser {ESQUEMA_PLUGIN}.",
            )
        )
    nombre = manifiesto.get("name")
    if not isinstance(nombre, str) or not NOMBRE_VALIDO.fullmatch(nombre):
        hallazgos.append(
            _error("manifiesto.nombre", "plugin.json", "name debe ir en kebab-case y ser estable.")
        )
    version = manifiesto.get("version")
    if not isinstance(version, str) or not VERSION_VALIDA.fullmatch(version):
        hallazgos.append(_error("manifiesto.version", "plugin.json", "version debe ser semver."))
    descripcion = manifiesto.get("description")
    if not isinstance(descripcion, str) or not 1 <= len(descripcion) <= 200:
        hallazgos.append(
            _error(
                "manifiesto.descripcion", "plugin.json", "description debe tener 1-200 caracteres."
            )
        )
    autor = manifiesto.get("author")
    if not isinstance(autor, dict) or not isinstance(autor.get("name"), str):
        hallazgos.append(_error("manifiesto.autor", "plugin.json", "Falta author.name."))
    if not isinstance(manifiesto.get("license"), str):
        hallazgos.append(_error("manifiesto.licencia", "plugin.json", "Falta license."))
    palabras = manifiesto.get("keywords")
    if not isinstance(palabras, list) or not palabras:
        hallazgos.append(
            _error("manifiesto.keywords", "plugin.json", "keywords no puede estar vacío.")
        )

    interfaz = (
        manifiesto.get("extensions", {}).get("com.openai", {}).get("interface", {})
        if isinstance(manifiesto.get("extensions"), dict)
        else {}
    )
    if not isinstance(interfaz, dict) or not interfaz:
        hallazgos.append(
            _error("manifiesto.interfaz", "plugin.json", "Falta extensions.com.openai.interface.")
        )
        return

    obligatorios = (
        "displayName",
        "shortDescription",
        "longDescription",
        "developerName",
        "category",
        "websiteURL",
        "supportURL",
        "privacyPolicyURL",
        "termsOfServiceURL",
    )
    for campo in obligatorios:
        if not isinstance(interfaz.get(campo), str) or not interfaz.get(campo):
            hallazgos.append(
                _error("manifiesto.interfaz_campo", "plugin.json", f"Falta interface.{campo}.")
            )
    corta = interfaz.get("shortDescription")
    if isinstance(corta, str) and len(corta) > 80:
        hallazgos.append(
            _aviso(
                "manifiesto.descripcion_corta",
                "plugin.json",
                "shortDescription pasa de 80 caracteres; algunos clientes la recortan.",
            )
        )
    capacidades = interfaz.get("capabilities")
    if not isinstance(capacidades, list) or not capacidades:
        hallazgos.append(
            _error("manifiesto.capacidades", "plugin.json", "Falta interface.capabilities.")
        )
    else:
        for capacidad in capacidades:
            texto = str(capacidad).casefold()
            if any(palabra in texto for palabra in PALABRAS_ESCRITURA):
                hallazgos.append(
                    _error(
                        "manifiesto.capacidad_escritura",
                        "plugin.json",
                        f"El ejemplo solo lee; capability declara escritura: {capacidad}",
                    )
                )
    prompts = interfaz.get("defaultPrompt")
    if not isinstance(prompts, list) or not 1 <= len(prompts) <= 5:
        hallazgos.append(
            _error(
                "manifiesto.prompts", "plugin.json", "defaultPrompt debe tener entre 1 y 5 frases."
            )
        )
    color = interfaz.get("brandColor")
    if not isinstance(color, str) or not COLOR_VALIDO.fullmatch(color):
        hallazgos.append(_error("manifiesto.color", "plugin.json", "brandColor debe ser #RRGGBB."))

    revision = manifiesto.get("extensions", {}).get("com.openai", {}).get("review", {})
    if not isinstance(revision, dict):
        hallazgos.append(
            _error("revision.ausente", "plugin.json", "Falta extensions.com.openai.review.")
        )
        return
    casos = revision.get("test_cases", {}) if isinstance(revision.get("test_cases"), dict) else {}
    positivos = casos.get("positive", []) if isinstance(casos.get("positive"), list) else []
    negativos = casos.get("negative", []) if isinstance(casos.get("negative"), list) else []
    if len(positivos) < 5:
        hallazgos.append(
            _error("revision.casos_positivos", "plugin.json", "Hacen falta 5 casos positivos.")
        )
    for indice, caso in enumerate(positivos, start=1):
        if not isinstance(caso, dict):
            hallazgos.append(_error("revision.caso_positivo", "plugin.json", "Caso no es objeto."))
            continue
        for campo in ("description", "prompt", "tools_triggered", "expected_behavior"):
            if not isinstance(caso.get(campo), str) or not caso.get(campo):
                hallazgos.append(
                    _error(
                        "revision.caso_positivo",
                        "plugin.json",
                        f"El caso positivo {indice} no declara {campo}.",
                    )
                )
    if len(negativos) < 3:
        hallazgos.append(
            _error("revision.casos_negativos", "plugin.json", "Hacen falta 3 casos negativos.")
        )
    for indice, caso in enumerate(negativos, start=1):
        if not isinstance(caso, dict) or not all(
            isinstance(caso.get(campo), str) and caso.get(campo)
            for campo in ("description", "prompt")
        ):
            hallazgos.append(
                _error(
                    "revision.caso_negativo",
                    "plugin.json",
                    f"El caso negativo {indice} necesita description y prompt.",
                )
            )
    if not isinstance(revision.get("demo_recording_url"), str):
        hallazgos.append(
            _error("revision.video", "plugin.json", "Falta review.demo_recording_url.")
        )
    if revision.get("commerce") is not False:
        hallazgos.append(
            _error("revision.comercio", "plugin.json", "commerce debe ser false en este ejemplo.")
        )
    if not isinstance(revision.get("commerce_description"), str):
        hallazgos.append(
            _error("revision.comercio_texto", "plugin.json", "Falta commerce_description.")
        )

    publicacion = manifiesto.get("extensions", {}).get("com.openai", {}).get("publication", {})
    if not isinstance(publicacion, dict):
        hallazgos.append(
            _error("publicacion.ausente", "plugin.json", "Falta extensions.com.openai.publication.")
        )
        return
    paises = publicacion.get("countries")
    if (
        not isinstance(paises, list)
        or not paises
        or not all(isinstance(pais, str) and len(pais) == 2 and pais.isupper() for pais in paises)
    ):
        hallazgos.append(
            _error(
                "publicacion.paises",
                "plugin.json",
                "countries debe ser una lista ISO de dos letras.",
            )
        )
    if not isinstance(publicacion.get("release_notes"), str) or not publicacion.get(
        "release_notes"
    ):
        hallazgos.append(
            _error("publicacion.notas", "plugin.json", "Falta publication.release_notes.")
        )


def _revisar_mcp(
    mcp: dict[str, Any], hallazgos: list[Hallazgo], permitir_dominio_real: bool
) -> None:
    if mcp.get("$schema") != ESQUEMA_MCP:
        hallazgos.append(_error("mcp.esquema", "mcp.json", f"El $schema debe ser {ESQUEMA_MCP}."))
    servidores = mcp.get("mcpServers")
    if not isinstance(servidores, dict) or not servidores:
        hallazgos.append(_error("mcp.servidores", "mcp.json", "Falta mcpServers con un servidor."))
        return
    if len(servidores) > 1:
        hallazgos.append(
            _error("mcp.varios", "mcp.json", "Solo se puede conectar un servidor MCP por plugin.")
        )
    for nombre, servidor in servidores.items():
        if not isinstance(servidor, dict):
            hallazgos.append(_error("mcp.servidor", "mcp.json", f"{nombre} no es un objeto."))
            continue
        tipo = servidor.get("type")
        if tipo not in {"streamable-http", "sse"}:
            hallazgos.append(
                _error(
                    "mcp.transporte", "mcp.json", f"{nombre}: type debe ser streamable-http o sse."
                )
            )
        url = servidor.get("url")
        if not isinstance(url, str) or not url.startswith("https://"):
            hallazgos.append(_error("mcp.url", "mcp.json", f"{nombre}: falta una URL HTTPS."))
        extension = servidor.get("extensions", {})
        autenticacion = (
            extension.get("com.openai", {}).get("auth", {}) if isinstance(extension, dict) else {}
        )
        tipo_auth = autenticacion.get("type") if isinstance(autenticacion, dict) else None
        if tipo_auth not in {"none", "oauth"}:
            hallazgos.append(
                _error("mcp.auth", "mcp.json", f"{nombre}: auth.type debe ser none u oauth.")
            )
        if tipo_auth == "oauth":
            for campo in ("authorizationUrl", "tokenUrl"):
                valor = autenticacion.get(campo)
                if not isinstance(valor, str) or not valor.startswith("https://"):
                    hallazgos.append(
                        _error("mcp.oauth", "mcp.json", f"{nombre}: falta {campo} HTTPS.")
                    )
            if "client_secret" in autenticacion or "clientSecret" in autenticacion:
                hallazgos.append(
                    _error(
                        "mcp.secreto",
                        "mcp.json",
                        f"{nombre}: los secretos de cliente no van en el paquete.",
                    )
                )
        _revisar_dominios("mcp.json", servidor, hallazgos, permitir_dominio_real)


def _revisar_herramientas(paquete: Path, hallazgos: list[Hallazgo]) -> None:
    datos = _cargar_json(paquete, "datos/herramientas.json", hallazgos)
    if datos is None:
        return
    herramientas = datos.get("herramientas")
    if not isinstance(herramientas, list) or not herramientas:
        hallazgos.append(
            _error(
                "herramientas.ausente", "datos/herramientas.json", "Falta la lista de herramientas."
            )
        )
        return
    for herramienta in herramientas:
        if not isinstance(herramienta, dict):
            hallazgos.append(
                _error("herramientas.forma", "datos/herramientas.json", "Herramienta inválida.")
            )
            continue
        nombre = herramienta.get("nombre")
        if not isinstance(nombre, str) or not NOMBRE_HERRAMIENTA.fullmatch(nombre):
            hallazgos.append(
                _error(
                    "herramientas.nombre", "datos/herramientas.json", f"Nombre inválido: {nombre}"
                )
            )
        descripcion = herramienta.get("descripcion")
        if not isinstance(descripcion, str) or not descripcion.startswith("Usa esta herramienta"):
            hallazgos.append(
                _error(
                    "herramientas.descripcion",
                    "datos/herramientas.json",
                    f"{nombre}: la descripción debe empezar por «Usa esta herramienta».",
                )
            )
        if herramienta.get("readOnlyHint") is not True:
            hallazgos.append(
                _error(
                    "herramientas.solo_lectura",
                    "datos/herramientas.json",
                    f"{nombre}: readOnlyHint debe ser true.",
                )
            )
        if herramienta.get("destructiveHint") is not False:
            hallazgos.append(
                _aviso(
                    "herramientas.destructiva",
                    "datos/herramientas.json",
                    f"{nombre}: destructiveHint debería ser false.",
                )
            )
        if herramienta.get("openWorldHint") is not False:
            hallazgos.append(
                _aviso(
                    "herramientas.abierta",
                    "datos/herramientas.json",
                    f"{nombre}: openWorldHint debería ser false (datos locales).",
                )
            )
        parametros = herramienta.get("parametros", [])
        if not isinstance(parametros, list):
            hallazgos.append(
                _error(
                    "herramientas.parametros",
                    "datos/herramientas.json",
                    f"{nombre}: parametros inválido.",
                )
            )
            continue
        for parametro in parametros:
            if str(parametro).casefold() in PARAMETROS_PROHIBIDOS:
                hallazgos.append(
                    _error(
                        "herramientas.parametro_prohibido",
                        "datos/herramientas.json",
                        f"{nombre}: no puede aceptar {parametro}.",
                    )
                )


def _revisar_datos(paquete: Path, hallazgos: list[Hallazgo], permitir_dominio_real: bool) -> None:
    for nombre in ("datos/catalogo.json", "datos/calendario.json", "datos/expediente.json"):
        datos = _cargar_json(paquete, nombre, hallazgos)
        if datos is None:
            continue
        if datos.get("ficticio") is not True:
            hallazgos.append(
                _error(
                    "datos.ficticio",
                    nombre,
                    "Los datos de ejemplo deben declarar «ficticio»: true.",
                )
            )
        _revisar_dominios(nombre, datos, hallazgos, permitir_dominio_real)
        for clave, valor in _pares(datos):
            if (
                (clave == "id" or clave.endswith("_id"))
                and isinstance(valor, str)
                and not valor.startswith("demo-")
            ):
                hallazgos.append(
                    _error(
                        "datos.id_no_ficticio",
                        nombre,
                        f"El identificador {valor} no usa el prefijo demo-.",
                    )
                )
            if clave == "email" and isinstance(valor, str) and not valor.endswith("@example.com"):
                hallazgos.append(
                    _error("datos.email", nombre, f"El correo {valor} no es de ejemplo.")
                )


def _pares(valor: Any) -> Iterator[tuple[str, Any]]:
    if isinstance(valor, dict):
        for clave, item in valor.items():
            yield str(clave), item
            yield from _pares(item)
    elif isinstance(valor, list):
        for item in valor:
            yield from _pares(item)


def _revisar_secretos(paquete: Path, hallazgos: list[Hallazgo]) -> None:
    for ruta in sorted(paquete.rglob("*")):
        if not ruta.is_file() or ruta.suffix not in SUFIJOS_TEXTO:
            continue
        texto = ruta.read_text(encoding="utf-8", errors="replace")
        relativa = str(ruta.relative_to(paquete))
        for codigo, patron in PATRONES_SECRETO:
            if patron.search(texto):
                hallazgos.append(
                    _error(codigo, relativa, "Hay una credencial o un secreto en el paquete.")
                )
        if RUTA_ABSOLUTA.search(texto):
            hallazgos.append(
                _error("rutas.absoluta", relativa, "Hay una ruta absoluta; usa rutas relativas.")
            )


def _revisar_tamano(paquete: Path, hallazgos: list[Hallazgo]) -> None:
    total = 0
    for ruta in paquete.rglob("*"):
        if not ruta.is_file() or "__pycache__" in ruta.parts:
            continue
        tamano = ruta.stat().st_size
        total += tamano
        relativa = str(ruta.relative_to(paquete))
        if tamano > 256 * 1024:
            hallazgos.append(_error("tamano.fichero", relativa, "Fichero mayor de 256 KiB."))
        if ruta.suffix not in SUFIJOS_PERMITIDOS:
            hallazgos.append(
                _aviso(
                    "tamano.sufijo", relativa, f"Sufijo no previsto en el ejemplo: {ruta.suffix}"
                )
            )
    if total > 1024 * 1024:
        hallazgos.append(_error("tamano.total", ".", "El paquete supera 1 MiB."))


def validar_paquete(paquete: Path, *, permitir_dominio_real: bool = False) -> list[Hallazgo]:
    """Devuelve los hallazgos del paquete; no lanza excepciones por datos mal formados."""

    hallazgos: list[Hallazgo] = []
    if not paquete.is_dir():
        return [_error("estructura.no_existe", str(paquete), "El paquete no es un directorio.")]

    _revisar_estructura(paquete, hallazgos)
    manifiesto = _cargar_json(paquete, "plugin.json", hallazgos)
    if manifiesto is not None:
        _revisar_dominios("plugin.json", manifiesto, hallazgos, permitir_dominio_real)
        _revisar_manifiesto(manifiesto, hallazgos)
    mcp = _cargar_json(paquete, "mcp.json", hallazgos)
    if mcp is not None:
        _revisar_mcp(mcp, hallazgos, permitir_dominio_real)
    _revisar_herramientas(paquete, hallazgos)
    _revisar_datos(paquete, hallazgos, permitir_dominio_real)
    _revisar_secretos(paquete, hallazgos)
    _revisar_tamano(paquete, hallazgos)
    return hallazgos


def main(argv: list[str] | None = None) -> int:
    analizador = argparse.ArgumentParser(description="Valida un paquete de ejemplo de MCP remoto.")
    analizador.add_argument("paquete", type=Path, help="Directorio del paquete a validar.")
    analizador.add_argument(
        "--json", action="store_true", help="Imprime el informe en JSON en vez de texto."
    )
    analizador.add_argument(
        "--permitir-dominio-real",
        action="store_true",
        help="No falla con dominios reales; úsalo solo para revisar un paquete ya autorizado.",
    )
    opciones = analizador.parse_args(argv)

    hallazgos = validar_paquete(
        opciones.paquete, permitir_dominio_real=opciones.permitir_dominio_real
    )
    errores = sum(1 for hallazgo in hallazgos if hallazgo.nivel == "error")
    avisos = len(hallazgos) - errores

    if opciones.json:
        print(
            json.dumps(
                {
                    "paquete": str(opciones.paquete),
                    "errores": errores,
                    "avisos": avisos,
                    "hallazgos": [asdict(hallazgo) for hallazgo in hallazgos],
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    else:
        for hallazgo in hallazgos:
            cabecera = f"{hallazgo.nivel.upper():5} {hallazgo.codigo:34}"
            print(f"{cabecera} {hallazgo.ruta}: {hallazgo.mensaje}")
        print(f"\n{errores} errores, {avisos} avisos.")

    return 1 if errores else 0


if __name__ == "__main__":
    raise SystemExit(main())
