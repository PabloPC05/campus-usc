# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Instalador de campus-usc: explica qué se instala y por qué, y lo instala.

Lo arrancan instalar.sh (Mac y Linux) e instalar.ps1 (Windows) con `uv run`; también se
puede ejecutar a mano: `uv run instalar.py`. Solo usa la biblioteca estándar.

    --si                  no preguntes: lo recomendado para este ordenador
    --horarios / --sin-horarios
    --navegador / --sin-navegador
    --version 0.11.0      instala (o vuelve a) esa versión publicada
    --desarrollo          instala lo último de main, a sabiendas: se mueve y no hay hashes
    --simular             enseña el plan y no instala nada

De dónde se instala: de la última versión **publicada**, con los cuatro wheels de su release y
los hashes de su manifiesto (``artefactos.json``). Los ficheros se descargan a una carpeta
temporal, se comprueba su sha256 antes de instalar nada y `uv` no busca en ningún índice: las
cuatro piezas salen de esos wheels y las de fuera, fijadas en ``constraints.txt``. Si no hay
ninguna versión publicada, o no se puede preguntar, **no** se instala lo último de ``main``: se
dice y se para. El canal de desarrollo se pide con ``--desarrollo``, que instala la rama sabiendo
que se mueve y que no hay hashes que comprobar. Es la misma regla que ya aplica `campus upgrade`,
que se niega a actualizar desde ``main``.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

REPO = "PabloPC05/campus-usc"
API = f"https://api.github.com/repos/{REPO}/releases"
ARTEFACTOS = "artefactos.json"
CHECKSUMS = "SHA256SUMS"
CONSTRAINTS = "constraints.txt"
ESQUEMA = 1
# El único sitio donde se nombra el zip de una rama: el canal de desarrollo, mientras no haya
# ninguna versión publicada. Una versión se instala desde sus wheels, nunca desde aquí.
CANAL_DESARROLLO = f"https://github.com/{REPO}/archive/refs/heads/main.zip"
CORE_MB = 40
BROWSER_MB = 160
_SHA256 = re.compile(r"[0-9a-f]{64}\Z")
_TAG = re.compile(r"v[0-9][A-Za-z0-9.+-]*\Z")

# --- what this computer has -----------------------------------------------------------------

_MAC = (
    ("Chrome", "/Applications/Google Chrome.app"),
    ("Edge", "/Applications/Microsoft Edge.app"),
    ("Brave", "/Applications/Brave Browser.app"),
    ("Chromium", "/Applications/Chromium.app"),
    ("Helium", "/Applications/Helium.app"),
)
_WINDOWS = (
    ("Chrome", r"Google\Chrome\Application\chrome.exe"),
    ("Edge", r"Microsoft\Edge\Application\msedge.exe"),
    ("Brave", r"BraveSoftware\Brave-Browser\Application\brave.exe"),
)
_LINUX = (
    ("Chrome", "google-chrome"),
    ("Chrome", "google-chrome-stable"),
    ("Edge", "microsoft-edge"),
    ("Brave", "brave-browser"),
    ("Chromium", "chromium"),
    ("Chromium", "chromium-browser"),
)


@dataclass
class Machine:
    system: str  # "macOS" | "Windows" | "Linux"
    browser: str | None  # a Chromium browser the login window can use
    screen: bool  # False: a server or a session over SSH
    installed: bool  # campus-usc is already there
    others: list[str] = field(default_factory=list)  # other browsers seen (Safari, Firefox)


def find_browser(system: str) -> str | None:
    if system == "macOS":
        for name, path in _MAC:
            if Path(path).exists() or (Path.home() / path.lstrip("/")).exists():
                return name
        return None
    if system == "Windows":
        roots = [os.getenv(k) for k in ("PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA")]
        for name, relative in _WINDOWS:
            if any(root and (Path(root) / relative).exists() for root in roots):
                return name
        return None
    for name, command in _LINUX:
        if shutil.which(command):
            return name
    return None


def look() -> Machine:
    system = {"Darwin": "macOS", "Windows": "Windows"}.get(platform.system(), "Linux")
    screen = True
    if system == "Linux":
        screen = bool(os.getenv("DISPLAY") or os.getenv("WAYLAND_DISPLAY"))
    others = []
    if system == "macOS" and Path("/Applications/Safari.app").exists():
        others.append("Safari")
    if shutil.which("firefox") or Path("/Applications/Firefox.app").exists():
        others.append("Firefox")
    installed = False
    uv = shutil.which("uv")
    if uv:
        listing = subprocess.run([uv, "tool", "list"], capture_output=True, text=True, check=False)
        installed = any(line.startswith("campus-usc ") for line in listing.stdout.splitlines())
    return Machine(system, find_browser(system), screen, installed, others)


