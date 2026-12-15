"""Valida un paquete de plugin/MCP sin red, sin cuentas y sin datos reales.

El contrato de referencia es **uno solo**: `remote/manifiestos/connector.json`, el descriptor
del gateway MCP de `remote/src/campus_usc_remote`. Todo lo que se valide aquí se mide contra
él, porque el repositorio tiene un único servidor permitido y un paquete que se desvíe de ese
contrato es un paquete que se distribuiría y fallaría en la primera llamada.

Se validan las dos formas que hay en el repositorio:

* un **paquete** Agent Plugins 1.0 (`plugin.json` + `mcp.json`), como `remote/paquete-demo/`;
* un **canal** (`connector.json` con `canal`), como `remote/claude/`, que no repite catálogo ni
  scopes: los hereda del contrato y aquí se comprueba que coinciden.

Esta herramienta no publica nada ni contacta con ningún servidor: solo lee ficheros.

Uso:
    python remote/validar_paquete.py remote/paquete-demo
    python remote/validar_paquete.py remote/claude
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
    # Aprobar no es un argumento. Un parámetro con estos nombres es la forma en que un modelo
    # se firmaría su propio consentimiento, que es justo lo que el contrato prohíbe.
    "aprobado",
    "aprobada",
    "aprobacion",
    "aprobación",
    "approved",
    "approval",
    "consentimiento",
    "consent",
    "confirmado",
}

#: Nombres que no pueden ser herramientas, porque aprobar ocurre en la superficie humana.
HERRAMIENTAS_DE_APROBACION = (
    "aprobar",
    "approve",
    "deny",
    "denegar",
    "grant",
    "conceder",
    "consent",
    "consentimiento",
    "login",
    "pegar_sesion",
    "pegar_sesión",
)

#: El contrato único, del que este validador toma el gateway y su catálogo.
CONTRATO = Path(__file__).resolve().parent / "manifiestos" / "connector.json"

#: Hosts de documentación de los proveedores a los que un canal puede enlazar. No son parte
#: del gateway: son citas, y por eso se admiten sin abrir la puerta a cualquier dominio real.
HOSTS_DE_DOCUMENTACION = frozenset(
    {
        "support.claude.com",
        "claude.com",
        "claude.ai",
        "platform.claude.com",
        "developers.openai.com",
        "help.openai.com",
        "modelcontextprotocol.io",
    }
)

#: Un host de bucle local es la única excepción al HTTPS: es donde el prototipo se arranca
#: sin desplegar nada, y `127.0.0.1` no sale de la máquina.
LOOPBACK_HOSTS = frozenset({"127.0.0.1", "::1", "localhost"})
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


@dataclass(frozen=True)
class Contrato:
    """Lo que el gateway declara ser, leído de `manifiestos/connector.json`.

    Es la única fuente de verdad del validador: la URL del recurso, quién emite, qué
    herramientas existen y qué scopes se conceden salen de aquí y no de cada paquete.
    """

    mcp_url: str
    issuer: str
    endpoints: dict[str, str]
    scopes: tuple[str, ...]
    herramientas: frozenset[str]
    not_tools: frozenset[str]


def cargar_contrato(ruta: Path = CONTRATO) -> Contrato:
    """Lee el contrato del gateway; sin él, el validador no puede decir nada útil."""

    datos = json.loads(ruta.read_text(encoding="utf-8"))
    autenticacion = datos["auth"]
    return Contrato(
        mcp_url=datos["mcp_url"],
        issuer=autenticacion["issuer"],
        endpoints={
            "authorizationUrl": autenticacion["authorization_endpoint"],
            "tokenUrl": autenticacion["token_endpoint"],
            "registrationUrl": autenticacion["registration_endpoint"],
            "resourceMetadataUrl": autenticacion["protected_resource_metadata"],
            "revocationUrl": autenticacion["revocation_endpoint"],
            "issuer": autenticacion["issuer"],
        },
        scopes=tuple(autenticacion["scopes"]),
        herramientas=frozenset(herramienta["name"] for herramienta in datos["tools"]),
        not_tools=frozenset(datos["not_tools"]),
    )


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


def _dominio_institucional(host: str) -> bool:
    """`usc.es` es el Campus y `usc.gal` su web: ninguno de los dos es un ejemplo."""

    return any(host == dominio or host.endswith(f".{dominio}") for dominio in ("usc.es", "usc.gal"))


def _revisar_dominios(
    archivo: str,
    datos: Any,
    hallazgos: list[Hallazgo],
    permitir_dominio_real: bool,
    *,
    canal: bool = False,
) -> None:
    for url in _urls(datos):
        host = _host(url)
        if not url.startswith("https://") and host not in LOOPBACK_HOSTS:
            hallazgos.append(_error("dominios.https", archivo, f"La URL no usa HTTPS: {url}"))
        if _dominio_institucional(host):
            hallazgos.append(
                _error(
                    "dominios.usc",
                    archivo,
                    f"El paquete no puede apuntar al Campus ni a su web institucional: {url}",
                )
            )
            continue
        if host in HOSTS_DE_ESQUEMA or _dominio_reservado(host) or host in LOOPBACK_HOSTS:
            continue
        if canal and host in HOSTS_DE_DOCUMENTACION:
            # Un canal cita la documentación de su proveedor. Son enlaces de lectura, no parte
            # del gateway, así que se admiten por nombre exacto y no abriendo «cualquier dominio».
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
    mcp: dict[str, Any],
    hallazgos: list[Hallazgo],
    permitir_dominio_real: bool,
    contrato: Contrato,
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
        elif url.rstrip("/") != contrato.mcp_url.rstrip("/"):
            # Un segundo servidor, o el mismo con otra URL, es una segunda superficie de
            # identidad: el cliente que llegue por la más débil sería el camino de entrada.
            hallazgos.append(
                _error(
                    "mcp.gateway_distinto",
                    "mcp.json",
                    (
                        f"{nombre}: el paquete debe apuntar al gateway único del contrato "
                        f"({contrato.mcp_url}), no a {url}."
                    ),
                )
            )
        extension = servidor.get("extensions", {})
        autenticacion = (
            extension.get("com.openai", {}).get("auth", {}) if isinstance(extension, dict) else {}
        )
        tipo_auth = autenticacion.get("type") if isinstance(autenticacion, dict) else None
        if tipo_auth == "none":
            # `auth.type: "none"` sobre un recurso que exige bearer no es una preferencia: es un
            # paquete que se distribuiría y fallaría, o que empuja a quitar la autenticación.
            hallazgos.append(
                _error(
                    "mcp.auth_none",
                    "mcp.json",
                    (
                        f"{nombre}: auth.type «none» sobre un recurso protegido es una "
                        "incoherencia; este gateway exige OAuth del conector."
                    ),
                )
            )
        elif tipo_auth != "oauth":
            hallazgos.append(_error("mcp.auth", "mcp.json", f"{nombre}: auth.type debe ser oauth."))
        if tipo_auth == "oauth":
            for campo in ("authorizationUrl", "tokenUrl"):
                valor = autenticacion.get(campo)
                if not isinstance(valor, str) or not valor.startswith("https://"):
                    hallazgos.append(
                        _error("mcp.oauth", "mcp.json", f"{nombre}: falta {campo} HTTPS.")
                    )
            for campo in ("authorizationUrl", "tokenUrl", "resourceMetadataUrl", "registrationUrl"):
                valor = autenticacion.get(campo)
                esperado = contrato.endpoints.get(campo)
                if (
                    isinstance(valor, str)
                    and esperado
                    and valor.rstrip("/") != esperado.rstrip("/")
                ):
                    hallazgos.append(
                        _error(
                            "mcp.oauth_endpoint",
                            "mcp.json",
                            f"{nombre}: {campo} no es el del contrato ({esperado}), es {valor}.",
                        )
                    )
            if autenticacion.get("pkce") != "S256":
                hallazgos.append(
                    _error(
                        "mcp.pkce",
                        "mcp.json",
                        f"{nombre}: pkce debe ser S256, no {autenticacion.get('pkce')!r}.",
                    )
                )
            scopes = autenticacion.get("scopes")
            if not isinstance(scopes, list) or not scopes:
                hallazgos.append(
                    _error("mcp.scopes", "mcp.json", f"{nombre}: falta la lista de scopes.")
                )
            else:
                fuera = [scope for scope in scopes if scope not in contrato.scopes]
                if fuera:
                    hallazgos.append(
                        _error(
                            "mcp.scope_desconocido",
                            "mcp.json",
                            (
                                f"{nombre}: scopes que el gateway no concede: "
                                f"{', '.join(str(scope) for scope in fuera)}. "
                                f"Solo {', '.join(contrato.scopes)}."
                            ),
                        )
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


def _revisar_herramientas(
    manifiesto: dict[str, Any], hallazgos: list[Hallazgo], contrato: Contrato
) -> None:
    """El paquete no inventa herramientas: las que demuestra son las del contrato.

    Un paquete remoto no lleva datos ni código: lleva manifiestos. Lo único que puede prometer
    sobre herramientas es lo que sus casos de revisión disparan, así que se comprueba ahí,
    herramienta por herramienta, contra el catálogo del gateway.
    """

    casos = (
        manifiesto.get("extensions", {})
        .get("com.openai", {})
        .get("review", {})
        .get("test_cases", {})
    )
    if not isinstance(casos, dict):
        return
    prohibidas = {nombre.casefold() for nombre in HERRAMIENTAS_DE_APROBACION}
    usadas: set[str] = set()
    for grupo in ("positive", "negative"):
        for caso in casos.get(grupo) or []:
            if not isinstance(caso, dict):
                continue
            disparada = caso.get("tools_triggered")
            if not isinstance(disparada, str) or not disparada.strip():
                continue
            for nombre in (parte.strip() for parte in disparada.split(",")):
                if not nombre:
                    continue
                usadas.add(nombre)
                if nombre in contrato.not_tools or nombre.casefold() in prohibidas:
                    hallazgos.append(
                        _error(
                            "herramientas.es_aprobacion",
                            "plugin.json",
                            (
                                f"«{nombre}» no puede ser una herramienta: aprobar ocurre en la "
                                "superficie humana, no en el catálogo del modelo."
                            ),
                        )
                    )
                elif nombre not in contrato.herramientas:
                    hallazgos.append(
                        _error(
                            "herramientas.desconocida",
                            "plugin.json",
                            (
                                f"«{nombre}» no está en el catálogo del contrato. "
                                f"Existen: {', '.join(sorted(contrato.herramientas))}."
                            ),
                        )
                    )
    if not usadas:
        hallazgos.append(
            _aviso(
                "herramientas.sin_casos",
                "plugin.json",
                "Ningún caso de revisión dispara una herramienta del contrato.",
            )
        )


def _revisar_sin_datos_locales(paquete: Path, hallazgos: list[Hallazgo]) -> None:
    """El paquete no puede traer su propia copia de los datos del gateway.

    Antes había un servidor de ejemplo con fixtures propias. Eso era un segundo servidor y una
    segunda copia de los datos, y las dos cosas se retiraron: los datos sintéticos son los de
    `campus_usc_remote.fixtures` y los sirve el gateway único. Si un paquete los duplica, el
    ejemplo puede acabar diciendo una cosa y el servidor otra.
    """

    carpeta = paquete / "datos"
    if not carpeta.is_dir():
        return
    ficheros = sorted(ruta.name for ruta in carpeta.rglob("*.json") if ruta.is_file())
    if ficheros:
        hallazgos.append(
            _error(
                "datos.duplicado",
                "datos/",
                (
                    "El paquete no lleva datos propios: los sintéticos son los del gateway "
                    f"({', '.join(ficheros)}). Duplicarlos deja que el ejemplo y el servidor "
                    "discrepen."
                ),
            )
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


def validar_paquete(
    paquete: Path, *, permitir_dominio_real: bool = False, contrato_ruta: Path = CONTRATO
) -> list[Hallazgo]:
    """Devuelve los hallazgos del paquete; no lanza excepciones por datos mal formados."""

    hallazgos: list[Hallazgo] = []
    if not paquete.is_dir():
        return [_error("estructura.no_existe", str(paquete), "El paquete no es un directorio.")]
    contrato = cargar_contrato(contrato_ruta)

    _revisar_estructura(paquete, hallazgos)
    manifiesto = _cargar_json(paquete, "plugin.json", hallazgos)
    if manifiesto is not None:
        _revisar_dominios("plugin.json", manifiesto, hallazgos, permitir_dominio_real)
        _revisar_manifiesto(manifiesto, hallazgos)
        _revisar_herramientas(manifiesto, hallazgos, contrato)
    mcp = _cargar_json(paquete, "mcp.json", hallazgos)
    if mcp is not None:
        _revisar_mcp(mcp, hallazgos, permitir_dominio_real, contrato)
    _revisar_sin_datos_locales(paquete, hallazgos)
    _revisar_secretos(paquete, hallazgos)
    _revisar_tamano(paquete, hallazgos)
    return hallazgos


def validar_conector(
    carpeta: Path,
    *,
    permitir_dominio_real: bool = False,
    contrato_ruta: Path = CONTRATO,
) -> list[Hallazgo]:
    """Valida un canal (`connector.json`) contra el contrato único.

    La regla que hace esto útil: un canal **no repite** catálogo, scopes ni precios. Si los
    repite, hay dos fuentes de verdad y una acabará mintiendo. Aquí se comprueba que lo que el
    canal declara sobre el gateway es exactamente lo que dice el contrato, y que lo propio del
    canal (callback, rangos de salida, enlaces) está donde debe.
    """

    hallazgos: list[Hallazgo] = []
    if not carpeta.is_dir():
        return [_error("estructura.no_existe", str(carpeta), "El canal no es un directorio.")]
    contrato = cargar_contrato(contrato_ruta)
    descriptor = _cargar_json(carpeta, "connector.json", hallazgos)
    if descriptor is None:
        return hallazgos

    for prohibido in ("tools", "not_tools", "costs", "budget_eur_per_month"):
        if prohibido in descriptor:
            hallazgos.append(
                _error(
                    "canal.duplica_contrato",
                    "connector.json",
                    (
                        f"«{prohibido}» no se repite en el canal: se hereda de "
                        "../manifiestos/connector.json, que es la única fuente de verdad."
                    ),
                )
            )

    if descriptor.get("synthetic") is not True:
        hallazgos.append(
            _error("canal.sintetico", "connector.json", "El ejemplo debe declarar synthetic: true.")
        )
    if descriptor.get("transport") != "streamable-http":
        hallazgos.append(
            _error(
                "canal.transporte",
                "connector.json",
                "transport debe ser streamable-http: el gateway tiene un solo transporte.",
            )
        )
    if descriptor.get("mcp_path") != "/mcp":
        hallazgos.append(
            _error("canal.ruta", "connector.json", "mcp_path debe ser /mcp para el gateway único.")
        )
    if str(descriptor.get("mcp_url", "")).rstrip("/") != contrato.mcp_url.rstrip("/"):
        hallazgos.append(
            _error(
                "canal.gateway_distinto",
                "connector.json",
                f"mcp_url debe ser el del contrato ({contrato.mcp_url}).",
            )
        )
    if descriptor.get("public_url") is not None:
        hallazgos.append(
            _error(
                "canal.publicado",
                "connector.json",
                "public_url debe ser null: no hay nada desplegado ni publicado.",
            )
        )

    autenticacion = descriptor.get("auth", {})
    if not isinstance(autenticacion, dict):
        hallazgos.append(_error("canal.auth", "connector.json", "auth no es un objeto."))
        return hallazgos
    if autenticacion.get("type") != "oauth_dcr":
        hallazgos.append(
            _error("canal.auth_tipo", "connector.json", "auth.type debe ser oauth_dcr.")
        )
    if autenticacion.get("pkce") != "S256":
        hallazgos.append(_error("canal.pkce", "connector.json", "pkce debe ser S256."))
    if autenticacion.get("client_type") != "public":
        hallazgos.append(_error("canal.cliente", "connector.json", "client_type debe ser public."))
    for campo, esperado in contrato.endpoints.items():
        valor = autenticacion.get(_CLAVE_CANAL.get(campo, campo))
        if isinstance(valor, str) and valor.rstrip("/") != esperado.rstrip("/"):
            hallazgos.append(
                _error(
                    "canal.endpoint",
                    "connector.json",
                    f"{campo} no es el del contrato ({esperado}), es {valor}.",
                )
            )
    for campo in ("issuer", "token_endpoint", "authorization_endpoint", "registration_endpoint"):
        if not isinstance(autenticacion.get(campo), str):
            hallazgos.append(
                _error("canal.endpoint_ausente", "connector.json", f"Falta auth.{campo}.")
            )
    if "client_secret" in autenticacion:
        hallazgos.append(
            _error(
                "canal.secreto",
                "connector.json",
                "Los secretos de cliente no van en un descriptor público.",
            )
        )

    solicitados = descriptor.get("requested_scopes")
    if not isinstance(solicitados, list) or not solicitados:
        hallazgos.append(
            _error(
                "canal.scopes",
                "connector.json",
                "requested_scopes debe decir qué pide el canal (mínimo privilegio).",
            )
        )
    else:
        fuera = [scope for scope in solicitados if scope not in contrato.scopes]
        if fuera:
            hallazgos.append(
                _error(
                    "canal.scope_desconocido",
                    "connector.json",
                    (
                        f"El canal pide scopes que el gateway no concede: "
                        f"{', '.join(str(scope) for scope in fuera)}."
                    ),
                )
            )

    _revisar_dominios("connector.json", descriptor, hallazgos, permitir_dominio_real, canal=True)
    _revisar_secretos(carpeta, hallazgos)
    return hallazgos


#: Cómo se llama en el descriptor del canal lo que el contrato llama de otra forma.
_CLAVE_CANAL = {
    "authorizationUrl": "authorization_endpoint",
    "tokenUrl": "token_endpoint",
    "registrationUrl": "registration_endpoint",
    "resourceMetadataUrl": "protected_resource_metadata",
    "revocationUrl": "revocation_endpoint",
    "issuer": "issuer",
}


def validar(ruta: Path, *, permitir_dominio_real: bool = False, contrato: Path = CONTRATO):
    """Valida lo que haya en `ruta`: un paquete Agent Plugins o un canal."""

    if (ruta / "connector.json").is_file() and not (ruta / "plugin.json").is_file():
        return validar_conector(
            ruta, permitir_dominio_real=permitir_dominio_real, contrato_ruta=contrato
        )
    return validar_paquete(
        ruta, permitir_dominio_real=permitir_dominio_real, contrato_ruta=contrato
    )


def main(argv: list[str] | None = None) -> int:
    analizador = argparse.ArgumentParser(
        description="Valida un paquete o un canal de MCP remoto contra el contrato del gateway."
    )
    analizador.add_argument("paquete", type=Path, help="Directorio del paquete o del canal.")
    analizador.add_argument(
        "--json", action="store_true", help="Imprime el informe en JSON en vez de texto."
    )
    analizador.add_argument(
        "--permitir-dominio-real",
        action="store_true",
        help="No falla con dominios reales; úsalo solo para revisar un paquete ya autorizado.",
    )
    analizador.add_argument(
        "--contrato",
        type=Path,
        default=CONTRATO,
        help="Descriptor del gateway contra el que se valida (por defecto, el del repositorio).",
    )
    opciones = analizador.parse_args(argv)

    hallazgos = validar(
        opciones.paquete,
        permitir_dominio_real=opciones.permitir_dominio_real,
        contrato=opciones.contrato,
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
