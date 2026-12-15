# Paquete remoto de ejemplo (Claude)

Ejemplo **sintético** del conector remoto que Claude pediría para usar el Campus desde el
iPhone o el iPad. No hay URL publicada, ni cuenta, ni datos reales: las respuestas llevan
`synthetic: true` y las URL usan `example.invalid`, el dominio reservado para documentación.

| Fichero | Qué es |
|---|---|
| `connector.json` | Manifiesto del conector remoto: URL, OAuth, herramientas, límites y coste |
| `desktop-mcpb.example.json` | Manifiesto MCPB de escritorio, secundario y no empaquetado |

El servidor que responde a este manifiesto es
[`mcp/src/mcp_usc/claude_connector.py`](../../mcp/src/mcp_usc/claude_connector.py); la guía
completa, con las fuentes oficiales y lo que no se ha probado, es
[`REMOTO-CLAUDE.md`](../../REMOTO-CLAUDE.md).

```bash
uv venv && uv pip install -e ./core -e ./mcp
.venv/bin/python -m mcp_usc.claude_connector --port 8765
```

Sin despliegue, sin cuentas y sin sesiones del Campus: eso es una decisión, no un efecto
secundario de instalar el paquete.
