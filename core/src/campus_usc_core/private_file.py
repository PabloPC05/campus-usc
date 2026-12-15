"""Un fichero privado: carpeta 0700, fichero 0600 y escrito de una vez.

Los datos personales que este programa guarda fuera de su caché —el perfil académico de
``campus.json``, las preferencias del CLI— no son secretos, pero son de una persona: nadie más
debería poder leerlos, y un corte a mitad de escritura no puede dejar un fichero a medias que la
siguiente lectura tome por bueno.

Es la misma regla que ya usaban la caché por cuenta y el almacén de credenciales; vive aquí para
que la CLI y el servidor MCP no tengan cada uno su copia. En Windows no hay bits de permiso POSIX
(``os.chmod`` solo mueve el de solo lectura), así que allí se hace lo que se puede y el resto lo
decide la ACL de NTFS: la escritura atómica sigue siendo la misma.
"""

from __future__ import annotations

import contextlib
import os
import tempfile
from pathlib import Path


def write_private(path: Path, text: str) -> None:
    """Escribe ``text`` en ``path`` de una vez y legible solo por su dueño.

    El fichero temporal se crea en la misma carpeta (un ``os.replace`` entre sistemas de ficheros
    distintos no es atómico), se le pone 0600 **antes** de escribir nada y solo entonces ocupa su
    sitio. Si algo falla, el fichero anterior sigue como estaba y no queda basura.
    """

    path.parent.mkdir(parents=True, exist_ok=True)
    with contextlib.suppress(OSError):
        path.parent.chmod(0o700)
    handle, temporary = tempfile.mkstemp(dir=path.parent, prefix=f".{path.stem}-", suffix=".tmp")
    try:
        if hasattr(os, "fchmod"):
            os.fchmod(handle, 0o600)  # only you can read it, from the first byte
        with os.fdopen(handle, "w", encoding="utf-8") as stream:
            stream.write(text)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    except BaseException:
        with contextlib.suppress(OSError):
            os.unlink(temporary)
        raise


__all__ = ["write_private"]
