"""Versión del motor falso, y una marca de importación para cazar sondeos.

Si `FALSO_REGISTRO` está puesta, importar este paquete deja un evento `importacion` con el
`sys.argv` del proceso. Así una prueba puede distinguir el proceso del motor (`-m mcp_usc serve`)
del sondeo del arranque (un `-c "import …"`, que trae `-c` en `sys.argv`), que es justo lo que ya
no debe ocurrir al empezar una sesión. Se registra `sys.argv` completo a propósito: con `-c`,
`sys.argv[1:]` viene vacío y no distinguiría nada.
"""

import json
import os
import sys

__version__ = "0.11.0+fixture"

_registro = os.environ.get("FALSO_REGISTRO")
if _registro:
    try:
        with open(_registro, "a", encoding="utf-8") as _fichero:
            _fichero.write(
                json.dumps(
                    {"evento": "importacion", "argv": sys.argv, "exe": sys.executable},
                    ensure_ascii=False,
                )
                + "\n"
            )
    except OSError:
        pass
