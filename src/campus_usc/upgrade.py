"""`campus upgrade`: put the program up to date, not the Campus data.

`campus actualizar` brings your pending work, grades and notices from the Campus. This is the
other thing: it updates `campus` itself. It asks GitHub for the last published version, says what
you have and what there is, and installs only when you confirm it (`--si` skips the question,
`--comprobar` only looks and writes nothing).

How it updates, and why this way:

* only installs made with `uv tool`, which is how the installer installs. From a development
  checkout or with `pip` nothing is touched: it says what to type instead;
* the command is an argument list (`subprocess.run`, no ``shell=True``) and never a
  ``curl | sh``: nothing that arrives over the network is ever executed;
* the origin is a constant of this file (``REPO``). From a GitHub answer only the tag and the
  commit are read, and both are validated with regular expressions; the URL that gets installed
  is built here from a template plus that reference, never from a URL that came in the JSON;
* the only reference it installs is a **commit**: the one a published release's tag points at.
  A branch moves and a tag can be re-pointed, so without a release, or when its commit cannot be
  resolved, nothing is installed: the state is reported and the manual command shown for whoever
  decides to run it. `main` is where the installer gets the latest from, not something to update
  to on your own;
* the extras (`horarios`, `navegador`) are rebuilt from what is installed. The session, the cache
  and the configuration live outside the package, so reinstalling does not touch them.

A commit-pinned install is still not byte-for-byte reproducible: the core and the modules are
declared against `main.zip` in pyproject.toml. That is the packaging fix, and until it lands this
reports it (:func:`mutable_dependencies`) instead of pretending otherwise.

Nothing here imports more than the standard library until a screen is actually drawn.
"""

from __future__ import annotations

import contextlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any

# --- the only origin accepted ---------------------------------------------------------------

REPO = "PabloPC05/campus-usc"
REPO_URL = f"https://github.com/{REPO}"
ASSETS = REPO_URL + "/releases/download/"  # where the files of a published version live
RELEASES = f"https://api.github.com/repos/{REPO}/releases?per_page=10"
TAG_REF = f"https://api.github.com/repos/{REPO}/git/ref/tags/{{tag}}"
TAG_OBJECT = f"https://api.github.com/repos/{REPO}/git/tags/{{sha}}"
MAIN = "refs/heads/main"  # the channel while there are no published versions
CONFIG = "https://docs.astral.sh/uv/"

TIMEOUT_CHECK = 6.0
TIMEOUT_UV = 10.0
TIMEOUT_INSTALL = 900.0  # the bundled browser is ~160 MB on a slow line
_MAX_BYTES = 1_000_000
_MAX_ASSET = 64_000_000  # one wheel; the bundled browser is not downloaded here

# A version tag, a commit, the main branch. Anything else is refused before reaching a URL.
_TAG = re.compile(r"^v?(\d+\.\d+\.\d+)(-[0-9A-Za-z][0-9A-Za-z.-]*)?$")
_SHA = re.compile(r"^[0-9a-f]{40}$")
_SHA256 = re.compile(r"^[0-9a-f]{64}$")
_VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)")
# What can appear after `==`: the same shape `artefactos` accepts as a version.
_EXACT = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+[0-9A-Za-z.+-]*\Z")

# What each optional part leaves behind, so it can be asked for again in the same install.
_EXTRAS = {"horarios": "campus_usc_horarios", "navegador": "playwright"}

KINDS = {
    "uv-tool": "instalado con uv",
    "checkout": "checkout de desarrollo",
    "pip": "instalado con pip",
}


class UpgradeError(Exception):
    """Something to say in a line: no connection, no uv, an answer that cannot be read."""


@dataclass(frozen=True, slots=True)
class Release:
    version: str  # 0.11.0, without the «v»
    tag: str  # v0.11.0, as published
    ref: str = ""  # the commit the tag points at
    pinned: bool = False  # the manifest agrees with that commit and names every piece
    preliminary: bool = False
    manifest: dict[str, Any] | None = None  # artefactos.json, validated
    assets: tuple[tuple[str, str], ...] = ()  # (file name, download URL under our releases)
    checksums: dict[str, str] = field(default_factory=dict)  # SHA256SUMS: name → sha256


@dataclass(frozen=True, slots=True)
class Published:
    release: Release | None = None  # the newest stable one
    preliminary: Release | None = None  # the newest preliminary, when there is no stable one


@dataclass(frozen=True, slots=True)
class Installation:
    kind: str  # "uv-tool" | "checkout" | "pip"
    version: str
    extras: tuple[str, ...] = ()
    uv: str | None = None
    path: Path | None = None


