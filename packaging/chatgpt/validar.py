#!/usr/bin/env python3
"""Valida el paquete de ChatGPT Desktop contra lo que la documentación sí exige.

Comprueba forma y honestidad, no el comportamiento de la app: no abre ChatGPT, no contacta
con la red y no lee nada del ordenador fuera del paquete. Lo que la app haga con el paquete
se prueba a mano; lo que el paquete *dice* ser se comprueba aquí.

    python3 packaging/chatgpt/validar.py
    python3 packaging/chatgpt/validar.py --json
    python3 packaging/chatgpt/validar.py --paquete /ruta/a/otra/copia

Sale con 1 si algo no cuadra. Nunca escribe en el repositorio.
"""

from __future__ import annotations

import argparse
import ast
import json
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

AQUI = Path(__file__).resolve().parent
ESQUEMA_PLUGIN = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"
ESQUEMA_MCP = "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json"
PLACEHOLDER = "${PLUGIN_ROOT}"

KEBAB = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
SEMVER = re.compile(r"^\d+\.\d+\.\d+$")

# Lo que no puede aparecer en un paquete que se instala en el ordenador de un estudiante.
SECRETOS = (
    ("cookie_de_sesion", re.compile(r"MoodleSession\s*=")),
    ("contrasinal_en_claro", re.compile(r"(?i)\bpassword\s*[:=]\s*\S")),
    ("clave_privada", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
    ("jwt", re.compile(r"eyJ[A-Za-z0-9_-]{10,}\.")),
    ("clave_openai", re.compile(r"\bsk-[A-Za-z0-9]{16,}")),
    ("clave_aws", re.compile(r"\bAKIA[0-9A-Z]{16}\b")),
)

# Dependencias que se mueven solas: una rama, un zip de rama, un `pip install` de una URL.
MUTABLES = (
    ("rama_de_github", re.compile(r"archive/refs/heads")),
    ("zip_de_commit", re.compile(r"archive/[0-9a-f]{7,40}\.zip")),
    ("pip_install_remoto", re.compile(r"(?i)pip\s+install\s+[^\n]*https?://")),
)

RED = frozenset(
    {
        "socket",
        "ssl",
        "http",
        "urllib",
        "ftplib",
        "telnetlib",
        "smtplib",
        "xmlrpc",
        "webbrowser",
        "requests",
        "httpx",
        "aiohttp",
    }
)

LOCALES = frozenset({"proxy", "motor"})
FICHEROS_TEXTO = frozenset({".py", ".json", ".md", ".txt", ".toml", ".cfg", ".ini", ".sh", ".ps1"})

# Lo que no viaja en el ZIP: las pruebas, las herramientas y la salida del empaquetado.
NO_VIAJAN = frozenset({"pruebas", "dist", "__pycache__"})
NO_VIAJAN_FICHEROS = frozenset({"validar.py", "empaquetar.py", "medir.py"})


@dataclass(frozen=True)
class Resultado:
    id: str
    ok: bool
    detalle: str

    def linea(self) -> str:
        marca = "ok  " if self.ok else "FALLA"
        return f"{marca} {self.id}: {self.detalle}"


def _leer_json(ruta: Path) -> tuple[dict | None, str]:
    if not ruta.is_file():
        return None, f"no existe {ruta.name}"
    try:
        with ruta.open(encoding="utf-8") as fichero:
            datos = json.load(fichero)
    except (OSError, ValueError) as exc:
        return None, f"JSON inválido en {ruta.name}: {exc}"
    if not isinstance(datos, dict):
        return None, f"{ruta.name} no es un objeto JSON"
    return datos, ""


def _version_del_repositorio(paquete: Path) -> str | None:
    for candidato in (paquete.parent.parent / "pyproject.toml", paquete.parent / "pyproject.toml"):
        if not candidato.is_file():
            continue
        try:
            with candidato.open("rb") as fichero:
                return str(tomllib.load(fichero)["project"]["version"])
        except (OSError, KeyError, tomllib.TOMLDecodeError):
            return None
    return None


def viaja(ruta: Path, paquete: Path) -> bool:
    """`True` si el fichero acaba dentro del paquete que se instala."""

    relativo = ruta.relative_to(paquete)
    if any(parte in NO_VIAJAN for parte in relativo.parts):
        return False
    return relativo.as_posix() not in NO_VIAJAN_FICHEROS


def _ficheros_texto(paquete: Path, solo_enviados: bool) -> list[Path]:
    return [
        ruta
        for ruta in sorted(paquete.rglob("*"))
        if ruta.is_file()
        and ruta.suffix in FICHEROS_TEXTO
        and "__pycache__" not in ruta.parts
        and (not solo_enviados or viaja(ruta, paquete))
    ]


def _frontmatter(texto: str) -> dict[str, str]:
    if not texto.startswith("---"):
        return {}
    cierre = texto.find("\n---", 3)
    if cierre < 0:
        return {}
    datos: dict[str, str] = {}
    for linea in texto[3:cierre].splitlines():
        if ":" not in linea:
            continue
        clave, valor = linea.split(":", 1)
        datos[clave.strip()] = valor.strip().strip("\"'")
    return datos


def _imports(fichero: Path) -> set[str]:
    arbol = ast.parse(fichero.read_text(encoding="utf-8"), filename=str(fichero))
    nombres: set[str] = set()
    for nodo in ast.walk(arbol):
        if isinstance(nodo, ast.Import):
            nombres.update(alias.name.split(".")[0] for alias in nodo.names)
        elif isinstance(nodo, ast.ImportFrom) and nodo.level == 0 and nodo.module:
            nombres.add(nodo.module.split(".")[0])
    return nombres


# --- Comprobaciones -------------------------------------------------------


def revisar_manifiesto(paquete: Path, version_esperada: str | None) -> list[Resultado]:
    resultados: list[Resultado] = []
    manifiesto, fallo = _leer_json(paquete / "plugin.json")
    resultados.append(
        Resultado("manifiesto.presente", manifiesto is not None, fallo or "plugin.json")
    )
    if manifiesto is None:
        return resultados

    esquema = manifiesto.get("$schema")
    resultados.append(
        Resultado(
            "manifiesto.esquema",
            esquema == ESQUEMA_PLUGIN,
            f"{esquema}" if esquema else "sin $schema",
        )
    )

    nombre = manifiesto.get("name")
    resultados.append(
        Resultado(
            "manifiesto.nombre",
            isinstance(nombre, str) and bool(KEBAB.match(nombre)),
            f"{nombre!r} (kebab-case estable)",
        )
    )

    version = manifiesto.get("version")
    if not isinstance(version, str) or not SEMVER.match(version):
        resultados.append(Resultado("manifiesto.version", False, f"{version!r} no es semver"))
    elif version_esperada is not None and version != version_esperada:
        resultados.append(
            Resultado(
                "manifiesto.version",
                False,
                f"el paquete dice {version} y el repositorio publica {version_esperada}",
            )
        )
    else:
        resultados.append(
            Resultado("manifiesto.version", True, f"{version} (la misma de pyproject.toml)")
        )

    descripcion = manifiesto.get("description")
    resultados.append(
        Resultado(
            "manifiesto.descripcion",
            isinstance(descripcion, str) and len(descripcion.strip()) >= 20,
            f"{len(descripcion.strip()) if isinstance(descripcion, str) else 0} caracteres",
        )
    )
    return resultados


def revisar_extension_openai(paquete: Path) -> list[Resultado]:
    manifiesto, _ = _leer_json(paquete / "plugin.json")
    if manifiesto is None:
        return [Resultado("openai.presente", False, "sin plugin.json")]
    extension = ((manifiesto.get("extensions") or {}).get("com.openai")) or {}
    interfaz = extension.get("interface") or {}

    faltan = [
        clave
        for clave in ("displayName", "shortDescription", "longDescription", "developerName")
        if not isinstance(interfaz.get(clave), str) or not interfaz.get(clave, "").strip()
    ]
    resultados = [
        Resultado(
            "openai.interface", not faltan, "faltan " + ", ".join(faltan) if faltan else "completa"
        )
    ]

    prompts = interfaz.get("defaultPrompt")
    resultados.append(
        Resultado(
            "openai.prompts",
            isinstance(prompts, list)
            and 1 <= len(prompts) <= 3
            and all(isinstance(p, str) for p in prompts),
            f"{len(prompts) if isinstance(prompts, list) else 0} prompts de arranque",
        )
    )

    capacidades = interfaz.get("capabilities")
    resultados.append(
        Resultado(
            "openai.capacidades",
            isinstance(capacidades, list) and all(isinstance(c, str) for c in capacidades),
            f"{capacidades}",
        )
    )

    rutas = [
        (clave, valor)
        for clave, valor in list(interfaz.items()) + list(extension.items())
        if isinstance(valor, str) and valor.startswith("./")
    ]
    inexistentes = [
        f"{clave}={valor}" for clave, valor in rutas if not (paquete / valor[2:]).is_file()
    ]
    resultados.append(
        Resultado(
            "openai.rutas",
            not inexistentes,
            ", ".join(inexistentes) if inexistentes else f"{len(rutas)} rutas relativas resuelven",
        )
    )
    return resultados


def revisar_skills(paquete: Path) -> list[Resultado]:
    carpeta = paquete / "skills"
    directorios = sorted(p for p in carpeta.glob("*") if p.is_dir()) if carpeta.is_dir() else []
    resultados = [
        Resultado("skills.presentes", bool(directorios), f"{len(directorios)} skills en skills/")
    ]
    problemas: list[str] = []
    for directorio in directorios:
        skill = directorio / "SKILL.md"
        if not skill.is_file():
            problemas.append(f"{directorio.name}: sin SKILL.md")
            continue
        datos = _frontmatter(skill.read_text(encoding="utf-8"))
        if datos.get("name") != directorio.name:
            problemas.append(f"{directorio.name}: name={datos.get('name')!r}")
        if len(datos.get("description", "")) < 40:
            problemas.append(f"{directorio.name}: descripción corta o ausente")
    resultados.append(
        Resultado(
            "skills.frontmatter",
            not problemas,
            "; ".join(problemas) if problemas else "name y description en todas",
        )
    )
    return resultados


def revisar_mcp(paquete: Path) -> list[Resultado]:
    resultados: list[Resultado] = []
    mcp, fallo = _leer_json(paquete / "mcp.json")
    resultados.append(Resultado("mcp.presente", mcp is not None, fallo or "mcp.json"))
    if mcp is None:
        return resultados

    esquema = mcp.get("$schema")
    resultados.append(
        Resultado("mcp.esquema", esquema == ESQUEMA_MCP, f"{esquema}" if esquema else "sin $schema")
    )

    servidores = mcp.get("mcpServers")
    if not isinstance(servidores, dict) or len(servidores) != 1:
        resultados.append(
            Resultado(
                "mcp.servidores",
                False,
                f"{len(servidores) if isinstance(servidores, dict) else 0} entradas",
            )
        )
        return resultados
    nombre, entrada = next(iter(servidores.items()))
    if not isinstance(entrada, dict):
        resultados.append(Resultado("mcp.servidores", False, f"{nombre} no es un objeto"))
        return resultados
    resultados.append(Resultado("mcp.servidores", True, f"uno: {nombre}"))

    tipo = entrada.get("type")
    resultados.append(
        Resultado("mcp.transporte", tipo == "stdio", f"type={tipo!r} (local, sin servidor remoto)")
    )

    comando = entrada.get("command")
    problemas: list[str] = []
    if not isinstance(comando, str) or not comando.strip():
        problemas.append("sin command")
    elif "/" in comando or "\\" in comando:
        problemas.append(f"command es una ruta: {comando}")
    elif "://" in comando:
        problemas.append("command es una URL")
    resultados.append(
        Resultado(
            "mcp.comando",
            not problemas,
            "; ".join(problemas) if problemas else f"command={comando}",
        )
    )

    argumentos = entrada.get("args")
    escapados: list[str] = []
    resueltos: list[str] = []
    if not isinstance(argumentos, list) or not all(isinstance(a, str) for a in argumentos):
        resultados.append(Resultado("mcp.args", False, "args no es una lista de cadenas"))
    else:
        for argumento in argumentos:
            if argumento.startswith(PLACEHOLDER + "/"):
                relativo = argumento[len(PLACEHOLDER) + 1 :]
                ruta = (paquete / relativo).resolve()
                try:
                    ruta.relative_to(paquete.resolve())
                except ValueError:
                    escapados.append(argumento)
                    continue
                if not ruta.is_file():
                    escapados.append(f"{argumento} (no existe)")
                else:
                    resueltos.append(relativo)
            elif argumento.startswith("/") or re.match(r"^[A-Za-z]:[\\/]", argumento):
                escapados.append(f"{argumento} (ruta absoluta: no viaja en el paquete)")
        resultados.append(
            Resultado(
                "mcp.args",
                not escapados,
                "; ".join(escapados) if escapados else f"resuelven dentro del paquete: {resueltos}",
            )
        )

    cwd = entrada.get("cwd")
    resultados.append(
        Resultado("mcp.cwd", cwd == PLACEHOLDER, f"cwd={cwd!r} (debe ser {PLACEHOLDER})")
    )

    texto = json.dumps(mcp, ensure_ascii=False)
    secretos = [nombre_patron for nombre_patron, patron in SECRETOS if patron.search(texto)]
    resultados.append(
        Resultado(
            "mcp.sin_secretos",
            not secretos,
            ", ".join(secretos) if secretos else "sin credenciales",
        )
    )
    return resultados


def revisar_variante_windows(paquete: Path) -> list[Resultado]:
    canonico, _ = _leer_json(paquete / "mcp.json")
    variante, fallo = _leer_json(paquete / "mcp.windows.json")
    resultados = [Resultado("windows.presente", variante is not None, fallo or "mcp.windows.json")]
    if canonico is None or variante is None:
        return resultados
    try:
        a = next(iter(canonico["mcpServers"].values()))
        b = next(iter(variante["mcpServers"].values()))
    except (KeyError, AttributeError, StopIteration):
        return [*resultados, Resultado("windows.variante", False, "estructura distinta")]
    diferencias = sorted(clave for clave in set(a) | set(b) if a.get(clave) != b.get(clave))
    distinta_esperada = diferencias == ["args", "command"]
    # El último argumento tiene que seguir siendo el mismo arranque del paquete.
    mismos_argumentos = a.get("args", [""])[-1:] == b.get("args", [""])[-1:]
    resultados.append(
        Resultado(
            "windows.variante",
            distinta_esperada and mismos_argumentos,
            f"difiere en {diferencias}; mismo arranque={mismos_argumentos}",
        )
    )
    return resultados


def revisar_runtime(paquete: Path) -> list[Resultado]:
    carpeta = paquete / "runtime"
    ficheros = sorted(carpeta.glob("*.py")) if carpeta.is_dir() else []
    resultados = [Resultado("runtime.presente", bool(ficheros), f"{len(ficheros)} módulos")]
    if not ficheros:
        return resultados

    arranque = carpeta / "arranque.py"
    resultados.append(Resultado("runtime.arranque", arranque.is_file(), "runtime/arranque.py"))

    stdlib = set(sys.stdlib_module_names)
    ajenos: list[str] = []
    de_red: list[str] = []
    for fichero in ficheros:
        try:
            nombres = _imports(fichero)
        except SyntaxError as exc:
            ajenos.append(f"{fichero.name}: no compila ({exc.msg})")
            continue
        for nombre in sorted(nombres):
            if nombre in RED:
                de_red.append(f"{fichero.name}:{nombre}")
            if nombre not in stdlib and nombre not in LOCALES:
                ajenos.append(f"{fichero.name}:{nombre}")
    resultados.append(
        Resultado(
            "runtime.autocontenido",
            not ajenos,
            ", ".join(ajenos) if ajenos else "solo biblioteca estándar",
        )
    )
    resultados.append(
        Resultado(
            "runtime.sin_red", not de_red, ", ".join(de_red) if de_red else "sin sockets ni HTTP"
        )
    )
    return resultados


def revisar_secretos_y_mutables(paquete: Path) -> list[Resultado]:
    """Lo que se comprueba es **lo que viaja**: es lo que acaba en un ordenador ajeno.

    Las pruebas se quedan fuera a propósito: fabrican cookies y claves falsas para probar
    que este mismo validador las detecta.
    """

    secretos: list[str] = []
    mutables: list[str] = []
    enviados = [
        ruta for ruta in _ficheros_texto(paquete, solo_enviados=False) if viaja(ruta, paquete)
    ]
    for fichero in enviados:
        texto = fichero.read_text(encoding="utf-8", errors="replace")
        relativo = fichero.relative_to(paquete).as_posix()
        for nombre, patron in SECRETOS:
            if patron.search(texto):
                secretos.append(f"{relativo}:{nombre}")
        for nombre, patron in MUTABLES:
            if patron.search(texto):
                mutables.append(f"{relativo}:{nombre}")
    return [
        Resultado(
            "paquete.sin_secretos",
            not secretos,
            ", ".join(secretos) if secretos else f"{len(enviados)} ficheros que viajan, limpios",
        ),
        Resultado(
            "paquete.sin_dependencias_mutables",
            not mutables,
            ", ".join(mutables)
            if mutables
            else f"sin ramas ni URLs de instalación en los {len(enviados)} ficheros que viajan",
        ),
    ]


def revisar_instrucciones(paquete: Path) -> list[Resultado]:
    ruta = paquete / "assets" / "INSTALACION.md"
    if not ruta.is_file():
        return [Resultado("instrucciones.presentes", False, "falta assets/INSTALACION.md")]
    texto = ruta.read_text(encoding="utf-8")
    claves = {
        "boton_plugins": "Plugins" in texto,
        "salir_y_reabrir": "Reiniciar" in texto,
        "acceso_oficial": "campus login" in texto,
        "desktop_only": "Desktop" in texto,
    }
    faltan = [nombre for nombre, presente in claves.items() if not presente]
    return [
        Resultado(
            "instrucciones.presentes",
            not faltan,
            f"faltan {faltan}" if faltan else "pasos gráficos completos",
        )
    ]


def revisar_catalogo(paquete: Path) -> list[Resultado]:
    catalogo, fallo = _leer_json(paquete / "assets" / "marketplace-personal.json")
    if catalogo is None:
        return [Resultado("catalogo.presente", False, fallo)]
    entradas = catalogo.get("plugins")
    if not isinstance(entradas, list) or not entradas:
        return [Resultado("catalogo.presente", False, "sin plugins[]")]
    problemas: list[str] = []
    for entrada in entradas:
        origen = entrada.get("source") or {}
        ruta = origen.get("path") if isinstance(origen, dict) else None
        politica = entrada.get("policy") or {}
        if not isinstance(ruta, str) or not ruta.startswith("./"):
            problemas.append("source.path debe empezar por ./")
        if "installation" not in politica or "authentication" not in politica:
            problemas.append("policy incompleta")
        if not entrada.get("category"):
            problemas.append("sin category")
        if not entrada.get("name"):
            problemas.append("sin name")
    return [
        Resultado(
            "catalogo.presente",
            not problemas,
            "; ".join(problemas)
            if problemas
            else f"{len(entradas)} entrada(s) con la forma documentada",
        )
    ]


def revisar_plataformas(paquete: Path) -> list[Resultado]:
    """La tabla de destinos tiene que ser cierta, no una lista de deseos.

    Se cruza con `mcp.json` y `mcp.windows.json`: si alguien cambia un intérprete en un sitio y
    no en el otro, aquí se ve. Y exige las dos arquitecturas en los tres sistemas, porque Linux
    no es un extra opcional.
    """

    tabla, fallo = _leer_json(paquete / "plataformas.json")
    if tabla is None:
        return [Resultado("plataformas.presente", False, fallo)]

    motor = tabla.get("motor") or {}
    destinos = tabla.get("destinos") or []
    resultados: list[Resultado] = [
        Resultado("plataformas.presente", True, f"{len(destinos)} destinos"),
        Resultado(
            "plataformas.transporte",
            motor.get("transporte") == "stdio",
            f"motor.transporte={motor.get('transporte')!r} (stdio estándar, sin servidor remoto)",
        ),
    ]

    sistemas = {destino.get("platform") for destino in destinos}
    maquinas = {destino.get("platform"): set() for destino in destinos}
    for destino in destinos:
        maquinas[destino.get("platform")].add(destino.get("machine"))
    faltan = {
        plataforma: sorted({"x86_64", "arm64"} - (maquinas.get(plataforma) or set()))
        for plataforma in ("darwin", "win32", "linux")
    }
    faltan = {plataforma: lista for plataforma, lista in faltan.items() if lista}
    resultados.append(
        Resultado(
            "plataformas.cobertura",
            sistemas == {"darwin", "win32", "linux"} and not faltan,
            f"sistemas={sorted(sistemas)}; sin cubrir={faltan}"
            if faltan
            else "3 sistemas × 2 arquitecturas",
        )
    )

    problemas: list[str] = []
    entrada_esperada = PLACEHOLDER + "/" + str(motor.get("entrada", ""))
    for destino in destinos:
        nombre = destino.get("id", "?")
        mcp, error = _leer_json(paquete / str(destino.get("mcp", "")))
        if mcp is None:
            problemas.append(f"{nombre}: {error}")
            continue
        try:
            servidor = next(iter(mcp["mcpServers"].values()))
        except (KeyError, AttributeError, StopIteration):
            problemas.append(f"{nombre}: mcp sin servidores")
            continue
        if servidor.get("type") != "stdio":
            problemas.append(f"{nombre}: type={servidor.get('type')!r}")
        if (servidor.get("args") or [""])[-1] != entrada_esperada:
            problemas.append(f"{nombre}: args no acaban en {entrada_esperada}")
        clave = "intérprete_windows" if destino.get("platform") == "win32" else "intérprete"
        esperado = list(motor.get(clave) or [])
        en_mcp = [servidor.get("command"), *(servidor.get("args") or [])[:-1]]
        if esperado != en_mcp:
            problemas.append(
                f"{nombre}: {clave}={esperado} no es lo que lanza su mcp.json ({en_mcp})"
            )
        if not destino.get("ci"):
            problemas.append(f"{nombre}: sin runner de CI")
    resultados.append(
        Resultado(
            "plataformas.coherente",
            not problemas,
            "; ".join(problemas) if problemas else "cada destino coincide con su mcp.json",
        )
    )

    vendorizado = bool(motor.get("runtime_vendorizado"))
    hay_runtime = (paquete / "python").is_dir() or (paquete / "runtime" / "python").is_dir()
    resultados.append(
        Resultado(
            "plataformas.sin_runtime_vendorizado",
            not vendorizado and not hay_runtime,
            "un solo artefacto para los seis destinos"
            if not vendorizado and not hay_runtime
            else "el paquete dice o lleva un intérprete vendorizado",
        )
    )

    alternativo = motor.get("alternativo")
    if isinstance(alternativo, dict):
        problemas_alt: list[str] = []
        contrato = alternativo.get("contrato")
        if not contrato or not (paquete / str(contrato)).is_file():
            problemas_alt.append(f"contrato={contrato!r} no existe")
        comando = str(alternativo.get("comando", ""))
        if not comando.startswith(PLACEHOLDER + "/"):
            problemas_alt.append("el comando no empieza por ${PLUGIN_ROOT}/")
        if not alternativo.get("que_no_cambia"):
            problemas_alt.append("no dice qué restricciones del cliente siguen igual")
        ruta_binario = paquete / comando[len(PLACEHOLDER) + 1 :] if comando else paquete
        if comando and ruta_binario.exists():
            problemas_alt.append("el binario viaja en el paquete: es un plan, no un artefacto")
        resultados.append(
            Resultado(
                "plataformas.alternativo",
                not problemas_alt,
                "; ".join(problemas_alt)
                if problemas_alt
                else f"declarado y no enviado ({alternativo.get('estado')})",
            )
        )

    clientes = {cliente.get("id") for cliente in tabla.get("clientes") or []}
    linux_documentado = any(
        any("Linux" in str(s) for s in cliente.get("sistemas") or [])
        for cliente in tabla.get("clientes") or []
        if cliente.get("id") == "chatgpt-desktop"
    )
    resultados.append(
        Resultado(
            "plataformas.clientes",
            {"chatgpt-desktop"} <= clientes and linux_documentado,
            f"clientes={sorted(c for c in clientes if c)}; "
            f"Linux documentado en el cliente={linux_documentado}",
        )
    )
    return resultados


def revisar(paquete: Path) -> list[Resultado]:
    version_esperada = _version_del_repositorio(paquete)
    return [
        *revisar_manifiesto(paquete, version_esperada),
        *revisar_extension_openai(paquete),
        *revisar_skills(paquete),
        *revisar_mcp(paquete),
        *revisar_variante_windows(paquete),
        *revisar_runtime(paquete),
        *revisar_secretos_y_mutables(paquete),
        *revisar_instrucciones(paquete),
        *revisar_catalogo(paquete),
        *revisar_plataformas(paquete),
    ]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Valida el paquete de ChatGPT Desktop.")
    parser.add_argument("--paquete", type=Path, default=AQUI, help="carpeta del paquete")
    parser.add_argument("--json", action="store_true", help="salida legible por máquina")
    argumentos = parser.parse_args(argv)

    paquete = argumentos.paquete.resolve()
    if not paquete.is_dir():
        print(f"no existe la carpeta {paquete}", file=sys.stderr)
        return 2

    resultados = revisar(paquete)
    fallos = [resultado for resultado in resultados if not resultado.ok]

    if argumentos.json:
        print(
            json.dumps(
                {
                    "paquete": str(paquete),
                    "total": len(resultados),
                    "fallos": len(fallos),
                    "resultados": [
                        {"id": r.id, "ok": r.ok, "detalle": r.detalle} for r in resultados
                    ],
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    else:
        for resultado in resultados:
            print(resultado.linea())
        print()
        print(
            f"{len(resultados) - len(fallos)}/{len(resultados)} comprobaciones en verde"
            + (f"; {len(fallos)} en rojo" if fallos else "")
        )
    return 1 if fallos else 0


if __name__ == "__main__":
    raise SystemExit(main())
