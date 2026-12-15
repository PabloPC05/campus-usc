# Distribución nativa del piloto Rust

Cómo se convierte lo que compila el workspace consolidado en un artefacto que alguien pueda
descargar, comprobar, instalar y desinstalar en macOS, Windows y Linux — y, sobre todo, **qué está
medido y qué no**.

Lo que hay aquí es empaquetado, no motor: no implementa ninguna herramienta, no habla con la USC y
no duplica la lógica de `crates/`. Llama a los binarios, los mide y comprueba lo mismo que comprueban
las pruebas del piloto.

## Qué lleva el paquete

El workspace consolidado tiene tres binarios. El paquete lleva **dos**, con su nombre real de Cargo:

| Binario | Papel | Qué es |
| --- | --- | --- |
| `campus-mcp-rs` | `servidor-mcp` | el servidor MCP por stdio: las cuatro herramientas de solo lectura del piloto |
| `campus-fuentes` | `cli-fuentes` | la CLI de fuentes públicas: inventario, iCalendar, catálogo, planes, horarios, exámenes y búsqueda en páginas guardadas |

Y **no** lleva `campus-usc-ui`, la ventana. No es un olvido: abre una ventana, no habla por stdio, no
entra en el contrato que este artefacto verifica, y sin firma ni notarización un paquete de escritorio
no es algo que se pueda entregar (ver `docs/MIGRATION-PRIORITIES.md`). Su CI es `rust.yml`, no este.

La exclusión no está solo escrita: está en la tabla del código (`FUERA_DEL_PAQUETE`), se imprime en el
manifiesto (`fuera_del_paquete`), se repite en el LEEME de cada artefacto y la comprueban tres cosas
distintas:

- `empaquetar --binario …/campus-usc-ui` **falla** y el error dice qué es y por qué no viaja;
- `verificar` comprueba que no esté dentro de la carpeta desplegada;
- si alguien lo mete a mano, la verificación sale en rojo (prueba
  `la_ventana_dentro_del_paquete_no_pasa_la_verificacion`).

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

«Sin documentar» no habla del binario: habla de que el fabricante del cliente no publica que su
aplicación cargue un servidor MCP local en ese destino. El binario se construye y se prueba; el
cliente no se promete. Son dos columnas distintas y en los informes van separadas.

`macos-x64` es el destino que el motor Python no puede resolver por falta de ruedas: aquí no hay
ruedas, el binario nativo cubre Intel sin depender de nadie.

Los identificadores, las plataformas y las máquinas son los mismos que usan los paquetes de escritorio
de #38 y #41 —que **no están en este repositorio**—. Esta tabla añade el triple de Rust y el runner.

## Qué se ha medido, y con qué versión del paquete

Hay dos medidas distintas en la historia de este documento y conviene no mezclarlas.

### La medida anterior a la consolidación (un solo binario)

Los seis destinos se construyeron, empaquetaron y verificaron en sus propios runners cuando el paquete
llevaba **un** binario (`campus-usc-mcp`, 2.177.792 bytes en `macos-arm64`, `rustc 1.100.1`, fecha
`1765000000`). Aquellos números están obsoletos desde que el workspace tiene HTTP y tres binarios:
siguen sirviendo para saber **qué** se comprobó, no como cifra de hoy. Lo que se comprobó entonces:

| Cosa | Resultado | Cómo se comprobó |
| --- | --- | --- |
| Empaquetado reproducible | **Sí**: dos ejecuciones dan el mismo sha256 del archivo | `empaquetar` dos veces, misma fecha → mismo `.sha256` |
| Recompilación reproducible | **Sí, en el mismo directorio y en los seis destinos** | `cargo clean -p <crate>` y volver a construir |
| Windows sin `/Brepro` | **No reproduce**: `8a2421f6…` y `0250025d…` en dos enlaces del mismo código | Dos compilaciones en el runner de Windows |
| Windows con `/Brepro` | **Sí reproduce**: el mismo sha256 dos veces | `-C link-arg=/Brepro` en la matriz, medido |
| Extracción con `tar` | **Sí**: `tar -xf` deja el binario con `0755` | `tar -tf`, `tar -xf`, `ls -l` |
| Extracción con `unzip` | **Sí**: `unzip -t` no encuentra errores | `unzip -t`, `unzip -l` del `.zip` de Windows |
| sha256 propio frente al del sistema | **Coinciden** | `shasum -a 256 -c` sobre el `.sha256` y sobre `SHA256SUMS` |
| Contrato stdio del artefacto | **Pasa**: saludo `2025-06-18`, 4 herramientas en orden, llamada igual al dorado, cierre con 0 | `campus-dist verificar` |
| Arquitectura del fichero | **Se lee del ejecutable**: un Mach-O no se empaqueta como `windows-x64` | `binario::describir` + `comprobar` |
| Instalar y desinstalar | **Limpio**: el recibo se lleva sus ficheros y no queda carpeta | `instalar.sh` y `instalar.sh --desinstalar` |

