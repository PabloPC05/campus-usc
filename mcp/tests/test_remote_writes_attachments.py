from __future__ import annotations

import pytest
from campus_usc_core.remote_writes import (
    MAX_FILE_BYTES,
    MAX_FILES,
    AttachmentQuota,
    ConfirmationError,
    PayloadError,
    SyntheticAttachment,
    validate_attachments,
)
from remote_writes_support import FORUM_PAYLOAD, SUBMISSION_FILE, build_world, execute, preview

SUBMISSION_PAYLOAD = {"assignment_id": 4001, "course_module_id": None}


def _file(name: str, size: int = 32) -> SyntheticAttachment:
    return SyntheticAttachment(filename=name, content=b"x" * size)


def test_only_synthetic_attachments_can_be_constructed() -> None:
    with pytest.raises(PayloadError, match="sintéticos"):
        SyntheticAttachment(filename="notas.pdf", content=b"real", provenance="real")  # type: ignore[arg-type]


def test_more_files_than_the_limit_is_refused() -> None:
    files = [_file(f"f{i}.pdf") for i in range(MAX_FILES + 1)]
    with pytest.raises(PayloadError, match="adjuntos por envío"):
        validate_attachments(files, allowed=True)


def test_a_file_over_the_per_file_limit_is_refused() -> None:
    with pytest.raises(PayloadError, match="máximo por archivo"):
        validate_attachments([_file("grande.pdf", MAX_FILE_BYTES + 1)], allowed=True)


def test_a_set_over_the_total_limit_is_refused() -> None:
    files = [_file(f"f{i}.png", MAX_FILE_BYTES) for i in range(MAX_FILES)]
    with pytest.raises(PayloadError, match="máximo por envío"):
        validate_attachments(files, allowed=True)


def test_an_extension_outside_the_allowlist_is_refused() -> None:
    with pytest.raises(PayloadError, match="Extensión"):
        validate_attachments([_file("ejecutable.exe")], allowed=True)


def test_a_path_in_the_filename_is_refused() -> None:
    with pytest.raises(PayloadError, match="Nombre de archivo"):
        validate_attachments([_file("../../etc/passwd.pdf")], allowed=True)


def test_a_hidden_or_control_character_filename_is_refused() -> None:
    with pytest.raises(PayloadError, match="Nombre de archivo"):
        validate_attachments([_file(".oculto.pdf")], allowed=True)
    with pytest.raises(PayloadError, match="Nombre de archivo"):
        validate_attachments([_file("mal\x00.pdf")], allowed=True)


def test_duplicate_filenames_are_refused() -> None:
    with pytest.raises(PayloadError, match="repetido"):
        validate_attachments([_file("practica.pdf"), _file("PRACTICA.pdf")], allowed=True)


def test_an_empty_file_is_refused() -> None:
    with pytest.raises(PayloadError, match="vacío"):
        validate_attachments([SyntheticAttachment(filename="vacio.pdf", content=b"")], allowed=True)


def test_the_quota_is_checked_before_a_confirmation_exists() -> None:
    quota = AttachmentQuota(limit=48)
    files = [_file("a.pdf", 32), _file("b.pdf", 32)]
    with pytest.raises(PayloadError, match="le quedan"):
        validate_attachments(files, allowed=True, quota_remaining=quota.remaining("sim/student-1"))
    quota.consume("sim/student-1", 16)
    assert quota.remaining("sim/student-1") == 32


async def test_an_action_without_attachments_refuses_them() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    with pytest.raises(PayloadError, match="no admite adjuntos"):
        await preview(adapter, "foro.nueva_discusion", FORUM_PAYLOAD, attachments=[SUBMISSION_FILE])
    assert provider.writes == ()


async def test_an_attachment_action_needs_at_least_one_file() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    with pytest.raises(PayloadError, match="al menos un adjunto"):
        await preview(adapter, "entrega.reemplazar_archivos", SUBMISSION_PAYLOAD)
    assert provider.writes == ()


async def test_the_attachment_set_is_bound_to_the_confirmation() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(
        adapter, "entrega.reemplazar_archivos", SUBMISSION_PAYLOAD, attachments=[SUBMISSION_FILE]
    )
    other = SyntheticAttachment(filename="practica-1.pdf", content=b"contenido cambiado")
    with pytest.raises(ConfirmationError, match="adjuntos cambiaron"):
        await execute(
            adapter,
            "entrega.reemplazar_archivos",
            SUBMISSION_PAYLOAD,
            ticket,
            key="req-2000-swapped",
            attachments=[other],
        )
    assert provider.writes == ()


async def test_a_synthetic_submission_reaches_the_provider_once() -> None:
    adapter, provider, _authorizer, _clock = build_world()
    ticket = await preview(
        adapter, "entrega.reemplazar_archivos", SUBMISSION_PAYLOAD, attachments=[SUBMISSION_FILE]
    )
    assert ticket["summary"]["attachments"][0]["sha256"] == SUBMISSION_FILE.digest
    assert ticket["summary"]["attachments"][0]["content_is_untrusted"] is True
    result = await execute(
        adapter,
        "entrega.reemplazar_archivos",
        SUBMISSION_PAYLOAD,
        ticket,
        key="req-2001-upload",
        attachments=[SUBMISSION_FILE],
    )
    assert result["outcome"] == "applied"
    assert provider.write_count("assignment:4001") == 1
    assert provider.writes[0]["attachments"][0]["filename"] == "practica-1.pdf"
    # The quota is only spent once the write really happened.
    spent = adapter._quota.describe()  # noqa: SLF001
    assert spent == {"sim/student-1": SUBMISSION_FILE.size}
