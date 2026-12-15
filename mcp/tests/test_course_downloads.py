"""Downloading course files: browser-like opening, incremental saving, confirmation, CLI."""

from __future__ import annotations

import asyncio
import dataclasses
import hashlib
import json
from pathlib import Path
from typing import Any

import httpx
import pytest
import respx
from campus_usc_core import service as service_module
from campus_usc_core.campus import (
    AuthenticationRequired,
    CampusCapabilityUnavailable,
    CampusError,
    CampusProtocolError,
    HttpSessionMoodleGateway,
)
from campus_usc_core.confirmations import ACTION_CONFIRMATIONS
from campus_usc_core.course_downloads import (
    MANIFEST_NAME,
    MAX_PARALLEL_DOWNLOADS,
    DownloadItem,
    course_folder_name,
    download_items,
    safe_component,
)
from campus_usc_core.service import UscService
from campus_usc_core.settings import Settings

from mcp_usc.cli_commands import CliError, match_course

BASE = "https://cv.usc.es"


class _Store:
    def __init__(self, value: str) -> None:
        self.value = value

    def get(self, name: str) -> str:
        del name
        return self.value

    def set(self, name: str, value: str) -> None:
        del name
        self.value = value


def _settings(tmp_path: Path) -> Settings:
    return Settings(
        moodle_url=BASE,
        moodle_token=None,
        browser_channel="auto",
        browser_profile_dir=tmp_path,
        exam_sources=(),
        download_root=tmp_path / "descargas",
    )


def _gateway(tmp_path: Path) -> HttpSessionMoodleGateway:
    return HttpSessionMoodleGateway(_settings(tmp_path), _Store("cookie-value-1234"))  # type: ignore[arg-type]


# --- Opening an activity like the browser ---------------------------------------------


@respx.mock
async def test_resource_is_opened_and_its_pluginfile_redirect_followed(tmp_path: Path) -> None:
    view = respx.get(f"{BASE}/mod/resource/view.php", params={"id": "77", "redirect": "1"}).mock(
        return_value=httpx.Response(
            303,
            headers={"location": f"{BASE}/pluginfile.php/9/mod_resource/content/2/Tema%201.pdf"},
        )
    )
    respx.get(f"{BASE}/pluginfile.php/9/mod_resource/content/2/Tema%201.pdf").mock(
        return_value=httpx.Response(
            200,
            content=b"%PDF-1.7",
            headers={
                "content-type": "application/pdf",
                "content-disposition": "inline; filename*=UTF-8''Tema%201%3A%20intro.pdf",
            },
        )
    )

    content, media, final_url, name = await _gateway(tmp_path).open_activity_file(
        77, "resource", 1024
    )

    assert view.called
    assert (content, media) == (b"%PDF-1.7", "application/pdf")
    assert final_url.endswith("/Tema%201.pdf")
    assert name == "Tema 1_ intro.pdf"  # the colon is not portable to Windows


@respx.mock
async def test_folder_is_downloaded_as_a_zip(tmp_path: Path) -> None:
    respx.get(f"{BASE}/mod/folder/download_folder.php", params={"id": "88"}).mock(
        return_value=httpx.Response(
            200,
            content=b"PK\x03\x04",
            headers=[
                (b"content-type", b"application/zip"),
                # Servers send raw UTF-8 bytes; httpx only accepts ASCII text here.
                (
                    b"content-disposition",
                    'attachment; filename="Prácticas-20261117.zip"'.encode(),
                ),
            ],
        )
    )

    content, _, _, name = await _gateway(tmp_path).open_activity_file(88, "folder", 1024)

    assert content.startswith(b"PK")
    assert name == "Prácticas-20261117.zip"


@pytest.mark.parametrize(
    ("location", "error"),
    [
        ("https://example.com/file.pdf", CampusProtocolError),
        (f"{BASE}/mod/url/view.php?id=5", CampusProtocolError),
        (f"{BASE}/login/index.php", AuthenticationRequired),
    ],
)
@respx.mock
async def test_redirects_may_only_lead_to_campus_files(
    tmp_path: Path, location: str, error: type[Exception]
) -> None:
    respx.get(f"{BASE}/mod/resource/view.php").mock(
        return_value=httpx.Response(303, headers={"location": location})
    )

    with pytest.raises(error):
        await _gateway(tmp_path).open_activity_file(77, "resource", 1024)