@dataclass(frozen=True, slots=True)
class Plan:
    action: str  # "none" | "release" | "preliminary" | "main"
    ref: str = ""
    version: str = ""
    pinned: bool = False
    why: str = ""
    manifest: dict[str, Any] | None = None  # artefactos.json: what gets installed and its hashes

    @property
    def installs(self) -> bool:
        """Whether this plan installs something: a complete, hash-verified published version."""
        return self.action == "release" and self.pinned and self.manifest is not None


# --- the machine ----------------------------------------------------------------------------


def uv_path() -> str | None:
    """The `uv` binary, or None when this computer does not have it."""
    return shutil.which("uv")


def _default_tools_dir() -> Path:
    if os.name == "nt":
        base = Path(os.environ.get("APPDATA") or Path.home() / "AppData" / "Roaming")
        return base / "uv" / "tools"
    return Path.home() / ".local" / "share" / "uv" / "tools"


def tools_dir(uv: str | None = None) -> Path:
    """Where `uv tool` keeps its environments (asked to uv itself when it is there)."""
    override = os.environ.get("UV_TOOL_DIR", "").strip()
    if override:
        return Path(override).expanduser()
    uv = uv or uv_path()
    if uv:
        with contextlib.suppress(UpgradeError):
            answer = _run([uv, "tool", "dir"], timeout=TIMEOUT_UV)
            where = (answer.stdout or "").strip()
            if answer.returncode == 0 and where and Path(where).expanduser().is_absolute():
                return Path(where).expanduser()
    return _default_tools_dir()


def checkout_root() -> Path | None:
    """The development checkout this copy runs from, if any (then it is not ours to update)."""
    for folder in Path(__file__).resolve().parents:
        if (folder / "pyproject.toml").is_file() and (folder / "src" / "campus_usc").is_dir():
            return folder
    return None


def extras_installed() -> tuple[str, ...]:
    """The optional parts already there, by the package each one leaves."""
    return tuple(sorted(extra for extra, package in _EXTRAS.items() if _has(package)))


def _has(package: str) -> bool:
    with contextlib.suppress(Exception):  # a half-installed module must not break the check
        return importlib.util.find_spec(package) is not None
    return False


def _inside(path: Path, folder: Path) -> bool:
    try:
        path.relative_to(folder)
    except ValueError:
        return False
    return True


def installation() -> Installation:
    """How this copy of `campus` was installed, and what it carries."""
    from . import __version__

    uv = uv_path()
    extras = extras_installed()
    checkout = checkout_root()
    if checkout is not None:
        return Installation("checkout", __version__, extras, uv, checkout)
    prefix = Path(sys.prefix).resolve()
    if _inside(prefix, tools_dir(uv).resolve()):
        return Installation("uv-tool", __version__, extras, uv, prefix)
    return Installation("pip", __version__, extras, uv, prefix)


def interactive() -> bool:
    """Whether there is someone there to answer a question."""
    try:
        return sys.stdin.isatty()
    except (AttributeError, ValueError, OSError):
        return False


def _run(argv: list[str], timeout: float) -> subprocess.CompletedProcess[str]:
    """Run one program: an argument list, no shell, no stdin, never a pipe from the network."""
    try:
        return subprocess.run(
            argv,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
            shell=False,
        )
    except subprocess.TimeoutExpired as exc:
        # The program was killed midway: the environment may be half installed, so this is
        # *not* the same as «nothing changed», and the caller has to say so.
        raise UpgradeError(
            f"{Path(argv[0]).name} no terminó a tiempo: el entorno puede haber quedado a medias. "
            "Mira el rollback antes de volver a intentarlo."
        ) from exc
    except (OSError, subprocess.SubprocessError) as exc:
        raise UpgradeError(f"No pude ejecutar {Path(argv[0]).name}: {exc}") from exc


# --- what has been published ----------------------------------------------------------------


def _json(url: str, timeout: float) -> Any:
    """The JSON at ``url``, None when GitHub answers 404, or UpgradeError when it cannot be read."""
    import urllib.error
    import urllib.request

    from . import __version__

    if not url.startswith(f"https://api.github.com/repos/{REPO}/"):
        raise UpgradeError(f"Solo consulto la API de {REPO}, y no {url}.")

    request = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": f"campus-usc/{__version__}",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=timeout) as answer:  # noqa: S310 (https)
            body = answer.read(_MAX_BYTES)
    except urllib.error.HTTPError as exc:
        if exc.code == 404:  # no releases at all: not an error, a state
            return None
        raise UpgradeError(
            f"GitHub contestó {exc.code} al mirar las versiones publicadas."
        ) from exc
    except OSError as exc:  # URLError, TimeoutError, a cut connection: all mean «no answer»
        raise UpgradeError(
            "No pude consultar si hay una versión nueva (¿sin internet?). "
            "Lo que tienes sigue funcionando."
        ) from exc
    try:
        return json.loads(body or b"null")
    except ValueError as exc:
        raise UpgradeError("GitHub devolvió algo que no sé leer.") from exc