# --- what to recommend ----------------------------------------------------------------------


@dataclass
class Plan:
    horarios: bool
    navegador: bool
    version: str | None = None  # una versión publicada; None: el canal de desarrollo pedido

    def extras(self) -> list[str]:
        return [
            name for name, on in (("horarios", self.horarios), ("navegador", self.navegador)) if on
        ]

    def target(self) -> str:
        """Lo que se le pide a uv: una versión exacta, o el zip de main (desarrollo)."""

        extras = self.extras()
        name = f"campus-usc[{','.join(extras)}]" if extras else "campus-usc"
        return f"{name}=={self.version}" if self.version else f"{name} @ {CANAL_DESARROLLO}"

    def size_mb(self) -> int:
        return CORE_MB + (BROWSER_MB if self.navegador else 0)


def recommend_browser(machine: Machine) -> tuple[bool, str]:
    """(install the bundled browser?, why), for this computer."""

    if not machine.screen:
        return False, (
            "No hace falta: este ordenador no tiene pantalla (¿estás por SSH?). Entrarás "
            "copiando la sesión desde el navegador de otro equipo: campus entrar te guía."
        )
    if machine.browser:
        return False, (
            f"No hace falta: tienes {machine.browser}, y la ventana de entrar se abrirá en él "
            "(con un perfil aparte, sin tocar tus pestañas ni tus datos)."
        )
    seen = " y ".join(machine.others) or "ningún navegador compatible"
    return True, (
        f"Recomendado: no encuentro Chrome, Edge, Brave ni Chromium (veo {seen}), y la ventana "
        "de entrar necesita uno de ellos. Sin él también se puede entrar, pero copiando la "
        "sesión a mano desde tu navegador (campus entrar te guía)."
    )


# --- the menu ---------------------------------------------------------------------------------

_COLOR = bool(os.getenv("FORCE_COLOR")) or (sys.stdout.isatty() and not os.getenv("NO_COLOR"))


def _paint(text: str, code: str) -> str:
    return f"\x1b[{code}m{text}\x1b[0m" if _COLOR else text


def bold(text: str) -> str:
    return _paint(text, "1")


def muted(text: str) -> str:
    return _paint(text, "2")


def header(text: str) -> str:
    return _paint(f" {text} ", "1;38;2;225;244;241;48;2;0;0;102")


def ask(question: str, default: bool) -> bool:
    hint = "[S/n]" if default else "[s/N]"
    try:
        answer = input(f"  {question} {hint} ").strip().casefold()
    except EOFError:
        return default
    if not answer:
        return default
    return answer in {"s", "si", "sí", "y", "yes"}


def describe(machine: Machine) -> list[str]:
    if not machine.screen:
        login = "pegando la sesión desde otro equipo, sin ventana"
    elif machine.browser:
        login = f"con una ventana de {machine.browser}"
    else:
        login = "con el navegador incluido (punto 3) o pegando la sesión"
    return [
        "",
        header("USC") + "  " + bold("Instalar campus-usc · el Campus Virtual en tu terminal"),
        "",
        "  Lo que he visto en este ordenador:",
        f"   · Sistema: {machine.system}",
        f"   · Navegador para la ventana de entrar: {machine.browser or 'ninguno compatible'}"
        + (muted(f"  (también tienes {', '.join(machine.others)})") if machine.others else ""),
        f"   · Pantalla: {'sí' if machine.screen else 'no (servidor o SSH)'}",
        f"   · Cómo entrarás en el Campus: {login}",
        *(
            ["   · campus-usc ya está instalado: esto lo actualiza y cambia sus partes"]
            if machine.installed
            else []
        ),
        "",
    ]


def heading(title: str, size: str) -> str:
    """A part's title with its size at the right; every size in the same column."""

    return bold(f"  {title}".ljust(66) + size.rjust(9))


