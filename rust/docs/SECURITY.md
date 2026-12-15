# Seguridad del piloto: lo que no se toca

Este documento existe porque el piloto es una migración de una herramienta que maneja datos de un
alumno real. El criterio es sencillo: **el piloto no accede a la cuenta de nadie.** Tiene el
mecanismo para guardar una sesión en el llavero del sistema —eso cambió en esta fase— pero el
binario que se distribuye no obtiene ninguna: el adaptador de acceso está bloqueado a propósito.

Este documento decía antes que el piloto no usaba el llavero del sistema porque no había `keyring`.
Eso ya no es verdad y está corregido abajo: lo que hay es una dependencia nueva, un backend por
plataforma y una política que falla cerrada. El resto de la lista sigue igual.

## Lo que el piloto no hace

| Prohibido | Cómo se garantiza |
| --- | --- |
| Hablar con la USC por su cuenta | el crate tiene transporte HTTP (`reqwest` con `rustls` y las raíces dentro del binario) y **no hay ninguna fuente de credencial** en la instalación de serie: sin sesión autorizada, toda lectura privada devuelve el error del oráculo. La CI comprueba que el árbol no gane `openssl`, `native-tls`, `hyper-tls` ni `schannel`, y que sí tenga `reqwest`, `rustls` y `webpki-roots` |
| Leer cookies del navegador | no hay lector de perfiles ni de almacenes de cookies. `contrato` deja `safari_exporter` y `safari_allowed` en `false` siempre, también con opt-in |
| Iniciar sesión por una persona | no hay ningún parámetro de usuario, contraseña ni MFA: `Peticion` tiene dos campos y `Apertura` tiene cuatro. Ver [`LOGIN-OFICIAL.md`](LOGIN-OFICIAL.md) |
| Saltarse o automatizar MFA | no hay ningún camino en el código que produzca un código de segundo factor; se escribe en la web de la USC |
| Abrir navegador o ventana por su cuenta | no hay toolkit gráfico en el árbol. La ventana es una costura inyectada (`AbrirOficial`) que este crate no implementa |
| Arrancar un daemon o un servidor de red | `serve` vive mientras viva stdin; `campus-motor` es un filtro de líneas que muere al cerrarse la entrada; no hay `bind`, ni hilos de fondo, ni temporizadores |
| Tocar correo real | no hay cliente de correo ni de mensajería. La fila del correo es un estado que se lee, nunca una credencial que este crate guarde |

### El llavero: lo que sí hay, y por qué no es una grieta

La fase anterior decía «no hay `keyring`, ni acceso a Keychain/Credential Manager/Secret Service».
Hoy hay las dos cosas, y el matiz importa: **el crate sabe guardar una sesión en el llavero; el
binario de esta distribución no obtiene ninguna sesión que guardar**, porque su flujo es
`ProveedorBloqueado` y contesta `no_flow`.

Lo que sí cambia y hay que decir:

- `campus-auth` depende de `keyring = "=3.6.3"` (MIT OR Apache-2.0), con `default-features = false`
  y las features `apple-native`, `windows-native`, `linux-native-sync-persistent` y `crypto-rust`.
  En macOS entra `security-framework`, en Windows `windows-sys` y en Linux `dbus-secret-service` y
  `linux-keyutils`.
- `crypto-rust` no es un detalle de tamaño: sin esa feature, `keyring` mete OpenSSL en el árbol de
  Linux. Con ella, el `Cargo.lock` no tiene ninguna entrada `openssl` ni `openssl-sys`.
- Un llavero es un sitio del sistema operativo, con su bloqueo y su cuenta. Guardar ahí una cookie de
  sesión es mejor que guardarla en un archivo en claro, y por eso la política de serie es el llavero
  o nada. Lo que no cambia es lo de siempre: el valor no se registra, no sale en un error y no se
  formatea.