@respx.mock
async def test_an_error_page_is_not_saved_as_the_file(tmp_path: Path) -> None:
    respx.get(f"{BASE}/mod/folder/download_folder.php").mock(
        return_value=httpx.Response(
            200,
            text="<html><body>Non se pode descargar</body></html>",
            headers={"content-type": "text/html; charset=utf-8"},
        )
    )

    with pytest.raises(CampusCapabilityUnavailable):
        await _gateway(tmp_path).open_activity_file(88, "folder", 1024)


async def test_only_files_and_folders_are_opened(tmp_path: Path) -> None:
    with pytest.raises(CampusCapabilityUnavailable):
        await _gateway(tmp_path).open_activity_file(5, "url", 1024)


# --- Saving files incrementally -------------------------------------------------------


class _FakeDownloads:
    def __init__(self) -> None:
        self.opened: list[int] = []

    async def open_activity_file(self, cmid: int, kind: str, max_bytes: int):
        del kind, max_bytes
        self.opened.append(cmid)
        names = {1: "tema1.pdf", 2: "tema1.pdf", 3: "../../escapar.txt", 4: "CON"}
        return f"contenido {cmid}".encode(), "application/pdf", f"{BASE}/x", names[cmid]


def _item(cmid: int, section: str = "Tema 1") -> DownloadItem:
    return DownloadItem(str(cmid), cmid, "resource", f"Material {cmid}", section)


async def test_downloads_are_saved_by_section_and_never_repeated(tmp_path: Path) -> None:
    gateway = _FakeDownloads()
    folder = tmp_path / "IA"

    first = await download_items(gateway, [_item(1), _item(2), _item(3, "Prácticas")], folder)
    second = await download_items(gateway, [_item(1), _item(2), _item(3, "Prácticas")], folder)

    assert [entry["path"] for entry in first["downloaded"]] == [
        "01 Tema 1/tema1.pdf",
        "01 Tema 1/tema1 (2).pdf",
        "02 Prácticas/_.._escapar.txt",  # no separators, no leading dots
    ]
    assert (folder / "01 Tema 1" / "tema1 (2).pdf").read_bytes() == b"contenido 2"
    assert second["downloaded"] == [] and len(second["already_downloaded"]) == 3
    assert gateway.opened == [1, 2, 3]  # nothing re-opened, so nothing re-recorded
    manifest = json.loads((folder / MANIFEST_NAME).read_text(encoding="utf-8"))
    assert set(manifest["items"]) == {"1", "2", "3"}


async def test_force_downloads_again(tmp_path: Path) -> None:
    gateway = _FakeDownloads()
    await download_items(gateway, [_item(1)], tmp_path)
    await download_items(gateway, [_item(1)], tmp_path, force=True)

    assert gateway.opened == [1, 1]


def test_names_are_portable_path_components() -> None:
    assert safe_component("a/b\\c:d*e?", fallback="x") == "a_b_c_d_e_"
    assert safe_component("CON", fallback="archivo") == "archivo"
    assert safe_component("  . ", fallback="archivo") == "archivo"
    assert course_folder_name("Intelixencia Artificial [G4012328] [2026/2027]", 7) == (
        "Intelixencia Artificial"
    )


# --- What the manifest remembers, and what it will not touch --------------------------


def _file(number: int, size: int | None = None, section: str = "Tema 1") -> DownloadItem:
    """A file from the token transport: a direct URL, and Moodle saying how big it is."""

    return DownloadItem(
        key=f"file-{number}",
        module_id=number,
        module_type="resource",
        name=f"Material {number}",
        section_name=section,
        url=f"{BASE}/pluginfile.php/{number}/mod_resource/content/1/tema{number}.pdf",
        file_name=f"tema{number}.pdf",
        size=size,
    )