def install_line(plan: Plan) -> str:
    """La línea equivalente, para copiar a mano si algo falla."""

    if plan.version is None:
        return " ".join(f'"{item}"' if " " in item else item for item in argv("uv", plan))
    return (
        "uv tool install --reinstall --no-config --constraint constraints.txt "
        f'--find-links <carpeta con los wheels de {plan.version}> "{plan.target()}"'
    )


def parts(machine: Machine) -> list[str]:
    _, why = recommend_browser(machine)
    return [
        heading("1. El Campus  (siempre)", f"~{CORE_MB} MB"),
        "     Tareas y entregas, notas, avisos y foros, mensajes, cuestionarios, materiales,",
        "     notificaciones y tus cursos. Cada pantalla tarda unos 30 ms.",
        "",
        heading("2. Horario y exámenes  (opcional)", "+0,3 MB"),
        "     Añade campus horario, hoy, mañana y examenes, y los muestra en el Taboleiro.",
        "     No son del Campus sino de usc.gal: la primera vez tardan 1 o 2 minutos en",
        "     localizar tus asignaturas en los planes de estudio; luego, al momento.",
        "",
        heading("3. Navegador incluido para entrar  (opcional)", f"+{BROWSER_MB} MB"),
        "     Solo sirve si no tienes Chrome, Edge, Brave ni Chromium. La primera vez que",
        "     entres descarga además su motor de navegador (un minuto más).",
        *("     " + line for line in textwrap.wrap(why, 80)),
        "",
    ]


def summary(plan: Plan) -> list[str]:
    chosen = ["el Campus"]
    if plan.horarios:
        chosen.append("horario y exámenes")
    if plan.navegador:
        chosen.append("el navegador incluido")
    seconds = "10–30 s" if plan.navegador else "unos 10 s"
    origin = (
        f"la versión {plan.version} publicada, con los hashes de su manifiesto"
        if plan.version
        else "lo último de main (canal de desarrollo, pedido con --desarrollo: no es una versión "
        "y no hay hashes)"
    )
    return [
        "",
        "  " + bold("Se instalará: ") + ", ".join(chosen),
        f"  Desde {origin}.",
        f"  Ocupará unos {plan.size_mb()} MB y tardará {seconds}.",
        "",
    ]


def choose(machine: Machine, options: argparse.Namespace) -> Plan:
    """The questions in the order of the list above: 2 (horario) and then 3 (navegador)."""

    horarios = bool(options.horarios)
    if options.horarios is None and not options.si:
        horarios = ask("¿Añado horario y exámenes (2)?", False)
    wants_browser, _ = recommend_browser(machine)
    if options.navegador is not None:
        wants_browser = options.navegador
    elif not options.si and machine.screen:
        wants_browser = ask("¿Añado el navegador incluido (3)?", wants_browser)
    return Plan(horarios=horarios, navegador=wants_browser)


def _utf8_output() -> None:
    """Redirected output in UTF-8, always.

    Windows writes to files and pipes in its old code page (cp1252), which has neither the
    box drawing nor the icons: the installer run by a script or in CI
    printed «s�» with UnicodeEncodeError. A real console is unaffected (Python writes it as text).
    """

    for stream in (sys.stdout, sys.stderr):
        encoding = (getattr(stream, "encoding", None) or "").lower().replace("-", "")
        if encoding != "utf8" and hasattr(stream, "reconfigure"):
            with contextlib.suppress(ValueError, OSError):
                stream.reconfigure(encoding="utf-8", errors="replace")


# --- de dónde se instala ----------------------------------------------------------------------


class SinRed(RuntimeError):
    """No se pudo hablar con GitHub: no hay forma de saber qué versiones hay publicadas."""


class ArtefactoAlterado(RuntimeError):
    """Un fichero descargado no coincide con el sha256 que dice su versión."""


@dataclass(frozen=True)
class Publicada:
    """Una versión publicada: su etiqueta, su commit y los sha256 de su manifiesto."""

    version: str
    tag: str
    commit: str
    paquetes: dict[str, dict]
    ficheros: dict[str, str]

    def wheel(self, paquete: str) -> str:
        name = (self.paquetes.get(paquete) or {}).get("wheel")
        if not name:
            raise ArtefactoAlterado(f"la versión {self.version} no publica el wheel de {paquete}")
        return str(name)

    def requeridos(self, plan: Plan) -> list[str]:
        """Los ficheros que hay que descargar para este plan; los cuatro salen de aquí."""

        names = [self.wheel("campus-usc"), self.wheel("campus-usc-core")]
        if plan.horarios:
            names.append(self.wheel("campus-usc-horarios"))
        names.append(CONSTRAINTS)
        return names


