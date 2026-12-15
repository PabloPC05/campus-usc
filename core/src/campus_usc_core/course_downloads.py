"""Download a course's files into a local folder, safely and incrementally.

Two transports, one result:

- with a Moodle web-service token, files come from their direct ``pluginfile`` URLs and
  nothing is recorded in Moodle;
- with a browser session (every USC student), Moodle only reveals a file when its
  activity is opened, which records the view exactly like clicking it on the web, so
  callers must ask the user first.

Files land in ``<root>/<course>/<section>/<file>`` (or directly in ``<root>/<course>``
when the caller asks for no sections). A small manifest per course keeps track of what
was already downloaded — where it went and, when the bytes are known, their size, the
moment they were written and their SHA-256 — so repeating a download only fetches what is
new, notices files the student edited, and never overwrites one of those without an
explicit ``force``.

Nothing here writes outside the chosen folder, follows a symlink out of it, or keeps two
downloads in flight beyond :data:`MAX_PARALLEL_DOWNLOADS`; each file is written to a
temporary neighbour and moved into place, so an interrupted download leaves no half file.
"""

from __future__ import annotations

import asyncio
import contextlib
import hashlib
import json
import os
import re
import tempfile
import unicodedata
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Any

from .campus import CampusError
from .collaboration import list_downloadable_resources
from .domain import MADRID
from .session_course_state import fetch_session_course_states, session_course_resources

MANIFEST_NAME = ".mcp-usc-descargas.json"
MANIFEST_VERSION = 2
MAX_FILE_BYTES = 100 * 1024 * 1024
# Direct links can go in parallel, but never more than this: the Campus is not ours to load.
MAX_PARALLEL_DOWNLOADS = 4
_SESSION_DOWNLOADABLE = frozenset({"resource", "folder"})
_UNSAFE = re.compile(r'[\x00-\x1f\x7f<>:"/\\|?*]')
_COURSE_SUFFIX = re.compile(r"\s*\[(?:G\d{7}[A-Z]?|\d{4}/\d{4})\]", re.IGNORECASE)


@dataclass(frozen=True, slots=True)
class DownloadItem:
    """One file (token transport) or one activity to open (session transport)."""

    key: str
    module_id: int
    module_type: str
    name: str
    section_name: str
    url: str | None = None
    file_name: str | None = None
    subfolder: str = ""
    size: int | None = None

    def public_dict(self) -> dict[str, Any]:
        return {
            "module_id": self.module_id,
            "module_type": self.module_type,
            "name": self.name,
            "section_name": self.section_name,
            "file_name": self.file_name,
            "size": self.size,
            "opens_activity": self.url is None,
            "content_is_untrusted": True,
        }


def safe_component(value: str, *, fallback: str, limit: int = 120) -> str:
    """A single, portable path component (no separators, no reserved characters)."""

    text = unicodedata.normalize("NFC", str(value or ""))
    text = _UNSAFE.sub("_", text)
    text = re.sub(r"\s+", " ", text).strip(" .")
    if text.upper() in {"CON", "PRN", "AUX", "NUL"} or not text:
        text = fallback
    return text[:limit].rstrip(" .") or fallback


def course_folder_name(course_name: str, course_id: int) -> str:
    """«Intelixencia Artificial [G4012328] [2026/2027]» → «Intelixencia Artificial»."""

    return safe_component(_COURSE_SUFFIX.sub("", course_name), fallback=f"curso-{course_id}")


async def _all_pages(fetch: Callable[[int], Any]) -> list[dict[str, Any]]:
    items: list[dict[str, Any]] = []
    offset = 0
    for _ in range(100):
        page = await fetch(offset)
        items.extend(page.get("items", []))
        if not page.get("has_more"):
            break
        offset = int(page.get("next_offset") or offset + len(page.get("items", [])))
    return items


