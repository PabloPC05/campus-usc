# Paquete `.mcpb` para Claude Desktop

Un `.mcpb` es un ZIP con un `manifest.json` en la raíz y el servidor MCP dentro. Claude Desktop
lo instala desde su interfaz, sin terminal y sin que la persona instale Python.

Este directorio solo se ocupa **del cliente**: el motor lo monta `../motor/`, y aquí se elige
qué ejecuta Claude (`--runtime`), se escribe el manifiesto, se valida contra el esquema real y
se comprime. Esa separación es deliberada: el motor soporta macOS, Windows y Linux; un cliente
concreto soporta lo que su fabricante soporte, y no son la misma lista.

## Lo que está comprobado, y cómo

Medido en este repositorio (macOS arm64, `0.11.0`):

| Cosa | Resultado | Cómo se comprueba |
| --- | --- | --- |
| Esquema MCPB | **Pasa** `mcpb validate` (`@anthropic-ai/mcpb@2.1.2`) | `build.py --mcpb-cli` |
| `manifest_version` | `0.4` | `manifest.py`, `test_contract.py` |
| Protocolo | `2025-06-18`, negociado con el cliente | `verify.py --run` |
| Superficie | 100 herramientas, 4 recursos, 4 prompts | `protocol.py` contra el inventario del motor |
| stdout | Sin una sola línea que no sea JSON-RPC | `protocol.py` (`non_protocol_lines`) |
| En reposo | **0,0 s de CPU en 3 s de silencio** | `verify.py --run --idle 3` |
| Memoria | ~127 MB RSS | `measure.py` |
| Tamaño | 24,2 MiB el `.mcpb`, 71 MiB descomprimido | informe `dist/*.json` |
| Arranque | ~12 s el primero tras descomprimir; ~0,85 s los siguientes | `measure`/`protocol` |
| Navegador dentro | **Ninguno** (ni Playwright ni Chromium) | `verify.py`, `payload._assert_no_browser` |
| Binario sin Python | **Sí**: `--runtime native` pasa validación y `initialize` | CI, trabajo `binario-sin-python` |

El primer arranque lento no es del servidor: es macOS validando cientos de binarios recién
escritos. En caliente son 850 ms. Está medido, no supuesto.

## Lo que **no** está comprobado

Esto es una prueba de contrato, no una prueba en la aplicación. **No** se ha instalado en un
Claude Desktop real: este trabajo no modifica aplicaciones ni configuraciones de nadie, y no
usa ninguna cuenta. Por tanto:

- No está comprobado que Claude Desktop instale y cargue este `.mcpb` concreto.
- **No está comprobado que el extractor del anfitrión restaure los permisos Unix del ZIP.** El
  paquete los lleva (`entry_point` y el intérprete salen con `0755`), y `verify.py` los
  restaura al extraer porque `zipfile.extractall` los ignora; si un anfitrión los perdiera, el
  servidor no arrancaría con `EACCES`. Es el riesgo más importante de un bundle `python`.
- No está comprobado el comportamiento de `server.type: "binary"` en Windows respecto a la
  regla documentada de «añadir `.exe`». Por eso el manifiesto declara `platform_overrides.win32`
  explícito en vez de confiar en esa regla.
- No hay firma. Un `.mcpb` sin firmar es válido y Claude Desktop lo acepta por defecto
  (`isDesktopExtensionSignatureRequired` viene en `false`). No se firma porque no hay
  certificado de verdad y una firma falsa daría una garantía que no existe.
- No hay límite de tamaño documentado en la especificación; 24 MiB no se ha contrastado contra
  ningún límite del anfitrión porque no hay ninguno publicado.

## Soporte por cliente, con la cita

La lista es del **cliente**. El motor soporta los seis destinos igual; lo que cambia es si
Anthropic documenta que Claude Desktop cargue `.mcpb` ahí.

| Destino | Claude Desktop | ¿`.mcpb` documentado? | Nivel |
| --- | --- | --- | --- |
| macOS arm64 | sí | sí | `documented` |
| macOS x64 | sí (build universal) | sí | `documented`, **sin paquete** (ver abajo) |
| Windows x64 | sí | sí | `documented` |
| Linux x64 | sí, **beta** | **no** | `unverified` |
| Linux arm64 | sí, **beta** | **no** | `unverified` |
| Windows arm64 | sí, instalador ARM64 nativo | **no** | `unverified` |

- «Claude Desktop runs on macOS (`darwin`) and Windows (`win32`). Specify supported platforms
  in the `compatibility` section» — documentación de MCPB de Anthropic. Es la base de
  `documented`.
- «Claude Desktop for Linux is in beta and supports Ubuntu and Debian (x64 and arm64)» y
  «Linux: Ubuntu 22.04 LTS+ or Debian 12 (bookworm)+, on x64 or arm64» — hay aplicación
  oficial en Linux, instalada por apt desde el repositorio de Anthropic. **Pero ninguna página
  de Anthropic dice que el Linux beta cargue `.mcpb`**, y la página de MCPB sigue afirmando que
  el cargador es el «used by Claude for macOS and Windows». De ahí `unverified`: se construye,
  se marca y no se promete.