class _DirectDownloads:
    """Direct URLs: how many are in flight, and which ones fail."""

    def __init__(self, fail: frozenset[int] = frozenset()) -> None:
        self.fail = fail
        self.in_flight = 0
        self.peak = 0
        self.fetched: list[int] = []

    async def fetch_file(self, url: str, max_bytes: int) -> tuple[bytes, str, str]:
        del max_bytes
        number = int(url.split("/pluginfile.php/")[1].split("/")[0])
        self.in_flight += 1
        self.peak = max(self.peak, self.in_flight)
        try:
            await asyncio.sleep(0)  # let the others start, so overlap is visible
            if number in self.fail:
                raise CampusError("no se pudo descargar")
            self.fetched.append(number)
            return f"contenido {number}".encode(), "application/pdf", url
        finally:
            self.in_flight -= 1


class _SlowSession:
    """The browser transport, one activity at a time: how many are opened at once."""

    def __init__(self) -> None:
        self.in_flight = 0
        self.peak = 0
        self.opened: list[int] = []

    async def open_activity_file(
        self, cmid: int, kind: str, max_bytes: int
    ) -> tuple[bytes, str, str, str]:
        del kind, max_bytes
        self.in_flight += 1
        self.peak = max(self.peak, self.in_flight)
        try:
            await asyncio.sleep(0)
            self.opened.append(cmid)
            return f"contenido {cmid}".encode(), "application/pdf", f"{BASE}/x", f"tema{cmid}.pdf"
        finally:
            self.in_flight -= 1


async def test_the_manifest_remembers_name_size_date_and_hash(tmp_path: Path) -> None:
    await download_items(_DirectDownloads(), [_file(1, size=99)], tmp_path)

    manifest = json.loads((tmp_path / MANIFEST_NAME).read_text(encoding="utf-8"))
    entry = manifest["items"]["file-1"]

    assert manifest["version"] == 2
    assert (entry["path"], entry["name"]) == ("01 Tema 1/tema1.pdf", "tema1.pdf")
    assert entry["size"] == len(b"contenido 1")
    assert entry["sha256"] == hashlib.sha256(b"contenido 1").hexdigest()
    assert entry["source_size"] == 99
    assert entry["written_at"] > 0 and entry["downloaded_at"]


async def test_a_file_you_edited_is_left_alone_until_you_allow_it(tmp_path: Path) -> None:
    gateway = _DirectDownloads()
    await download_items(gateway, [_file(1)], tmp_path)
    target = tmp_path / "01 Tema 1" / "tema1.pdf"
    target.write_bytes(b"mis apuntes")

    kept = await download_items(gateway, [_file(1)], tmp_path)

    assert kept["downloaded"] == [] and target.read_bytes() == b"mis apuntes"
    assert [entry["reason"] for entry in kept["skipped"]] == ["modificado"]

    forced = await download_items(gateway, [_file(1)], tmp_path, force=True)

    assert [entry["path"] for entry in forced["downloaded"]] == ["01 Tema 1/tema1.pdf"]
    assert target.read_bytes() == b"contenido 1"
    # Forcing replaces the file in place: no «tema1 (2).pdf» beside it.
    assert sorted(item.name for item in (tmp_path / "01 Tema 1").iterdir()) == ["tema1.pdf"]


async def test_only_new_ignores_what_the_manifest_knows_even_if_the_file_is_gone(
    tmp_path: Path,
) -> None:
    gateway = _FakeDownloads()
    await download_items(gateway, [_item(1), _item(2)], tmp_path)
    (tmp_path / "01 Tema 1" / "tema1.pdf").unlink()

    strict = await download_items(gateway, [_item(1), _item(2)], tmp_path, only_new=True)

    assert strict["downloaded"] == [] and gateway.opened == [1, 2]
    assert [entry["reason"] for entry in strict["skipped"]] == ["en el manifiesto"]
    assert [entry["module_id"] for entry in strict["already_downloaded"]] == [2]

    repaired = await download_items(gateway, [_item(1), _item(2)], tmp_path)

    assert [entry["reason"] for entry in repaired["downloaded"]] == ["faltaba"]
    assert (tmp_path / "01 Tema 1" / "tema1.pdf").read_bytes() == b"contenido 1"


