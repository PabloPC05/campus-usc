# Paquete de ejemplo y herramientas del MCP remoto

Este directorio contiene el paquete que se distribuiría y las herramientas que lo comprueban,
todo **sin red y sin cuentas reales**. El servidor es uno solo: el gateway
[`src/campus_usc_remote`](src/campus_usc_remote), descrito en
[`manifiestos/connector.json`](manifiestos/connector.json).

No es la USC, no es Moodle y no se conecta a nada. No hay servidor desplegado: la URL del
paquete es `https://gateway.example.invalid/mcp`, un dominio reservado que no resuelve.

## Qué hay aquí

| Ruta | Qué es |
|---|---|
| `manifiestos/connector.json` | **El contrato**: recurso, emisor, endpoints, catálogo y scopes |
| `manifiestos/mcp.json` | Ejemplo mínimo de `mcpServers` con `oauth` sobre el mismo `/mcp` |
| `paquete-demo/` | Paquete Agent Plugins 1.0 (`plugin.json` + `mcp.json`) apuntando al gateway |
| `claude/` | Vista del **canal** Claude sobre el contrato, y el MCPB de escritorio |
| `validar_paquete.py` | Validador sin dependencias: paquete **y** canal, contra el contrato |
| `empaquetar_paquete.py` | Genera un ZIP reproducible, solo si la validación pasa |
| `e2e/` | E2E con el cliente **oficial** del SDK: el gateway se levanta desde el manifiesto |
| `CONECTORES.md` | Cómo encajan los canales, y qué rompería el gateway único |
| `README.md` | El gateway: módulos, orden de una escritura, lo que se rechaza |
| `GUIA-MOVIL.md` | Alta personalizada frente a publicación, y guion de prueba en iPad |
| `INTEGRACION.md` | Qué vino de qué PR, qué se descartó y por qué |

## Cómo se usa

```bash
python remote/validar_paquete.py remote/paquete-demo
python remote/validar_paquete.py remote/claude
python remote/empaquetar_paquete.py remote/paquete-demo --salida /tmp/campus-demo.zip
.venv/bin/python -m pytest remote/e2e -q
```

El validador devuelve 1 si hay errores y 0 si solo hay avisos. `--json` da el informe para
máquinas, `--contrato` permite validar contra otro descriptor y `--permitir-dominio-real` sirve
para revisar un paquete ya autorizado, nunca para saltarse la revisión.

El ZIP se genera con fechas y permisos fijos: dos ejecuciones dan los mismos bytes. Ese ZIP es
para probar el circuito en local; **no es un envío al directorio**.

## Qué comprueba el validador

- **Estructura**: `plugin.json`, `mcp.json`, sin `.app.json`, sin hooks y sin enlaces
  simbólicos.
- **Manifiesto**: esquema, nombre, versión, descripción, interfaz, capacidades sin palabras de
  escritura, prompts, color, países y notas de versión.
- **MCP contra el contrato**: un solo servidor, transporte y URL HTTPS, **la URL del gateway**
  (no otra), `auth.type: "oauth"` —`"none"` sobre un recurso protegido es un error con código
  `mcp.auth_none`—, los cuatro endpoints idénticos a los del contrato, PKCE `S256` y scopes que
  el gateway conceda.
- **Herramientas**: las que disparan los casos de revisión existen en el catálogo del contrato;
  ninguna se llama `aprobar`, `deny`, `grant`, `login` ni `pegar_sesion`; y ningún parámetro se
  llama `aprobado`, `approved`, `consentimiento` o parecido, porque aprobar no es un argumento.
- **Datos**: el paquete **no** lleva fixtures propias (`datos.duplicado`). Los datos sintéticos
  son los de `campus_usc_core`/`fixtures.py` y los sirve el gateway.
- **Dominios**: solo dominios de ejemplo; `usc.es` y `usc.gal` fallan siempre, con su subdominio
  o sin él.
- **Secretos y rutas**: cookies, tokens, claves privadas y rutas absolutas, con códigos
  estables.
- **Tamaño**: límites por fichero y por paquete.
- **Canal** (`validar_conector`): no repite `tools`, `not_tools`, `costs` ni presupuesto; su
  `mcp_url` y sus endpoints son los del contrato; `public_url` es `null`; sus
  `requested_scopes` son un subconjunto de los del gateway.

## Diseño y límites

- **Un servidor, no dos.** El `servidor_demo.py` de #23 y el `claude_connector.py` de #26 se
  retiraron: eran dos servidores más y una segunda superficie de identidad.
- **Sin motor nuevo**: el proveedor es en proceso y sintético. El gateway no habla con Moodle y
  no hay cliente HTTP del Campus en ningún sitio.
- **Sin red**: el validador y el empaquetador usan solo la biblioteca estándar; las pruebas
  usan el paquete `mcp` que el repositorio ya fija.
- **Sin datos reales**: todo es ficticio y toda URL es de `example.invalid`.
- **Sin despliegue**: cualquier intento de publicar requiere autorización y revisión, y no
  forma parte de este encargo.

## Bloqueadores y lo que no se ha probado

- **R1 sigue bloqueada**: no hay mecanismo autorizado de acceso al Campus, así que el gateway no
  puede leer ni escribir datos reales. Este paquete no lo resuelve ni lo pretende.
- No se ha probado el alta en ChatGPT (web o iOS) ni en Claude, ni el envío del ZIP al portal
  de OpenAI. `GUIA-MOVIL.md` lo declara en cada paso.
- El informe de la máquina de desarrollo del proveedor no está disponible en este entorno. Lo
  que se usa en su lugar, y es reproducible, está en `e2e/` y en `GUIA-MOVIL.md` §0-bis.
- Un solo nodo: el estado es memoria o SQLite, sin coordinación entre máquinas.

## Fuentes consultadas (15-12-2026)

- [Add custom MCP server](https://developers.openai.com/api/docs/guides/custom-mcp-server)
- [Connecting custom MCP servers in ChatGPT](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)
- [Package your plugin](https://developers.openai.com/plugins/build/plugins)
- [Upload and submit your plugin](https://developers.openai.com/plugins/deploy/submission)
- [MCP server review requirements](https://developers.openai.com/plugins/deploy/app-review)
- [Custom connectors using remote MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)
- [Use connectors to extend Claude's capabilities](https://support.claude.com/en/articles/11176164-use-connectors-to-extend-claude-s-capabilities)