### La medida de ahora (dos binarios), en esta máquina

En local (macOS arm64, `rustc 1.100.1`, fecha `1765000000`) el paquete de dos binarios sale así:

| Cosa | Valor |
| --- | --- |
| Artefacto | `campus-usc-0.1.0-macos-arm64.tar`, 3.451.392 bytes |
| sha256 del artefacto | `bba68ba294b22b596e9ab06c640bb26de67cf340994cde8aa93caa6bc80e531a` |
| `campus-mcp-rs` | 2.447.904 bytes, `64b173d22aa01a1eb87f121336834be9041a97899355e486668cbc8574dc65be` |
| `campus-fuentes` | 983.280 bytes, `269c49c7bc40768c1c0314015c4eb48d62d4298e6aff51c0ad93c0e1013b3ba0` |
| `campus-dist verificar` | **18 comprobaciones, 0 fallos** |
| Contrato stdio | protocolo `2025-06-18`, 3 líneas JSON-RPC, cierre limpio en 12 ms |
| Inventario de la CLI | `campus-fuentes 0.1.0, 9 fuentes en el inventario` |
| `shasum -a 256 -c SHA256SUMS` | los dos binarios `OK` |
| Instalar, ejecutar los dos y desinstalar | limpio: no queda carpeta |

Esos sha256 son de un directorio de trabajo concreto y **no se reproducen en otro** en macOS (ver
más abajo, `LC_UUID`): sirven para esta máquina y para esta fecha, no como valor de referencia. Lo que
sí vale en cualquier sitio es la forma del artefacto, la lista de binarios y las comprobaciones.

**Lo que esta máquina no puede medir:** `windows-x64`, `windows-arm64`, `linux-x64`, `linux-arm64` y
`macos-x64` se construyen y se verifican en sus propios runners de CI, y aquí no se ejecutan. Tampoco
se puede empaquetar un binario de otro sistema: `empaquetar` lee la cabecera y se niega, así que lo que
hay medido en local es un destino, el de esta máquina. Lo que los otros cinco tienen —qué ficheros,
con qué nombre, con qué extensión y con qué línea en `SHA256SUMS`— se comprueba en las pruebas de la
tabla, que recorren los seis sin compilar para los seis.

### La única divergencia medida, y por qué se cuenta

Dos compilaciones del mismo código en **directorios distintos** no dan el mismo sha256 en macOS:
difieren 48 bytes. No es el código: son los 16 bytes del `LC_UUID` que inserta el enlazador de Apple
más los 32 del hash de la firma ad-hoc que dyld exige en arm64. Todo lo demás —secciones, cadenas,
tamaño— es idéntico.

Se probó `-C link-arg=-Wl,-no_uuid` para quitarlo: **no sirve**. El binario resultante no arranca
(`dyld: missing LC_UUID load command`). Así que la reproducibilidad se afirma donde es cierta —misma
máquina, mismo directorio de trabajo, misma orden— y no donde no lo es.

En **Windows** hay un segundo motivo, y está medido: sin banderas, dos compilaciones del mismo código
en el mismo directorio daban binarios distintos (`8a2421f6…` y `0250025d…`), porque el enlazador de
MSVC incrusta en el ejecutable la firma de un PDB que se genera en cada enlace. Con
`-C link-arg=/Brepro` —que `rustc` **no** pone por su cuenta: `strings "$(rustc --print sysroot)/bin/rustc"
| grep -c Brepro` da 0— las dos compilaciones dan el mismo número. Quien compile a mano para Windows y
quiera el mismo sha256 necesita la misma bandera. La matriz de CI la sigue llevando en los dos destinos
de Windows, y el trabajo lo comprueba recompilando **los dos** binarios.

