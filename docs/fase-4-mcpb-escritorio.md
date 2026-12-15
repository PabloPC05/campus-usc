# Fase 4, parte A: extensión MCPB para Claude Desktop

**Estado:** investigado y documentado. **Secundario desde el 2026-12-15** por decisión de
producto: la mayoría de los usuarios no técnicos a los que apunta el proyecto usan iPhone o
iPad, no un escritorio. No se ha publicado, firmado ni instalado nada; el prototipo de
empaquetado no se llegó a escribir.

Sirve como registro de lo aprendido y como plan si esta vía se retoma.

## Qué se quería comprobar

1. Instalación y desinstalación gráficas en Windows y macOS, sin terminal.
2. Un runtime incluido o gestionado que no obligue al alumno a instalar Python.
3. Onboarding y login en la web del Campus, sin pedir la contraseña dentro de la extensión.
4. Que ni la cookie de sesión ni ningún secreto acabaran en el manifest, en la configuración
   de texto o en un `user_config`.
5. Saber si el formato puede abrir un navegador o instalar un runtime **sin consentimiento**.

## Qué es un `.mcpb`, con fuentes

Un `.mcpb` es un ZIP con un `manifest.json` y los archivos del servidor MCP local. Lo carga
Claude para macOS y Windows; el código que hace esa carga es público.

- Versión de manifest vigente: `0.4` (`0.3` es la que genera la CLI por defecto).
  Fuente: `MANIFEST.md` y `src/shared/constants.ts` de `modelcontextprotocol/mcpb`.
- Tipos de servidor: `node`, `python`, `binary` y `uv`. El tipo `uv` (manifest `0.4`) declara
  las dependencias en `pyproject.toml` y las instala el anfitrión.
- Sustituciones en `mcp_config`: `${__dirname}`, `${HOME}`, `${DOCUMENTS}`, `${user_config.…}`.
- `user_config` genera la pantalla de ajustes de la extensión; `"sensitive": true` guarda el
  valor cifrado en el llavero del sistema.
- Permisos declarativos: **no existen**. El manifest no describe acceso a archivos ni a red.
- Firma: `mcpb sign|verify|unsign`, PKCS#7 adjunto al ZIP, certificado X.509 con *Code Signing
  EKU*. Fuente: `CLI.md`.
- No hay campo de actualización ni límite de tamaño documentado.

## Capacidades: lo comprobado y lo que no

| Pregunta | Resultado | Evidencia |
| --- | --- | --- |
| ¿Instalación gráfica? | Sí: doble clic, arrastrar sobre la ventana, o Ajustes → Extensions → Advanced → Install Extension | docs de Anthropic sobre MCPB |
| ¿Hace falta Developer Mode? | No para un `.mcpb` empaquetado; la clave `isDesktopExtensionEnabled` es la que manda | docs de configuración de Claude Desktop |
| ¿Firma obligatoria? | No: `isDesktopExtensionSignatureRequired` viene en `false` | docs de configuración de Claude Desktop |
| ¿Firma útil hoy? | No: `p7.verify()` de node-forge no verifica y `mcpb sign` 2.1.2 genera archivos que la app rechaza | issues del repo MCPB, no verificado en la app |
| ¿Abre un navegador? | No desde el bundle. Solo un MCP App puede pedir `ui/open-link`, y el usuario confirma en un modal | docs de MCP Apps, external links |
| ¿Ventana propia? | No documentado; las vistas se dibujan dentro de Claude | docs de display modes |
| ¿Sandbox del proceso? | No: corre como proceso hijo con los permisos del usuario y puede lanzar subprocesos | docs de conectores locales |
| ¿Instala runtime sin consentimiento? | Con `server.type: "uv"`, Claude Desktop descarga uv, Python y dependencias por su cuenta; no hay aviso de consentimiento documentado | README de `hello-world-uv`; ausencia de mención en la doc |
| ¿Funciona sin red? | La primera instalación de un bundle `uv` necesita red; el arranque posterior no está documentado | inferencia marcada |
| ¿Autoactualización? | No para `.mcpb` instalados a mano; hay que reinstalar el archivo | FAQ del centro de ayuda de Claude |
| ¿`server.type: "binary"`? | Riesgo: la extracción deja los archivos en `0600` y los binarios fallan con `EACCES` | issue del repo MCPB, no verificado |

## Consecuencias para el proyecto

- La petición sin terminal se cumple **en la instalación**, no en el runtime: el runtime lo
  gestiona el anfitrión, con descarga automática y sin consentimiento documentado. Eso choca
  con el principio de no instalar nada a espaldas del alumno, así que el bloqueador es real y
  no se puede resolver desde el manifest.
- Como el proceso no está en sandbox y hereda los permisos del usuario, la extensión podría
  abrir el navegador con `open`/`start`. **No se hace**: no es una capacidad del formato y
  depende de automatización del sistema operativo, justo lo que la hoja de ruta pide evitar.
- El login tenía que venir del puente local de la Fase 2 (loopback, cookie en el llavero,
  estado sin secretos hacia la extensión). Se documentó el contrato en esta fase; no se
  implementó porque dependía de la Fase 2 y ahora la vía es secundaria.
- Si se retoma, primero hacen falta los artefactos verificados de la Fase 1 (#12, #13): hoy
  no existe wheel publicado que el bundle pueda declarar sin apuntar a `main`.
- Distribución: sin notarización de binarios en macOS ni Authenticode en Windows, un bundle
  con binarios nativos genera avisos. No es un requisito del formato, es de la plataforma.
- El directorio de extensiones dejó de aceptar MCPB nuevos; la vía de distribución pasó a
  plugins. Un `.mcpb` propio se entrega como archivo y se instala a mano.

## Nota aparte, válida para cualquier servidor MCP del proyecto

La revisión `2026-07-28` del protocolo MCP **elimina `initialize`** y el handshake, añade
`server/discover` (obligatorio) y traslada la versión y las capacidades a `_meta` en cada
petición. `server/discover`, `tools/list` y `tools/call` siguen siendo JSON-RPC delimitado por
líneas sobre stdio. Cualquier servidor del proyecto debe atender las dos formas mientras los
clientes maduran. Fuente: `changelog.mdx` de `modelcontextprotocol/modelcontextprotocol`.

## Qué queda como plan, no como código

Diseño del prototipo que se habría construido, por si se retoma:

- `manifest.json` con `manifest_version: "0.4"`, `server.type: "uv"`, `mcp_config.command: "uv"`,
  `PYTHONPATH` apuntando a `${__dirname}/src` y cuatro herramientas de onboarding y sesión
  (`onboarding_status`, `runtime_status`, `login_start`, `login_status`).
- Un host sintético en las pruebas: descomprimir el `.mcpb`, sustituir variables, arrancar el
  comando con un `PATH` lleno de dobles (`open`, `pip`, `uv`, `curl`) que apuntan a un registro,
  y hablar MCP por stdio. Así se demuestra, sin Claude Desktop, que el bundle no abre navegador
  ni instala nada; y se documenta como simulación, no como prueba en la app real.
