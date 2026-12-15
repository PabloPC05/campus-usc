"""Synthetic uploads with hard limits, bound to the confirmation by digest.

A remote write that carries files is the most expensive thing this layer can do: bytes
leave the student's device, reach a server that is not the Campus, and land in Moodle.
Until a security review covers real uploads, only fixture content is allowed: the
``provenance`` marker is part of the contract, and the limits are checked before a
confirmation exists, never after.

Limits are deliberately small and per-file *and* per-set, so a caller cannot trade many
tiny files against one large one.  Filenames are validated instead of sanitised: a name
that needs fixing is a name the caller should change.
"""

from __future__ import annotations

import hashlib
import re
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from typing import Any, Literal

from .errors import PayloadError

MAX_FILES = 5
MAX_FILE_BYTES = 1024 * 1024
MAX_TOTAL_BYTES = 4 * 1024 * 1024
MAX_QUOTA_BYTES_PER_PRINCIPAL = 20 * 1024 * 1024
ALLOWED_EXTENSIONS: frozenset[str] = frozenset({"pdf", "txt", "md", "png", "jpg", "jpeg"})

_FILENAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9 ._-]{0,80}\.[A-Za-z0-9]{2,5}\Z")

Provenance = Literal["synthetic"]


@dataclass(frozen=True, slots=True)
class SyntheticAttachment:
    """Fixture content only; ``provenance`` exists so this is not a silent assumption."""

    filename: str
    content: bytes
    provenance: Provenance = "synthetic"

    def __post_init__(self) -> None:
        if self.provenance != "synthetic":
            raise PayloadError(
                "Solo se admiten adjuntos sintéticos mientras no haya una revisión de "
                "seguridad para subidas reales."
            )

    @property
    def size(self) -> int:
        return len(self.content)

    @property
    def digest(self) -> str:
        return hashlib.sha256(self.content).hexdigest()

    def describe(self) -> dict[str, Any]:
        return {
            "filename": self.filename,
            "size": self.size,
            "sha256": self.digest,
            "content_is_untrusted": True,
        }


def _check_filename(filename: Any) -> str:
    if not isinstance(filename, str) or not _FILENAME.match(filename):
        raise PayloadError(
            f"Nombre de archivo no válido: {filename!r}. Se admiten letras, dígitos, "
            "espacios, punto, guion y guion bajo, con extensión conocida."
        )
    extension = filename.rsplit(".", 1)[1].lower()
    if extension not in ALLOWED_EXTENSIONS:
        raise PayloadError(
            f"Extensión no admitida en {filename!r}: {', '.join(sorted(ALLOWED_EXTENSIONS))}."
        )
    return filename


def validate_attachments(
    attachments: Iterable[SyntheticAttachment] | None,
    *,
    allowed: bool,
    quota_remaining: int = MAX_QUOTA_BYTES_PER_PRINCIPAL,
) -> tuple[SyntheticAttachment, ...]:
    """Return the attachments or refuse; ``allowed`` follows the action's declaration."""

    items = tuple(attachments or ())
    if not items:
        if allowed:
            raise PayloadError("Esta acción necesita al menos un adjunto.")
        return ()
    if not allowed:
        raise PayloadError("Esta acción no admite adjuntos.")
    if len(items) > MAX_FILES:
        raise PayloadError(f"Como mucho {MAX_FILES} adjuntos por envío (llegaron {len(items)}).")

    names: set[str] = set()
    total = 0
    for item in items:
        if not isinstance(item, SyntheticAttachment):
            raise PayloadError("Cada adjunto debe ser un SyntheticAttachment.")
        filename = _check_filename(item.filename)
        if filename.casefold() in names:
            raise PayloadError(f"El adjunto {filename!r} está repetido.")
        names.add(filename.casefold())
        if not isinstance(item.content, (bytes, bytearray)) or not item.content:
            raise PayloadError(f"El adjunto {filename!r} está vacío o no son bytes.")
        if item.size > MAX_FILE_BYTES:
            raise PayloadError(
                f"El adjunto {filename!r} ocupa {item.size} bytes y el máximo por archivo "
                f"son {MAX_FILE_BYTES}."
            )
        total += item.size
    if total > MAX_TOTAL_BYTES:
        raise PayloadError(
            f"Los adjuntos suman {total} bytes y el máximo por envío son {MAX_TOTAL_BYTES}."
        )
    if total > quota_remaining:
        raise PayloadError(
            f"Los adjuntos suman {total} bytes y a este principal solo le quedan {quota_remaining}."
        )
    return items


def attachment_digest(attachments: Iterable[SyntheticAttachment]) -> str:
    """Digest of the whole set, order-independent, so contents cannot change later."""

    material = "\n".join(
        sorted(f"{item.filename}\x00{item.size}\x00{item.digest}" for item in attachments)
    )
    return hashlib.sha256(material.encode("utf-8")).hexdigest()


class AttachmentQuota:
    """Cumulative byte budget per principal for the lifetime of the process."""

    def __init__(self, limit: int = MAX_QUOTA_BYTES_PER_PRINCIPAL) -> None:
        self._limit = limit
        self._used: dict[str, int] = {}

    def remaining(self, principal_key: str) -> int:
        return max(0, self._limit - self._used.get(principal_key, 0))

    def consume(self, principal_key: str, size: int) -> None:
        self._used[principal_key] = self._used.get(principal_key, 0) + size

    def describe(self) -> Mapping[str, int]:
        return dict(self._used)


__all__ = [
    "ALLOWED_EXTENSIONS",
    "MAX_FILES",
    "MAX_FILE_BYTES",
    "MAX_QUOTA_BYTES_PER_PRINCIPAL",
    "MAX_TOTAL_BYTES",
    "AttachmentQuota",
    "SyntheticAttachment",
    "attachment_digest",
    "validate_attachments",
]