- «To install on Windows 10 with an ARM64 processor, download the ARM64 installer» — existe
  instalador ARM64. Que cargue `.mcpb` en ARM64, y que un paquete x64 corra bajo emulación
  Prism, no está documentado para extensiones.

Los paquetes de Linux y Windows ARM64 salen con `"verified": false` en su informe JSON.
`--documented-only` construye solo los documentados.

**macOS Intel no lleva paquete de Python, y no es una decisión de producto.** `cryptography`
(que entra por `pyjwt`) no publica rueda para macOS x86_64 — ni en la versión fijada ni en la
última—, así que el cierre de dependencias solo se resuelve compilando Rust desde el sdist. Está
marcado como bloqueado en `packaging/motor/targets.py`, con el motivo, y `build.py` se para ahí
en vez de intentarlo. Claude Desktop sí existe en Mac Intel y el motor también; lo que falta es
la vía de Python empaquetado. Para Intel, el camino es el binario nativo:

```bash
python3 packaging/claude/build.py build --target darwin-x64 \
    --runtime native --executable build/campus-usc-mcp --out dist
```

(ese comando hoy se para porque el destino está bloqueado; se desbloquea marcando
`blocked=False` cuando haya rueda, o usando el destino `darwin-arm64` para probar el mismo
mecanismo).

## Instalar (Claude Desktop)

Rutas oficiales, en orden de lo que documenta Anthropic hoy:

1. **Arrastra el `.mcpb` sobre la página de Extensiones** de Claude Desktop. Se abre una
   vista previa; pulsa **Install** y confirma.
2. Si no aparece, **Ajustes → Desktop app → Manage** (junto a **Extensions**), y desde ahí
   instala el archivo.
3. En versiones anteriores la ruta era **Ajustes → Extensions → Advanced settings → Install
   Extension…**. Sigue apareciendo en la documentación, pero hay informes de que ya no está en
   las versiones actuales; úsala solo como plan B.

En Linux el beta no registra un manejador para `.mcpb`: doble clic no hace nada, hay que
arrastrarlo o usar el menú.

Elige el paquete de tu máquina:

- Mac con Apple Silicon (M1 o posterior) → `…-darwin-arm64`
- Mac con Intel → `…-darwin-x64`
- Windows normal → `…-win32-x64`

El nombre de la extensión instalada incluye el destino a propósito: instalar el de otra
arquitectura no reemplaza el que ya funcionaba.

## Actualizar

No hay actualización automática para un `.mcpb` distribuido a mano: Anthropic la da solo para
las extensiones del directorio, que además ya no acepta envíos de MCPB.

1. Descarga el `.mcpb` nuevo de la misma versión de destino.
2. Instálalo encima (arrastrar → Install). Reemplaza al anterior.
3. Comprueba el SHA-256 contra el `informe` publicado de ese destino.

Cada build deja un `SHA256SUMS` y un informe con el sha256 del `.mcpb`; dos builds del mismo
commit dan los mismos bytes (fechas normalizadas, entradas ordenadas).

## Desinstalar

Extensiones → la extensión → **Uninstall** (o **Remove**). Eso borra su carpeta y su entrada.
Después, si quieres, borra el `.mcpb` que descargaste. No hay servicio, ni tarea programada, ni
nada fuera de la carpeta de la extensión: el servidor es un proceso que Claude arranca y que
muere al cerrar la conversación.

Los datos del motor (perfil académico, caché) viven en los directorios que el motor ya usa, no
en el paquete; desinstalar la extensión no los borra. Para eso está `mcp-usc logout` y el
borrado de su carpeta de configuración, documentado en el README del proyecto.

## Construir

```bash
# El paquete de un destino, validado con el validador oficial
python3 packaging/claude/build.py build --target darwin-arm64 --out dist \
    --mcpb-cli "@anthropic-ai/mcpb@2.1.2"

# Comprobarlo sin fiarse del build
python3 packaging/claude/verify.py --bundle dist/campus-usc-mcp-darwin-arm64-0.11.0.mcpb --run --idle 3

# Un paquete con un binario nativo, sin Python dentro
python3 packaging/claude/build.py build --target darwin-arm64 \
    --runtime native --executable build/campus-usc-mcp --out dist
```

`build.py list` enseña los destinos y su nivel de soporte.

## Por qué el manifiesto no usa `${HOME}`

La especificación solo permite `${__dirname}`, `${pathSeparator}`, `${/}` y
`${user_config.<clave>}` dentro de `mcp_config`. `${HOME}` y compañía funcionan en tiempo de
ejecución pero **`mcpb validate` de 2.1.2 los acepta igualmente**: la comprobación existe en el
`main` del repositorio de MCPB, no en la versión que se instala desde npm. Por eso `manifest.py`
repite esa comprobación por su cuenta. Un build verde con el validador oficial no basta, y
`test_contract.py` fija ese caso.
