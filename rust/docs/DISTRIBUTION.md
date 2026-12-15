# Distribución nativa del piloto Rust

Cómo se convierte el binario del piloto en un artefacto que alguien pueda descargar, comprobar,
instalar y desinstalar en macOS, Windows y Linux — y, sobre todo, **qué está medido y qué no**.

Lo que hay aquí es empaquetado, no motor: no implementa ninguna herramienta, no habla con la USC y
no duplica la lógica de `crates/`. Llama al binario, lo mide y comprueba lo mismo que comprueban las
pruebas del piloto.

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

«Sin documentar» no habla del binario: habla de que el fabricante del cliente no publica que su
aplicación cargue un servidor MCP local en ese destino. El binario se construye y se prueba; el
cliente no se promete. Son dos columnas distintas y en los informes van separadas.

`macos-x64` es el destino que el motor Python no puede resolver por falta de ruedas (#41). Aquí no
hay ruedas: el binario nativo cubre Intel sin depender de nadie.

## Qué se ha medido, y cómo

Los seis destinos se han construido, empaquetado y verificado en sus propios runners, y el
`SHA256SUMS` conjunto comprobó los seis archivos. Estos son los artefactos que salieron
(`rustc 1.100.1`, piloto `0.1.0`, fecha `1765000000`):

| Destino | Bytes del binario | sha256 |
| --- | --- | --- |
| `macos-arm64` | 2.177.792 | `a42dbaae7df0671ffc4d476921daf516ef0a261bda0dbb90cafe04b281714736` |
| `macos-x64` | 2.362.264 | `6f4b4dd80d8d9c3fb906567cfb0e59fe72b351af6f63e94cf1b9f84dfcdb1a4c` |
| `windows-x64` | 2.218.496 | `49ac9ec68ccf2567edeb4cd6fa96661f2e6edb0e3465e8039f26d642ef2f71e7` |
| `windows-arm64` | 1.995.776 | `7bf106f03eef505094a4c48c8c3b1055d15fe3ad1e6014016a5417184bc39876` |
| `linux-x64` | 2.590.352 | `c165676d34dd26123c3171b0780c3e66502a99e5fbf8363f4311a37a81abf503` |
| `linux-arm64` | 2.300.064 | `d7d9e2cc6b920992c14bc065035421eee7825201eea6196e7a129c9510e118e2` |

Y esto es lo que se comprobó, en local (macOS arm64) y en los seis runners:

| Cosa | Resultado | Cómo se comprobó |
| --- | --- | --- |
| Empaquetado reproducible | **Sí**: dos ejecuciones dan el mismo sha256 del archivo | `empaquetar` dos veces, misma fecha → mismo `.sha256` |
| Recompilación reproducible | **Sí, en el mismo directorio y en los seis destinos**: borrar `campus-cli`, recompilar → mismo sha256 | `cargo clean -p campus-cli` y volver a construir |
| Windows sin `/Brepro` | **No reproduce**: `8a2421f6…` y `0250025d…` en dos enlaces del mismo código | Dos compilaciones en el runner de Windows |
| Windows con `/Brepro` | **Sí reproduce**: `49ac9ec6…` dos veces y el manifiesto | `-C link-arg=/Brepro` en el matriz, medido |
| Extracción con `tar` | **Sí**: `tar -xf` deja el binario con `0755` | `tar -tf`, `tar -xf`, `ls -l` |
| Extracción con `unzip` | **Sí**: `unzip -t` no encuentra errores y lista los cinco ficheros con su fecha fija | `unzip -t`, `unzip -l` del `.zip` de Windows |
| sha256 propio frente al del sistema | **Coinciden** | `shasum -a 256 -c` sobre el `.sha256` y sobre `SHA256SUMS` |
| Contrato stdio del artefacto | **Pasa**: saludo `2025-06-18`, 4 herramientas en orden, llamada igual al dorado, cierre con 0 en 11 ms | `campus-dist verificar` (10 comprobaciones) |
| Arquitectura del fichero | **Se lee del ejecutable**: `Mach-O (macOS) arm64`; un Mach-O no se empaqueta como `windows-x64` | `binario::describir` + `comprobar` |
| Herramientas reales | `tar -tf` listan y `unzip -t` no encuentra errores (lo comprueban las pruebas de `cargo test`) | `tar_lee_el_archivo`, `unzip_verifica_el_archivo` |
| Instalar y desinstalar | **Limpio**: el recibo se lleva sus tres ficheros y no queda carpeta | `instalar.sh` y `instalar.sh --desinstalar` |
| Tamaño del binario | 2.177.792 bytes (2,08 MiB) | `ls -l` |

### La única divergencia medida, y por qué se cuenta

Dos compilaciones del mismo código en **directorios distintos** no dan el mismo sha256 en macOS:
difieren 48 bytes. No es el código: son los 16 bytes del `LC_UUID` que inserta el enlazador de Apple
más los 32 del hash de la firma ad-hoc que dyld exige en arm64. Todo lo demás —secciones, cadenas,
tamaño— es idéntico.

Se probó `-C link-arg=-Wl,-no_uuid` para quitarlo: **no sirve**. El binario resultante no arranca
(`dyld: missing LC_UUID load command`). Así que la reproducibilidad se afirma donde es cierta —misma
máquina, mismo directorio de trabajo, misma orden— y no donde no lo es. Cualquier persona que
reconstruya en su propio directorio obtendrá el mismo tamaño y los mismos contenidos, y un sha256
distinto en macOS; en Linux y Windows el flujo de trabajo lo mide por destino y lo dirá con sus
números, no con esta suposición.

En **Windows** había un segundo motivo, y también está medido: sin banderas, dos compilaciones del
mismo código en el mismo directorio daban binarios distintos (`8a2421f6…` y `0250025d…`), porque el
enlazador de MSVC incrusta en el ejecutable la firma de un PDB que se genera en cada enlace. Con
`-C link-arg=/Brepro` —que `rustc` **no** pone por su cuenta: `strings "$(rustc --print sysroot)/bin/rustc"
| grep -c Brepro` da 0— las dos compilaciones dan `49ac9ec6…`, el mismo número que declara el
manifiesto. Quien compile a mano para Windows y quiera el mismo sha256 necesita la misma bandera.

Las cabeceras del archivo llevan fecha fija (`--epoch`, por defecto `SOURCE_DATE_EPOCH` o 1980-01-01),
de modo que el contenido del `.tar`/`.zip` no depende del reloj. Se comprobó que `SOURCE_DATE_EPOCH`
no cambia el binario: solo la fecha de los ficheros del archivo.

## Cómo se construye y se empaqueta

```bash
cd rust
cargo build --release --locked                                   # el binario del piloto
cargo build --release --manifest-path empaquetado/Cargo.toml      # la herramienta de empaquetado

SOURCE_DATE_EPOCH=1765000000 ./empaquetado/target/release/campus-dist empaquetar \
  --binario target/release/campus-mcp-rs \
  --destino macos-arm64 \
  --salida target/artefactos \
  --firma sin_firmar --notarizacion no

./empaquetado/target/release/campus-dist verificar \
  --directorio target/artefactos/campus-usc-mcp-0.1.0-macos-arm64 \
  --fixtures fixtures/golden/pilot_cases.json
```

Y para ver el resto de órdenes:

```bash
campus-dist destinos              # la tabla de arriba, desde el código
campus-dist destinos --json       # lo mismo, para un script (lo usa CI)
campus-dist enchufe --destino macos-arm64   # cómo se enchufa en #38 y en #41
```

## Qué lleva el artefacto

Un `.tar` (macOS, Linux) o un `.zip` (Windows) sin comprimir, con una sola carpeta dentro:

```
campus-usc-mcp-0.1.0-macos-arm64/
  campus-usc-mcp      el binario, 0755 (en Windows, campus-usc-mcp.exe)
  LEEME.md            qué es, qué no es, cómo se instala, firma y límites
  artefacto.json      el manifiesto: destino, triple, versión, sha256, tamaño, firma, protocolo
  SHA256SUMS          el hash del binario, en formato de `shasum -c`
  instalar.sh         el instalador local (instalar.ps1 en Windows)
```

El manifiesto lleva `arquitectura` (`Mach-O (macOS) arm64`, `ELF (Linux) x86_64`, `PE (Windows)
arm64`…), leída del propio fichero al empaquetar. No es un adorno: es la única columna que no se puede
falsear escribiendo el manifiesto.

Al lado del archivo, en la salida, quedan tres cosas más: `<archivo>.sha256`, el mismo manifiesto con
`sha256_archivo`, y la carpeta desplegada que se verifica. El manifiesto de dentro no puede llevar el
hash del archivo que lo contiene; el de fuera sí, y es el que se compara con una descarga.

**Sin comprimir, a propósito.** Comprimir exige una implementación de deflate: una dependencia grande
para una herramienta de desarrollo que además haría el resultado dependiente de la versión de la
librería. Un `.tar` de 2 MiB y un `.zip` «stored» se escriben con aritmética de bloques, salen
idénticos byte a byte y los abren las herramientas de serie de los tres sistemas. El precio es el
tamaño, y está dicho.

## El fichero manda sobre el nombre

Al empaquetar se leen los primeros bytes del ejecutable y se comprueba que el contenedor y la
arquitectura sean los del destino: Mach-O para `darwin`, ELF para `linux`, PE para `win32`, y `arm64`
o `x86_64` dentro. Si no coinciden, no se empaqueta nada y el error dice qué es el fichero.

`verificar` repite la comprobación leyendo el artefacto. Sin ella, la comprobación del manifiesto era
circular —el manifiesto lo escribe esta misma herramienta desde su tabla de destinos, así que
compararlo con la tabla solo confirma que el fichero se escribió— y un Mach-O podía viajar dentro de
un artefacto llamado `windows-x64` con el informe en verde. Lo encontró la revisión del piloto, no
una prueba, y de ahí salen las pruebas `un_macho_no_pasa_por_un_artefacto_de_windows` y
`un_binario_de_otro_sistema_no_se_empaqueta_con_ese_nombre`.

## Instalación local

El instalador comprueba el sha256 **antes** de copiar nada, deja el binario en una carpeta privada de
la cuenta y escribe un recibo:

| Sistema | Destino por defecto |
| --- | --- |
| macOS, Linux | `${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc-mcp/<versión>/<destino>/` |
| Windows | `%LOCALAPPDATA%\campus-usc-mcp\<versión>\<destino>\` |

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
añade nada al `PATH`, no pide permisos de administrador y no descarga nada. Al terminar imprime la
ruta del binario y recuerda que hay que declararlo en el cliente; no lo declara por su cuenta.

La desinstalación lee el recibo, borra **solo los ficheros que están dentro de su carpeta** —una ruta
de fuera se avisa y no se toca, con recibo manipulado o sin él— y solo quita las carpetas que quedan
vacías: si hay otra versión al lado, se queda. La raíz se resuelve a absoluta al instalar, para que
una `--raiz` relativa no deje un recibo que la desinstalación no sepa encontrar desde otra carpeta.

El LEEME de cada artefacto explica **solo su sistema**: un `.zip` de Windows no manda `tar -xf` y un
`.tar` de macOS no manda `Expand-Archive`. Lo sujeta la prueba
`el_leeme_solo_explica_el_sistema_de_su_artefacto`.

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

Cómo se enchufa el binario en cada paquete, sin tocar sus empaquetadores:

- **#41 Claude**: `python3 packaging/claude/build.py build --target macos-arm64 --runtime native
  --executable <ruta al campus-usc-mcp>`. El manifiesto sale con `server.type: "binary"` y
  `entry_point: server/bin/campus-usc-mcp`, sin intérprete y sin `PYTHONPATH`. Este binario ya se
  llama `campus-usc-mcp`, que es el nombre que ese camino copia.
- **#38 ChatGPT**: la entrada de `mcp.json` cambia de `python3 runtime/arranque.py` al binario de al
  lado (`${PLUGIN_ROOT}/bin/campus-usc-mcp`), que es el comando que `plataformas.json` ya declara
  como alternativo.

`campus-dist enchufe --destino <id>` imprime esas dos costuras en JSON para copiarlas.

Lo que **no** cambia al usar un binario nativo: ChatGPT Desktop sigue necesitando **catálogo**
(`marketplace.json`) — no hay instalación de una carpeta suelta ni de un `.zip`, y por tanto **no hay
doble clic** donde el cliente exige catálogo; Claude Desktop sigue instalando desde su interfaz, y el
paquete sigue sin firmar; en Linux manda el preview del cliente, no el binario.

## Lo que esto no demuestra

- **No se ha instalado en un Claude Desktop ni en un ChatGPT Desktop reales.** No se ha tocado la
  aplicación ni la configuración de nadie. Todo lo de arriba es contrato de stdio y de formato.
- **Windows y Linux se han ejecutado, pero en los runners de CI, no en esta máquina.** Allí se
  descomprime, se verifica el contrato stdio, se instala, se arranca desde la carpeta instalada, se
  desinstala y se recompila para comparar. Eso es ejecución real en cada sistema; lo que sigue sin
  hacerse es abrirlo en un cliente real.
- **Los runners ARM64 e Intel** (`macos-15-intel`, `windows-11-arm`, `ubuntu-24.04-arm`) son las
  etiquetas que ya usa #38. Si no están disponibles para el repositorio, ese trabajo de la matriz no
  arranca y lo dice con un error de runner; no se finge que el destino existe.
- **Linux enlaza contra la glibc de Ubuntu 24.04.** En una distribución más antigua puede faltar una
  versión de glibc. No se publica una variante musl; si hace falta, es otra decisión de distribución.
- **Nada se publica.** No hay *release*, ni directorio, ni firma, ni envío a ningún sitio: los
  artefactos son de la ejecución de CI y caducan en siete días.

## Contrato de integración

### Qué hay en esta rama y de quién es

| Ruta | Dueño | Notas |
| --- | --- | --- |
| `rust/empaquetado/**` | esta rama | herramienta, plantillas y pruebas |
| `rust/docs/DISTRIBUTION.md` | esta rama | este documento |
| `.github/workflows/rust-dist.yml` | esta rama | CI de distribución, sin publicación |
| `rust/crates/**`, `rust/fixtures/**` | piloto (#43) | **sin tocar**; se consumen, no se copian |
| `rust/Cargo.toml` | piloto (#43) | **una línea**: `exclude = ["parity-harness", "empaquetado"]` |
| `rust/Cargo.lock` | piloto (#43) | **sin tocar**: el crate de empaquetado tiene su propio `Cargo.lock` |
| `packaging/**` | #38 y #41 | **sin tocar**; este trabajo solo genera la costura |

### Delta para el integrador

1. `rust/Cargo.toml`: añadir `"empaquetado"` al `exclude`. Es lo único que cambia en un fichero
   compartido; el `Cargo.lock` del piloto no se mueve y sus cinco crates siguen siendo cinco.
2. `rust/README.md`: sugerencia de fila para su tabla de documentos, si el integrador la quiere —
   `| [`docs/DISTRIBUTION.md`](docs/DISTRIBUTION.md) | cómo se empaqueta el binario para los seis destinos y qué está medido |`.
   No se ha editado ese README porque es del piloto.

### Lo que el arnés (#44) puede dar por hecho

- El binario del artefacto se llama `campus-usc-mcp` (en Cargo, `campus-mcp-rs`). Habla MCP por stdio
  con la revisión `2025-06-18` y anuncia exactamente `get_my_grades`, `list_courses`,
  `list_pending_work`, `simulate_grade`, en ese orden.
- `campus-dist verificar --directorio <carpeta> --fixtures <dorado>` sale con 0 y escribe un informe
  con una línea por comprobación; con `--json`, el mismo informe como objeto. Sirve para un artefacto
  recién empaquetado y para uno descomprimido.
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
3. Si Linux tiene que llegar a distribuciones con glibc vieja, añadir un destino `linux-*-musl`
   (estático) con su propio runner y su propia fila en la tabla.
4. Decidir si los artefactos se publican en una *release* fijada por etiqueta (como quiere #30 para el
   Python) o se quedan en artefactos de CI. Hoy caducan en siete días: lo que hay en este PR es una
   prueba reproducible de que se pueden construir, no una entrega.
