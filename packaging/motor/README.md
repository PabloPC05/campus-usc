# Motor MCP local: soporte de macOS, Windows y Linux

Este directorio construye **el motor**, sin cliente propietario ninguno: un intérprete, las
dependencias y un punto de entrada que habla MCP por stdio (JSON-RPC delimitado por líneas).
Sirve para cualquier cliente que sepa arrancar un proceso local.

El `.mcpb` de Claude Desktop se monta encima, en `../claude/`. Separar las dos capas es lo que
permite decir la verdad: el motor soporta macOS, Windows y Linux; cada cliente soporta lo que su
fabricante soporte.

## Destinos

| Destino | Sistema | Base del intérprete | Estado |
| --- | --- | --- | --- |
| `darwin-arm64` | macOS Apple Silicon | `aarch64-apple-darwin` | se publica |
| `darwin-x64` | macOS Intel | `x86_64-apple-darwin` | **bloqueado** (ver abajo) |
| `win32-x64` | Windows x64 | `x86_64-pc-windows-msvc` | se publica |
| `linux-x64` | Linux x86_64 | `x86_64-unknown-linux-gnu` | se publica |
| `linux-arm64` | Linux ARM64 | `aarch64-unknown-linux-gnu` | se publica |
| `win32-arm64` | Windows ARM64 | `aarch64-pc-windows-msvc` | **en estudio** |

Linux no es un extra: es objetivo de distribución, igual que macOS y Windows. `win32-arm64` se
puede construir y medir, pero no se promete: Claude Desktop sí publica instalador ARM64 nativo
para Windows 11, pero no está documentado que cargue `.mcpb` en ARM64.

### Por qué macOS Intel está bloqueado

`cryptography` entra en el cierre por `pyjwt`, y **no publica ninguna rueda para macOS x86_64**:
ni para la versión fijada ni para la última (51.0.1, comprobado contra la API de PyPI el
2026-12-15; solo hay `macosx_11_0_arm64` y el `.tar.gz`). Sin rueda, `--require-hashes` obliga a
compilar desde el sdist, y eso significa Rust y OpenSSL en la máquina que construye: deja de ser
un paquete autocontenido y no es reproducible.

El motor **sí** soporta Intel: el intérprete `x86_64-apple-darwin` existe, se descarga y se
verifica, y el código es Python puro. Lo que no se puede hoy es resolver el cierre de
dependencias con ruedas para esa arquitectura. La vía que cubre Intel sin ruedas es el **binario
nativo** (`packaging/claude/build.py --runtime native`), donde no hay dependencias de Python que
resolver.

`build.py list` lo enseña como `BLOQUEADO`, y construir sin `--force` se para con el motivo en
vez de intentar compilar Rust durante varios minutos. `--force` existe para investigar, no para
publicar.

Que esto aparezca ahora es el resultado de construir los cinco destinos en CI en vez de suponer
que el que funcionaba en local funcionaría en todas partes.

**El formato `.mcpb` no puede expresar arquitectura.** Ni `compatibility.platforms` ni
`mcp_config.platform_overrides` tienen un campo de arquitectura; solo entienden `darwin`,
`win32` y `linux`. Por eso hay un paquete por destino y no uno por sistema: es la única forma de
que lo que se promete se pueda probar entero.

## Cómo se construye, y por qué eso importa

```bash
python3 packaging/motor/build.py list
python3 packaging/motor/build.py build --target linux-x64 --out dist
python3 packaging/motor/build.py build --all --out dist          # los cinco publicables
python3 packaging/motor/build.py check-runtime                   # revalida cada sha256
python3 packaging/motor/build.py verify --artifact dist/campus-usc-mcp-0.11.0-linux-x64.tar.gz
```

Una sola máquina construye los seis destinos: `uv pip install --python-platform` resuelve las
dependencias del sistema que se le pide, así que no hace falta un runner por SO. Se ha
comprobado construyendo el artefacto de Linux desde macOS.

El intérprete va dentro (`python-build-standalone`, `install_only_stripped`), fijado por
**sha256 en `runtime.lock.json`** y verificado antes de extraer. Las dependencias van fijadas por
`locks/<destino>.txt`, que llevan versión **y hash** y se instalan con `--require-hashes`: uv se
niega a usar un fichero que no esté pinado.

Actualizar el intérprete es manual y a propósito: se cambian `release`, `python` y los `sha256`
a mano, se ejecuta `check-runtime` y después las pruebas. Una actualización silenciosa del
intérprete es justo lo que este fichero impide.

## Lo que se recorta, y por qué

El intérprete completo trae Tk, IDLE, `pip`, los tests y un árbol de `terminfo` hecho de enlaces
simbólicos. Nada de eso lo usa el motor, y los enlaces, además, rompen la extracción con
«demasiados niveles de enlaces simbólicos». Se quitan, junto con los alias `python3` y `python`
del intérprete: el manifiesto apunta al binario real (`bin/python3.12` o `python.exe`), así que
los alias solo servían para meter enlaces en un ZIP, donde no se interpretan igual en todas las
herramientas.