def _order(version: str) -> tuple[int, int, int]:
    """The numbers that order two versions. A dev build («0.2.0.dev1») counts as 0.2.0."""
    match = _VERSION.search(str(version or ""))
    if match is None:
        return (0, 0, 0)
    return int(match.group(1)), int(match.group(2)), int(match.group(3))


def _assets(item: Any) -> tuple[tuple[str, str], ...]:
    """``(name, url)`` of the release's files, only from this repository's releases page.

    Nothing that arrives in the JSON is installed from or downloaded from unless it is under
    our own ``releases/download/`` prefix and the name is a plain file name: a URL from the
    network never decides where bytes come from.
    """

    found: list[tuple[str, str]] = []
    for asset in item.get("assets") or ():
        if not isinstance(asset, dict):
            continue
        name = str(asset.get("name") or "")
        url = str(asset.get("browser_download_url") or "")
        if not name or "/" in name or "\\" in name or not url.startswith(ASSETS):
            continue
        found.append((name, url))
    return tuple(sorted(found))


def _release(item: Any) -> Release | None:
    """One release of a GitHub answer, or None when its tag is not a version we can use."""
    if not isinstance(item, dict) or item.get("draft"):
        return None
    tag = str(item.get("tag_name") or "")
    match = _TAG.match(tag)
    if match is None:  # a name like «main» or a joke tag: never becomes a reference
        return None
    return Release(
        match.group(1),
        tag,
        preliminary=bool(item.get("prerelease") or match.group(2)),
        assets=_assets(item),
    )


def _tag_commit(tag: str, timeout: float) -> str:
    """The commit ``tag`` points at, or "" when that cannot be verified.

    Empty means «do not install»: a tag is a name, and a name can be moved. Nothing is
    installed from a reference we could not pin to a commit.
    """
    if _TAG.match(tag) is None:  # nothing that is not a version of ours reaches a URL
        return ""
    payload = _json(TAG_REF.format(tag=tag), timeout)
    target = payload.get("object") if isinstance(payload, dict) else None
    sha = str((target or {}).get("sha") or "")
    if (target or {}).get("type") == "tag" and _SHA.match(sha):
        payload = _json(TAG_OBJECT.format(sha=sha), timeout)  # annotated: one hop to the commit
        target = payload.get("object") if isinstance(payload, dict) else None
        sha = str((target or {}).get("sha") or "")
    return sha if _SHA.match(sha) else ""


def _checksums(body: bytes) -> dict[str, str]:
    """``SHA256SUMS`` as ``name → sha256``, the way `sha256sum -c` reads it.

    A line that is not ``<64 hex><two spaces><name>`` is ignored: this file is only a second
    opinion about the manifest, never the one that decides what a wheel is called.
    """

    found: dict[str, str] = {}
    for line in str(body or b"", "utf-8", "replace").splitlines():
        digest, _, name = line.strip().partition(" ")
        name = name.strip().lstrip("*")
        if name and _SHA256.match(digest):
            found[name] = digest.lower()
    return found


def _agrees(manifest: dict[str, Any], checksums: dict[str, str]) -> bool:
    """Whether ``SHA256SUMS`` says the same as the manifest about every file it names."""

    if not checksums:
        return False
    ficheros = manifest.get("ficheros") or {}
    return all(checksums.get(name) == digest for name, digest in ficheros.items())


def _complete(manifest: dict[str, Any]) -> bool:
    """Whether the manifest names a wheel *with a hash* for all four pieces."""
    from . import artefactos

    ficheros = manifest.get("ficheros") or {}
    for paquete in ("campus-usc", "campus-usc-core", "mcp-usc", "campus-usc-horarios"):
        try:
            wheel = artefactos.wheel(manifest, paquete)
        except ValueError:
            return False
        if wheel not in ficheros:
            return False
    return True


def _download(url: str, timeout: float, limit: int = _MAX_ASSET) -> bytes:
    """The bytes at one release asset. Only our releases page, never a URL from elsewhere."""
    import urllib.error
    import urllib.request

    if not url.startswith(ASSETS) or not url.split(ASSETS, 1)[1]:
        raise UpgradeError(f"Solo descargo de {ASSETS}, y no de {url}.")
    request = urllib.request.Request(url, headers={"User-Agent": f"campus-usc/{_version()}"})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as answer:  # noqa: S310 (https)
            body = answer.read(limit + 1)
    except urllib.error.HTTPError as exc:
        raise UpgradeError(
            f"GitHub contestó {exc.code} al descargar un fichero de la versión."
        ) from exc
    except OSError as exc:
        raise UpgradeError(
            "No pude descargar los ficheros de la versión (¿sin internet?). No he instalado nada."
        ) from exc
    if len(body) > limit:
        raise UpgradeError(
            "Un fichero de la versión es más grande de lo que espero: no lo instalo."
        )
    return body


