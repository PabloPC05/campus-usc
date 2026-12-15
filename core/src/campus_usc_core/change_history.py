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
* **una lectura, un cambio y una escritura bajo un cerrojo por cuenta**: dos instancias del
  servidor MCP (Claude Desktop y ChatGPT Desktop hablando con el mismo servidor local) guardan
  aquí a la vez, y leer el historial y escribirlo en dos pasos hace que la segunda escritura
  borre la instantánea que la primera acababa de guardar. El cerrojo es
  ``.<cuenta>.lock``, en esta misma carpeta, y deja de contar como abandonado a los 30 s
  (:mod:`campus_usc_core.filelock`); si no se consigue, no se escribe nada y ``save`` dice ``0``.
  ``load`` sigue leyendo sin cerrojo a propósito: ``os.replace`` ya hace que una lectura nunca
  vea un archivo a medias.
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

from .campus_changes import RETENCION, remembered, usable
from .disk_cache import disk_cache_root
from .filelock import exclusive as _exclusive

FORMAT = 1
NAMESPACE = "cambios"
MAX_BYTES = 4_000_000
_LOCK_NAME = ".{scope}.lock"
_LOCK_STALE_SECONDS = 30.0  # un escritor muerto se aparta pasado este tiempo, y no antes
_LOCK_TIMEOUT_SECONDS = 5.0  # ...y quien espera deja de esperar aquí (y no escribe)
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


def lock_for(scope: str) -> Path:
    """El cerrojo de esa cuenta: uno por cuenta, en la misma carpeta que su archivo."""

    if not _SCOPE.fullmatch(scope or ""):
        raise ValueError("la cuenta no tiene la forma u123")
    return directory() / _LOCK_NAME.format(scope=scope)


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

    ``0`` significa que no se escribió nada (sin cuenta, formato raro, el cerrojo en manos de
    otro proceso o el disco dijo que no), y es lo que la herramienta lee para no decir «guardado»
    sobre un archivo que no existe.

    La lectura del historial, la decisión y la escritura van bajo el cerrojo de esa cuenta: si se
    leyeran fuera, dos instancias del servidor MCP guardando a la vez dejarían solo la
    instantánea del segundo, que es una actualización perdida. Una pasada que no cambió nada
    sustituye la instantánea anterior en vez de amontonar copias
    (:func:`campus_changes.remembered`, la misma regla que usa el almacén de la CLI).
    """

    if not _SCOPE.fullmatch(scope or "") or not usable(snapshot):
        return 0
    path = path_for(scope)
    try:  # la carpeta se crea aquí, con 0700, antes del cerrojo: el cerrojo no decide permisos
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with contextlib.suppress(OSError):
            os.chmod(path.parent, 0o700)
    except OSError:
        return 0
    with _exclusive(
        lock_for(scope),
        stale_seconds=_LOCK_STALE_SECONDS,
        timeout_seconds=_LOCK_TIMEOUT_SECONDS,
    ) as acquired:
        if not acquired:
            return 0  # otro proceso está guardando: fallar cerrado es no escribir
        kept = remembered(load(scope, keep=keep), snapshot, keep=keep)
        data = json.dumps(
            {"v": FORMAT, "cuenta": scope, "instantaneas": kept},
            ensure_ascii=False,
            separators=(",", ":"),
        ).encode("utf-8")
        if len(data) > MAX_BYTES:
            return 0
        temporary: str | None = None
        try:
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


__all__ = [
    "FORMAT",
    "NAMESPACE",
    "clear",
    "directory",
    "load",
    "lock_for",
    "path_for",
    "save",
    "scope_for",
]
