# Paquete remoto de ejemplo (Claude)

Ejemplo **sintético** del conector remoto que Claude pediría para usar el Campus desde el
iPhone o el iPad. No hay URL publicada, ni cuenta, ni datos reales: las respuestas llevan
`synthetic: true` y las URL usan `gateway.example.invalid`, el dominio reservado para
documentación.

| Fichero | Qué es |
|---|---|
| `connector.json` | Vista del **canal** Claude sobre el contrato único: callback, rangos de salida y enlaces. No repite catálogo, scopes ni precios |
| `desktop-mcpb.example.json` | Manifiesto MCPB de escritorio, canal secundario y no empaquetado |

El servidor que responde a este manifiesto es **el gateway único** de este repositorio,
[`remote/src/campus_usc_remote`](../src/campus_usc_remote): Streamable HTTP con OAuth propio,
identidad por `(proveedor, principal)` y datos ficticios. El contrato del recurso, con el
catálogo de siete herramientas y los dos scopes, está en
[`../manifiestos/connector.json`](../manifiestos/connector.json), y la prueba
[`../e2e/test_paquetes.py`](../e2e/test_paquetes.py) comprueba que este canal y el contrato no
se separan.

El antiguo `mcp/src/mcp_usc/claude_connector.py` de #26 **no** se incorpora: era el modo
`engine`, que servía las herramientas reales del motor a cualquier `Bearer` con la sesión del
anfitrión. El gateway lo rechaza al arrancar (`config.reject_engine_environment`) y tiene una
prueba estática de que no importa el motor.

El gateway **no trae servidor**: `python -m campus_usc_remote` es una autocomprobación que
valida la configuración, imprime lo que expondría y termina. No hay `--serve` a propósito, y
por eso el canal Claude no puede apuntarse a nada de aquí sin un host.

```bash
export REMOTE_ISSUER_URL=http://127.0.0.1:9080
export REMOTE_RESOURCE_URL=http://127.0.0.1:9080/mcp
export REMOTE_ALLOW_SIMULATED_IDENTITIES=true
.venv/bin/python -m campus_usc_remote --check   # comprueba; no sirve nada
```

Para servirlo en local, si alguien decide hacerlo, hace falta `uvicorn` con la fábrica de la
aplicación (extra `serve`), y eso ya es una decisión de despliegue que este repositorio no
toma: es la costura que un host real tendría que revisar antes, no un botón que falte.

Sin despliegue, sin cuentas y sin sesiones del Campus: eso es una decisión, no un efecto
secundario de instalar el paquete. La guía completa, con las fuentes oficiales y lo que no se
ha probado, es [`../../REMOTO-CLAUDE.md`](../../REMOTO-CLAUDE.md).