def _version() -> str:
    from . import __version__

    return __version__


def manifest_for(release: Release, timeout: float = TIMEOUT_CHECK) -> Release:
    """``release`` with its manifest read, validated and tied to the commit of its tag.

    A release without a manifest, with one that does not name every piece and its hash, or
    built from another commit than the one the tag points at is **not** installable: it keeps
    being reported, with its reason, and nothing gets installed from it.
    """
    from . import artefactos

    urls = dict(release.assets)
    if artefactos.NOMBRE not in urls or artefactos.CHECKSUMS not in urls:
        return replace(release, pinned=False)
    body = _download(urls[artefactos.NOMBRE], timeout)
    try:
        manifest = artefactos.leer(body)
    except ValueError as exc:
        raise UpgradeError(f"{release.tag}: {exc}") from exc
    checksums = _checksums(_download(urls[artefactos.CHECKSUMS], timeout))
    import hashlib

    # The manifest is trusted only as far as `SHA256SUMS` — another file of the same release,
    # written by the publishing tools — says the same about it and about every file it names.
    ours = hashlib.sha256(body).hexdigest()
    same_manifest = checksums.get(artefactos.NOMBRE) == ours
    agrees = bool(release.ref) and str(manifest.get("commit") or "") == release.ref
    return replace(
        release,
        manifest=manifest,
        checksums=checksums,
        pinned=bool(
            agrees and same_manifest and _agrees(manifest, checksums) and _complete(manifest)
        ),
    )


def published(timeout: float = TIMEOUT_CHECK) -> Published:
    """The newest published versions: the stable one, or only a preliminary one, or nothing."""
    payload = _json(RELEASES, timeout)
    if payload is None:
        return Published()
    if not isinstance(payload, list):
        raise UpgradeError("GitHub devolvió una lista de versiones que no sé leer.")
    stable: list[Release] = []
    preliminary: list[Release] = []
    for item in payload:
        found = _release(item)
        if found is None:
            continue
        (preliminary if found.preliminary else stable).append(found)
    if not stable:
        # A preliminary is published, but nobody gets it without asking: it is only reported.
        if preliminary:
            return Published(None, max(preliminary, key=lambda r: _order(r.version)))
        return Published()
    newest = max(stable, key=lambda r: _order(r.version))
    try:
        sha = _tag_commit(newest.tag, timeout)
    except UpgradeError:
        # Published, but we could not see which commit it is: it is reported, not installed.
        sha = ""
    if not sha:
        return Published(replace(newest, ref="", pinned=False))
    try:
        resolved = manifest_for(replace(newest, ref=sha), timeout)
    except UpgradeError:
        # Its manifest could not be read: reported with its files, never installed.
        resolved = replace(newest, ref=sha, pinned=False)
    return Published(resolved)


# --- what to do -----------------------------------------------------------------------------


def plan_for(found: Installation, state: Published) -> Plan:
    """What this copy needs, compared with what is published.

    Only a published version whose files are all described and verified is installed. Without
    a release, or with a manifest that is missing or says another commit, there is nothing
    reproducible to install: the plan says so instead of falling back to a branch that moves.
    """
    release = state.release
    if release is not None:
        mine = _order(found.version)
        theirs = _order(release.version)
        if theirs > mine:
            return Plan(
                "release", release.ref, release.version, release.pinned, manifest=release.manifest
            )
        if theirs == mine:
            return Plan("none", version=found.version, why="Ya tienes la última versión publicada.")
        return Plan("none", version=found.version, why="Tu versión va por delante de la publicada.")
    if state.preliminary is not None:
        return Plan("preliminary", state.preliminary.tag, state.preliminary.version)
    return Plan("main", "", found.version)


def target(version: str, extras: tuple[str, ...]) -> str:
    """The exact requirement that gets installed: ``campus-usc[horarios]==0.11.0``."""
    from . import artefactos

    if _EXACT.match(str(version or "")) is None:
        raise UpgradeError(f"Versión no válida: {version!r}. No he instalado nada.")
    return artefactos.requisito(version, extras)


