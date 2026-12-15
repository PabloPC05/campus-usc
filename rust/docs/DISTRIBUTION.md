# Distribución nativa del piloto Rust

Cómo se convierten los dos binarios del piloto en un artefacto que alguien pueda descargar, comprobar,
instalar y desinstalar en macOS, Windows y Linux — y, sobre todo, **qué está medido y qué no**.

Lo que hay aquí es empaquetado, no motor: no implementa ninguna herramienta, no habla con la USC y
no duplica la lógica de `crates/`. Llama a los binarios, los mide y comprueba lo mismo que comprueban
las pruebas del piloto.

Esta fase cambia qué es el artefacto. Antes llevaba un binario; ahora lleva **dos** —el servidor MCP
con su CLI de diagnóstico y la ventana de acceso y configuración— y su manifiesto es de **esquema 2**,
con un array `componentes`. Los números que se midieron con el artefacto de un solo binario no
describen este, y donde aparecen están marcados como históricos.

## Qué es una versión y qué es un artefacto

Una **versión** es la que anuncia el binario del MCP: `campus-usc-mcp --version` imprime su nombre y
la versión del workspace, y el empaquetador se queda con la última palabra (`0.1.0` hoy). No hay un
número aparte para la distribución: los dos componentes salen del mismo workspace y del mismo
`Cargo.lock`, así que una versión los cubre a los dos, y la ventana tiene que anunciar la misma o el
verificador falla. La versión aparece tres veces, y las tres dicen lo mismo: en el nombre del archivo,
en el nombre de la carpeta y en el campo `version` del manifiesto.

Un **artefacto** es, por destino, un archivo —`.tar` o `.zip`— y su manifiesto al lado. El nombre
sigue siendo `campus-usc-mcp-<versión>-<destino>` aunque dentro vayan dos componentes: es el que ya
está en los enlaces, en el `SHA256SUMS` conjunto y en el flujo de trabajo, y cambiarlo no daría nada
a cambio. Dentro, los dos ejecutables van en `bin/` y el manifiesto los lista; no hay un tercer
programa, ni un intérprete, ni un motor aparte.

## Los seis destinos

Un destino es un sistema y una arquitectura. Se compila **en su propio sistema**, sin compilación
cruzada, porque un binario ARM64 construido desde x64 es justo el que nadie ha ejecutado nunca.

| Destino | Triple de Rust | Formato | Runner de CI | Cliente de escritorio |
| --- | --- | --- | --- | --- |
| `macos-arm64` | `aarch64-apple-darwin` | `.tar` | `macos-latest` | documentado |
| `macos-x64` | `x86_64-apple-darwin` | `.tar` | `macos-15-intel` | documentado |
| `windows-x64` | `x86_64-pc-windows-msvc` | `.zip` | `windows-latest` | documentado |
| `windows-arm64` | `aarch64-pc-windows-msvc` | `.zip` | `windows-11-arm` | **sin documentar** |
| `linux-x64` | `x86_64-unknown-linux-gnu` | `.tar` | `ubuntu-latest` | **sin documentar** (beta) |
| `linux-arm64` | `aarch64-unknown-linux-gnu` | `.tar` | `ubuntu-24.04-arm` | **sin documentar** (beta) |

