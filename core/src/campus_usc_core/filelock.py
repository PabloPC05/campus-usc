"""Un cerrojo exclusivo entre procesos, portable: un archivo que solo uno consigue crear.

Lo comparten el almacén de la caché de la CLI (``campus_usc.store``), el historial de cambios y
las credenciales, porque los tres hacen leer-modificar-escribir sobre un archivo. Con dos
instancias vivas —Claude Desktop y ChatGPT Desktop hablando con el mismo servidor local, o
``campus`` en otra ventana— dos lecturas simultáneas hacen que la segunda escritura pise la
primera: eso es una actualización perdida, el archivo sigue siendo válido y miente.

No se usa ``fcntl`` ni ``msvcrt``: el primero no existe fuera de POSIX y el segundo solo en
Windows, así que ninguno de los dos sirve aquí. El cerrojo es el archivo mismo: quien lo crea con
``O_EXCL`` lo tiene, y el sistema de archivos decide el ganador. Dentro va quién es y cuándo lo
tomó, para que el cerrojo de un proceso que murió se pueda reconocer y tomar en vez de bloquear
el programa para siempre.

Tres reglas que importan:

* **nunca se roba un cerrojo joven.** Uno creado hace menos de ``stale_seconds`` es de alguien
  que está trabajando, aunque su ``pid`` ya no exista (otro contenedor, otra máquina, un ``pid``
  reciclado). Solo pasado ese tiempo —o, si el archivo no se puede leer, cuando su fecha de
  modificación es igual de vieja— se aparta con ``os.rename``, que es atómico: solo un proceso
  puede llevárselo, el resto vuelve a intentar crear el suyo.
* **se suelta solo si sigue siendo nuestro.** Quien tomó por encima un cerrojo abandonado es
  ahora el dueño, y borrarlo sería dejar dos dueños a la vez.
* **falla cerrado y no lanza.** Si no se consigue en ``timeout_seconds``, ``exclusive`` da
  ``False``. No sale ninguna ``OSError`` del ``with``: un disco raro o una carpeta sin permiso no
  pueden tumbar la orden que pedía el cerrojo.
"""

from __future__ import annotations

import contextlib
import json
import os
import socket
import time
import uuid
from collections.abc import Iterator
from pathlib import Path
from typing import Any

POLL_SECONDS = 0.01  # espera entre intentos: el cerrojo se tiene milisegundos, no segundos


class _Unavailable(Exception):
    """El sistema de archivos no deja ni intentarlo (sin permiso, sin espacio, ruta rota)."""


def new_token() -> str:
    """Un nombre nuevo para este intento: ``pid`` y un aleatorio, que no se repiten."""

    return f"{os.getpid()}-{uuid.uuid4().hex}"


def holder(path: Path) -> dict[str, Any] | None:
    """Quién tiene el cerrojo, o ``None`` si no se puede leer (a medias, ajeno, inexistente)."""

    try:
        record = json.loads(Path(path).read_bytes())
    except (OSError, ValueError):
        return None
    return record if isinstance(record, dict) else None


@contextlib.contextmanager
def exclusive(
    path: Path, *, stale_seconds: float = 30.0, timeout_seconds: float = 5.0
) -> Iterator[bool]:
    """Toma ``path`` como cerrojo exclusivo; dice si lo consiguió y lo suelta al salir.

    ``False`` no significa «sigue adelante»: significa que otro proceso lo tiene y que quien
    llama decida qué hacer con eso (aquí, no escribir). El cuerpo del ``with`` se ejecuta igual,
    para que la decisión esté en un solo sitio y no en un ``if`` que alguien pueda olvidar.
    """

    target = Path(path)
    token = new_token()
    acquired = _acquire(target, token, stale_seconds=stale_seconds, timeout_seconds=timeout_seconds)
    try:
        yield acquired
    finally:
        if acquired:
            _release(target, token)


def _acquire(target: Path, token: str, *, stale_seconds: float, timeout_seconds: float) -> bool:
    """Crea el cerrojo, apartando el de un proceso muerto; False si no se consigue a tiempo."""

    deadline = time.monotonic() + max(0.0, timeout_seconds)
    try:
        target.parent.mkdir(parents=True, exist_ok=True)
    except OSError:
        return False
    while True:
        try:
            if _create(target, token):
                return True
            if _take_over_if_abandoned(target, token, stale_seconds=stale_seconds):
                continue  # ya está apartado: el siguiente `_create` decide el ganador
        except _Unavailable:
            return False
        if time.monotonic() >= deadline:
            return False
        time.sleep(POLL_SECONDS)


def _create(target: Path, token: str) -> bool:
    """Crea el cerrojo; ``False`` si ya existe. ``O_EXCL`` decide el ganador, no una suposición."""

    try:
        descriptor = os.open(target, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError:
        return False
    except OSError as exc:
        raise _Unavailable(str(exc)) from exc
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            handle.write(_document(target, token))
    except OSError as exc:
        with contextlib.suppress(OSError):
            target.unlink()
        raise _Unavailable(str(exc)) from exc
    return True


def _document(target: Path, token: str) -> str:
    return json.dumps(
        {
            "lock": target.name,
            "token": token,
            "pid": os.getpid(),
            "host": socket.gethostname(),
            "created_at": time.time(),
        },
        ensure_ascii=False,
        separators=(",", ":"),
    )


def _take_over_if_abandoned(target: Path, token: str, *, stale_seconds: float) -> bool:
    """Aparta el cerrojo de un proceso muerto; ``True`` si este proceso se lo llevó.

    Para saber la edad se prefiere lo que el propio cerrojo dice (``created_at``); un archivo que
    no se puede leer —a medias, o de otro programa— se juzga por su fecha de modificación. Si no
    hay forma de saber la edad, no se toca: un cerrojo que no se puede leer no es una invitación.
    """

    abandoned = holder(target)
    age = _age(target, abandoned)
    if age is None or age < stale_seconds:
        return False
    if holder(target) != abandoned:  # cambió entre la lectura y ahora: no es el que juzgamos
        return False
    # El nombre lleva el prefijo de los temporales del motor para que el barrido de la caché
    # pueda recoger lo que deje un corte de luz entre el `rename` y el borrado.
    spare = target.with_name(f".stale-{target.name}-{token}")
    try:
        os.rename(target, spare)  # atómico: solo un proceso puede apartarlo
    except OSError:
        return False
    with contextlib.suppress(OSError):
        spare.unlink()
    return True


def _age(target: Path, record: dict[str, Any] | None) -> float | None:
    """Segundos que lleva tomado el cerrojo, o ``None`` si no hay forma de saberlo."""

    if record is not None:
        created_at = record.get("created_at")
        if isinstance(created_at, (int, float)) and not isinstance(created_at, bool):
            return max(0.0, time.time() - float(created_at))
    try:
        return max(0.0, time.time() - target.stat().st_mtime)
    except OSError:
        return None


def _release(target: Path, token: str) -> None:
    """Suelta el cerrojo solo si el token sigue siendo el nuestro: otro pudo tomarlo."""

    current = holder(target)
    if current is None or current.get("token") != token:
        return  # ajeno o ilegible: no es nuestro para borrarlo
    with contextlib.suppress(OSError):
        target.unlink()


__all__ = ["POLL_SECONDS", "exclusive", "holder", "new_token"]
