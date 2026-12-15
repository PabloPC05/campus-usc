# Paquete de ejemplo para un MCP remoto ficticio

Este directorio contiene el ejemplo que el repositorio usa para ensayar, **sin red y sin
cuentas reales**, el circuito de un MCP remoto: un paquete con manifiestos, unas fixtures
inventadas, un servidor de solo lectura, un validador y pruebas.

No es la USC, no es Moodle y no se conecta a nada. No hay servidor desplegado: la URL del
paquete es de `example.com`.

## Qué hay aquí

| Ruta | Qué es |
|---|---|
| `paquete-demo/plugin.json` | Manifiesto Agent Plugins 1.0 con la interfaz y el material de revisión |
| `paquete-demo/mcp.json` | Un servidor MCP remoto ficticio, con autenticación `none` |
| `paquete-demo/datos/` | Fixtures inventadas: catálogo, calendario, expediente y superficie de herramientas |
| `paquete-demo/servidor_demo.py` | Servidor MCP local de solo lectura sobre las fixtures |
| `validar_paquete.py` | Validador sin dependencias: estructura, manifiestos, dominios, secretos, datos y tamaño |
| `empaquetar_paquete.py` | Genera un ZIP reproducible, solo si la validación pasa |
| `GUIA-MOVIL.md` | Guía honesta para iPhone/iPad, condiciones de revisión y alternativas |
| `tests/` | Pruebas del validador, del empaquetado y del servidor |

## Cómo se usa

```bash
python remote/validar_paquete.py remote/paquete-demo
python remote/empaquetar_paquete.py remote/paquete-demo --salida /tmp/campus-demo.zip
python -m pytest remote/tests
```

El validador devuelve 1 si hay errores y 0 si solo hay avisos. `--json` da el informe para
máquinas y `--permitir-dominio-real` sirve para revisar un paquete ya autorizado, nunca para
saltarse la revisión.

El ZIP se genera con fechas y permisos fijos: dos ejecuciones dan los mismos bytes. Ese ZIP
es para probar el circuito en local; **no es un envío al directorio**. Para un envío real
habría que dejar fuera las fixtures y el servidor de ejemplo, y completar la identidad, el
dominio y la cuenta de prueba.

## Qué comprueba el validador

- Estructura: `plugin.json`, `mcp.json`, sin `.app.json`, sin hooks y sin enlaces simbólicos.
- Manifiesto: esquema, nombre, versión, descripción, interfaz, capacidades de solo lectura,
  prompts, color, países y notas de versión.
- MCP: un solo servidor, transporte y URL HTTPS, autenticación `none` u `oauth`, sin secretos
  de cliente en el paquete.
- Dominios: solo dominios de ejemplo mientras no haya despliegue; `usc.es` y cualquier
  subdominio fallan siempre.
- Herramientas: todas `readOnlyHint: true`, sin parámetros de sesión, cookie o contraseña, y
  con la descripción orientada a uso («Usa esta herramienta cuando…»).
- Datos: marcador `ficticio`, identificadores con prefijo `demo-`, correos de ejemplo.
- Secretos y rutas: cookies, tokens, claves privadas y rutas absolutas, con códigos estables.
- Tamaño: límites por fichero y por paquete.

## Diseño y límites

- **Sin motor nuevo**: el servidor de ejemplo no habla con Moodle ni reimplementa el motor
  del repositorio; solo lee tres JSON inventados. La superficie remota real y su contrato
  viven en `MCP_REMOTO.md` y `remote_prototype.py` del PR #16, que no se duplican aquí.
- **Sin red**: el validador y el empaquetador usan solo la biblioteca estándar; las pruebas
  del servidor usan el paquete `mcp` ya fijado por el repositorio.
- **Sin datos reales**: todo identificador empieza por `demo-` y toda URL es de
  `example.com`.
- **Sin despliegue**: `mcp.example.com` no existe. Cualquier intento de publicar requiere
  autorización y revisión, y no forma parte de este encargo.

## Bloqueadores y lo que no se ha probado

- El acceso remoto a datos privados del Campus sigue bloqueado sin colaboración institucional
  y sin custodia de sesiones; este paquete no lo resuelve ni lo pretende.
- No se ha probado el alta en ChatGPT (web o iOS) ni en Claude, ni el envío del ZIP al
  portal de OpenAI. La guía lo declara en cada paso.
- El informe de la máquina de desarrollo (`mcp:0a12da03-e2f7-47d7-9821-971ceb99dce9`) no era
  accesible desde este entorno; el contraste se ha hecho con la documentación oficial
  enlazada en `GUIA-MOVIL.md` y con el diseño del PR #16.

## Fuentes consultadas (15-12-2026)

- [Add custom MCP server](https://developers.openai.com/api/docs/guides/custom-mcp-server)
- [Connecting custom MCP servers in ChatGPT](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)
- [Package your plugin](https://developers.openai.com/plugins/build/plugins)
- [Upload and submit your plugin](https://developers.openai.com/plugins/deploy/submission)
- [MCP server review requirements](https://developers.openai.com/plugins/deploy/app-review)
- [Custom connectors using remote MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)
- [Use connectors to extend Claude's capabilities](https://support.claude.com/en/articles/11176164-use-connectors-to-extend-claude-s-capabilities)