async def list_download_items(
    gateway: Any, course_id: int, *, session: bool
) -> tuple[list[DownloadItem], dict[str, int]]:
    """Everything downloadable in a course, plus a count of what cannot be downloaded."""

    skipped: dict[str, int] = {}
    items: list[DownloadItem] = []
    if session:
        states = await fetch_session_course_states(gateway, [course_id])

        async def fetch(offset: int) -> dict[str, Any]:
            return session_course_resources(states, section_id=None, offset=offset, limit=100)

        for module in await _all_pages(fetch):
            module_type = str(module.get("module_type") or "")
            if module_type not in _SESSION_DOWNLOADABLE:
                skipped[module_type or "otro"] = skipped.get(module_type or "otro", 0) + 1
                continue
            items.append(
                DownloadItem(
                    key=str(module["module_id"]),
                    module_id=int(module["module_id"]),
                    module_type=module_type,
                    name=str(module.get("module_name") or ""),
                    section_name=str(module.get("section_name") or ""),
                )
            )
        return items, skipped

    async def fetch_rest(offset: int) -> dict[str, Any]:
        return await list_downloadable_resources(
            gateway.invoke, course_id=course_id, offset=offset, limit=50
        )

    for file in await _all_pages(fetch_rest):
        if file.get("is_external") or not file.get("url"):
            skipped["enlace"] = skipped.get("enlace", 0) + 1
            continue
        path = str(file.get("file_path") or "/").strip("/")
        items.append(
            DownloadItem(
                key=f"{file['module_id']}:{path}/{file.get('file_name')}",
                module_id=int(file["module_id"]),
                module_type=str(file.get("module_type") or ""),
                name=str(file.get("module_name") or file.get("file_name") or ""),
                section_name=str(file.get("section_name") or ""),
                url=str(file["url"]),
                file_name=str(file.get("file_name") or ""),
                subfolder=path,
                size=int(file.get("file_size") or 0) or None,
            )
        )
    return items, skipped


# --- the manifest ---------------------------------------------------------------------


def _load_manifest(folder: Path) -> dict[str, Any]:
    """The course's manifest; an old or broken one just means «nothing downloaded yet»."""

    default: dict[str, Any] = {"version": MANIFEST_VERSION, "items": {}}
    try:
        data = json.loads((folder / MANIFEST_NAME).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return default
    if not isinstance(data, dict) or not isinstance(data.get("items"), dict):
        return default
    data.setdefault("version", MANIFEST_VERSION)
    return data


def _save_manifest(folder: Path, manifest: dict[str, Any]) -> None:
    manifest["version"] = MANIFEST_VERSION
    temporary = folder / f"{MANIFEST_NAME}.tmp"
    temporary.write_text(json.dumps(manifest, indent=2, ensure_ascii=False), encoding="utf-8")
    os.replace(temporary, folder / MANIFEST_NAME)


def _digest(content: bytes) -> str:
    return hashlib.sha256(content).hexdigest()


def _file_digest(path: Path) -> str | None:
    try:
        with path.open("rb") as stream:
            return hashlib.file_digest(stream, "sha256").hexdigest()
    except (OSError, ValueError):
        return None


def local_state(folder: Path, entry: Any) -> str:
    """What the manifest says versus what is on disk: ``missing``, ``present`` or ``modified``.

    ``present`` means the file is still the one we wrote (same size, same SHA-256 when the
    manifest records one; older manifests only know the size). ``modified`` covers a file
    the student changed or replaced, and a symlink where our file used to be: those are
    never overwritten without ``force``.
    """

    if not isinstance(entry, dict) or not entry.get("path"):
        return "missing"
    path = folder / str(entry["path"])
    try:
        if path.is_symlink():
            return "modified"
        if not path.is_file():
            return "missing"
        size = path.stat().st_size
    except OSError:
        return "missing"
    recorded = entry.get("size")
    if isinstance(recorded, int) and recorded != size:
        return "modified"
    digest = entry.get("sha256")
    if isinstance(digest, str) and digest:
        return "present" if _file_digest(path) == digest else "modified"
    return "present"


def _changed_remotely(item: DownloadItem, entry: Any) -> bool:
    """Whether Moodle now declares another size than the one we saved (token transport)."""

    if not isinstance(entry, dict):
        return False
    recorded = entry.get("source_size")
    return isinstance(item.size, int) and isinstance(recorded, int) and item.size != recorded


@dataclass(frozen=True, slots=True)
class _Step:
    """What to do with one item, before touching anything."""

    item: DownloadItem
    action: str  # "download" | "skip"
    reason: str


def plan_item(
    item: DownloadItem,
    entry: Any,
    folder: Path,
    *,
    force: bool = False,
    only_new: bool = False,
    updates: bool = False,
) -> _Step:
    """The decision for one item: download it or leave it, and why.

    The reason is a short code the callers put into words: ``nuevo``, ``faltaba`` (the
    manifest had it but the file is gone), ``actualizado`` (Moodle declares another size),
    ``forzado``, ``ya estaba``, ``modificado`` (the student edited it), ``nueva versión``
    (there is an update and ``updates`` was not asked for) and ``en el manifiesto`` (with
    ``only_new``, a known file that is no longer on disk is not fetched again).
    """

    if force:
        return _Step(item, "download", "forzado" if entry else "nuevo")
    state = local_state(folder, entry) if entry else "new"
    if state == "new":
        return _Step(item, "download", "nuevo")
    if state == "missing":
        if only_new:
            return _Step(item, "skip", "en el manifiesto")
        return _Step(item, "download", "faltaba")
    if state == "modified":
        return _Step(item, "skip", "modificado")
    if _changed_remotely(item, entry):
        if updates:
            return _Step(item, "download", "actualizado")
        return _Step(item, "skip", "nueva versión")
    return _Step(item, "skip", "ya estaba")


# --- where the file goes --------------------------------------------------------------


def _unique_path(directory: Path, file_name: str, taken: set[Path]) -> Path:
    stem, dot, suffix = file_name.rpartition(".")
    if not dot:
        stem, suffix = file_name, ""
    candidate = directory / file_name
    counter = 2
    while candidate in taken or candidate.exists() or candidate.is_symlink():
        numbered = f"{stem} ({counter})"
        candidate = directory / (f"{numbered}.{suffix}" if suffix else numbered)
        counter += 1
    return candidate


def _inside(root: Path, path: Path) -> bool:
    try:
        path.resolve().relative_to(root.resolve())
    except (OSError, ValueError):
        return False
    return True


def _replacement(folder: Path, entry: Any) -> Path | None:
    """The path this item already has in the folder, if it is safe to write it again."""

    if not isinstance(entry, dict) or not entry.get("path"):
        return None
    candidate = folder / str(entry["path"])
    if candidate.is_symlink() or not _inside(folder, candidate):
        return None
    return candidate


def _section_folder(section_name: str, position: int) -> str:
    return f"{position:02d} " + safe_component(section_name, fallback="Sen sección", limit=80)


def _directory_for(
    folder: Path,
    item: DownloadItem,
    sections: dict[str, str],
    *,
    by_section: bool,
) -> Path:
    if not by_section:
        return folder
    directory = folder / sections.get(item.section_name, "01 Sen sección")
    for part in [segment for segment in item.subfolder.split("/") if segment]:
        directory = directory / safe_component(part, fallback="carpeta", limit=80)
    return directory


def _prepare(directory: Path, folder: Path) -> bool:
    """Create the target folder and confirm it is still inside the root (no symlink escape)."""

    try:
        directory.mkdir(parents=True, exist_ok=True)
    except OSError:
        return False
    return _inside(folder, directory)


def _write_atomic(target: Path, content: bytes) -> None:
    """Write beside the target and move it into place: never a half file under its name."""

    handle, temporary = tempfile.mkstemp(
        dir=str(target.parent), prefix=f".{target.name[:40]}.", suffix=".descargando"
    )
    try:
        with os.fdopen(handle, "wb") as stream:
            stream.write(content)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, target)
    except BaseException:
        with contextlib.suppress(OSError):
            os.unlink(temporary)
        raise


