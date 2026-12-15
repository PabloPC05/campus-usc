# Campus USC para ChatGPT Desktop

Paquete **local**: no hay servidor remoto, ni túnel, ni clave de API. El servidor MCP que
declara `mcp.json` arranca en tu ordenador, con el Python que ya tienes, y reenvía las
herramientas del motor del proyecto (`mcp-usc`) que hayas instalado.

| fichero | qué es |
|---|---|
| `plugin.json` | manifiesto portable (Agent Plugins 1.0.0) |
| `mcp.json` | servidor `stdio`: `python3 ${PLUGIN_ROOT}/runtime/arranque.py` |
| `mcp.windows.json` | la misma entrada con `py -3`, si en Windows no hay `python3` |
| `runtime/` | el runtime, solo biblioteca estándar |
| `skills/` | `campus` y `configuracion` |
| `assets/INSTALACION.md` | los pasos de instalación, con los nombres de los botones |

Los pasos completos están en `assets/INSTALACION.md`. Resumen: copia esta carpeta a
`~/.codex/plugins/`, copia `assets/marketplace-personal.json` como
`~/.agents/plugins/marketplace.json`, reinicia ChatGPT Desktop, y en la pestaña **Plugins**
instala **Campus USC** con el botón **+**.

Un solo paquete sirve en macOS arm64 y x64, Windows x64 y ARM64, y Linux x86_64 y ARM64
(`plataformas.json` es la tabla): no lleva ningún intérprete dentro, usa el Python 3.11+ que ya
tenga la máquina. En Linux la app de escritorio está en preview.

Qué no es: no está publicado en el directorio de plugins, no se instala con doble clic y no
funciona en la web de ChatGPT. El acceso al Campus es el flujo oficial del proyecto
(`campus login`), en tu navegador: este paquete nunca pide tu contraseña ni lee tus cookies.