async def test_a_new_size_in_moodle_only_matters_with_updates(tmp_path: Path) -> None:
    gateway = _DirectDownloads()
    await download_items(gateway, [_file(1, size=10)], tmp_path)

    later = await download_items(gateway, [_file(1, size=20)], tmp_path)

    assert later["downloaded"] == []
    assert [entry["reason"] for entry in later["skipped"]] == ["nueva versión"]

    updated = await download_items(gateway, [_file(1, size=20)], tmp_path, updates=True)

    assert [entry["reason"] for entry in updated["downloaded"]] == ["actualizado"]
    assert updated["downloaded"][0]["path"] == "01 Tema 1/tema1.pdf"
    assert len(list((tmp_path / "01 Tema 1").iterdir())) == 1


async def test_simulate_writes_nothing_at_all(tmp_path: Path) -> None:
    gateway = _FakeDownloads()
    folder = tmp_path / "IA"
    outcomes: list[str] = []

    result = await download_items(
        gateway,
        [_item(1), _item(2, "Prácticas")],
        folder,
        dry_run=True,
        progress=lambda item, outcome: outcomes.append(outcome),
    )

    assert result["dry_run"] is True
    # With the browser transport the file name only arrives when the activity is opened, so
    # the plan announces the activity's name: an estimate, and that is why --simular is safe.
    assert [entry["path"] for entry in result["planned"]] == [
        "01 Tema 1/Material 1",
        "02 Prácticas/Material 2",
    ]
    assert [entry["reason"] for entry in result["planned"]] == ["nuevo", "nuevo"]
    assert result["downloaded"] == []
    assert gateway.opened == [] and outcomes == []
    assert not folder.exists()


async def test_every_file_can_go_straight_into_the_folder(tmp_path: Path) -> None:
    result = await download_items(
        _FakeDownloads(), [_item(1), _item(2), _item(3, "Prácticas")], tmp_path, by_section=False
    )

    assert [entry["path"] for entry in result["downloaded"]] == [
        "tema1.pdf",
        "tema1 (2).pdf",
        "_.._escapar.txt",
    ]
    assert not (tmp_path / "01 Tema 1").exists()


async def test_a_symlinked_section_is_refused_and_nothing_leaves_the_folder(
    tmp_path: Path,
) -> None:
    outside = tmp_path / "fuera"
    outside.mkdir()
    folder = tmp_path / "IA"
    folder.mkdir()
    (folder / "01 Tema 1").symlink_to(outside, target_is_directory=True)

    result = await download_items(_FakeDownloads(), [_item(1)], folder)

    assert result["downloaded"] == []
    assert "no permitida" in result["failed"][0]["error"]
    assert list(outside.iterdir()) == []


async def test_a_symlinked_file_is_not_written_through(tmp_path: Path) -> None:
    folder = tmp_path / "IA"
    gateway = _FakeDownloads()
    await download_items(gateway, [_item(1)], folder)
    target = folder / "01 Tema 1" / "tema1.pdf"
    target.unlink()
    outside = tmp_path / "ajeno.pdf"
    outside.write_bytes(b"original")
    target.symlink_to(outside)

    kept = await download_items(gateway, [_item(1)], folder)

    assert kept["downloaded"] == [] and [e["reason"] for e in kept["skipped"]] == ["modificado"]

    forced = await download_items(gateway, [_item(1)], folder, force=True)

    assert [entry["path"] for entry in forced["downloaded"]] == ["01 Tema 1/tema1 (2).pdf"]
    assert outside.read_bytes() == b"original"