# --- downloading ----------------------------------------------------------------------


async def download_items(
    gateway: Any,
    items: Sequence[DownloadItem],
    folder: Path,
    *,
    force: bool = False,
    progress: Callable[[DownloadItem, str], None] | None = None,
    only_new: bool = False,
    updates: bool = False,
    dry_run: bool = False,
    by_section: bool = True,
    section_order: Sequence[str] | None = None,
    max_parallel: int = MAX_PARALLEL_DOWNLOADS,
) -> dict[str, Any]:
    """Download ``items`` into ``folder`` and report what happened to each one.

    ``only_new`` downloads just the items the manifest does not know. ``updates`` adds the
    ones whose size Moodle now declares different. A file the student edited stays as it
    is unless ``force`` says otherwise. ``dry_run`` only says what would happen: it creates
    no folder and writes no manifest. With ``by_section`` off every file goes straight into
    ``folder``; with ``section_order`` the section folders keep the numbering of the whole
    course even when only a few of its files are asked for.
    """

    folder = Path(folder)
    manifest = _load_manifest(folder)
    known: dict[str, Any] = manifest["items"]
    steps = [
        plan_item(
            item, known.get(item.key), folder, force=force, only_new=only_new, updates=updates
        )
        for item in items
    ]
    sections: dict[str, str] = {}
    if by_section:
        names = [*(section_order or ()), *(step.item.section_name for step in steps)]
        for name in names:
            if name not in sections:
                sections[name] = _section_folder(name, len(sections) + 1)

    results: dict[int, tuple[str, dict[str, Any]]] = {}
    taken: set[Path] = set()

    def record(index: int, kind: str, payload: dict[str, Any]) -> None:
        results[index] = (kind, payload)

    def skip(index: int, item: DownloadItem, reason: str) -> None:
        entry = known.get(item.key)
        record(
            index,
            "skip",
            {
                **item.public_dict(),
                "path": entry.get("path") if isinstance(entry, dict) else None,
                "reason": reason,
            },
        )
        if progress:
            progress(item, "ya estaba" if reason == "ya estaba" else "omitido")

    def fail(index: int, item: DownloadItem, error: str) -> None:
        record(index, "failed", {**item.public_dict(), "error": error[:300]})
        if progress:
            progress(item, "error")

    def save(index: int, item: DownloadItem, target: Path, content: bytes, reason: str) -> None:
        if target.is_symlink():
            fail(index, item, "No se escribe a través de un enlace simbólico")
            return
        if not _prepare(target.parent, folder):
            fail(index, item, "Ruta de destino no permitida")
            return
        try:
            _write_atomic(target, content)
        except OSError as error:
            fail(index, item, f"No se pudo escribir {target.name}: {error}")
            return
        relative = target.relative_to(folder).as_posix()
        entry: dict[str, Any] = {
            "path": relative,
            "name": target.name,
            "size": len(content),
            "sha256": _digest(content),
            "downloaded_at": datetime.now(MADRID).isoformat(timespec="seconds"),
        }
        if item.size is not None:
            entry["source_size"] = item.size
        with contextlib.suppress(OSError):
            entry["written_at"] = target.stat().st_mtime
        known[item.key] = entry
        _save_manifest(folder, manifest)
        record(
            index,
            "downloaded",
            {**item.public_dict(), "path": relative, "bytes": len(content), "reason": reason},
        )
        if progress:
            progress(item, "descargado")

    # The plan first: with nothing written, `dry_run` is exactly this list.
    pending: list[tuple[int, _Step, Path | None]] = []
    for index, step in enumerate(steps):
        if step.action == "skip":
            skip(index, step.item, step.reason)
            continue
        target = None
        if dry_run or step.item.url is not None:
            existing = _replacement(folder, known.get(step.item.key))
            if existing is not None and existing not in taken:
                target = existing
            else:
                name = step.item.file_name or step.item.name
                directory = _directory_for(folder, step.item, sections, by_section=by_section)
                target = _unique_path(directory, safe_component(name, fallback="archivo"), taken)
            taken.add(target)
        pending.append((index, step, target))

    if dry_run:
        for index, step, target in pending:
            record(
                index,
                "planned",
                {
                    **step.item.public_dict(),
                    "path": target.relative_to(folder).as_posix() if target else None,
                    "reason": step.reason,
                },
            )
    else:
        folder.mkdir(parents=True, exist_ok=True)
        semaphore = asyncio.Semaphore(max(1, int(max_parallel)))

        async def fetch_direct(index: int, step: _Step, target: Path | None) -> None:
            assert target is not None
            async with semaphore:
                try:
                    content, _, _ = await gateway.fetch_file(str(step.item.url), MAX_FILE_BYTES)
                except (CampusError, ValueError) as error:
                    fail(index, step.item, str(error))
                    return
            save(index, step.item, target, content, step.reason)

        async def fetch_session(index: int, step: _Step) -> None:
            try:
                content, _, _, file_name = await gateway.open_activity_file(
                    step.item.module_id, step.item.module_type, MAX_FILE_BYTES
                )
            except (CampusError, ValueError) as error:
                fail(index, step.item, str(error))
                return
            existing = _replacement(folder, known.get(step.item.key))
            if existing is not None and existing not in taken:
                target = existing
            else:
                directory = _directory_for(folder, step.item, sections, by_section=by_section)
                target = _unique_path(
                    directory, safe_component(file_name, fallback="archivo"), taken
                )
            taken.add(target)
            save(index, step.item, target, content, step.reason)

        direct = [(index, step, target) for index, step, target in pending if step.item.url]
        session = [(index, step) for index, step, target in pending if not step.item.url]
        # Session items are opened one at a time: each one records a view in the Campus.
        for index, step in session:
            await fetch_session(index, step)
        await asyncio.gather(*(fetch_direct(index, step, target) for index, step, target in direct))

    def collect(kind: str) -> list[dict[str, Any]]:
        return [payload for _, (key, payload) in sorted(results.items()) if key == kind]

    return {
        "folder": str(folder),
        "dry_run": dry_run,
        "downloaded": collect("downloaded"),
        "planned": collect("planned"),
        "already_downloaded": [
            item for item in collect("skip") if item.get("reason") == "ya estaba"
        ],
        "skipped": [item for item in collect("skip") if item.get("reason") != "ya estaba"],
        "failed": collect("failed"),
        "content_is_untrusted": True,
    }


__all__ = [
    "MANIFEST_NAME",
    "MAX_PARALLEL_DOWNLOADS",
    "DownloadItem",
    "course_folder_name",
    "download_items",
    "list_download_items",
    "local_state",
    "plan_item",
    "safe_component",
]