def materialize(release: Release, timeout: float = TIMEOUT_CHECK) -> Path:
    """Download the version's files, check their sha256 and keep them for uv, offline.

    The bytes are checked *here* because uv does not verify a ``file://`` URL at all: this is
    the only check on the local path (see ``DISTRIBUCION.md``). A file that comes from a
    previous, already verified attempt is reused; anything that does not match is refused.
    """
    from . import artefactos

    manifest = release.manifest
    if manifest is None:
        raise UpgradeError(f"{release.tag} no publicó su manifiesto de artefactos.")
    folder = artefactos.carpeta(artefactos.version(manifest))
    urls = dict(release.assets)
    try:
        folder.mkdir(parents=True, exist_ok=True)
    except OSError as exc:
        raise UpgradeError(f"No pude preparar {folder}: {exc}") from exc
    for name, expected in manifest["ficheros"].items():
        url = urls.get(name)
        if url is None:
            raise UpgradeError(f"La versión no publica «{name}»: no he instalado nada.")
        if release.checksums.get(name) != expected:
            raise UpgradeError(f"«{name}» no coincide con SHA256SUMS: no he instalado nada.")
        destino = folder / name
        if destino.exists() and _digest(destino) == expected:
            continue  # already here, from an attempt that verified it
        body = _download(url, timeout)
        try:
            artefactos.comprobar(body, expected)
        except ValueError as exc:
            raise UpgradeError(f"{name}: {exc}. No he instalado nada.") from exc
        try:
            destino.write_bytes(body)
        except OSError as exc:
            raise UpgradeError(f"No pude guardar {name} en {folder}: {exc}") from exc
    return folder


def _digest(path: Path) -> str:
    import hashlib

    try:
        return hashlib.sha256(path.read_bytes()).hexdigest()
    except OSError:
        return ""


def command(
    uv: str, version: str, extras: tuple[str, ...], folder: Path | None = None
) -> list[str]:
    """The argv that installs that version from its verified files, as a list, never a shell.

    ``--constraint`` fixes the outside world and ``--find-links`` is where the four pieces are:
    no index for them and no branch, so the exact version and its extras are what gets
    installed.
    """
    from . import artefactos

    target(version, extras)  # the same validation as the manual line: nothing else is a target
    return artefactos.argv(uv, version, extras, carpeta_=folder)


def shown(version: str, extras: tuple[str, ...], folder: Path | None = None) -> str:
    """The same, as one line to copy and paste."""
    from . import artefactos

    return artefactos.linea(command("uv", version, extras, folder))


def rollback(found: Installation, state: Published) -> str | None:
    """How to go back to what is installed now, when those bytes are still here.

    A version's files live in ``artefactos/<versión>/``, so going back is installing the same
    bytes again, offline. When that folder is gone this says nothing, instead of pointing at a
    branch that moves.
    """
    from . import artefactos

    folder = artefactos.carpeta(found.version)
    if not _kept(folder):
        return None
    try:
        return shown(found.version, found.extras, folder)
    except UpgradeError:
        return None


def _kept(folder: Path) -> bool:
    """Whether ``folder`` still has what is needed to install that version again, offline."""
    from . import artefactos

    return folder.is_dir() and (folder / artefactos.CONSTRAINTS).is_file()


def _short(path: Path | None) -> str:
    if path is None:
        return ""
    try:
        return "~/" + str(path.relative_to(Path.home()))
    except ValueError:
        return str(path)


def _available(state: Published) -> str:
    if state.release is not None:
        release = state.release
        if release.pinned:
            return f"campus {release.version}  ·  {release.tag}  ·  commit {release.ref[:7]}"
        return f"campus {release.version}  ·  {release.tag}  ·  sin verificar"
    if state.preliminary is not None:
        return f"campus {state.preliminary.version}  ·  preliminar"
    return "no hay ninguna versión estable publicada"


# The four pieces, as they are named on the index and in the manifest.
PIECES = ("campus-usc", "campus-usc-core", "mcp-usc", "campus-usc-horarios")


def mutable_dependencies() -> tuple[str, ...]:
    """The pieces declared against *any* archive instead of an exact version, if any.

    An archive of a branch moves, and an archive of a tag can be re-pointed: neither is a
    reference that can be verified afterwards. Since the packaging change, pyproject.toml names
    exact versions (``campus-usc-core==0.11.0``), so this should be empty; when a wheel still
    points at an ``…/archive/<ref>``, it is *reported* rather than guessed at.
    """
    from importlib.metadata import PackageNotFoundError, requires

    try:
        declared = requires("campus-usc") or []
    except PackageNotFoundError:
        return ()
    found = {
        re.split(r"[ @<\[]", line, maxsplit=1)[0].strip()
        for line in declared
        if "/archive/" in line  # refs/heads/main zip *or* archive/<tag>.zip
    }
    return tuple(sorted(name for name in found if name))