También se quita **todo** `__pycache__` y cualquier rastro de navegador: el build **falla** si
aparece Playwright, Chromium, Selenium o similar. El paquete no lleva navegador porque quien lo
usa ya tiene Chrome, Edge, Brave o Safari, y meter otro multiplicaría el tamaño.

### `sitecustomize.py`: por qué hay un fichero más

`site/` viaja en `PYTHONPATH`, y Python **no** procesa los ficheros `.pth` de un directorio que
solo está en `PYTHONPATH`: solo lo hace con directorios de sitio. `pywin32`, que `mcp` necesita
en Windows para terminar árboles de procesos, depende de su `pywin32.pth` para poner `win32` en
el camino y encontrar `win32job`.

Sin ese procesado, en Windows salía `ModuleNotFoundError: No module named 'win32job'` y el
servidor no arrancaba. El `sitecustomize.py` que el build deja dentro de `site/` llama a
`site.addsitedir`, que es la función estándar que hace justo eso. En macOS y Linux no hay ningún
`.pth`, así que es inofensivo.

## Números medidos

macOS arm64, versión `0.11.0`:

| Medida | Valor |
| --- | --- |
| Artefacto portable (`.tar.gz`) | 23,1 MiB |
| Árbol descomprimido | 71,0 MiB en 2564 ficheros |
| Arranque en caliente hasta `initialize` | ~0,85 s |
| Primer arranque tras descomprimir | ~12 s (macOS validando binarios nuevos) |
| Memoria residente | ~127 MB |
| CPU en reposo (ventana de 3 s) | **0,0 s** |

El 0,0 s de CPU en reposo es lo que respalda «stdio durmiente»: no hay servicio, ni puerto, ni
sondeo, ni temporizador. El proceso lo arranca el cliente, atiende lo que se le pide y muere al
cerrar stdin. `measure.py` lo mide con `ps`; en Windows no hay `ps`, así que allí las métricas de
proceso salen vacías en vez de inventadas.

## Linux: base real

Los binarios `linux-*` de python-build-standalone enlazan contra una **glibc mínima de 2.17**
para la mayoría de destinos, lo que cubre RHEL/CentOS 7+, Debian 8+ y Ubuntu 14.04+. En la
práctica el límite no es ese: la aplicación de Anthropic pide **Ubuntu 22.04+ o Debian 12+**. Se
usa la variante `x86_64` base y no `x86_64_v2`/`v3`, que revientan en CPUs anteriores.

Lo que **no** se puede prometer, y conviene decirlo:

- No se ha probado en un Linux real. El artefacto se construye y su contrato se valida, pero
  ejecutarlo necesita una máquina Linux; el job de instalación limpia de CI lo hace en
  `ubuntu-latest` con el artefacto de `linux-x64`.
- Un `$HOME` montado con `noexec` (habitual en aulas y en NFS) impide ejecutar el intérprete
  incluido. No hay nada que el paquete pueda hacer: el síntoma es un `EACCES` al arrancar.
- Alpine y otras distribuciones con musl no sirven con estos binarios glibc.

## Alternativa si el cliente no carga `.mcpb`

El motor no depende de Claude Desktop. Cualquier cliente que sepa añadir un servidor MCP local
por stdio puede usarlo:

- **VS Code + Copilot (agent mode)**: tiene instalación gráfica en Linux (`.deb`, `.rpm`, Snap)
  y un formulario para añadir un servidor `stdio` sin editar JSON. Es la opción con las tres
  cosas a la vez: instalar sin terminal, añadir por interfaz y estar documentada por el
  fabricante.
- **Zed**: su interfaz de MCP es la mejor de la lista (*Add Server → Add Local Server*), pero su
  instalación en Linux es `curl | sh`, o sea, terminal.
- **Msty Studio**: documenta pegar la configuración de un servidor `stdio` en una caja de texto.
  Solo x64 y con licencia comercial.
- **Claude Code**: se configura por comandos (`claude mcp add`), así que no cumple «sin
  terminal».
- **LibreChat**: su «Add MCP» es solo para servidores remotos; `stdio` sigue necesitando editar
  `librechat.yaml`.

En todos ellos lo que se configura es un comando:
`<carpeta>/server/run.sh` (o `server\run.cmd` en Windows), sin argumentos. El paquete trae un
`LEEME.txt` con el JSON listo para pegar y la carpeta que hay que sustituir.

## Estructura de un paquete

```
campus-usc-mcp-<versión>-<destino>.tar.gz|zip
├── LEEME.txt                 qué es, cómo se usa, cómo se quita
└── server/
    ├── entry.py              arranca `serve` por stdio
    ├── run.sh / run.cmd      lanzador sin estado: hace exec y termina
    ├── python/               intérprete relativo, sin Tk ni IDLE ni pip
    └── site/                 mcp_usc, campus_usc_core y dependencias del lock
        └── sitecustomize.py  hace que site/ procese sus .pth (lo necesita pywin32)
```

## Pruebas

```bash
python3 -m pytest packaging/tests -q      # contrato, sin red, en segundos
```

La instalación limpia se prueba en CI sobre el artefacto de verdad, en su sistema nativo y con
un entorno hostil (`PYTHONHOME` basura, `PATH` sin el intérprete del sistema): si el paquete no
fuera autocontenido, no arrancaría.