- El backend que se compiló se puede comprobar sin tocar el almacén, con
  `LlaveroSistema::backend_compilado()` y con `campus-motor --doctor`. Sirve para que un cambio de
  features no haga que «guardado» signifique «guardado en el almacén de mentira de `keyring`»: cuando
  pasa, el error lo dice con esas palabras.

## Lo que sí se escribe en disco

Corrección a la versión anterior de este documento, que decía «no hay fichero de configuración, ni
`.env`, ni caché en disco». Hay tres cosas, y ninguna es una credencial en claro en la instalación
normal:

| Fichero | Contenido | Permisos |
| --- | --- | --- |
| fichero de metadatos de la sesión | cuenta, método, vencimiento, cuándo se obtuvo. Sin secretos | `0600` / ACL cerrada |
| fichero de la generación | contador, `nonce` y motivo. Solo números y texto sin secretos | `0600` / ACL cerrada |
| fichero de marcas del almacén | el nombre de cada entrada y cuándo se escribió. Sin secretos | `0600` / ACL cerrada |
| fichero privado de credenciales | la cookie y el `sesskey` | `0600`, y **solo** si alguien pide la política `Consistente` |

La instalación de serie no escribe nunca el último: `Politica::SoloLlavero` es la política por
defecto, y un valor de `USC_CREDENTIALS_KEYRING` que no se reconozca también deja esa política. Si no
hay llavero, se falla cerrado con `keyring_unavailable` y un texto que dice qué hacer, en vez de
escribir la credencial en texto plano. La única forma de permitir el archivo es pedirlo
explícitamente con `optional`, `opcional`, `file`, `archivo`, `false` o `0`.

Los permisos los pone `campus-auth::permisos`: `0600` en archivos y `0700` en carpetas en Unix, y en
Windows el cierre de la herencia con `icacls` a la cuenta actual, sin `unsafe` propio. En Windows la
comprobación (`es_privado`) es **textual sobre la salida de `icacls`** y busca cuatro nombres de
grupo amplio; una ACL rara que no los nombre pasaría. Sirve para detectar el caso normal, no para
certificar una máquina.

## Verificación estructural, no promesa

El perfil release del workspace fija `panic = "abort"` y `strip = "symbols"`, y las dependencias
directas externas del workspace son **ocho distintas**, todas fijadas por versión exacta y con
`Cargo.lock` commiteado:

| Crate | Versión | Para qué |
| --- | --- | --- |
| `rmcp` | `=3.14.0` | servidor MCP por stdio |
| `tokio` | `=1.54.2` | runtime del transporte |
| `serde_json` | `=1.0.157` | JSON con orden de claves preservado |
| `rust_decimal` | `=1.43.0` | aritmética exacta de las notas |
| `unicode-normalization` | `=0.1.26` | NFKD para comparar nombres |
| `caseless` | `=0.2.2` | `casefold` completo |
| `thiserror` | `=2.0.21` | errores con mensaje por capa |
| `keyring` | `=3.6.3` | el llavero del sistema, con un backend por plataforma |

Ocho paquetes distintos, pero **catorce entradas** si se cuenta cada declaración de cada crate
(`campus-auth` 3, `campus-cli` 3, `campus-core` 4, `campus-protocol` 3, `campus-ui` 1), que es lo que
cuenta la CI: `serde_json` aparece en cuatro crates. Aquí se cuenta por paquete.

`keyring` es la única que entró en la fase de sesión y es la que arrastra dependencias con
`cfg(target_os)`: `security-framework` en macOS, `windows-sys` en Windows y `dbus-secret-service` más
`linux-keyutils` en Linux. `Cargo.lock` pasa de 112 a 217 paquetes: **212 externos y 5 del
workspace**, y 212 es justo el número de paquetes externos que revisa `tools/licencias.py`. El salto
es del llavero y de su cadena, no de una pila de red: el paso de `cargo tree --workspace -e normal
--locked` comprueba las dos mitades y, según el informe de validación, sale con código 0.