async def test_direct_downloads_run_in_parallel_but_capped(tmp_path: Path) -> None:
    gateway = _DirectDownloads()

    result = await download_items(gateway, [_file(n) for n in range(1, 11)], tmp_path)

    assert len(result["downloaded"]) == 10
    assert 1 < gateway.peak <= MAX_PARALLEL_DOWNLOADS

    one = _DirectDownloads()
    await download_items(one, [_file(n) for n in range(1, 5)], tmp_path / "uno", max_parallel=1)

    assert one.peak == 1


async def test_activities_are_opened_one_at_a_time(tmp_path: Path) -> None:
    gateway = _SlowSession()

    result = await download_items(gateway, [_item(n) for n in range(1, 6)], tmp_path)

    assert len(result["downloaded"]) == 5
    assert gateway.peak == 1  # each opening is a recorded view: never two at once


async def test_one_broken_file_does_not_stop_the_others(tmp_path: Path) -> None:
    result = await download_items(
        _DirectDownloads(fail=frozenset({2})), [_file(1), _file(2), _file(3)], tmp_path
    )

    assert [entry["module_id"] for entry in result["downloaded"]] == [1, 3]
    assert [entry["module_id"] for entry in result["failed"]] == [2]
    assert "no se pudo descargar" in result["failed"][0]["error"]
    assert sorted(item.name for item in (tmp_path / "01 Tema 1").iterdir()) == [
        "tema1.pdf",
        "tema3.pdf",
    ]


async def test_an_old_manifest_still_counts_as_already_downloaded(tmp_path: Path) -> None:
    folder = tmp_path / "IA"
    (folder / "01 Tema 1").mkdir(parents=True)
    (folder / "01 Tema 1" / "tema1.pdf").write_bytes(b"contenido 1")
    (folder / MANIFEST_NAME).write_text(
        json.dumps(
            {
                "version": 1,
                "items": {
                    "1": {
                        "path": "01 Tema 1/tema1.pdf",
                        "size": len(b"contenido 1"),
                        "downloaded_at": "2026-01-01T10:00:00+01:00",
                    }
                },
            }
        ),
        encoding="utf-8",
    )
    gateway = _FakeDownloads()

    result = await download_items(gateway, [_item(1)], folder)

    assert result["downloaded"] == [] and gateway.opened == []
    assert [entry["path"] for entry in result["already_downloaded"]] == ["01 Tema 1/tema1.pdf"]


# --- MCP flow: preview, confirmation, download ----------------------------------------


class _CourseGateway(_FakeDownloads):
    def session_forms(self) -> object:
        return object()  # session transport

    async def status(self) -> dict[str, Any]:
        return {"authenticated": True, "user_id": 5}

    async def list_courses(self, include_archived: bool = False) -> list[dict[str, Any]]:
        del include_archived
        return [{"id": 41, "fullname": "Redes [G4012224] [2026/2027]", "shortname": "R"}]