def misaligned_pieces() -> tuple[str, ...]:
    """The installed pieces that do not share the CLI's version, if any.

    The four are published together and name each other with exact pins, so an installed set
    where they disagree is a half-updated environment: it is reported (and the JSON says which)
    instead of being called healthy.
    """
    from importlib.metadata import PackageNotFoundError, version

    mine = ""
    misaligned: list[str] = []
    for name in PIECES:
        try:
            found = version(name)
        except PackageNotFoundError:
            continue
        if not mine and name == "campus-usc":
            mine = found
        else:
            misaligned.append(f"{name} {found}")
    if not mine:
        return ()
    return tuple(item for item in misaligned if not item.endswith(f" {mine}"))


def _wrap(text: str) -> list[str]:
    """A paragraph for the person, indented and cut to this terminal."""
    import textwrap

    from .style import term_width

    return textwrap.wrap(
        text, max(40, term_width() - 2), initial_indent="  ", subsequent_indent="  "
    )


def _notes(found: Installation) -> list[str]:
    """Why it will not be updated from here, when that is the case."""
    if found.kind == "checkout":
        how = "git pull" if (found.path or Path()).joinpath(".git").exists() else "el instalador"
        return [
            *_wrap(
                "No lo actualizo por mi cuenta: campus se ejecuta desde un checkout de "
                f"desarrollo ({_short(found.path)}). Ponte al día tú con {how}."
            ),
            "",
        ]
    if found.kind == "pip":
        return [
            *_wrap(
                "No lo actualizo por mi cuenta: lo instaló pip, no uv tool. Vuelve a lanzar el "
                "instalador para pasar a una instalación con uv."
            ),
            "",
        ]
    if not found.uv:
        return [
            *_wrap(
                "No lo actualizo por mi cuenta: no encuentro uv, que es quien instala campus "
                f"({CONFIG})."
            ),
            "",
        ]
    return []


def _motivo(
    found: Installation,
    plan: Plan,
    problem: str | None,
    *,
    check_only: bool,
    allowed: bool,
    terminal: bool,
) -> str | None:
    """One line saying why it cannot (or will not) be updated now; None when it can."""
    if problem is not None:
        return problem
    if check_only or plan.action == "none":
        return None
    if plan.action == "main":
        return (
            "No hay ninguna versión estable publicada: no actualizo desde main, que se mueve. "
            "Para lo último de main, vuelve a lanzar el instalador."
        )
    if plan.action == "preliminary":
        return f"Solo hay una versión preliminar (campus {plan.version}): no la instalo sola."
    if not plan.pinned:
        return (
            f"campus {plan.version} está publicada, pero no pude verificar su manifiesto de "
            "artefactos (commit, cuatro piezas y sus sha256): no la instalo por mi cuenta."
        )
    if found.kind == "checkout":
        return "campus se ejecuta desde un checkout de desarrollo: no lo actualizo por mi cuenta."
    if found.kind == "pip":
        return "campus está instalado con pip, no con uv tool: no lo actualizo por mi cuenta."
    if not found.uv:
        return "No encuentro uv, que es quien instala campus."
    if not allowed:
        if terminal:  # `campus upgrade --json` in a terminal: a report, not an install
            return "Para actualizar hace falta --si: pedir el estado no instala nada."
        return "No hay terminal para preguntar, así que no he cambiado nada."
    return None


def _payload(
    found: Installation,
    plan: Plan,
    state: Published,
    motivo: str | None,
    *,
    blind: bool,
    mutable: tuple[str, ...] = (),
) -> dict[str, Any]:
    """The ``--json`` shape: short, and only what cannot be derived.

    ``blind``: the published versions could not be read, so there is nothing to compare and
    nothing can be called «available» without guessing.
    """
    can = found.kind == "uv-tool" and bool(found.uv) and plan.installs and not blind
    return {
        "instalado": found.version,
        "instalacion": found.kind,
        "publicado": state.release.version if state.release else None,
        "preliminar": state.preliminary.version if state.preliminary else None,
        "canal": "versiones" if state.release else "main",
        "disponible": plan.version if plan.action == "release" else None,
        "fijada": plan.pinned,  # manifiesto completo y sus sha256 verificados
        "actualizable": can,
        "al_dia": plan.action == "none",
        "partes": list(found.extras),
        "piezas_mutables": list(mutable),  # de main hasta que aterrice el empaquetado de #3
        "objetivo": target(plan.version, found.extras) if plan.installs else None,
        "motivo": motivo,
        "actualizado": False,
    }