Las cabeceras del archivo llevan fecha fija (`--epoch`, por defecto `SOURCE_DATE_EPOCH` o 1980-01-01),
de modo que el contenido del `.tar`/`.zip` no depende del reloj. Se comprobó que `SOURCE_DATE_EPOCH`
no cambia el binario: solo la fecha de los ficheros del archivo.

## Cómo se construye y se empaqueta

```bash
cd rust
cargo build --release --locked                                     # los tres binarios del workspace
cargo build --release --manifest-path empaquetado/Cargo.toml       # la herramienta de empaquetado

SOURCE_DATE_EPOCH=1765000000 ./empaquetado/target/release/campus-dist empaquetar \
  --binario target/release/campus-mcp-rs \
  --binario target/release/campus-fuentes \
  --destino macos-arm64 \
  --salida target/artefactos \
  --firma sin_firmar --notarizacion no

./empaquetado/target/release/campus-dist verificar \
  --directorio target/artefactos/campus-usc-0.1.0-macos-arm64 \
  --fixtures fixtures/golden/pilot_cases.json
```

`--binario` se repite **una vez por binario del paquete**: si falta uno, `empaquetar` no escribe nada
y dice cuál falta; si sobra uno, dice qué es y por qué no viaja. El orden de los argumentos no cambia
el artefacto: dentro se escriben siempre en el orden de la tabla, con la versión que anuncian los
binarios (y si no coinciden entre ellos, no se empaqueta).

Y para ver el resto de órdenes:

```bash
campus-dist destinos              # la tabla de arriba, desde el código
campus-dist destinos --json       # lo mismo, para un script (lo usa CI)
campus-dist enchufe --destino macos-arm64   # cómo se enchufa en #38 y en #41
```

## Qué lleva el artefacto

Un `.tar` (macOS, Linux) o un `.zip` (Windows) sin comprimir, con una sola carpeta dentro:

```
campus-usc-0.1.0-macos-arm64/
  campus-mcp-rs       el servidor MCP, 0755 (en Windows, campus-mcp-rs.exe)
  campus-fuentes      la CLI de fuentes públicas, 0755 (en Windows, campus-fuentes.exe)
  LEEME.md            qué es, qué no es, qué no lleva, cómo se instala, firma y límites
  artefacto.json      el manifiesto: destino, triple, versión, binarios, tamaños, firma, protocolo
  SHA256SUMS          un hash por binario, en formato de `shasum -c`
  instalar.sh         el instalador local (instalar.ps1 en Windows)
```

El manifiesto (`esquema: 2`) lleva una lista `binarios`, en el orden en que viajan, con el nombre real,
el papel (`servidor-mcp` o `cli-fuentes`), el sha256, el tamaño y la `arquitectura` leída del propio
fichero (`Mach-O (macOS) arm64`, `ELF (Linux) x86_64`, `PE (Windows) arm64`…). Esa última columna no es
un adorno: es la única que no se puede falsear escribiendo el manifiesto.

Lleva además `fuera_del_paquete`: la lista de lo que el artefacto **no** trae, con su motivo. Hoy tiene
una entrada, `campus-usc-ui`.

Al lado del archivo, en la salida, quedan tres cosas más: `<archivo>.sha256`, el mismo manifiesto con
`sha256_archivo`, y la carpeta desplegada que se verifica. El manifiesto de dentro no puede llevar el
hash del archivo que lo contiene; el de fuera sí, y es el que se compara con una descarga.

**Sin comprimir, a propósito.** Comprimir exige una implementación de deflate: una dependencia grande
para una herramienta de desarrollo que además haría el resultado dependiente de la versión de la
librería. Un `.tar` de 3,4 MiB y un `.zip` «stored» se escriben con aritmética de bloques, salen
idénticos byte a byte y los abren las herramientas de serie de los tres sistemas. El precio es el
tamaño, y está dicho.

## El fichero manda sobre el nombre