@pytest.fixture
def download_service(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> UscService:
    ACTION_CONFIRMATIONS.clear()

    async def items(gateway: Any, course_id: int, *, session: bool):
        del gateway, course_id
        assert session is True
        return [_item(1), _item(2)], {"url": 3}

    monkeypatch.setattr(service_module, "list_download_items", items)
    service = UscService(_settings(tmp_path))
    gateway = _CourseGateway()
    service._campus = lambda: gateway  # type: ignore[method-assign]
    return service


async def test_preview_downloads_nothing_and_warns_about_recorded_views(
    download_service: UscService, tmp_path: Path
) -> None:
    preview = await download_service.preview_download_course_files(41)

    assert preview["count"] == 2
    assert preview["records_views"] is True
    assert Path(preview["folder"]).parts[-2:] == ("descargas", "Redes")
    assert preview["not_downloadable"] == {"url": 3}
    assert download_service._campus().opened == []  # type: ignore[attr-defined]
    assert not (tmp_path / "descargas").exists()

    result = await download_service.download_course_files(41, None, preview["confirmation_token"])

    assert len(result["downloaded"]) == 2
    assert (tmp_path / "descargas" / "Redes" / "01 Tema 1" / "tema1.pdf").is_file()


async def test_download_without_a_valid_confirmation_never_opens_anything(
    download_service: UscService,
) -> None:
    with pytest.raises(ValueError, match="confirmación"):
        await download_service.download_course_files(41, None, "inventado")

    assert download_service._campus().opened == []  # type: ignore[attr-defined]


async def test_unknown_module_ids_are_rejected_before_any_token(
    download_service: UscService,
) -> None:
    with pytest.raises(ValueError, match="99"):
        await download_service.preview_download_course_files(41, [1, 99])


# --- CLI: choosing a course -----------------------------------------------------------

_COURSES = [
    {"id": 1, "full_name": "Intelixencia Artificial [G4012328] [2026/2027]", "short_name": "IA"},
    {"id": 6, "full_name": "Variable Complexa [G1011422] [2026/2027]", "short_name": "VC"},
    {"id": 7, "full_name": "Coordinación 3º Curso [G1011P01] [2026/2027]", "short_name": "C"},
    {"id": 2, "full_name": "Redes [G4012224] [2026/2027]", "short_name": "R"},
    {"id": 3, "full_name": "Redes [G4012224] [2025/2026]", "short_name": "R"},
    {"id": 4, "full_name": "Sistemas Operativos I [G4012223] [2026/2027]", "short_name": "SO1"},
    {"id": 5, "full_name": "Sistemas Operativos II [G4012227] [2026/2027]", "short_name": "SO2"},
]


@pytest.mark.parametrize(
    ("query", "expected"),
    [
        ("1", 1),
        ("G4012224", 2),
        ("redes", 2),
        ("intelixencia", 1),
        ("sistemas operativos ii", 5),
        ("ia", 1),  # initials, not "ia" inside other words
        ("soi", 4),
        ("intel", 1),
    ],
)
def test_course_is_chosen_by_id_code_or_name_preferring_this_year(
    query: str, expected: int
) -> None:
    assert match_course(_COURSES, query, "2026/2027")["id"] == expected


def test_ambiguous_or_unknown_course_explains_the_options() -> None:
    with pytest.raises(CliError, match="varias"):
        match_course(_COURSES, "sistemas", "2026/2027")
    with pytest.raises(CliError, match="ninguna"):
        match_course(_COURSES, "química", "2026/2027")


def test_settings_default_download_root_is_the_user_downloads_folder(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.delenv("USC_DOWNLOAD_ROOT", raising=False)
    settings = Settings.from_env()

    assert settings.download_root is not None
    assert settings.download_root.name == "mcp-usc"
    replaced = dataclasses.replace(settings, download_root=Path("/tmp/x"))
    assert replaced.download_root == Path("/tmp/x")


async def test_section_folders_keep_the_course_numbering_for_a_partial_download(
    tmp_path: Path,
) -> None:
    gateway = _DirectDownloads()
    whole = [_file(1, section="Tema 1"), _file(2, section="Prácticas"), _file(3, section="Tema 2")]
    await download_items(gateway, whole, tmp_path)

    only = await download_items(
        gateway,
        [_file(4, section="Tema 2")],
        tmp_path,
        section_order=["Tema 1", "Prácticas", "Tema 2"],
    )

    assert only["downloaded"][0]["path"] == "03 Tema 2/tema4.pdf"
    assert sorted(item.name for item in tmp_path.iterdir()) == [
        ".mcp-usc-descargas.json",
        "01 Tema 1",
        "02 Prácticas",
        "03 Tema 2",
    ]


async def test_the_plan_carries_the_section_order_of_the_whole_course(
    download_service: UscService, monkeypatch: pytest.MonkeyPatch
) -> None:
    async def items(gateway: Any, course_id: int, *, session: bool):
        del gateway, course_id, session
        return [_item(1, "Tema 1"), _item(2, "Prácticas"), _item(3, "Exames")], {}

    monkeypatch.setattr(service_module, "list_download_items", items)

    plan = await download_service.course_download_plan(41, [3])

    assert [item.module_id for item in plan["items"]] == [3]
    assert plan["section_order"] == ["Tema 1", "Prácticas", "Exames"]