def carpeta_artefactos(version: str) -> Path:
    """Where the verified files of ``version`` are kept.

    The same rule as ``campus_usc.artefactos.base()``, repeated here because this script runs
    *before* anything is installed and cannot import the package; ``tests/test_instalador.py``
    compares the two so they cannot drift apart.
    """

    if root := os.environ.get("CAMPUS_ARTEFACTOS"):
        return Path(root) / "artefactos" / version
    if os.name == "nt":
        local = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
        base = Path(local) / "campus-usc"
    elif sys.platform == "darwin":
        base = Path.home() / "Library" / "Application Support" / "campus-usc"
    else:
        share = os.environ.get("XDG_DATA_HOME") or (Path.home() / ".local" / "share")
        base = Path(share) / "campus-usc"
    return base / "artefactos" / version


def guardar(version: Publicada, ficheros: list[Path]) -> Path:
    """Keep the verified files: `campus modulos` and a rollback use them without the network."""

    destino = carpeta_artefactos(version.version)
    with contextlib.suppress(OSError):
        destino.mkdir(parents=True, exist_ok=True)
        for path in ficheros:
            shutil.copy2(path, destino / path.name)
    return destino


def _orden(tag: str) -> tuple[int, ...]:
    """«v0.11.0» → (0, 11, 0); lo que no sea un número cuenta como 0, para no romper el orden."""

    numbers = re.findall(r"\d+", tag)
    return tuple(int(number) for number in numbers[:4]) or (0,)