La CI **falla** si el árbol normal gana `reqwest`, `hyper`, `openssl`, `openssl-sys`, `native-tls`,
`rustls` o `schannel`, y en los sistemas que no son macOS también si aparece `security-framework`.
Esa crate es la API del Keychain y se permite **solo en macOS y solo como backend de `keyring`**: no
cifra tráfico ni abre sockets. La misma comprobación exige lo contrario en la otra dirección, y es la
que impide que la política se quede sin llavero sin que nadie se entere: `keyring` más el backend del
sistema tienen que estar en el árbol, o el paso falla. En Linux, `dbus-secret-service` enlaza
`libdbus-1` por FFI, así que el trabajo de Linux instala `libdbus-1-dev` y `pkg-config` antes de
compilar.

Además, `rust/tools/licencias.py` recorre **todo** el grafo resuelto —transitivas incluidas, y
también las que solo se compilan en otro sistema— y falla si un paquete se sale de una lista blanca
de identificadores SPDX. No sustituye a una revisión legal: no lee el texto de ninguna licencia, no
abre `license-file`, no mira `NOTICE` ni la licencia del código que se enlaza del sistema
(`libdbus-1`, el Keychain). Antes de distribuir un binario, alguien tiene que leerlo.

Matiz que conviene decir entero: `tokio` compila su módulo `net` porque el SDK lo usa para reabrir
las tuberías de stdin/stdout en Linux; compilar ese módulo no abre nada. El servidor no llama a
ninguna función de red ni crea ninguna tarea que lo haga, y un binario en reposo no tiene sockets ni
CPU (lo mide `tools/bench/medir.py`, que lee `cputime` en una ventana de 3 s).

### Las pruebas abren un socket, y es de loopback

`tests/idp_sintetico.rs` y `tests/soporte_idp/mod.rs` levantan un «Moodle» de juguete en
`127.0.0.1:0` y le hablan HTTP/1.1 a mano por `std::net`. Es la única red de todo el árbol de Rust, no
sale del equipo, no tiene TLS ni nombre de host, y los datos son inventados: usuario `alumno`,
contraseña `clave-de-juguete`, cuenta `4242`, cookies `ficticia-…`. La biblioteca no abre sockets; el
binario tampoco.

## Lo que hay dentro del binario

Fixtures escritos a mano y compilados con `include_str!`:

- tres cursos, cuatro eventos, dos respuestas de calificaciones y una respuesta de `site_info`;
- una cuenta sintética, `userid = 4242`, que no existe en la USC;
- una nota con la clave `token` a propósito, para demostrar que el saneado la redacta, y una URL
  con `wstoken=secreto123` a propósito, para demostrar lo mismo.

Ningún dato procede de una cuenta real y ninguno se ha copiado de una respuesta del Campus.

## `#![forbid(unsafe_code)]`

Los cinco crates lo llevan. Las dependencias no: `tokio`, `rmcp`, `serde` y `keyring` tienen su
propio código `unsafe` auditado por sus autores, y el enlace con `libdbus-1` y con el Keychain va por
ahí. Este piloto no añade ninguno: los permisos de Windows se cierran lanzando `icacls` con
`std::process::Command`, no con llamadas al sistema.

## Manejo de errores

- Un fallo de una herramienta se devuelve como resultado de error de la herramienta
  (`isError: true`) con el texto del oráculo; no se convierte en error de protocolo, porque el
  cliente tiene que poder enseñar el mensaje.
- Un nombre de herramienta desconocido no se inventa: `Unknown tool: <nombre>`.
- Ningún mensaje incluye rutas del sistema, nombres de usuario ni variables de entorno. El error de
  `keyring` es `#[non_exhaustive]` y su `Display` es suyo: no se filtra al usuario. Solo salen dos
  variantes propias, «no está disponible» (con un motivo fijo) y «falló».
- Un error de sesión es `{code, message, action}`, con códigos estables (`keyring_unavailable`,
  `no_session`, `session_expired`, `no_flow`, `needs_person`, …) y sin el valor de nada.
