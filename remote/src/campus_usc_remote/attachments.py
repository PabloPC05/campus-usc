"""Synthetic attachments: a declared shape, a digest that a person can approve.

A remote write that carries a file is the hardest case for consent: the payload digest covers
the text, and the file has to be covered by something equally exact. So an attachment is a
:class:`SyntheticAttachment` — name, size and a SHA-256 that the *caller* computed over content
this prototype never stores — and :func:`attachment_digest` reduces the whole set to one
digest, order-independent, which is what the ticket and the human approval bind.

``provenance`` is mandatory and must be ``"sintetico"``: a real file has a real provenance and
belongs to a surface that does not exist yet. Refusing anything else keeps this module from
becoming the place where somebody wires a real upload "because it already validates".
"""

from __future__ import annotations

import hashlib
import unicodedata
from collections.abc import Sequence
from dataclasses import dataclass
from typing import Any

from .inventory import PayloadInvalid

MAX_FILES = 5
MAX_FILE_BYTES = 2 * 1024 * 1024
MAX_TOTAL_BYTES = 5 * 1024 * 1024
SYNTHETIC_PROVENANCE = "sintetico"
_FORBIDDEN = frozenset({"/", "\\"})
_RESERVED = frozenset({"..", "."})


@dataclass(frozen=True, slots=True)
class SyntheticAttachment:
    """One file, described rather than carried: name, size and digest."""

    filename: str
    size: int
    sha256: str
    provenance: str = SYNTHETIC_PROVENANCE

    def __post_init__(self) -> None:
        check_filename(self.filename)
        if not isinstance(self.size, int) or isinstance(self.size, bool):
            raise PayloadInvalid("el tamaño del adjunto debe ser un número entero")
        if not 0 < self.size <= MAX_FILE_BYTES:
            raise PayloadInvalid(f"cada adjunto debe ocupar entre 1 y {MAX_FILE_BYTES} bytes")
        if (
            not isinstance(self.sha256, str)
            or len(self.sha256) != 64
            or any(char not in "0123456789abcdef" for char in self.sha256)
        ):
            raise PayloadInvalid("el sha256 del adjunto debe ser hexadecimal de 64 caracteres")
        if self.provenance != SYNTHETIC_PROVENANCE:
            # Fail closed: a real file needs a channel that does not exist in this prototype,
            # and pretending otherwise is how a synthetic layer becomes a real upload path.
            raise PayloadInvalid("solo se admiten adjuntos sintéticos en este prototipo")

    def describe(self) -> dict[str, Any]:
        return {"filename": self.filename, "size": self.size, "sha256": self.sha256}


def check_filename(name: str) -> str:
    """Normalise and validate a name; refuse instead of sanitising."""

    if not isinstance(name, str) or not name.strip():
        raise PayloadInvalid("el nombre del adjunto no puede estar vacío")
    normalised = unicodedata.normalize("NFC", name).strip()
    if len(normalised.encode("utf-8")) > 180:
        raise PayloadInvalid("el nombre del adjunto supera 180 bytes")
    if any(char in normalised for char in _FORBIDDEN) or normalised in _RESERVED:
        raise PayloadInvalid("el nombre del adjunto no puede ser una ruta")
    if any(ord(char) < 32 for char in normalised):
        raise PayloadInvalid("el nombre del adjunto contiene caracteres de control")
    return normalised


def validate_attachments(
    attachments: Sequence[SyntheticAttachment] | None,
    *,
    allowed: bool,
) -> tuple[SyntheticAttachment, ...]:
    """The declared set, or a refusal naming the rule that broke."""

    if attachments is None:
        return ()
    files = tuple(attachments)
    if not files:
        # An empty set is "no attachments", not "attachments on an action that forbids them".
        return ()
    if not allowed:
        raise PayloadInvalid("esta acción no admite adjuntos")
    if len(files) > MAX_FILES:
        raise PayloadInvalid(f"como mucho {MAX_FILES} adjuntos por entrega")
    if sum(item.size for item in files) > MAX_TOTAL_BYTES:
        raise PayloadInvalid(f"los adjuntos superan {MAX_TOTAL_BYTES} bytes en total")
    seen: set[str] = set()
    for item in files:
        folded = item.filename.casefold()
        if folded in seen:
            # Two names that differ only in case overwrite each other on a case-insensitive
            # filesystem, which is a way to make an approved set become a different set.
            raise PayloadInvalid("hay dos adjuntos con el mismo nombre")
        seen.add(folded)
    return files


def attachment_digest(attachments: Sequence[SyntheticAttachment]) -> str:
    """One digest for the set, independent of the order the caller listed them in."""

    if not attachments:
        return ""
    parts = sorted(f"{item.filename}\x00{item.size}\x00{item.sha256}" for item in attachments)
    body = "\x1e".join(parts).encode("utf-8")
    return hashlib.sha256(body).hexdigest()


__all__ = [
    "MAX_FILES",
    "MAX_FILE_BYTES",
    "MAX_TOTAL_BYTES",
    "SYNTHETIC_PROVENANCE",
    "SyntheticAttachment",
    "attachment_digest",
    "check_filename",
    "validate_attachments",
]