def _rows(
    found: Installation, plan: Plan, motivo: str | None, mutable: tuple[str, ...] = ()
) -> list[str]:
    """``--plano``: one tab-separated line per fact, nothing else."""
    from . import plano

    rows = [
        plano.row("instalado", found.version, found.kind),
        plano.row("canal", "versiones" if plan.action != "main" else "main"),
        plano.row("disponible", plan.version if plan.action == "release" else ""),
        plano.row("fijada", "1" if plan.pinned else "0"),
        plano.row("partes", ",".join(found.extras)),
    ]
    if plan.installs:
        rows.append(plano.row("objetivo", target(plan.version, found.extras)))
    if mutable:
        rows.append(plano.row("piezas_mutables", ",".join(mutable)))
    if motivo:
        rows.append(plano.note(motivo))
    return rows


def _human(
    found: Installation,
    plan: Plan,
    state: Published,
    *,
    asking: bool,
    mutable: tuple[str, ...] = (),
    done: tuple[str, str | None] | None = None,
) -> list[str]:
    from .style import AMBER, GREEN, bold, muted, paint
    from .ui import navbar

    label = 9
    lines = [navbar(["Actualizar programa"]), ""]

    def row(name: str, value: str) -> str:
        return f"  {bold(name.ljust(label))}  {value}"

    detail = f"campus {found.version}  ·  {KINDS.get(found.kind, found.kind)}"
    lines.append(row("Programa", detail))
    lines.append(row("Publicada", _available(state)))
    if found.extras:
        parts = " y ".join(sorted(found.extras))
        lines.append(row("Partes", parts + muted("  (se conservan)")))
    lines.append("")

    installs = plan.installs or done is not None
    if found.kind == "uv-tool" and installs:
        lines.extend(
            [
                "  Tu sesión, tus datos guardados y tu configuración no dependen del programa:",
                muted("  se quedan donde están y una reinstalación no los toca."),
                "",
            ]
        )
    if mutable and installs:
        lines.extend(
            _wrap(
                "Las piezas internas (" + ", ".join(mutable) + ") todavía se declaran contra "
                "main, así que la instalación no es reproducible byte a byte hasta que se "
                "fijen (es el arreglo de empaquetado pendiente)."
            )
        )
        lines.append("")

    lines.extend(_notes(found))

    if done is not None:
        version, back = done
        lines.append("  " + paint("✓", GREEN, bold=True) + f" Actualizado a campus {version}.")
        lines.append(muted("  campus ya es esa versión."))
        if back:
            lines.append(muted(f"  Si algo va mal, para volver a {found.version}:"))
            lines.append(f"  {back}")
        return lines

    if plan.action == "none":
        lines.append("  " + paint("✓", GREEN, bold=True) + " " + plan.why)
        return lines

    if plan.action == "main":
        lines.append("  " + paint("!", AMBER, bold=True) + " Nada que instalar todavía.")
        lines.extend(
            _wrap(
                "campus upgrade solo instala una versión publicada con una referencia fija (un "
                "commit). No lo hace desde main, que se mueve, así que ahora mismo no hay nada "
                "que instalar: para lo último de main, vuelve a lanzar el instalador."
            )
        )
        return lines

    if plan.action == "preliminary":
        lines.append(
            "  "
            + paint("!", AMBER, bold=True)
            + f" La última publicada es preliminar (campus {plan.version})."
        )
        lines.append("  No se instala sin pedirlo. A mano, si la quieres:")
        lines.append(f"  {shown(plan.version, found.extras)}")
        return lines

    if not plan.pinned:  # published, but we could not pin it to a commit
        lines.append(
            "  "
            + paint("!", AMBER, bold=True)
            + f" campus {plan.version} está publicada, pero no pude verificar su commit."
        )
        lines.extend(
            _wrap(
                "No la instalo por mi cuenta: una etiqueta puede moverse. Si te fías de ella, "
                "a mano:"
            )
        )
        lines.append(f"  {shown(plan.version, found.extras)}")
        return lines

    if asking:
        lines.append(
            f"  Se instalará {bold('campus ' + plan.version)} con las partes que ya tienes, "
            f"desde los ficheros publicados y verificados ({plan.ref[:7]})."
        )
        lines.append(muted("  Tarda unos segundos."))
        lines.append(muted(f"  Por dentro: {shown(plan.version, found.extras)}"))
        lines.append("")
        return lines

    if found.kind != "uv-tool" or not found.uv:  # _notes already said why
        return lines
    lines.append("  Para actualizar, sin preguntas:")
    lines.append(f"  {bold('campus upgrade --si')}")
    return lines


def _lines_out(lines: list[str]) -> None:
    from .ui import out

    while lines and not lines[-1].strip():  # no blank line at the end
        lines = lines[:-1]
    out(lines)