Al empaquetar se leen los primeros bytes de **cada** ejecutable y se comprueba que el contenedor y la
arquitectura sean los del destino: Mach-O para `darwin`, ELF para `linux`, PE para `win32`, y `arm64`
o `x86_64` dentro. Si no coinciden, no se empaqueta nada y el error dice qué es el fichero.

`verificar` repite la comprobación leyendo el artefacto, binario a binario. Sin ella, la comprobación
del manifiesto era circular —el manifiesto lo escribe esta misma herramienta desde su tabla de
destinos, así que compararlo con la tabla solo confirma que el fichero se escribió— y un Mach-O podía
viajar dentro de un artefacto llamado `windows-x64` con el informe en verde. Lo encontró la revisión
del piloto, no una prueba, y de ahí salen las pruebas
`un_macho_no_pasa_por_un_artefacto_de_windows` y `un_binario_de_otro_sistema_no_se_empaqueta_con_ese_nombre`.

## Instalación local

El instalador comprueba el sha256 **de cada binario antes** de copiar nada, deja el binario en una
carpeta privada de la cuenta y escribe un recibo:

| Sistema | Destino por defecto |
| --- | --- |
| macOS, Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc/<versión>/<destino>/` |
| Windows | `%LOCALAPPDATA%\campus-usc\<versión>\<destino>\` |

```sh
./instalar.sh                      # instala los dos binarios
./instalar.sh --raiz DIR           # en otra carpeta
./instalar.sh --desinstalar        # quita exactamente lo que instaló
```

```powershell
powershell -ExecutionPolicy Bypass -File .\instalar.ps1
powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Raiz C:\ruta -Desinstalar
```

El instalador recorre la lista de binarios del paquete, y para cada uno comprueba dos fuentes: el
sha256 que el propio instalador lleva escrito y el que declara `SHA256SUMS`. Si alguna de las dos no
coincide con el fichero, no se copia **nada**; primero se comprueba todo, después se copia.

Lo que el instalador **no** hace, y es una decisión: no toca la configuración de ningún cliente, no
añade nada al `PATH`, no pide permisos de administrador y no descarga nada. Al terminar imprime las
rutas de los binarios y recuerda que hay que declararlos en el cliente; no los declara por su cuenta.
La CLI `campus-fuentes` no se declara en ningún cliente: se ejecuta a mano.

La desinstalación lee el recibo, borra **solo los ficheros que están dentro de su carpeta** —una ruta
de fuera se avisa y no se toca, con recibo manipulado o sin él— y solo quita las carpetas que quedan
vacías: si hay otra versión al lado, se queda. La raíz se resuelve a absoluta al instalar, para que
una `--raiz` relativa no deje un recibo que la desinstalación no sepa encontrar desde otra carpeta.

El LEEME de cada artefacto explica **solo su sistema**: un `.zip` de Windows no manda `tar -xf` y un
`.tar` de macOS no manda `Expand-Archive`. Lo sujeta la prueba
`las_plantillas_y_los_valores_casan_en_las_dos_direcciones`, que además comprueba que no quede ningún
hueco sin rellenar ni ningún valor sin plantilla.

## Firma y notarización: el estado real

**Sin firmar. Sin notarizar.** No hay certificado de desarrollador en este repositorio y no se ha
firmado nada; una firma de mentira daría una garantía que no existe. El manifiesto lo dice con dos
campos —`"firma": "sin_firmar"`, `"notarizacion": "no"`— y CI falla si un artefacto declara otra cosa
sin que haya certificado.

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

## Compatibilidad con clientes, con la cita

| Destino | Claude Desktop (`.mcpb`, #41) | ChatGPT Desktop (plugin, #38) |
| --- | --- | --- |
| `macos-arm64` | documentado | documentado |
| `macos-x64` | documentado (build universal del cliente) | documentado |
| `windows-x64` | documentado | documentado |
| `windows-arm64` | sin documentar | sin documentar en extensiones |
| `linux-x64` | **sin documentar** (cliente en beta) | **sin documentar** (app en preview) |
| `linux-arm64` | **sin documentar** (cliente en beta) | **sin documentar** (app en preview) |

Cómo se enchufa el servidor en cada paquete, sin tocar sus empaquetadores. **Ninguno de los dos
empaquetadores está en este repositorio**: esto describe la costura para cuando lleguen, no una orden
que se pueda ejecutar desde aquí.

- **#41 Claude**: `python3 packaging/claude/build.py build --target macos-arm64 --runtime native
  --executable <ruta al campus-mcp-rs>`. El manifiesto sale con `server.type: "binary"` y
  `entry_point: server/bin/campus-mcp-rs`, sin intérprete y sin `PYTHONPATH`.
- **#38 ChatGPT**: la entrada de `mcp.json` cambia de `python3 runtime/arranque.py` al binario de al
  lado (`${PLUGIN_ROOT}/bin/campus-mcp-rs`).

`campus-dist enchufe --destino <id>` imprime esas dos costuras en JSON para copiarlas, y dice también
que la CLI no se enchufa en ningún cliente.

Lo que **no** cambia al usar un binario nativo: ChatGPT Desktop sigue necesitando **catálogo**
(`marketplace.json`) — no hay instalación de una carpeta suelta ni de un `.zip`, y por tanto **no hay
doble clic** donde el cliente exige catálogo; Claude Desktop sigue instalando desde su interfaz, y el
paquete sigue sin firmar; en Linux manda el preview del cliente, no el binario.

## Lo que esto no demuestra

- **No se ha instalado en un Claude Desktop ni en un ChatGPT Desktop reales.** No se ha tocado la
  aplicación ni la configuración de nadie. Todo lo de arriba es contrato de stdio y de formato.
- **Windows y Linux se han ejecutado en los runners de CI, no en esta máquina.** Allí se descomprime,
  se verifica el contrato stdio, se instala, se arranca desde la carpeta instalada, se desinstala y se
  recompila para comparar. Lo que sigue sin hacerse es abrirlo en un cliente real.
- **De los seis destinos, en esta máquina solo se ha empaquetado el suyo.** Los otros cinco no se
  pueden empaquetar aquí: el fichero tiene que ser del destino.
- **Los runners ARM64 e Intel** (`macos-15-intel`, `windows-11-arm`, `ubuntu-24.04-arm`) son las
  etiquetas que ya usa #38. Si no están disponibles para el repositorio, ese trabajo de la matriz no
  arranca y lo dice con un error de runner; no se finge que el destino existe.
- **Linux enlaza contra la glibc de Ubuntu 24.04.** En una distribución más antigua puede faltar una
  versión de glibc. No se publica una variante musl; si hace falta, es otra decisión de distribución.
- **Nada se publica.** No hay *release*, ni directorio, ni firma, ni envío a ningún sitio: los
  artefactos son de la ejecución de CI y caducan en siete días.

## Lo que cambió al consolidarse el workspace

El paquete se escribió cuando el producto tenía un binario. La consolidación (fase 2) trajo HTTP,
`campus-fuentes` y `campus-usc-ui`, y el empaquetado se alineó así:

| Antes | Ahora | Por qué |
| --- | --- | --- |
| un binario, `--binario` una vez | dos binarios, `--binario` una vez por cada uno | el workspace tiene dos binarios que se reparten |
| dentro del artefacto, `campus-usc-mcp` (renombrado) | `campus-mcp-rs` y `campus-fuentes`, sus nombres de Cargo | el renombre existía solo para los paquetes de #38/#41, que no están aquí; lo que se compila es lo que se entrega |
| paquete y carpeta `campus-usc-mcp-<v>-<destino>` | `campus-usc-<v>-<destino>` | el paquete ya no es solo el servidor MCP |
| raíz de instalación `…/campus-usc-mcp/` | `…/campus-usc/` | lo mismo; nada se ha publicado, así que no hay instalación que quede huérfana |
| manifiesto `esquema: 1`, con `sha256`/`bytes`/`contenido` | `esquema: 2`, con `binarios` y `fuera_del_paquete` | un solo ejecutable ya no describe el artefacto |
| `SHA256SUMS` con una línea | una línea por binario | el instalador recorre la lista y comprueba cada uno |
| CI: «el árbol de dependencias del piloto sigue sin red», prohibía `reqwest`/`rustls` | «no lleva la pila TLS del sistema», exige `reqwest`/`rustls`/`webpki-roots` | la fase 2 metió el cliente HTTP: la regla vieja habría dejado el trabajo en rojo por tener lo que el producto pide |

Lo que **no** cambió: los seis destinos, la matriz de tres sistemas con `/Brepro` en los dos Windows,
la verificación por stdio, ni la decisión de no firmar y no publicar.

## Contrato de integración

### Qué hay en esta rama y de quién es

| Ruta | Dueño | Notas |
| --- | --- | --- |
| `rust/empaquetado/**` | esta rama | herramienta, plantillas y pruebas |
| `rust/docs/DISTRIBUTION.md` | esta rama | este documento |
| `.github/workflows/rust-dist.yml` | esta rama | CI de distribución, sin publicación |
| `rust/crates/**`, `rust/fixtures/**` | piloto (#43) | **sin tocar**; se consumen, no se copian |
| `rust/Cargo.toml` | piloto (#43) | **una línea**: `exclude = ["empaquetado"]` |
| `rust/Cargo.lock` | piloto (#43) | **sin tocar**: el crate de empaquetado tiene su propio `Cargo.lock` |
| `packaging/**` | #38 y #41 | **no está en este repositorio**; este trabajo solo describe la costura |

### Lo que el arnés (#44) puede dar por hecho

- El artefacto lleva dos binarios con su nombre de Cargo: `campus-mcp-rs` (el servidor) y
  `campus-fuentes` (la CLI). No hay ningún `campus-usc-mcp`.
- El servidor habla MCP por stdio con la revisión `2025-06-18` y anuncia exactamente `get_my_grades`,
  `list_courses`, `list_pending_work`, `simulate_grade`, en ese orden.
- `campus-dist verificar --directorio <carpeta> --fixtures <dorado>` sale con 0 y escribe un informe
  con una línea por comprobación (hoy 18); con `--json`, el mismo informe como objeto. Sirve para un
  artefacto recién empaquetado y para uno descomprimido.
- El reloj se congela con `CAMPUS_USC_RS_AHORA`, igual que en el piloto; el verificador lo toma del
  campo `ahora` del dorado.

### Lo que necesita CI

Nada nuevo: `rustup`, `jq`, `tar`/`Expand-Archive` y `shasum`/`sha256sum`, todo de serie en los
runners. El flujo de trabajo no usa credenciales ni secretos.

## Detalles del formato que se respetan a propósito

- **tar**: ustar sin comprimir, `mtime` igual a la fecha pedida, uid/gid 0, sin `uname`/`gname`, y el
  campo de checksum con sus seis dígitos octales, un `NUL` y un espacio, como pide POSIX.
- **zip**: método «stored», sin extra fields ni comentario, atributos externos con el modo POSIX
  (`0755`/`0644`) y, si el nombre lleva algo que no es ASCII, el bit 11 marcado para que el nombre se
  lea en UTF-8 y no como CP437.
- **Fechas**: el zip usa el formato de MS-DOS (dos segundos de resolución, desde 1980); una fecha
  anterior se satura al mínimo y el tar no tiene ese límite.

## Pendientes, en orden

1. Probar un `.mcpb` de #41 montado sobre este binario y abrirlo en un Claude Desktop, con permiso de
   la persona dueña de la máquina. Es el único paso que convierte «contrato de stdio» en
   «compatibilidad con el cliente», y no se puede dar por hecho desde aquí.
2. Decidir la firma: certificado de Apple y de Windows, secretos en CI, y actualizar el manifiesto y la
   comprobación de «no presume de firma».
3. Decidir cuándo la ventana (`campus-usc-ui`) entra en el paquete: exige firma y notarización, un
   destino con pantalla y una verificación que no sea la de stdio. Mientras no se decida, se queda
   fuera y se dice.
4. Si Linux tiene que llegar a distribuciones con glibc vieja, añadir un destino `linux-*-musl`
   (estático) con su propio runner y su propia fila en la tabla.
5. Decidir si los artefactos se publican en una *release* fijada por etiqueta (como quiere #30 para el
   Python) o se quedan en artefactos de CI. Hoy caducan en siete días: lo que hay en este PR es una
   prueba reproducible de que se pueden construir, no una entrega.