Los identificadores, las plataformas y las máquinas son los mismos que ya usan los paquetes de
escritorio: `packaging/chatgpt/plataformas.json` (#38) y `packaging/motor/targets.py` (#41). No hay
dos listas de destinos en el repositorio; esta añade el triple de Rust y el runner.

**`packaging/` no está en esta rama.** Esas dos rutas —y todas las que empiezan por `packaging/` en
este documento— viven en las ramas de #38 y #41; aquí no hay ni un fichero de esas carpetas. Este
documento describe la **costura** contra esos paquetes, no los paquetes: quien busque `packaging/` en
esta rama no lo va a encontrar, y no le falta nada. Lo que sí está aquí es el nombre que esa costura
espera (`bin/campus-usc-mcp`) y el manifiesto de cliente que lo declara.

«Sin documentar» no habla del binario: habla de que el fabricante del cliente no publica que su
aplicación cargue un servidor MCP local en ese destino. El binario se construye y se prueba; el
cliente no se promete. Son dos columnas distintas y en los informes van separadas. El manifiesto
lleva el dato en `cliente_documentado`, y el LEEME de cada artefacto lo repite con la nota de su
destino.

`macos-x64` es el destino que el motor Python no puede resolver por falta de ruedas (#41). Aquí no
hay ruedas: el binario nativo cubre Intel sin depender de nadie.

## Qué lleva el artefacto

Un `.tar` (macOS, Linux) o un `.zip` (Windows) sin comprimir, con una sola carpeta dentro:

```
campus-usc-mcp-0.1.0-macos-arm64/
  bin/campus-usc-mcp        el servidor MCP y su CLI (rol mcp-cli), 0755
  bin/campus-usc-ui         la ventana de acceso y configuración (rol ui), 0755
  cliente/mcp.json          la entrada del servidor, apuntando al ejecutable de este paquete
  cliente/plugin.json       la ficha del plugin, en el esquema agent-plugins 1.0.0
  cliente/manifest.json     el manifiesto del bundle (.mcpb), revisión 0.4 del esquema
  cliente/LEEME-cliente.md  qué es cada documento de cliente y qué no se ha probado
  LEEME.md                  qué es el artefacto, cómo se instala, firma y límites
  artefacto.json            el manifiesto del artefacto, esquema 2
  SHA256SUMS                una línea por componente (dos), en formato de `shasum -c`
  instalar.sh               el instalador local (instalar.ps1 en Windows)
```

En Windows los dos ejecutables llevan `.exe`, y el archivo es un `.zip`. La carpeta de dentro, el
nombre de los ficheros y las rutas de `SHA256SUMS` son los mismos en los seis destinos; solo cambia
el sufijo y el contenedor.

`bin/` no es una carpeta decorativa: es la ruta que los paquetes de escritorio ya esperan
(`${PLUGIN_ROOT}/bin/campus-usc-mcp` en #38, `server/bin/` en #41) y la que leen las líneas de
`SHA256SUMS`, que se comprueban **desde la raíz del artefacto**.

`cliente/` es el paquete de cliente de esta fase: los cuatro documentos que un cliente necesita para
arrancar el servidor de dentro, escritos en el mismo acto de empaquetar para que no puedan apuntar a
otro ejecutable que el que va al lado, con su propio LEEME diciendo qué son y qué no. No instala nada
y no declara nada en la configuración de nadie —lo que hace y lo que no, en «Clientes» y en
[`docs/CLIENTES.md`](CLIENTES.md)—. `verificar` los revisa los cuatro, y también el paquete: son
cuatro de sus comprobaciones (ver «Verificación»).

Al lado del archivo, en la salida, quedan además: `<archivo>.sha256`; `<base>.mcpb` con su propio
`<base>.mcpb.sha256`, porque es otro fichero publicado y lleva su línea de suma; el mismo manifiesto
con `sha256_archivo` y `sha256_mcpb`; y la carpeta desplegada que se verifica. El manifiesto de dentro
no puede llevar el hash del archivo que lo contiene ni el del `.mcpb`, que no está en su carpeta; los
dos de fuera son los que se comparan con una descarga.

**Sin comprimir, a propósito.** Comprimir exige una implementación de deflate: una dependencia grande
para una herramienta de desarrollo que además haría el resultado dependiente de la versión de la
librería. Un `.tar` de unos pocos MiB y un `.zip` «stored» se escriben con aritmética de bloques,
salen idénticos byte a byte y los abren las herramientas de serie de los tres sistemas. El precio es
el tamaño, y está dicho.

## El manifiesto, esquema 2

Un solo documento, escrito en este orden y con las claves estables —`serde_json` con
`preserve_order`—, para que dos empaquetados del mismo par de binarios den el mismo archivo:

| Campo | Qué dice |
| --- | --- |
| `esquema` | `2`. Sube cuando cambia un campo con significado. |
| `version` | la del binario del MCP, y la del artefacto |
| `destino`, `triple`, `sistema` | el identificador, el triple de Rust y el sistema en una frase legible |
| `plataforma`, `maquina` | los nombres de Node (`darwin`, `win32`, `linux`; `arm64`, `x86_64`), que son los que entienden `plataformas.json` y el `.mcpb` |
| `formato` | `tar` o `zip` |
| `archivo` | el nombre del archivo que lo contiene |
| `sha256`, `contenido`, `bytes` | **del componente principal**, no del archivo ni de la suma de los dos |
| `epoch`, `rustc` | la fecha de las cabeceras y el `rustc --version` que compiló |
| `firma`, `notarizacion` | el estado real de las dos cosas, por separado |
| `protocolo` | `2025-06-18` |
| `herramientas` | los nombres anunciados, en su orden |
| `alcance` | la frase que resume qué es esto, compuesta con la lista anunciada |
| `cliente_documentado` | si el fabricante documenta cargar un servidor local en ese destino |
| `componentes` | el array con los dos ejecutables |
| `cliente` | las rutas de los cuatro documentos de dentro, el nombre del `.mcpb` que va al lado, y lo que **no** se cumple: `catalogo` vale `requerido_para_chatgpt`, `instala_cliente` y `probado_en_cliente_real` van en `false`, `firmado` también, y `validador_oficial` dice `no_ejecutado` |

Cada entrada de `componentes` lleva `nombre` (sin `.exe` y sin carpeta), `archivo` (su ruta relativa,
`bin/campus-usc-mcp`), `rol` (`mcp-cli` o `ui`), `sha256`, `bytes`, `arquitectura` y `modo`. El modo
va como texto octal (`"0755"`) y no como número: un 493 en JSON no le dice nada a quien lo lee, y los
permisos se leen y se escriben en octal en todas partes.

**`sha256`, `contenido` y `bytes` son del componente principal, y por eso se llaman así.** Los tres
nombres son de nivel de artefacto y describen el MCP —`contenido` es su ruta, `sha256` y `bytes` son
los suyos—, no el archivo y no la suma de los dos. El motivo es de compatibilidad y no de gusto: los
verificadores anteriores al esquema 2 leen exactamente esos tres nombres, y tienen que seguir
encontrando lo mismo. Quien quiera el detalle de la ventana lo tiene en `componentes[1]`.

Hay **dos** manifiestos y no es un descuido: `artefacto.json` dentro del archivo, con el hash de cada
componente y sin el del archivo; y `<mismo nombre>.json` al lado, con todo lo de dentro más
`sha256_archivo` y `sha256_mcpb`. Un archivo no puede contener su propio sha256, y el `.mcpb` es un
fichero de fuera que tampoco está en esta carpeta; los dos hashes de fuera son los que se comparan con
una descarga.

## El paquete de cliente y el `.mcpb`

Un `.mcpb` es un ZIP con un `manifest.json` en la raíz y el servidor dentro; Claude Desktop lo
instala desde su interfaz, sin terminal. Aquí sale uno por destino, `<base>.mcpb`, al lado del
archivo, con el **servidor** dentro —los mismos bytes que el componente `mcp-cli`, y no la ventana—:
lo que un cliente MCP carga es un servidor, y la ventana se abre a mano. El `manifest.json` que va en
la raíz del paquete es el mismo documento que viaja como `cliente/manifest.json`, para que no haya dos
versiones de lo mismo.

**Un paquete, un destino.** Dentro del bundle va un ejecutable, y ese ejecutable es nativo de una
arquitectura. El formato declara un `entry_point`, una ruta, no una tabla de rutas: no hay forma de
meter los seis binarios y que el cliente elija. Se podría fingir un paquete «universal» que solo
funciona donde se construyó, y sería exactamente el tipo de promesa que este documento no hace. Así
que seis paquetes, uno por destino; y los de Linux y Windows ARM64 se entregan sin promesa, porque el
fabricante no documenta extensiones locales ahí, igual que dice la tabla de arriba.

El paquete **no se instala solo**: lo instala la persona desde la interfaz del cliente, o no lo
instala. Este repositorio no escribe configuración de ningún cliente, ni la del que lo abra.

Dos cosas del `.mcpb` siguen pendientes y son de #41, que es el trabajo que conoce el esquema: el
**icono** y el **validador** oficial del formato. Este repositorio no tiene ningún icono del producto,
así que el manifiesto **no declara `icon`**: un icono que apunta a un fichero que no está es peor que
no declararlo. Y el validador no se ha ejecutado —el manifiesto lo dice con `validador_oficial:
no_ejecutado`—, porque aquí no se trae el CLI de `mcpb`. Aquí se produce el bundle con el binario y su
manifiesto; que lleve icono y que pase el validador se comprueba allí, no aquí.

## Verificación: las 26 comprobaciones

`campus-dist verificar` no mira el archivo: mira **la carpeta que ha salido del archivo**, porque
`tar -xf` y `Expand-Archive` son las herramientas que va a usar quien descargue esto y el camino que
se prueba tiene que ser el mismo. No lee el código: habla con los binarios. Y no compara contra listas
escritas dentro de sí mismo: el universo de herramientas es el inventario del oráculo, y lo que el
artefacto declara se lee de su propio campo `herramientas`.

Estas son las 26, en el orden en que las emite, con el nombre exacto que sale en el informe:

| Comprobación | Qué mira |
| --- | --- |
| `manifiesto` | `esquema` = 2, `triple` = el del destino, `protocolo` = `2025-06-18`, que exista un componente `mcp-cli`, y que `contenido`, `sha256` y `bytes` sean los de ese componente. El detalle dice esquema, triple, firma y notarización. |
| `ficheros del artefacto` | que existen y no están vacíos: los ficheros de los componentes declarados, `LEEME.md`, `artefacto.json`, `SHA256SUMS` y el instalador del sistema. |
| `componentes` | cuántos hay y cuáles: `2: bin/campus-usc-mcp (mcp-cli), bin/campus-usc-ui (ui)`. Se recorre el array; nada se supone sobre cuántos ni cómo se llaman. |
| `fichero de bin/campus-usc-mcp` | sus bytes y su sha256 medidos son los que declara el manifiesto. |
| `arquitectura de bin/campus-usc-mcp` | contenedor y arquitectura leídos **del propio fichero** (`Mach-O (macOS) arm64`, `ELF (Linux) x86_64`, `PE (Windows) arm64`…), iguales a los del destino y a los que declara el manifiesto. |
| `modo de bin/campus-usc-mcp` | el modo POSIX es el declarado y tiene bit de ejecución. En Windows dice «no aplica: este sistema no tiene bits de permiso». |
| `fichero de bin/campus-usc-ui` | lo mismo, para la ventana. |
| `arquitectura de bin/campus-usc-ui` | lo mismo, para la ventana. |
| `modo de bin/campus-usc-ui` | lo mismo, para la ventana. |
| `cliente mcp.json` | el documento existe y es JSON; declara el esquema `agent-plugins` 1.0.0, **un solo** servidor `campus-usc` con `type` `stdio`, `command` `${PLUGIN_ROOT}/bin/campus-usc-mcp`, `args` vacío y `cwd` `${PLUGIN_ROOT}`; el fichero al que apunta está de verdad en el artefacto; y ninguna palabra del documento dice «python», porque no hay intérprete. |
| `cliente plugin.json` | el documento existe y es JSON; `name` `campus-usc` y `version` la del artefacto; la interfaz declara al menos una capacidad y **todas** las del documento son `Read` —una capacidad de escritura en cualquier nivel es una promesa que este piloto no cumple—; y si declarara un `onboardingSkill`, ese fichero tendría que existir dentro del artefacto. |
| `cliente manifest.json` | el documento existe y es JSON, y cumple las reglas del manifiesto `.mcpb`: `manifest_version` 0.4, `$schema` el de 0.4, `name` `campus-usc-mcp-<destino>` (un paquete es un destino), `version` la del artefacto, `server.type` `binary`, `entry_point` relativo y sin salirse del paquete, `mcp_config.command` `${__dirname}/<entry_point>`, ni `${HOME}` ni rutas absolutas en ningún texto, `compatibility.platforms` con la plataforma del destino y, si declarara `icon`, que el icono esté dentro del paquete. |
| `paquete .mcpb` | el paquete está al lado del archivo —se busca junto a la carpeta desplegada y en las carpetas hermanas de su padre, un solo nivel y por nombre exacto— y se abre con el lector de ZIP propio (`stored`, sin dependencias): trae `manifest.json` en la raíz y no en una carpeta, ese manifiesto cumple las mismas reglas que el de dentro, trae `server/bin/<ejecutable>` con bit de ejecución y con el **mismo sha256 que el componente `mcp-cli`**, no trae entradas de basura (`__pycache__`, `.pyc`, `.DS_Store`, `.git`, `node_modules`) y su sha256 es el que declara `sha256_mcpb` en el manifiesto de fuera. |
| `manifiesto de fuera` | el `<base>.json` que va al lado del archivo declara un `sha256_archivo`, y es el del `.tar`/`.zip` de verdad, cuando los dos están al lado —se buscan junto a la carpeta desplegada y en las hermanas de su padre, un solo nivel y por nombre exacto—. Si falta el manifiesto o falta el archivo, lo dice y **no** falla: una carpeta extraída sin sus ficheros de al lado es una forma válida de verificarla. Si el manifiesto está pero no es JSON, o no trae `sha256_archivo`, falla. |
| `SHA256SUMS` | una línea por componente con la forma `<sha256>  <ruta>`, ninguna declarada ausente y todas comprobadas contra los ficheros. |
| `--version (mcp-cli)` | la última palabra de `--version` es la `version` del manifiesto. |
| `manifest (mcp-cli)` | los nombres que imprime `manifest` son los del campo `herramientas`, en el mismo orden; si es el mismo conjunto en otro orden, lo dice y falla. |
| `--version (ui)` | imprime exactamente `campus-usc-ui <versión>`. |
| `--resumen (ui)` | sale con 0 **sin `DISPLAY` ni `WAYLAND_DISPLAY`**, imprime texto, nombra el Campus Virtual y el correo de la USC y no deja procesos hijo vivos. Es lo que demuestra que el binario de la ventana arranca de verdad sin abrirse. |
| `inventario del oráculo` | el inventario se pudo leer y no está vacío; dice cuántas herramientas tiene, que es la `M` del recuento. |
| `saludo (initialize)` | negocia `2025-06-18` y contesta con nombre y versión. |
| `tools/list` | los nombres anunciados por stdio son los del manifiesto, en el mismo orden. |
| `herramientas en el inventario` | ninguna anunciada es inventada, y dice el recuento: `4 de 100 del inventario del oráculo`. |
| `annotations` | las cuatro anotaciones (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) coinciden con las del inventario. Las que el binario no anuncia se dicen y no se comparan: no se inventan. |
| `llamada de referencia` | llama a una herramienta con el caso `pendiente_una_parte` del dorado y la respuesta es la del dorado. |
| `cierre de la entrada` | al cerrarle la entrada, sale con 0. |

Las seis últimas salen de **una sola conversación** de stdio: saludar, listar, llamar y cerrar. Si no
hay saludo, se anotan igual las que dependían de él, con el motivo, en vez de desaparecer del
informe. Las cuatro de cliente se emiten **una vez por artefacto**, no una por componente: hablan del
artefacto entero, y si falta algo antes de empezar —un destino desconocido, ningún componente
`mcp-cli`— los cuatro nombres dicen por qué, en vez de dejar dos comprobaciones y dos silencios. La de
`manifiesto de fuera` también se emite una vez por artefacto, y puede salir «ok» sin haber comparado
nada —a propósito—: cuando no hay con qué comparar, lo dice en el detalle.

El reparto de los dos hashes de fuera, que es donde se lía: **`manifiesto de fuera`** compara
`sha256_archivo` con el archivo cuando los dos están al lado, y **`paquete .mcpb`** compara
`sha256_mcpb` con el paquete. El CI comprueba además `<archivo>.sha256` y `<base>.mcpb.sha256` con la
herramienta del sistema —`shasum -a 256 -c`, o `Get-FileHash` en Windows—, que es lo que puede
comprobar quien descarga sin tener este crate. Y si falta `artefacto.json` no hay informe: es un error,
no un «0 de 26», porque sin manifiesto no hay nada que verificar.

Una consecuencia que hay que decir entera: una carpeta extraída **sola** no sale con 0 fallos. La
comprobación `manifiesto de fuera` sí sabe decir que no hay nada que comparar y no falla, pero la del
`.mcpb` no: si el paquete no viaja al lado, no está, y si viaja y falta el manifiesto de fuera, no hay
contra qué comparar su sha256. El informe sale con 0 cuando viajan los dos, que es como los deja
`empaquetar`.

El informe sale con una línea por comprobación y un «26 comprobaciones, 0 fallos» al final; con
`--json`, el mismo contenido como objeto, con `herramientas_anunciadas`, el inventario y el array de
comprobaciones. Sale con 0 si no ha fallado ninguna y con 1 si alguna falla —el informe se imprime
igual—, así que sirve para un artefacto recién empaquetado y para uno descomprimido **con sus ficheros
de al lado**, y sirve en un script.

### Las tres fuentes de herramientas, y por qué son tres

| Fuente | Qué aporta | Quién la escribe |
| --- | --- | --- |
| El campo `herramientas` del manifiesto | lo que el artefacto **declara** | el empaquetador, preguntándole al binario en el momento de empaquetar |
| El binario, por dos caminos: `tools/list` (stdio) y la orden `manifest` (CLI) | lo que el binario **dice** que hace, y por dos puertas distintas | el servidor, en tiempo de ejecución |
| El inventario del oráculo (`rust/fixtures/golden/tools_manifest.json`, 100 herramientas) | lo que **existe** en el servidor Python de referencia | el oráculo, no este trabajo |

Que las tres coincidan en nombres y orden es la comprobación. Si el manifiesto mintiera, `tools/list`
lo delata; si las dos puertas del binario discreparan, la del manifiesto y la del listado lo delata;
y si el binario se inventara una herramienta, el inventario la delata. Ninguna de las tres es una
lista que este verificador se escriba a sí mismo.

**«Sólo 4 de 100» es una afirmación, no una promesa.** El binario anuncia cuatro herramientas de solo
lectura —`get_my_grades`, `list_courses`, `list_pending_work`, `simulate_grade`, en ese orden— y el
oráculo tiene 100. El verificador imprime el recuento tal cual, sin adornos: `4 de 100 del inventario
del oráculo`. Lo que no se hace es anunciar lo que no está ni prometer las otras 96: el campo
`alcance` del manifiesto y el LEEME se componen de la lista anunciada, así que si mañana el binario
anunciara otras, la frase cambiaría sola; y si no anunciara ninguna, la frase diría que no hay
ninguna en vez de inventar un número.

## Lo medido y lo no medido

### Histórico: el artefacto de un solo binario (commit `322a8fa`)

Esto se midió **antes** de esta fase, con el artefacto que llevaba un solo binario. Se queda aquí
porque son las medidas que sostienen las decisiones de formato y de herramientas, pero **no describe
el artefacto de esta rama**: un artefacto de dos componentes tiene otros hashes, otro tamaño y otras
comprobaciones. Los números de ahora están en la sección siguiente, que está a la espera del informe.

Los seis artefactos que salieron entonces (`rustc 1.100.1`, piloto `0.1.0`, fecha `1765000000`):

| Destino | Bytes del binario | sha256 |
| --- | --- | --- |
| `macos-arm64` | 2.177.792 | `a42dbaae7df0671ffc4d476921daf516ef0a261bda0dbb90cafe04b281714736` |
| `macos-x64` | 2.362.264 | `6f4b4dd80d8d9c3fb906567cfb0e59fe72b351af6f63e94cf1b9f84dfcdb1a4c` |
| `windows-x64` | 2.218.496 | `49ac9ec68ccf2567edeb4cd6fa96661f2e6edb0e3465e8039f26d642ef2f71e7` |
| `windows-arm64` | 1.995.776 | `7bf106f03eef505094a4c48c8c3b1055d15fe3ad1e6014016a5417184bc39876` |
| `linux-x64` | 2.590.352 | `c165676d34dd26123c3171b0780c3e66502a99e5fbf8363f4311a37a81abf503` |
| `linux-arm64` | 2.300.064 | `d7d9e2cc6b920992c14bc065035421eee7825201eea6196e7a129c9510e118e2` |

Y esto es lo que se comprobó entonces, en local (macOS arm64) y en los seis runners:

| Cosa | Resultado | Cómo se comprobó |
| --- | --- | --- |
| Empaquetado reproducible | **Sí**: dos ejecuciones dan el mismo sha256 del archivo | `empaquetar` dos veces, misma fecha → mismo `.sha256` |
| Recompilación reproducible | **Sí, entonces, con un solo binario**: borrar el binario y recompilar → mismo sha256 | `cargo clean -p` y volver a construir. **Con dos componentes esto no vale así**: ver «Reproducibilidad: qué reproduce, y qué no» |
| Windows sin `/Brepro` | **No reproduce**: `8a2421f6…` y `0250025d…` en dos enlaces del mismo código | Dos compilaciones en el runner de Windows |
| Windows con `/Brepro` | **Sí reproduce**: `49ac9ec6…` dos veces y el manifiesto | `-C link-arg=/Brepro` en la matriz, medido |
| Extracción con `tar` | **Sí**: `tar -xf` deja el binario con `0755` | `tar -tf`, `tar -xf`, `ls -l` |
| Extracción con `unzip` | **Sí**: `unzip -t` no encuentra errores y lista los ficheros con su fecha fija | `unzip -t`, `unzip -l` del `.zip` de Windows |
| sha256 propio frente al del sistema | **Coinciden** | `shasum -a 256 -c` sobre el `.sha256` y sobre `SHA256SUMS` |
| Contrato stdio del artefacto | **Pasa**: saludo `2025-06-18`, 4 herramientas en orden, llamada igual al dorado, cierre con 0 en 11 ms | `campus-dist verificar` (10 comprobaciones entonces) |
| Arquitectura del fichero | **Se lee del ejecutable**: `Mach-O (macOS) arm64`; un Mach-O no se empaqueta como `windows-x64` | `binario::describir` + `comprobar` |
| Instalar y desinstalar | **Limpio**: el recibo se lleva sus ficheros y no queda carpeta | `instalar.sh` y `instalar.sh --desinstalar` |
| Tamaño del binario | 2.177.792 bytes (2,08 MiB) | `ls -l` |

### Reproducibilidad: qué reproduce, y qué no

Medido en macOS arm64 sobre este artefacto de dos componentes. Son dos cosas distintas y conviene no
mezclarlas:

| Qué se repite | Resultado | Cómo se comprobó |
| --- | --- | --- |
| **Empaquetar** dos veces con la misma fecha | **Sí, byte a byte**: el `.tar`, el `.mcpb`, `artefacto.json` de dentro y de fuera, y la carpeta desplegada | dos ejecuciones con el mismo `SOURCE_DATE_EPOCH` → mismo sha256 del archivo y del `.mcpb`, y la carpeta idéntica |
| **Recompilar los dos paquetes a la vez y en la misma orden**: `cargo build --release --locked -p campus-cli -p campus-ui-desktop` | **Sí**: los dos sha256 vuelven a ser los que declara el manifiesto | borrar los dos binarios y repetir la misma invocación, con las mismas banderas |
| **Recompilar un solo paquete** con `-p` | **No** | ver la tabla de abajo |

Y el «no», con sus números, medidos **con las banderas del CI** (las de remapeo de la sección
siguiente y, en Windows, `/Brepro`):

| Qué se recompiló | Bytes que salen | sha256 que sale | Lo que declara el manifiesto |
| --- | --- | --- | --- |
| sólo el MCP (`-p campus-cli`) | 2.161.280 | `3b0a9329b054726e0039b3069a93d0824dd0e8e8b678eedd966c70b132362f41` | 2.161.296 y `e711957e…` |
| sólo la ventana (`-p campus-ui-desktop`) | 4.959.392 | `49cdca0553706e7b3f68eeca29e7f6cfac36ef5706d2bd235c962a70156e40c6` | 4.926.416 y `5ca00a82…` |

No es el código ni la versión de `rustc`: es la **lista de `-p`**. Cargo unifica las features de una
dependencia compartida entre los paquetes del workspace que se compilan en la misma invocación;
compilar uno solo deja esa unión más pequeña, y el código que sale —su tamaño y sus bytes— cambia. Por
eso el CI compila los dos en una sola orden y compara los dos hashes del manifiesto, y por eso quien
reconstruya a mano tiene que usar **la misma invocación y las mismas banderas** si quiere el mismo
sha256: un `-p` suelto no reproduce.

En **Windows** hay que sumar `-C link-arg=/Brepro` a esa invocación: el motivo y la medida están en la
sección siguiente. Y en macOS y Linux, las banderas de remapeo de rutas de «Higiene del binario: las
rutas que se quedan dentro» forman parte del «mismas banderas»: sin ellas el sha256 depende de dónde
viva el registro de Cargo.

### Por qué dos compilaciones dan hashes distintos (medido, y sigue siendo cierto)

Esto no depende del artefacto, depende del enlazador de cada sistema, y es otra causa distinta de la de
arriba; el CI de esta fase lo vuelve a medir, por destino, con los dos binarios.

Dos compilaciones del mismo código en **directorios distintos** no dan el mismo sha256 en macOS:
difieren 48 bytes. No es el código: son los 16 bytes del `LC_UUID` que inserta el enlazador de Apple
más los 32 del hash de la firma ad-hoc que dyld exige en arm64. Todo lo demás —secciones, cadenas,
tamaño— es idéntico.

Se probó `-C link-arg=-Wl,-no_uuid` para quitarlo: **no sirve**. El binario resultante no arranca
(`dyld: missing LC_UUID load command`). Así que la reproducibilidad se afirma donde es cierta —misma
máquina, mismo directorio de trabajo, misma invocación de `cargo` con los dos `-p`, mismas banderas— y
no donde no lo es. Cualquier persona que reconstruya en su propio directorio obtendrá el mismo tamaño y
los mismos contenidos, y un sha256 distinto en macOS; en Linux y Windows el flujo de trabajo lo mide por
destino, y sus números están en «Los seis destinos, medidos en CI».

En **Windows** hay un segundo motivo, y también está medido: sin banderas, dos compilaciones del mismo
código en el mismo directorio daban binarios distintos, porque el enlazador de MSVC incrusta en el
ejecutable la firma de un PDB que se genera en cada enlace. Con `-C link-arg=/Brepro` —que `rustc`
**no** pone por su cuenta: `strings "$(rustc --print sysroot)/bin/rustc" | grep -c Brepro` da 0— las
dos compilaciones dan el mismo número. Quien compile a mano para Windows y quiera el mismo sha256
necesita la misma bandera. En esta fase la bandera va en `RUSTFLAGS` del trabajo, así que la llevan
las dos compilaciones: el MCP y la ventana.

Las cabeceras del archivo llevan fecha fija (`--epoch`, por defecto `SOURCE_DATE_EPOCH` o 1980-01-01),
de modo que el contenido del `.tar`/`.zip` no depende del reloj. Se comprobó que `SOURCE_DATE_EPOCH`
no cambia el binario: solo la fecha de los ficheros del archivo.

### Los números de este artefacto

Medido por la revisión independiente (`rust/validation-audit`) sobre este artefacto de dos componentes,
en **macOS 26.7.3, arm64**, con `rustc 1.100.1 (20ddd0171 2026-11-25)` y `cargo 1.100.1`, y con las
banderas del CI. Es la medida local, en una máquina; los seis destinos se midieron además en la matriz,
y sus números están en la sección siguiente.

| Componente | Bytes | sha256 | Arquitectura |
| --- | --- | --- | --- |
| `bin/campus-usc-mcp` | 2.161.296 | `e711957e39d3fbb99057ba2cedf92c7193dca8f145abb3f249fba0d0d85f9428` | `Mach-O (macOS) arm64` |
| `bin/campus-usc-ui` | 4.926.416 | `5ca00a821a2fbc1e3f11919251f7cb64cb3dde5d59c83640a2df8e22b207817d` | `Mach-O (macOS) arm64` |

Lo que sale al lado del archivo, en la misma carpeta de salida:

| Fichero | Bytes | sha256 |
| --- | --- | --- |
| `campus-usc-mcp-0.1.0-macos-arm64.tar` | 7.122.432 | `31862a7cd046ed743e832a332232b75a1016c7253a9da0a3e74b3ce9e6042fd2` |
| `campus-usc-mcp-0.1.0-macos-arm64.mcpb` | 2.163.544 | `d7737ec9bb97152065141d5e5e7ff77d97e49a38e0bb26cb223961fc579201fb` |
| `campus-usc-mcp-0.1.0-macos-arm64.json` | 2.088 | `f09d845b75b99f8a2afdad70b4d001078adf677d505bb039ad0b638ccf12e47a` |

El manifiesto de fuera declara los dos sha256 de componente de la primera tabla y unos `sha256_archivo`
y `sha256_mcpb` iguales a los medidos. La carpeta desplegada son **10 ficheros** y 7.114.316 bytes
sumados (6.972 KiB según `du -sk`), y `shasum -a 256 -c` pasa con las dos líneas de `SHA256SUMS`, con
el `.sha256` del archivo y con el del `.mcpb`.

La verificación, sobre la carpeta extraída con `tar -xf` y sin pasar `--fixtures` ni `--inventario`:
**26 comprobaciones, 0 fallos**, y el recuento real del inventario, `4 de 100 del inventario del
oráculo`. La comprobación `manifiesto de fuera`, que es la 14, dice: «campus-usc-mcp-0.1.0-macos-arm64.tar:
sha256_archivo 31862a7c…, el mismo que el del fichero».

Casos negativos, ejecutados sobre copias:

| Se rompe | Qué sale |
| --- | --- |
| `sha256_archivo` manipulado en el manifiesto de fuera | 1 FALLO |
| el `.mcpb` no está al lado | 1 FALLO, en `paquete .mcpb` |
| sin el manifiesto de fuera | `manifiesto de fuera` lo dice y no falla; el informe sale con 1 fallo si el `.mcpb` está al lado, porque no hay contra qué comparar su sha256, y también si no hay nada |
| el manifiesto de fuera no es JSON | 2 FALLOS |
| manifiesto de fuera sin `sha256_archivo` | 1 FALLO |

Las compuertas del árbol, en el mismo commit: `rust/` con `fmt` 0, `clippy --all-targets --locked -D
warnings` 0 y **95 pruebas** (campus-cli 7, campus-core 6, campus-protocol 5, campus-ui-desktop 29,
campus-ui-state 48); `rust/empaquetado/` con `fmt` 0, clippy 0 y **122 pruebas** (93 unitarias y 29 de
integración).

Los tiempos, en esta máquina: empaquetar 0,04-0,05 s en caliente; `verificar` 0,76 s en frío y 0,14 s
en caliente; recompilar los dos binarios 16,1 s; instalar 58 ms; desinstalar 17 ms; la conversación de
stdio que se cierra con EOF, 6 ms; `--resumen` de la ventana 11 ms, con 992 caracteres (991 de ellos
los que cuenta el verificador) y una RSS máxima de 9.011.200 bytes; `--version` de la ventana, en el
acto.

La instalación deja `<raíz>/0.1.0/macos-arm64/bin/campus-usc-mcp` y `campus-usc-ui`, y un recibo con
las dos rutas; una versión vecina `0.0.9`, escrita a mano al lado, sigue intacta; después de
desinstalar no queda ni un fichero ni una carpeta vacía.

### Los seis destinos, medidos en CI

La matriz de `.github/workflows/rust-dist.yml` corrió entera en el **run 49619755541** del PR #65, sobre
el commit **`8631437`**: un runner por destino, **los seis en verde** y el trabajo de resumen conjunto
también. Cada trabajo hizo su cadena completa —compilar los dos binarios, empaquetar, comprobar las sumas
con la herramienta del sistema, descomprimir con `tar` o `Expand-Archive`, verificar, la ventana sin
pantalla, instalar y desinstalar con una versión vecina al lado, y recompilar para comparar con el
manifiesto— y cada uno informó **26 comprobaciones, 0 fallos** y «4 de 100 del inventario del oráculo».

| Destino | `bin/campus-usc-mcp` | `bin/campus-usc-ui` | Archivo |
| --- | --- | --- | --- |
| `macos-arm64` | 2.161.280 · `0dbf68fe040b22a3d75af127c88e21380324561c55675642e85ecf0e81d04210` | 4.926.416 · `f699ced224adc57e498c2a0772c1bfcc777bd75bcc55aafeeae0269f834bcb24` | `.tar` `2301edde9ae6992c37a17f5cc038b0fd99496f7b2f472c6abca3d3ce1ad867fd` |
| `macos-x64` | 2.358.176 · `8e44334c6aa1075b8f438803ddd3c21f3047c5e259a6d519305fcfe4723c7fb0` | 5.841.896 · `ba42a9b75c20eb789e8134d7286ac239322e83ecf98a4ccc8dc7f662346afbc6` | `.tar` `8bfc74cebe8888728c6b954efde5114164b1f8998ffcc5bc82d18e8efa4429f1` |
| `windows-x64` | 2.218.496 · `ccc18471a3b8c9d3ec2d1a1460036a6809e16f95521ec9a69746d844b183e8ca` | 5.830.656 · `bb33ff137ac1126752b63dd58f9ebabdb1804ae638c55ff83122abf745abef27` | `.zip` `4209f300d48187141f1ece660b860fcdf0a7934ede0a22d1b1a5ea78160fa0d1` |
| `windows-arm64` | 1.995.776 · `74e73134292dab37a365a23cdc8cf8f9c9ffa320141e32fb1195f521f280613c` | 4.797.952 · `3dbac8420c3ea50fea856a4fa55d2d1f0917c5b92853c15f5ea64fe190b10b46` | `.zip` `bd8b4688e8c703982005b5c6eb9625652f8c1bbd34edf8404f730eaeaeeb69d4` |
| `linux-x64` | 2.588.624 · `e1590a869344764cb91fbee058df4623fc48724f50ae6aecf4731d268b20d6d8` | 10.144.664 · `dab4fe837e97db64a5e88aaf2f0daca1f1d484849cf7118669a2c611eb765d50` | `.tar` `d45a85e971d54adfb3059ade1197a6c23552e4e05571325ae415ae5a06a93b6b` |
| `linux-arm64` | 2.300.064 · `b9e56455539f27c639ecc48106184241eeb41d09e3ef50a9448c828711b31aae` | 8.607.144 · `b2d58157b0917773f97006f452456ae3c91045a8c150446b2310c38c51ebbe21` | `.tar` `b3bd1cb3cfe157c0308af763c5268236f8209a047242f0e53028469c137375c5` |

En las columnas de componente, los bytes y el sha256 de cada binario; en la del archivo, el sha256 del
`.tar` o del `.zip`. Las dos primeras son las que declara `componentes` en el manifiesto de cada destino;
la del archivo es el `sha256_archivo` del manifiesto de fuera.

Y cuatro cosas que la tabla deja ver, porque son medidas y no adornos:

1. **Los runners ARM64 e Intel existen y arrancan.** `macos-15-intel`, `windows-11-arm` y
   `ubuntu-24.04-arm` hicieron su trabajo en este run. La advertencia de la cabecera del flujo —«pueden
   no arrancar»— ya no es una duda: arrancaron los tres.
2. **El binario que más cambia de tamaño entre sistemas es el de la ventana**: 4,8 MB en `windows-arm64`,
   4,9 MB en `macos-arm64`, 5,8 MB en `windows-x64`, 5,8 MB en `macos-x64`, 8,6 MB en `linux-arm64` y
   10,1 MB en `linux-x64`. Es el coste de `glow` y de las bibliotecas de ventana de cada sistema; el MCP
   se mueve entre 2,0 y 2,6 MB.
3. **El mismo destino no da el mismo sha256 en dos máquinas.** En `macos-arm64`, el MCP local mide
   2.161.296 bytes y el de CI 2.161.280: son los 16 bytes del `LC_UUID` que ya están descritos. La
   ventana cambia de sha con el mismo tamaño, por lo mismo. Las dos tablas no se contradicen: miden
   compilaciones distintas del mismo código.
4. **Nada de esto se publicó.** Son artefactos del run, con siete días de vida: ni *release*, ni
   directorio, ni firma.

## Higiene del binario: las rutas que se quedan dentro

Los dos ejecutables llevan dentro cadenas con rutas de donde se compilaron, del tipo
`/Users/<usuario>/.cargo/registry/src/...`. No son un descuido del código de este repositorio: son las
`Location` que el compilador incrusta para las consultas de pánico de las dependencias, y
`strip = "symbols"` —que el perfil de release sí lleva— no las quita, porque no son símbolos.

Consecuencia doble, y las dos se notan:

- **el nombre de la cuenta que compiló viaja dentro del fichero** que alguien descarga;
- **el sha256 depende de dónde viva el registro de Cargo**: dos máquinas con el registro en rutas
  distintas sacan hashes distintos del mismo código, aunque compilen con la misma invocación.

No es un secreto ni un dato personal más allá del nombre de usuario, y no se va a dramatizar: son un
nombre de cuenta y una ruta de instalación. Pero viajan, y quien descargue el artefacto tiene derecho a
saberlo.

Qué se hace, por sistema:

| Destino | Qué se hace | Con qué |
| --- | --- | --- |
| `macos-*`, `linux-*` | se remapean las dos raíces que nombran a alguien o a un sitio: el registro de Cargo y la raíz del árbol | `--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo` y `--remap-path-prefix=$(pwd)=/build`, en `RUSTFLAGS` (`.github/workflows/rust-dist.yml`) |
| `windows-*` | **no** se remapea | el `bash` del runner traduce las rutas al estilo MSYS y el remapeo saldría mal; allí las rutas que quedan son las de la cuenta del runner, no las de una persona |

Medido con esas banderas, en los dos binarios de esta versión: **`0` apariciones de `/Users/` y `0`
rutas distintas**, y `0` de `/build/`. Lo que queda es el prefijo ya remapeado: `/cargo/` aparece 102
veces (136 rutas distintas) en el MCP y 332 veces (317 rutas distintas) en la ventana.

La métrica importa, y por eso se dice cuál es: se cuentan dos cosas distintas, **apariciones** del
prefijo y **rutas distintas**. Las «apariciones» son líneas de `strings -a <binario> | grep -c`, no
coincidencias dentro de una misma línea, así que otra herramienta —`grep -a -o`, por ejemplo— da un
número mayor del mismo binario: es la misma realidad contada de otra forma. Las cifras de la primera
pasada —127 y 308— eran rutas distintas contadas **sin** remapeo, y sus apariciones, 93 y 323,
tampoco describen este artefacto. Con las banderas del CI lo que hay es lo de arriba, y el nombre de
quien compila no aparece ni una vez.

Y la consecuencia práctica, la misma que ya está dicha para `/Brepro`: quien recompile a mano y quiera
el mismo sha256 tiene que usar **las mismas banderas**. Sin el remapeo el binario funciona igual y no
coincide con el del manifiesto.

## Firma y notarización: el estado real

**Sin firmar. Sin notarizar.** No hay certificado de desarrollador en este repositorio y no se ha
firmado nada; una firma de mentira daría una garantía que no existe. El manifiesto lo dice con dos
campos —`"firma": "sin_firmar"`, `"notarizacion": "no"`—, que son los dos que el empaquetador escribe
si no se le dice otra cosa, y el flujo de trabajo falla si un artefacto declara otra cosa sin que haya
certificado detrás.

Consecuencias, que el LEEME de cada artefacto repite:

- **macOS**: Gatekeeper avisa de un desarrollador no identificado; se abre con clic derecho → Abrir, o
  con `xattr -d com.apple.quarantine <binario>` sobre ese fichero.
- **Windows**: SmartScreen puede pedir «Más información → Ejecutar de todas formas».
- **Linux**: no hay firma de código de por medio; queda el sha256.

No se recomienda desactivar Gatekeeper ni SmartScreen para toda la máquina: el permiso se da a un
fichero, no al sistema.

Firmar y notarizar de verdad exige una cuenta de desarrollador de Apple (99 USD/año) y un certificado
de firma de código de Windows, y los dos pasos se hacen **con el certificado en un secreto de CI**,
no en un `main` público. Eso queda fuera de este trabajo y está anotado como pendiente.

## Clientes

| Destino | Claude Desktop (`.mcpb`, #41) | ChatGPT Desktop (plugin, #38) |
| --- | --- | --- |
| `macos-arm64` | documentado | documentado |
| `macos-x64` | documentado (build universal del cliente) | documentado |
| `windows-x64` | documentado | documentado |
| `windows-arm64` | sin documentar | sin documentar en extensiones |
| `linux-x64` | **sin documentar** (cliente en beta) | **sin documentar** (app en preview) |
| `linux-arm64` | **sin documentar** (cliente en beta) | **sin documentar** (app en preview) |

Lo que este paquete **hace**: dejar los dos ejecutables en `bin/` y, en `cliente/`, la entrada del
servidor, los manifiestos que un cliente necesita y un LEEME que explica qué es cada uno, con el
nombre `campus-usc-mcp` que los paquetes de escritorio ya declaran. Y decir en voz alta lo que no:
el manifiesto lleva `instala_cliente: false` y `probado_en_cliente_real: false`, y no son adornos.

Lo que este paquete **no** hace, y es la parte que se suele dar por hecha:

- **No instala ni declara nada en la configuración de ningún cliente.** El instalador comprueba los
  hashes, copia a una carpeta privada de la cuenta e imprime la ruta para que la declares donde
  quieras. No escribe el fichero de configuración de nadie, ni el de la persona que ejecuta el
  instalador.
- **No hay instalación de doble clic en el lado de ChatGPT.** ChatGPT Desktop necesita **catálogo**:
  no instala una carpeta suelta ni un `.zip`. Lo que hay es el catálogo personal
  (`marketplace.json`, #38): se copia el paquete a la carpeta de plugins y el catálogo a su sitio, se
  reinicia la aplicación y se instala desde la pestaña de plugins. Eso es un catálogo de esta persona,
  no el directorio público de plugins, y no está publicado en ninguna parte.
- **El `.mcpb` sigue instalándose desde la interfaz del cliente**, y su icono y su validación contra el
  esquema oficial son de #41 y están pendientes (ver «El paquete de cliente y el `.mcpb`»).
- **En Linux manda el preview del cliente**, no el binario.

**Nada de esto se ha probado en un cliente real.** No se ha abierto Claude Desktop ni ChatGPT Desktop
con este paquete, ni se ha tocado su configuración. Lo que hay es contrato de stdio y de formato. Los
documentos, el paquete y lo que el verificador les exige están en [`docs/CLIENTES.md`](CLIENTES.md);
este documento se queda con el artefacto y su verificación.

Cómo se enchufa el binario en cada paquete de escritorio, sin tocar sus empaquetadores:

- **#41 Claude**: `python3 packaging/claude/build.py build --target macos-arm64 --runtime native
  --executable <ruta al campus-usc-mcp>` —esa orden se ejecuta en la rama de #41, no aquí, donde no
  existe el script—. El manifiesto sale con `server.type: "binary"` y
  `entry_point: server/bin/campus-usc-mcp`, sin intérprete y sin `PYTHONPATH`. Este binario ya se
  llama `campus-usc-mcp`, que es el nombre que ese camino copia.
- **#38 ChatGPT**: la entrada de `mcp.json` cambia de `python3 runtime/arranque.py` al binario de al
  lado (`${PLUGIN_ROOT}/bin/campus-usc-mcp`), que es el comando que `plataformas.json` ya declara
  como alternativo.

`campus-dist enchufe --destino <id>` imprime, en JSON, los documentos de cliente que genera este
artefacto, dónde va cada uno, las dos costuras de arriba, qué sigue siendo de #38 y de #41, y lo que no
está comprobado. Con `--version` cambia los nombres; sin él deja el hueco `<versión>` escrito, que es
más honesto que inventarse un número.

## Cómo se construye y se empaqueta

```bash
cd rust
cargo build --release --locked -p campus-cli -p campus-ui-desktop   # los dos binarios
cargo build --release --manifest-path empaquetado/Cargo.toml        # la herramienta de empaquetado

SOURCE_DATE_EPOCH=1765000000 ./empaquetado/target/release/campus-dist empaquetar \
  --mcp target/release/campus-mcp-rs \
  --ui target/release/campus-usc-ui \
  --destino macos-arm64 \
  --salida target/artefactos \
  --firma sin_firmar --notarizacion no

./empaquetado/target/release/campus-dist verificar \
  --directorio target/artefactos/campus-usc-mcp-0.1.0-macos-arm64
```

`--ui` es obligatorio: el artefacto lleva los dos componentes y no se empaqueta con uno solo. El
`--binario` de la primera versión sigue valiendo como alias de `--mcp`, para no romper los scripts que
ya lo usaban.

Si no se le pasan `--fixtures` ni `--inventario`, `verificar` **busca** el dorado
(`pilot_cases.json`) y el inventario (`tools_manifest.json`), en este orden y desde el directorio
actual: `fixtures/golden/<fichero>`, `rust/fixtures/golden/<fichero>`, junto al ejecutable en
`fixtures/golden/` y en `../fixtures/golden/`, y por último el árbol donde se compiló el crate. El
primero que exista es el que se usa. Si no hay ninguno, el error enumera todas las rutas probadas y
dice cómo fijarlas con `--fixtures` o `--inventario`: no falla leyendo un fichero que no está, falla
diciendo cuáles miró. Del dorado se usa el caso `pendiente_una_parte`, y el reloj se congela con
`CAMPUS_USC_RS_AHORA`, igual que en el piloto, con el valor que trae el campo `ahora` del dorado.
`--limite` son los segundos que se espera a cada respuesta de los binarios (20 por defecto).

Y para ver el resto de órdenes:

```bash
campus-dist destinos                          # la tabla de arriba, desde el código
campus-dist destinos --json                   # lo mismo, para un script (lo usa CI)
campus-dist enchufe --destino macos-arm64     # documentos de cliente, costuras y lo que es de #38/#41
```

## Instalación local

El instalador comprueba el sha256 **de los dos ficheros** —contra `SHA256SUMS` y contra el que
declara `artefacto.json`— antes de copiar nada, deja los dos en `bin/` de una carpeta privada de la
cuenta y escribe un recibo con las dos rutas:

| Sistema | Destino por defecto |
| --- | --- |
| macOS, Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc-mcp/<versión>/<destino>/bin/` |
| Windows | `%LOCALAPPDATA%\campus-usc-mcp\<versión>\<destino>\bin\` |

```sh
./instalar.sh                      # instala
./instalar.sh --raiz DIR           # en otra carpeta
./instalar.sh --desinstalar        # quita exactamente lo que instaló
```

```powershell
powershell -ExecutionPolicy Bypass -File .\instalar.ps1
powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Raiz C:\ruta -Desinstalar
```

Lo que el instalador **no** hace, y es una decisión: no toca la configuración de ningún cliente, no
añade nada al `PATH`, no pide permisos de administrador, no abre la ventana y no descarga nada. Al
terminar imprime la ruta de los dos binarios y recuerda que hay que declarar el servidor en el
cliente; no lo declara por su cuenta.

La desinstalación lee el recibo, borra **solo los ficheros que están dentro de su carpeta** —una ruta
de fuera se avisa y no se toca, con recibo manipulado o sin él— y solo quita las carpetas que quedan
vacías: si hay otra versión al lado, se queda. La raíz se resuelve a absoluta al instalar, para que
una `--raiz` relativa no deje un recibo que la desinstalación no sepa encontrar desde otra carpeta.

El LEEME de cada artefacto explica **solo su sistema**: un `.zip` de Windows no manda `tar -xf` y un
`.tar` de macOS no manda `Expand-Archive`. Lo sujeta la prueba
`el_leeme_solo_explica_el_sistema_de_su_artefacto`.

## El fichero manda sobre el nombre

Al empaquetar se leen los primeros bytes de **cada** ejecutable y se comprueba que el contenedor y la
arquitectura sean los del destino: Mach-O para `darwin`, ELF para `linux`, PE para `win32`, y `arm64`
o `x86_64` dentro. Si alguno no coincide, no se empaqueta nada —ni el archivo ni los ficheros de al
lado— y el error dice qué es el fichero.

`verificar` repite la comprobación leyendo el artefacto, ahora por componente. Sin ella, la
comprobación del manifiesto era circular —el manifiesto lo escribe esta misma herramienta desde su
tabla de destinos, así que compararlo con la tabla solo confirma que el fichero se escribió— y un
Mach-O podía viajar dentro de un artefacto llamado `windows-x64` con el informe en verde. Lo encontró
la revisión del piloto, no una prueba, y de ahí salen las pruebas
`un_macho_no_pasa_por_un_artefacto_de_windows` y `un_binario_de_otro_sistema_no_se_empaqueta_con_ese_nombre`.

## La interfaz de esta fase

La interfaz de esta fase es **sólo acceso y configuración**: la ventana que dice en qué estado está la
sesión, qué falta, y cómo se conecta. No es el Campus entero, no enseña notas ni encargos, y no
sustituye a la terminal ni al cliente.

- **Se abre a demanda.** La lanza una persona; el servidor MCP no la lanza nunca —ni al arrancar, ni
  al listar herramientas, ni al llamar a una— y el instalador tampoco. Son dos binarios separados a
  propósito: un servidor que vive en una terminal no arrastra un toolkit gráfico.
- **Contesta sin pantalla.** `--version` y `--resumen` imprimen y salen sin abrir ventana ni dejar
  procesos hijo; es lo que se puede comprobar en un runner sin servidor gráfico, y son dos de las 26
  comprobaciones.
- **Los instaladores son automatización, no la experiencia final.** Sirven para que un script —o el
  CI— deje los binarios en su sitio y los pueda arrancar; la experiencia de una persona es el
  instalador del cliente que use.
- **No se empaqueta cliente académico ni móvil.** No hay app móvil, ni un cliente propio del Campus,
  ni WebView: lo que se entrega son dos ejecutables nativos.

Los límites de la ventana —estados, permisos, aprobación, accesibilidad, y lo que costó elegir el
toolkit— están en [`docs/UI-NATIVA.md`](UI-NATIVA.md), que es otro documento.

## Contrato de integración

### Qué es de esta rama y qué viene de otros trabajos

| Ruta | Dueño | Notas |
| --- | --- | --- |
| `rust/empaquetado/**` | esta rama | herramienta, plantillas y pruebas; incluye el paquete de cliente |
| `rust/docs/DISTRIBUTION.md` | esta rama | este documento |
| `.github/workflows/rust-dist.yml` | esta rama | CI de distribución, sin publicación |
| `rust/crates/campus-ui-state`, `rust/crates/campus-ui-desktop` | #51, incorporados aquí | la ventana de acceso y configuración; son los crates 6 y 7 |
| `rust/crates/**` (los otros cinco), `rust/fixtures/**` | piloto (#43) | **sin tocar**; se consumen, no se copian |
| `rust/Cargo.toml` | piloto (#43), tocado aquí para los dos crates de la ventana | dos miembros y `eframe`; el `exclude` de siempre sigue igual |
| `rust/Cargo.lock` | piloto (#43) | lo mueve la incorporación de los crates de la ventana, no el empaquetado |
| `rust/parity-harness/**` | #44 | **sin tocar** |
| `packaging/**` | #38 y #41 | **no existe en esta rama**: vive en las suyas; aquí solo se describe la costura |
| `rust/docs/UI-NATIVA.md`, `rust/docs/CLIENTES.md` | otros trabajos | este documento solo los enlaza |

### Delta para el integrador

1. **`rust/Cargo.toml`**: dos miembros nuevos —`crates/campus-ui-state` y `crates/campus-ui-desktop`—
   y `eframe` en `[workspace.dependencies]` (con `glow`, sin `wgpu` y sin WebView), fijado por versión
   exacta como el resto. La línea `exclude = ["parity-harness", "empaquetado"]` **sigue haciendo falta
   tal cual**: el crate de empaquetado tiene su propio workspace y su propio `Cargo.lock`, y el del
   piloto no se mueve por eso. El workspace declara **siete** crates.
2. **`rust/empaquetado`**: la herramienta pasa a pedir **dos** binarios (`--mcp` y `--ui`, con
   `--binario` como alias del primero), escribe manifiesto de esquema 2 con `componentes` y un
   `SHA256SUMS` de dos líneas, `cliente/` con sus cuatro documentos y un `.mcpb` al lado, y `verificar`
   pasa de 10 a 26 comprobaciones. `--inventario` y `--limite` son nuevos; `--json` sigue igual.
3. **`.github/workflows/rust-dist.yml`**: compila `-p campus-cli -p campus-ui-desktop`, empaqueta con
   los dos, ejecuta la ventana sin pantalla y comprueba los dos hashes del manifiesto al recompilar.
   Pasa los dos binarios a las pruebas del crate por **`CAMPUS_DIST_BINARIO`** y **`CAMPUS_DIST_UI`**,
   y define `CAMPUS_DIST_EXIGIR_BINARIO=1` para que su ausencia sea un fallo y no una prueba omitida.
   Sube el archivo, su `.sha256`, el `.mcpb` con el suyo y los manifiestos: los patrones ya cubren lo
   que `empaquetar` deja en la carpeta.
   No publica nada, no usa secretos y no toca la configuración de ningún cliente.
4. **`rust/README.md`**: la tabla de documentos lleva la fila de este documento.

### Lo que el arnés (#44) puede dar por hecho

- **Nombres.** En el artefacto, el servidor se llama `campus-usc-mcp` (en Cargo, `campus-mcp-rs`) y la
  ventana `campus-usc-ui`; los dos están en `bin/`, con `.exe` en Windows.
- **Protocolo.** El servidor habla MCP por stdio con la revisión `2025-06-18` y anuncia exactamente
  `get_my_grades`, `list_courses`, `list_pending_work`, `simulate_grade`, en ese orden.
- **Subórdenes de la CLI.** Sin argumentos (o con `serve`) arranca el servidor; `manifest` imprime las
  herramientas en JSON con la clave `tools`; `call <herramienta> [json] [--humano]` ejecuta una;
  `doctor` dice con qué transporte y qué reloj arranca; `--version` imprime nombre y versión. Todo eso
  sin red, sin credenciales y sin abrir ventanas.
- **La ventana.** `--version` imprime `campus-usc-ui <versión>` y sale; `--resumen` imprime la
  pantalla como texto y sale, sin `DISPLAY` ni `WAYLAND_DISPLAY` y sin dejar procesos hijo. Ninguna de
  las dos abre ventana.
- **`campus-dist verificar --directorio <carpeta>`** sale con 0 si pasa, con 1 si no, y escribe una
  línea por comprobación; con `--json`, el mismo informe como objeto. Sirve para un artefacto recién
  empaquetado y para uno descomprimido.
- **El recuento «N de M».** La comprobación `herramientas en el inventario` dice cuántas anuncia el
  binario y cuántas tiene el inventario del oráculo, y el JSON lo repite en
  `herramientas_anunciadas` e `inventario.herramientas`. Hoy es «4 de 100»; el arnés puede leerlo en
  vez de escribirlo.
- **El reloj** se congela con `CAMPUS_USC_RS_AHORA`, igual que en el piloto.

### Lo que necesita CI

`rustup`, `jq`, `tar`/`Expand-Archive` y `shasum`/`sha256sum`, todo de serie en los runners. En Linux,
`campus-ui-desktop` necesita además `pkg-config`, `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev` y
`libgl1-mesa-dev` para compilar, y `libwayland-client` en tiempo de ejecución porque aquí la ventana se
ejecuta (`--resumen`). El flujo de trabajo no usa credenciales ni secretos.

## Detalles del formato que se respetan a propósito

- **tar**: ustar sin comprimir, `mtime` igual a la fecha pedida, uid/gid 0, sin `uname`/`gname`, y el
  campo de checksum con sus seis dígitos octales, un `NUL` y un espacio, como pide POSIX.
- **zip**: método «stored», sin extra fields ni comentario, atributos externos con el modo POSIX
  (`0755`/`0644`) y, si el nombre lleva algo que no es ASCII, el bit 11 marcado para que el nombre se
  lea en UTF-8 y no como CP437.
- **Fechas**: el zip usa el formato de MS-DOS (dos segundos de resolución, desde 1980); una fecha
  anterior se satura al mínimo y el tar no tiene ese límite.
- **Orden dentro del archivo**: primero los dos componentes, en el orden del manifiesto; después los
  textos —`LEEME.md`, `artefacto.json`, `SHA256SUMS` e instalador—; y al final los cuatro documentos de
  cliente, en su orden. El mismo orden en los seis destinos, para que dos empaquetados se puedan
  comparar.

## Lo que esto no demuestra y pendientes, en orden

1. **Un cliente real.** No se ha abierto el paquete en un Claude Desktop ni en un ChatGPT Desktop, ni
   se ha tocado la configuración de nadie. Es el único paso que convierte «contrato de stdio y de
   formato» en «compatibilidad con el cliente», y no se puede dar por hecho desde aquí.
2. **Firma y notarización.** No hay certificado y no se finge: ver «Firma y notarización».
3. **Las etiquetas de los runners ARM64 e Intel** (`macos-15-intel`, `windows-11-arm`,
   `ubuntu-24.04-arm`) **existen y arrancaron**: hicieron su trabajo en el run 49619755541. Lo que
   queda abierto no es si arrancan, sino que son etiquetas de GitHub y pueden cambiar: si un día
   desaparecen, ese trabajo de la matriz no arranca y lo dice con un error de runner; no se finge que el
   destino existe.
4. **La glibc de Linux.** El binario enlaza contra la glibc de Ubuntu 24.04; en una distribución más
   antigua puede faltar una versión. No se publica una variante estática.
5. **musl, si hiciera falta.** Sería otro destino `linux-*-musl`, con su propio runner y su propia fila
   en la tabla. Hoy no está, y no se anuncia.
6. **La decisión de publicar o no.** No hay *release*, ni directorio, ni envío a ningún sitio: lo que
   sube el CI es el artefacto de la ejecución y caduca en siete días. Decidir si esto se publica fijado
   por etiqueta —como quiere #30 para el Python— o se queda en artefactos de CI es una decisión que no
   toma este documento. Lo que hay aquí es una prueba reproducible de que se puede construir, no una
   entrega.