def _warnings(motive: str | None) -> None:
    if motive:
        from .views import fail

        fail(motive)


def _confirm(question: str, default: bool = True) -> bool:
    hint = "[S/n]" if default else "[s/N]"
    try:
        answer = input(f"  {question} {hint} ").strip().casefold()
    except EOFError:
        return False
    if not answer:
        return default
    return answer in {"s", "si", "sí", "y", "yes"}


def _detail(answer: subprocess.CompletedProcess[str]) -> str:
    """The last thing uv said, made safe to print (it is other people's text)."""
    from .text import scrub

    text = (answer.stderr or "") + "\n" + (answer.stdout or "")
    lines = [line.strip() for line in scrub(text).splitlines() if line.strip()]
    return lines[-1][:200] if lines else ""


def _failed(answer: subprocess.CompletedProcess[str], back: str | None) -> int:
    from .views import fail

    message = f"No se pudo actualizar (uv terminó con {answer.returncode})."
    detail = _detail(answer)
    if detail:
        message += f"\n     uv dijo: {detail}"
    if back:
        message += f"\n     Si campus no arranca, reinstala lo que tenías: {back}"
    else:
        message += "\n     Si campus no arranca, vuelve a lanzar el instalador."
    return fail(message)


# --- the command ----------------------------------------------------------------------------


def run(args: Any) -> int:
    """`campus upgrade`: look, say (and, if asked and possible, install)."""
    from . import plano
    from .views import emit_json, fail

    check_only = bool(getattr(args, "comprobar", False))
    assume_yes = bool(getattr(args, "si", False))
    as_json = bool(getattr(args, "json", False))
    for_agents = as_json or plano.wanted(args)
    terminal = interactive()
    # Asking needs a terminal; --si is the answer. Asking for the state (--json, --plano, or a
    # dry run) never installs on its own.
    asking = terminal and not (check_only or for_agents or assume_yes)
    allowed = assume_yes or asking

    found = installation()
    problem: str | None = None
    state = Published()
    try:
        state = published()
    except UpgradeError as exc:
        problem = str(exc)
    plan = plan_for(found, state)
    motive = _motivo(
        found, plan, problem, check_only=check_only, allowed=allowed, terminal=terminal
    )
    deps = mutable_dependencies()
    payload = _payload(found, plan, state, motive, blind=problem is not None, mutable=deps)

    def report(code: int) -> int:
        if as_json:
            # Same envelope as every other JSON command (`--meta`): a program that asked for
            # JSON must not have to know which command answered.
            emit_json(args, payload, ok=code == 0)
        elif for_agents:
            _lines_out([plano.UNTRUSTED, *_rows(found, plan, motive, deps)])
        else:
            _lines_out(_human(found, plan, state, asking=False, mutable=deps))
        _warnings(motive)
        return code

    # Without a network answer there is nothing to compare: what is installed still works, and
    # deciding «then there is no release» would install from main behind your back.
    if problem is not None or check_only or plan.action == "none" or motive is not None:
        return report(1 if motive and plan.action != "none" else 0)

    assert found.uv is not None  # _motivo guarantees it
    if not for_agents:  # with --json or --plano only the data goes to stdout
        _lines_out(_human(found, plan, state, asking=True, mutable=deps))
        if asking and not _confirm("¿Actualizo?"):
            _lines_out(["", "  No he cambiado nada."])
            return 0
        _lines_out(["  Instalando… (unos segundos)", ""])

    back = rollback(found, state)
    assert state.release is not None  # `plan.action == "release"` comes with one
    try:
        folder = materialize(state.release)
        answer = _run(
            command(found.uv, plan.version, found.extras, folder), timeout=TIMEOUT_INSTALL
        )
    except UpgradeError as exc:
        return fail(f"{exc}  No he cambiado nada.")
    if answer.returncode != 0:
        return _failed(answer, back)

    if as_json:
        payload["actualizado"] = True
        payload["version"] = plan.version
        emit_json(args, payload, ok=True)
    elif for_agents:
        _lines_out(
            [
                plano.UNTRUSTED,
                plano.row("actualizado", plan.version),
                *_rows(found, plan, None, deps),
            ]
        )
    else:
        _lines_out(
            _human(found, plan, state, asking=False, mutable=deps, done=(plan.version, back))
        )
    return 0


__all__ = [
    "Installation",
    "Plan",
    "Published",
    "Release",
    "UpgradeError",
    "checkout_root",
    "command",
    "extras_installed",
    "installation",
    "interactive",
    "plan_for",
    "published",
    "rollback",
    "run",
    "shown",
    "target",
    "tools_dir",
    "uv_path",
]