def pedir(url: str) -> bytes:
    request = urllib.request.Request(
        url, headers={"Accept": "application/vnd.github+json", "User-Agent": "campus-usc-instalar"}
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:  # noqa: S310 - https, nuestro repo
            return response.read()
    except (urllib.error.URLError, OSError) as error:
        raise SinRed(f"{url}: {error}") from error


def _asset(url: object) -> str:
    """Solo se descarga de la página de releases de este repositorio."""

    text = str(url or "")
    prefix = f"https://github.com/{REPO}/releases/download/"
    if not text.startswith(prefix):
        raise ArtefactoAlterado(
            f"la release manda descargar de «{text}», que no es este repositorio"
        )
    return text


def desde_manifiesto(manifiesto: object, tag: str) -> Publicada:
    """La versión, a partir del ``artefactos.json`` que publicó su release.

    Se comprueba antes de instalar nada: el esquema, que el manifiesto y la etiqueta sean la misma
    versión, y que cada fichero traiga un sha256 con forma de sha256. Un manifiesto incompleto no
    es una versión: es una release a la que le falta lo que hay que comprobar.
    """

    if not isinstance(manifiesto, dict) or manifiesto.get("esquema") != ESQUEMA:
        raise ArtefactoAlterado(f"el {ARTEFACTOS} de {tag} no tiene el esquema {ESQUEMA}")
    ficheros = manifiesto.get("ficheros")
    if not isinstance(ficheros, dict) or not ficheros:
        raise ArtefactoAlterado(f"el {ARTEFACTOS} de {tag} no dice los ficheros y sus sha256")
    for name, value in ficheros.items():
        if not isinstance(name, str) or not isinstance(value, str) or not _SHA256.match(value):
            raise ArtefactoAlterado(
                f"el {ARTEFACTOS} de {tag} tiene un sha256 inválido en «{name}»"
            )
    if manifiesto.get("version") != tag[1:]:
        raise ArtefactoAlterado(
            f"la etiqueta {tag} y su manifiesto ({manifiesto.get('version')}) no son la misma "
            "versión"
        )
    paquetes = manifiesto.get("paquetes")
    return Publicada(
        version=str(manifiesto["version"]),
        tag=tag,
        commit=str(manifiesto.get("commit") or ""),
        paquetes=paquetes if isinstance(paquetes, dict) else {},
        ficheros=ficheros,
    )


def publicada(version: str | None = None) -> Publicada | None:
    """La versión estable más alta publicada (o la pedida); ``None`` si no hay ninguna."""

    releases = json.loads(pedir(f"{API}?per_page=30").decode("utf-8"))
    if not isinstance(releases, list):
        raise ArtefactoAlterado("GitHub no devolvió una lista de versiones")
    candidates = [
        release
        for release in releases
        if isinstance(release, dict)
        and not release.get("draft")
        and not release.get("prerelease")
        and _TAG.match(str(release.get("tag_name") or ""))
    ]
    if version is not None:
        wanted = version if version.startswith("v") else f"v{version}"
        candidates = [release for release in candidates if release.get("tag_name") == wanted]
    if not candidates:
        return None
    release = max(candidates, key=lambda item: _orden(str(item["tag_name"])))
    tag = str(release["tag_name"])
    asset = next(
        (item for item in release.get("assets") or [] if item.get("name") == ARTEFACTOS), None
    )
    if asset is None:
        # Sin manifiesto no se sabe qué bytes son suyos: no se puede verificar, no se instala.
        raise ArtefactoAlterado(f"la versión {tag} no publica {ARTEFACTOS}: no hay qué comprobar")
    return desde_manifiesto(json.loads(pedir(_asset(asset.get("browser_download_url")))), tag)


def descargar(version: Publicada, nombres: list[str], carpeta: Path) -> list[Path]:
    """Descarga a ``carpeta`` y comprueba el sha256 aquí: uv no lo hace con ficheros locales."""

    carpeta.mkdir(parents=True, exist_ok=True)
    descargados: list[Path] = []
    for name in nombres:
        expected = version.ficheros.get(name)
        if not isinstance(expected, str) or not _SHA256.match(expected):
            raise ArtefactoAlterado(f"{name} no está en el manifiesto de {version.version}")
        data = pedir(f"https://github.com/{REPO}/releases/download/{version.tag}/{name}")
        real = hashlib.sha256(data).hexdigest()
        if real != expected:
            raise ArtefactoAlterado(
                f"{name}: el manifiesto dice {expected[:16]} y los bytes dan {real[:16]}"
            )
        path = carpeta / name
        path.write_bytes(data)
        descargados.append(path)
    return descargados


def argv(uv: str, plan: Plan, carpeta: Path | None = None) -> list[str]:
    """El argv de uv: versión exacta con los wheels de su release, o el canal de desarrollo.

    ``--no-config`` para que un ``uv.toml`` del directorio actual no meta índices a escondidas;
    ``--constraint`` y ``--find-links`` para que las cuatro piezas salgan de esta carpeta y las de
    fuera de las versiones probadas. Los extras pedidos viajan en el requisito, así que se
    conservan tal cual.
    """

    if plan.version is None:
        core = "campus-usc-core[browser-auth]" if plan.navegador else "campus-usc-core"
        args = [
            uv,
            "tool",
            "install",
            "--reinstall",
            "--no-config",
            "--quiet",
            plan.target(),
            "--with",
            f"{core} @ {CANAL_DESARROLLO}#subdirectory=core",
        ]
        if plan.horarios:
            args += [
                "--with",
                f"campus-usc-horarios @ {CANAL_DESARROLLO}#subdirectory=modulos/horarios",
            ]
        return args
    folder = carpeta or Path("<carpeta temporal>")
    return [
        uv,
        "tool",
        "install",
        "--reinstall",
        "--no-config",
        "--quiet",
        "--constraint",
        str(folder / CONSTRAINTS),
        "--find-links",
        str(folder),
        plan.target(),
    ]


def resolver(version: str | None, *, desarrollo: bool = False) -> Publicada | None:
    """Qué versión publicada se instala, o ``None`` con ``--desarrollo``.

    Que no haya versión publicada, o que no se pueda preguntar, **no** es motivo para instalar lo
    último de ``main``: eso se mueve, no es una versión y no tiene hashes que comprobar. Se dice y
    se para; el canal de desarrollo es una decisión de quien instala, y se pide.
    """

    if desarrollo:
        print(
            muted("  (canal de desarrollo: se instala lo último de main, no una versión publicada)")
        )
        return None
    try:
        found = publicada(version)
    except (SinRed, ArtefactoAlterado) as error:
        print(f"  No puedo consultar las versiones publicadas: {error}", file=sys.stderr)
        raise SystemExit(_pide_desarrollo()) from error
    if found is None:
        if version is not None:
            print(f"  No hay ninguna versión publicada {version}.", file=sys.stderr)
        else:
            print("  No hay ninguna versión estable publicada.", file=sys.stderr)
        raise SystemExit(_pide_desarrollo())
    return found


def _pide_desarrollo() -> int:
    """Lo que hay que decir cuando no hay versión: por qué no se instala `main` por su cuenta."""

    print(
        "  No instalo lo último de main por mi cuenta: se mueve, y sus ficheros no tienen hashes\n"
        "  que comprobar. Si es lo que quieres, pídelo:\n"
        "    … | sh -s -- --desarrollo",
        file=sys.stderr,
    )
    return 1


# --- installing --------------------------------------------------------------------------------


def install(plan: Plan, version: Publicada | None = None) -> int:
    uv = shutil.which("uv")
    if uv is None:
        print("  No encuentro uv. Instálalo primero: https://docs.astral.sh/uv/")
        return 1
    seconds = "10–30 s" if plan.navegador else "unos 10 s"
    print(bold("  Instalando…") + muted(f"  ({seconds})"), flush=True)
    with tempfile.TemporaryDirectory() as folder:
        carpeta: Path | None = None
        if version is not None:
            carpeta = Path(folder) / "artefactos"
            print(muted(f"  Descargando los ficheros de {version.version} y sus sha256…"))
            try:
                descargados = descargar(version, version.requeridos(plan), carpeta)
            except (SinRed, ArtefactoAlterado) as error:
                print(f"  No se instaló nada: {error}")
                return 1
            quedan = guardar(version, descargados)
            print(muted(f"  Los ficheros verificados quedan en {quedan}"))
        done = subprocess.run(argv(uv, plan, carpeta), check=False)
        if done.returncode != 0:
            print("  No se pudo instalar. Prueba de nuevo, o escribe esto a mano:")
            print(f"  {install_line(plan)}")
            return done.returncode
    subprocess.run([uv, "tool", "update-shell"], capture_output=True, check=False)
    return 0


def campus_path() -> str:
    uv = shutil.which("uv")
    if uv:
        found = subprocess.run([uv, "tool", "dir", "--bin"], capture_output=True, text=True)
        candidate = Path(found.stdout.strip()) / ("campus.exe" if os.name == "nt" else "campus")
        if candidate.exists():
            return str(candidate)
    return "campus"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="instalar", description="Instala campus-usc.")
    parser.add_argument("--si", action="store_true", help="Lo recomendado, sin preguntar")
    parser.add_argument("--horarios", dest="horarios", action="store_true", default=None)
    parser.add_argument("--sin-horarios", dest="horarios", action="store_false")
    parser.add_argument("--navegador", dest="navegador", action="store_true", default=None)
    parser.add_argument("--sin-navegador", dest="navegador", action="store_false")
    parser.add_argument("--version", default=None, help="La versión publicada (0.11.0)")
    parser.add_argument(
        "--desarrollo",
        action="store_true",
        help="Lo último de main, a sabiendas: se mueve y no hay hashes",
    )
    parser.add_argument("--simular", action="store_true", help="Enseña el plan sin instalar")
    options = parser.parse_args(argv)
    _utf8_output()

    machine = look()
    if not options.si and not sys.stdin.isatty():
        # Nobody to answer (a script, CI, a pipe with no terminal): never wait on a question
        # and never open the sign-in window; the recommended parts, as with --si.
        options.si = True
        print(muted("  (Sin terminal para preguntar: instalo lo recomendado y no abro el login.)"))
    print("\n".join(describe(machine) + parts(machine)))
    plan = choose(machine, options)
    # Which published version (if any) is installed; `--version` also goes back to an older one.
    version = resolver(options.version, desarrollo=options.desarrollo)
    plan.version = version.version if version else None
    print("\n".join(summary(plan)))
    if options.simular:
        print(muted(f"  Por dentro: {install_line(plan)}"))
        print(muted("  (simulación: no se ha instalado nada)"))
        return 0
    if not options.si and not ask("¿Instalo?", True):
        print("  No se ha instalado nada.")
        return 0
    code = install(plan, version)
    if code:
        return code
    print("")
    print("  " + bold("Listo.") + " Abre una terminal nueva y escribe " + bold("campus") + ".")
    if plan.horarios:
        print(muted("  El horario tardará un poco la primera vez que lo pidas."))
    if options.si:
        return 0
    if ask("¿Entras ya en el Campus?", True):
        return subprocess.run([campus_path(), "entrar"], check=False).returncode
    print("  Cuando quieras: campus entrar")
    return 0


if __name__ == "__main__":
    sys.exit(main())