- Entrar y cerrar sesión toman el mismo cerrojo entre procesos sobre `<config>/sesion.json.lock`, y
  la comprobación de generación va dentro. Si el cerrojo no se consigue en cinco segundos, las dos
  **fallan cerrado** con `cancelled` y el detalle de `sesion::MOTIVO_ESTADO_OCUPADO`, sin escribir
  nada. No se aplica aquí la decisión de #40 de «escribir igual»: lo que se resucitaría es una sesión
  que alguien acaba de cerrar.

## Riesgos residuales conocidos

El informe de validación [`AUDIT-AUTH.md`](AUDIT-AUTH.md) es el documento que recoge la ejecución
real y los hallazgos con su severidad. A fecha de esta pasada quedan **dos abiertos, los dos de
severidad baja**, y ninguno es un secreto expuesto:

| Id | Qué es | Alcance real |
| --- | --- | --- |
| R-1 | con `USC_CREDENTIALS_KEYRING=optional`, una **lectura** puede adoptar una copia en claro en el llavero fuera del cerrojo del estado, así que una cookie puede volver después de un cierre | inalcanzable con la política de serie: `leer_con_peticion` corta antes de `adoptar`. Hace falta pedir la política `Consistente`, tener una copia en claro con marca más nueva y solapar la lectura con el cierre. Sin prueba que lo ejercite |
| H-6 | un aviso de `rustdoc` en `campus-core/src/html.rs:9`, preexistente y de otro crate | no afecta a compilar, ni a distribuir, ni a la seguridad; `cargo doc` sale con código 0 |

Los cinco hallazgos anteriores (H-1 a H-5) están **cerrados** y verificados en el código: la prueba
que estaba en rojo, la sesión que podía resucitar tras revocar o cerrar, el TOCTOU al apartar un
cerrojo abandonado, el aviso de rotación dado antes de comprobar la generación, y los permisos de
más que dejaba `--pruebas`. El detalle, con `fichero:línea`, está en el informe.

Lo que este documento no puede afirmar, y el informe dice en su sección 7: ningún llavero real se ha
leído ni escrito, Windows y Linux no se han ejecutado, la exclusión mutua entre procesos se prueba
con dos instancias en un proceso y no con dos procesos, y la CI no se ha visto correr.

## Qué revisar antes de aprobar la fase 2

Cuando el transporte pase a hablar con el Campus:

1. **La decisión de la pila TLS.** El paso de CI prohíbe `rustls` hoy. Cuando entre el transporte
   HTTP con `rustls` (rama `rust/academic-http`), ese paso **fallará a propósito** hasta que alguien
   decida y justifique qué se permite. No se afloja sin argumento.
2. Que el token nunca aparezca en logs, ni en `Debug`, ni en un mensaje de error. En el oráculo eso
   se consigue silenciando `httpx`/`httpcore`; en Rust, no derivando `Debug` sobre la credencial y
   redactando en el saneado (que ya está portado y probado).
3. Que el saneado de resultados siga aplicándose **antes** de que el JSON llegue al agente, con sus
   tests de redacción de URL y de claves.
4. Que las escrituras no existan hasta que el modelo de confirmación esté portado y probado con
   dobles de prueba: hoy `writes.enabled` va en `false` a propósito.
5. Que las fixtures reales estén anonimizadas y revisadas una a una antes de entrar al repositorio.
6. Que el llavero real se pruebe en los tres sistemas antes de prometer que guarda. Hoy se comprueba
   que el backend está compilado; que lea y escriba, solo lo prueba un doble.

El reparto de responsabilidades del acceso interactivo —qué hace la aplicación, qué haces tú y qué no
hace nadie— está en [`LOGIN-OFICIAL.md`](LOGIN-OFICIAL.md). El estado técnico, en
[`AUTH-SESION.md`](AUTH-SESION.md).
