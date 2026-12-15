"""Dónde viven las instantáneas que compara el servidor MCP: un archivo por cuenta.

El servidor MCP no tiene la caché de la CLI, así que las instantáneas de «qué cambió» necesitan
un sitio propio. Este es deliberadamente pequeño y muy desconfiado:

* **un archivo por cuenta**, con el nombre de la cuenta dentro del propio archivo: si los dos no
  coinciden, se lee como vacío. Un archivo renombrado o de otra persona nunca se convierte en
  la línea base de esta.
* **nada sin identidad**: sin ``u123`` no se lee ni se escribe nada; la cuenta la demuestra el
  Campus, no una suposición.
* JSON, escritura atómica con ``os.replace`` y permisos 0600 en una carpeta 0700, como el resto
  de cachés del motor. Es la agenda de una persona.
* una instantánea guardada solo lleva ids, títulos, fechas y notas: nunca cuerpos de mensajes ni
  comentarios.

Las instantáneas de la CLI viven en su propio almacén (``campus salir`` las borra con la caché);
estas son independientes a propósito: dos procesos con dos ciclos de vida no deben compartir un
archivo que uno puede vaciar.
"""

from __future__ import annotations

import contextlib
import json
import os
import re
import tempfile
from pathlib import Path
from typing import Any

from .campus_changes import RETENCION, usable
from .disk_cache import disk_cache_root

FORMAT = 1
NAMESPACE = "cambios"
MAX_BYTES = 4_000_000
_SCOPE = re.compile(r"^u[1-9][0-9]{0,19}$")


def scope_for(user_id: int) -> str:
    """El nombre de la cuenta a partir del id de Moodle: ``u123``; ``""`` si no sirve."""

    if isinstance(user_id, bool) or not isinstance(user_id, int) or user_id <= 0:
        return ""
    return f"u{user_id}"


def directory() -> Path:
    return disk_cache_root() / NAMESPACE


def path_for(scope: str) -> Path:
    """El archivo de esa cuenta. Un nombre de cuenta que no lo parece no tiene archivo."""

    if not _SCOPE.fullmatch(scope or ""):
        raise ValueError("la cuenta no tiene la forma u123")
    return directory() / f"{scope}.json"


def load(scope: str, *, keep: int = RETENCION) -> list[dict[str, Any]]:
    """Las instantáneas guardadas de esa cuenta, de la más vieja a la más nueva.

    Cualquier cosa rara —sin cuenta, un archivo de otra cuenta, otro formato, basura— se lee
    como «no hay historial»: es una comparación, no una apuesta.
    """

    if not _SCOPE.fullmatch(scope or ""):
        return []
    try:
        path = path_for(scope)
        with path.open("rb") as handle:
            raw = handle.read(MAX_BYTES + 1)
        if len(raw) > MAX_BYTES:
            return []
        payload = json.loads(raw)
    except (OSError, ValueError, TypeError, UnicodeError):
        return []
    if not isinstance(payload, dict) or payload.get("v") != FORMAT:
        return []
    if payload.get("cuenta") != scope:  # las respuestas de otra persona no se leen
        return []
    snapped = [item for item in payload.get("instantaneas") or [] if usable(item)]
    return snapped[-keep:] if keep > 0 else []


def save(scope: str, snapshot: dict[str, Any], *, keep: int = RETENCION) -> int:
    """Guarda ``snapshot`` como la más nueva de esa cuenta y dice cuántas quedan.

    ``0`` significa que no se escribió nada (sin cuenta, formato raro o el disco dijo que no), y
    es lo que la herramienta lee para no decir «guardado» sobre un archivo que no existe. Una
    pasada que no cambió nada sustituye la instantánea anterior en vez de amontonar copias.
    """

    if not _SCOPE.fullmatch(scope or "") or not usable(snapshot):
        return 0
    kept = load(scope, keep=keep)
    if kept and kept[-1].get("registros") == snapshot.get("registros"):
        kept[-1] = snapshot
    else:
        kept.append(snapshot)
    kept = kept[-keep:] if keep > 0 else []
    data = json.dumps(
        {"v": FORMAT, "cuenta": scope, "instantaneas": kept},
        ensure_ascii=False,
        separators=(",", ":"),
    ).encode("utf-8")
    if len(data) > MAX_BYTES:
        return 0
    temporary: str | None = None
    try:
        path = path_for(scope)
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(path.parent, 0o700)
        with tempfile.NamedTemporaryFile(
            "wb", dir=path.parent, prefix=f".{scope}-", delete=False
        ) as handle:
            temporary = handle.name
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(temporary, 0o600)
        os.replace(temporary, path)
    except OSError:
        if temporary is not None:
            with contextlib.suppress(OSError):
                os.unlink(temporary)
        return 0
    return len(kept)


def clear(scope: str) -> bool:
    """Borra el historial de esa cuenta (y solo el de esa)."""

    if not _SCOPE.fullmatch(scope or ""):
        return False
    with contextlib.suppress(OSError):
        path_for(scope).unlink()
    return True


__all__ = ["FORMAT", "NAMESPACE", "clear", "directory", "load", "path_for", "save", "scope_for"]
