# Auditoría del correo: qué es real, qué es sintético y qué está bloqueado

Este documento es el modelo de amenazas y el inventario del correo del piloto, escrito para que un
revisor independiente pueda aprobarlo o rechazarlo leyendo el árbol y ejecutando comandos. No hay
nada aquí que no se pueda comprobar con un `grep`, un `sha256` o uno de los comandos de la sección 5.

En esta ronda **no se ha ejecutado ninguna prueba**: ni `cargo test`, ni `fmt`, ni `clippy`, ni nada
contra un servicio. Se ha leído el árbol y se ha escrito esto. Los resultados de pruebas que se citan
son los que declara `docs/CORREO-INTEGRACION.md`, y se citan como suyos.

## 0. Sobre qué árbol se ha auditado

| Dato | Valor |
| --- | --- |
| Repositorio | `campus-usc` |
| Rama | `rust/mail-completion` |
| Commit | `df5deb36b133a0a6d59e834277c7956c16cfa779` (`Correo: la procedencia se comprueba…`) |
| Árbol de trabajo | **sucio**: `Cargo.toml`, `Cargo.lock`, `crates/campus-mail/src/capacidad.rs` y `crates/campus-ui/src/lib.rs` modificados; `crates/campus-transporte/` sin versionar |
| Miembros del workspace | 7 (`rust/Cargo.toml`, campo `members`) |

`crates/campus-transporte` se está escribiendo **mientras se redacta este documento**: durante la
lectura, `envio.rs` cambió tres veces (18:56:38, 18:56:55 y 18:59 del 2026-12-15 UTC) y pasó de 739 a
744 líneas. Por eso cada afirmación sobre ese crate cita el `sha256` con el que se leyó, y las citas
llevan el texto literal de la línea para poder encontrarla aunque la numeración se mueva. Si el hash ya no coincide, el fichero ha cambiado y la cita describe
una versión anterior; las citas llevan también el texto literal de la línea para que se pueda
localizar por búsqueda aunque la numeración se haya movido.

Hashes de la instantánea auditada (`shasum -a 256`, desde `rust/`):

| Fichero | sha256 |
| --- | --- |
| `crates/campus-mail/src/motor.rs` | `27a3084c8eea604df2c8a015e173c57854c60afc558e0e80974ef44482159695` |
| `crates/campus-mail/src/http.rs` | `92cd30176406d00d7ed4a0fc8cbc2d2ab5390f7f828aa5c6b55893757d39b2e3` |
| `crates/campus-mail/src/graph.rs` | `43b014299a47c34bf678104f02528d51237b4058c143d156ddf434a2308e90c8` |
| `crates/campus-mail/src/imap.rs` | `84274fa1a4ca04b756cec4e2900f2835625f172147fb07132ee95626f1d471a2` |
| `crates/campus-mail/src/busqueda.rs` | `094fa0ca619d7bf1815592930320a4cec6953f928bf67e1602df760eb74a6354` |
| `crates/campus-mail/src/adjuntos.rs` | `bb787f7d3dd56789f97eac1946d417a009094b12bfba73bf0384b7f716f5a07c` |
| `crates/campus-mail/src/saneado.rs` | `a8159f4d8174411c7005b9befb58abc77f71f77098cf73732747b320570c47e8` |
| `crates/campus-mail/src/capacidad.rs` | `c8ff17220ec67089ee5f51194f93e93a822535a43fe24da887d0f538792271f7` |
| `crates/campus-mail/src/contrato.rs` | `22e349ae1e2b1a4ac336b5f96f7214f062191761487fd87aaad14160fd5492fd` |
| `crates/campus-mail/src/sintetico.rs` | `065cfd3bac8231633b699b1bf29d1033b0145d779e80444bbb39c2e6219ebaf9` |
| `crates/campus-transporte/src/envio.rs` | `93b22fd5da2a475625e98272adf35537a38c36f64ed97975f3aeef676b308387` (744 líneas) |
| `crates/campus-transporte/src/lib.rs` | `98aef83361fd5f617323ac8ad31207503339e0d28e2ecda4611e4ea72c5be2d4` |

## 1. Inventario: qué es sintético y qué es real

La regla de lectura es esta: **nada de este árbol ha hablado con un proveedor de correo**. Lo que hay
son datos escritos a mano, un buzón en memoria y sockets de bucle local. Lo que sigue separa las tres
cosas sin mezclarlas.

### 1.1. Lo que se prueba contra un socket de verdad, en bucle local

| Qué | Dónde | Qué se prueba de verdad | Qué no |
| --- | --- | --- | --- |
| Graph contra un HTTP mínimo | `crates/campus-mail/tests/graph_loopback.rs`, servidor en `tests/comun/mod.rs:38` (`TcpListener::bind("127.0.0.1:0")`) | bytes en el cable: URL pedida, `$select`/`$expand`/`$filter`, paginación por `@odata.nextLink`, `429`/`401`, saneado de lo que llega, adjunto a disco, y que en reposo no se abre ninguna conexión | TLS, DNS, autenticación, tenant, ni una sola respuesta real de Microsoft |
| IMAP contra un socket de verdad | `crates/campus-mail/tests/imap_loopback.rs`, mismo servidor en `tests/comun/mod.rs:217` | composición de órdenes, lectura de literales `{n}` por sus bytes, paginación por `UID`, `BODY.PEEK` (aserción en `tests/imap_loopback.rs:193-199`), hilo, y que escribir no está disponible | TLS, XOAUTH2, IDLE, y el comportamiento de un servidor IMAP real, que lee literales a su manera |

Es bucle local **sintético**: `127.0.0.1`, puerto efímero, respuestas escritas a mano. Una prueba
contra `127.0.0.1` demuestra que el adaptador compone y lee lo que dice componer y leer; no
demuestra nada sobre un servidor de la universidad.

### 1.2. Lo que se prueba contra datos en memoria

| Qué | Dónde | Naturaleza |
| --- | --- | --- |
| El contrato (7 operaciones, alias, topes, códigos) | `crates/campus-mail/src/contrato.rs` | Port del `contrato.py` de `#39`. Se compara con el oráculo por texto exacto en `tests/contrato_diferencial.rs` contra `fixtures/correo/golden_contrato.json` (94 casos, generados por `tools/correo-paridad/make_golden.py`, que saca el Python con `git show`) |
| Fixtures de correo | `fixtures/correo/correo_sintetico.json` | Copiadas de `#39` con procedencia en `fixtures/correo/PROCEDENCIA.json` (commit `2c1ca5a3…`, sha256 de origen y sha1 de las copias) |
| Buzón sintético | `crates/campus-mail/src/sintetico.rs` | `Buzon` y `Guion` en memoria: pagina, agrupa, sanea y reproduce las fixtures. No guarda nada |
| Aprobación humana | `crates/campus-mail/src/motor.rs:91` (`pub struct AprobacionHumana`) | Un valor en memoria, no un token de red, que se gasta al usarse |
| Plan y despacho de envío | `crates/campus-transporte/src/envio.rs` | Validación del mensaje de prueba, huella del plan, agenda de direcciones propias, y `EjecutorBloqueado` como ejecutor por defecto. **No hay envío** |
| Estado del módulo | `crates/campus-mail/src/capacidad.rs:177` (`pub fn estado()`) | JSON con `lectura_disponible: false` y el inventario de capacidades, todas con `disponible: false` (`capacidad.rs:100-112`) |

Todo dato personal de estas fixtures usa el dominio reservado `.test`. Lo comprueba una prueba
(`tests/contrato_diferencial.rs:319-346`, `ninguna_fixture_lleva_un_buzon_real`) y lo vuelve a
comprobar el barrido de la sección 6.

### 1.3. Lo que no existe

Esto es lo que hay que leer dos veces, porque es la mitad del asunto:

| No existe | Consecuencia | Dónde se declara |
| --- | --- | --- |
| **Canal TLS criptográfico** | No hay forma de hablar con `outlook.office365.com` ni con `graph.microsoft.com`. `crates/campus-transporte/src/tls.rs` contiene una sola línea, `//! Pendiente de implementación.` | `crates/campus-transporte/src/lib.rs:10-13`; bloqueo B-3 |
| **Canal IMAP real** | `CanalImap` no tiene implementación fuera de las pruebas (sin autenticación, sin TLS) | `crates/campus-mail/src/imap.rs:9-11` |
| **Cliente HTTP** | `ConexionHttp` no tiene implementación fuera de las pruebas | `crates/campus-mail/src/http.rs:261` |
| **SMTP o envío de Graph** | `ModoEnvio::Produccion` no se puede planificar; no hay `EjecutorEnvio` real | `crates/campus-transporte/src/envio.rs`, `planificar` rechaza producción |
| **Consentimiento del tenant** | No se ha consultado la política de la USC ni se ha hecho ningún acceso | `capacidad.rs` (`"consentimiento": "no_verificado"`); bloqueo B-1 |
| **Aplicación propia registrada** | No hay `client_id` propio, ni registro, ni se reutiliza el de otro programa | bloqueo B-2 |
| **Llavero** | El token entra por el constructor; guardarlo es de `#45` | `docs/CORREO-INTEGRACION.md`, tabla de decisiones; bloqueo B-4 |
| **Buzón** | No hay ninguna cuenta conectada, ni de Pablo ni de prueba | `docs/CORREO-MOTOR.md`, «Qué no se ha hecho» |
| **Documentación del transporte** | `crates/campus-transporte/src/lib.rs:29` remite a `docs/CORREO-TRANSPORTE.md`, que **no está en `rust/docs/`** | hallazgo F-2 |

## 2. Superficie de ataque y qué la contiene

Cada fila dice: cuál es el vector, qué lo contiene **hoy** (y con qué se comprueba), y qué lo
contendría de verdad cuando exista canal. «Hoy» casi siempre significa «no hay canal», y eso hay que
decirlo tal cual: la contención de la mitad de esta tabla es la ausencia de transporte, no el código.

### 2.1. Contenido de correo no confiable

| Vector | Qué lo contiene hoy | Hueco |
| --- | --- | --- |
| HTML activo (`script`, `iframe`, `object`, `svg`…) | `saneado.rs:117` `html_seguro`: lista blanca de 17 etiquetas (`saneado.rs:24-43`), sin un solo atributo, y contenido tirado entero para las 9 peligrosas (`saneado.rs:45-48`) | `abrir_etiqueta` corta en el primer `>` (`saneado.rs:161-192`), así que un atributo con `>` dentro deja el resto como texto. No es una etiqueta, es texto inerte: aceptable, pero conviene saberlo |
| Recursos remotos (píxel de seguimiento) | `saneado.rs:50-52`: 9 etiquetas con recurso se descartan enteras, y no se pide ninguna imagen nunca | Si algún día se pintan imágenes, falta el filtro de rangos privados: está declarado como decisión pendiente en `CORREO-INTEGRACION.md` |
| Cabeceras plegadas y RFC 2047 | `mime.rs` despliega y decodifica; probado en `mime.rs` (`las_cabeceras_se_despliegan…`) | No hay tope de longitud por cabecera: un mensaje con una cabecera de megabytes se materializa hasta el tope de 4 MiB del cuerpo, que no cubre cabeceras |
| Literales IMAP (`{n}`) | `imap.rs:571` `literales`: suma con `checked_add` (`imap.rs:598`) y descarta lo que no cabe; prueba con `{18446744073709551615}` en `imap.rs:794-800` | Un literal declarado mayor que lo recibido se recorta con `.min(bytes.len())` (`imap.rs:598`): no desborda, pero **no distingue una respuesta truncada de una completa**. Con un canal real, eso es un mensaje a medias leído como entero |
| MIME anidado | `mime.rs:22` `MAX_PROFUNDIDAD = 3`; más profundo no se recorre | No se soporta `message/rfc822` anidado (declarado en `CORREO-MOTOR.md`) |
| Cuerpo enorme | `saneado.rs:70-92`: se recorta **antes** de sanear, al tope de `LIMITES.cuerpo_bytes` (4 MiB) | Ninguno, y la propiedad está probada |

### 2.2. Rutas de adjuntos

El nombre del adjunto es dato del remitente. `adjuntos::nombre_seguro` (`adjuntos.rs:89`) se queda en
el último componente, quita controles y prohibidos, corrige 25 nombres reservados de Windows
(`adjuntos.rs:36-40`) y recorta conservando extensión. El destino se resuelve y se comprueba
(`adjuntos.rs:204-223`), se escribe con `create_new` (`adjuntos.rs:237`) y `0600` en Unix
(`adjuntos.rs:241`).

Lo que queda fuera y hay que decir:

- **No hay `O_NOFOLLOW`**, pero `create_new` implica `O_EXCL`, así que un enlace simbólico en el
  nombre destino hace fallar la escritura (`DescargaError::YaExiste`). Es suficiente, y es por
  accidente de `create_new`, no por diseño explícito.
- **TOCTOU del directorio**: se canonicaliza al abrir (`adjuntos.rs:176`) y se usa después. Si algo
  sustituye el directorio entre las dos cosas, la comprobación de padre no lo ve. En el modelo de
  amenazas esto importa poco (el atacante tendría que escribir ya en el sistema de ficheros), pero no
  es cero.
- **La descarga es explícita**: `descargar` exige `id` e índice (`adjuntos.rs:271`) y nunca se llama
  desde una búsqueda ni desde una lectura.

### 2.3. Redirecciones HTTP y fuga de `Authorization`

Esta es la parte más floja del árbol, y son tres cosas distintas que conviene no confundir:

1. **`@odata.nextLink` se sigue sin comprobar el host.** `graph.rs:274` toma la URL absoluta que
   manda el servidor (`Some(pagina) if pagina.starts_with("g:") => pagina.trim_start_matches("g:")`)
   y `graph.rs:71` le pone `Authorization: Bearer <token>` a lo que sea. Un `nextLink` que apunte a
   otro host manda el token a ese host. La prueba de bucle local lo presenta como indiferente:
   `tests/graph_loopback.rs:9-11`, «El adaptador no lo interpreta: lo devuelve como
   `siguiente_pagina` y lo pide tal cual». Es un hallazgo, no una decisión inocente.
2. **El identificador se interpola crudo en la URL.** `graph.rs:310`
   (`"me/messages/{id}?$select=…"`) y `graph.rs:357` usan el `id` que llega del cliente sin
   escapar. `contrato.rs:502-505` solo exige que sea texto no vacío. Un `id` con `?`, `&` o `../`
   reescribe la consulta o la ruta; con `/users/<otro>/messages` apunta a otro buzón. Está contenido hoy solo
   porque no hay cliente HTTP; es un fallo del adaptador, no del transporte.
3. **El contrato de la costura no dice nada de redirecciones.** `http.rs:261` y
   `CORREO-INTEGRACION.md` («mandar el pedido con sus cabeceras») no fijan política de `30x`, ni de
   tiempos de espera, ni de lista de hosts permitidos. Un `ConexionHttp` real que siga redirecciones
   reenvía el `Authorization` al destino, que es el fallo clásico. Eso tiene que estar escrito en el
   contrato **antes** de escribir el cliente.

### 2.4. Throttling

`graph.rs:79-107` traduce `401`/`403` a `sin_permiso`, `404` a `no_existe`, `429`/`503` a `throttled`
con su `Retry-After` entero (`http.rs:202-205`; una fecha HTTP devuelve `None` a propósito) y por
encima de 120 s a `limite`. Un `429` sin `Retry-After` devuelve 30 s.

Lo que hay que saber: **no se reintenta nada**. No hay bucle, ni cola, ni temporizador. La espera la
decide quien llama. Eso es lo correcto para un motor puro, pero el comentario `graph.rs:103` («se
reintenta como mucho una vez») y la cabecera `graph.rs:5-6` describen un reintento que no existe:
hallazgo F-6.

Tampoco hay limitación de ritmo en el lado del cliente: nada impide llamar en bucle. Con un canal
real, un `429` repetido es un problema de quien llama, y hoy ese «quien llama» no existe.

### 2.5. Aprobación humana de un solo uso

`AprobacionHumana` (`motor.rs:91-139`) compara por nombre de acción y se gasta con
`AtomicBool::swap` (`motor.rs:123`), así que una segunda llamada con la misma aprobación falla. Es
una garantía real **dentro de un proceso**, y es lo que impide duplicar un envío por descuido.

Lo que no es:

- **No prueba que una persona viera nada.** `emitir` es público y acepta cualquier `&'static str`
  (`motor.rs:104`); cualquiera que llame al motor puede fabricarse el permiso en una línea. La
  garantía es «el llamante pasó un valor», no «un humano lo aprobó».
- **No está ligada al contenido en el motor.** El motor aprueba una *acción*, no un mensaje.
  `crates/campus-transporte/src/envio.rs` sí ata la aprobación a la huella del plan (SHA-1 de una
  cadena canónica con longitudes por campo) y se lleva el permiso por valor, sin `Clone`. Esa es la
  pieza que hace falta, y está en un crate sin versionar.
- **No sobrevive a un reinicio, y no lo pretende**: no hay estado en disco, así que no hay nada que
  reutilizar ni que revocar.

### 2.6. Destinatarios restringidos

Aquí hay una tensión que conviene resolver antes de la prueba real:

- El **motor** admite `cc` y `cco` en un borrador: `contrato.rs:519-536` los tiene en la lista de
  claves permitidas, y `para` es una lista.
- La **restricción** (un único destinatario, dirección propia y verificada, sin copia) vive en
  `crates/campus-transporte/src/envio.rs`: `MensajeDePrueba` no tiene campo de copia, `planificar`
  admite un destinatario de la `AgendaPropia` con `verificada = true`, y `validar_direccion` rechaza
  comas, puntos y coma, espacios, controles y `: < > "` — además de las marcas `cc:` y `bcc:`.
- El **estado publicado** afirma lo segundo: `capacidad.rs` incluye `"destinatarios": "solo
  direcciones propias verificadas"` y `"aprobacion": "obligatoria"`.

Ese JSON promete una restricción que no está en el motor y que hoy solo existe en un crate sin
versionar y sin ejecutor real. Si alguien usa `campus-mail` directamente, la restricción no está.
Hallazgo F-5.

### 2.7. La prohibición de reutilizar el cliente de Thunderbird o el de otro programa

El oráculo lo hace con código: `ajustes.py` valida que el `client_id` sea un GUID y rechaza cinco
clientes públicos conocidos (`Thunderbird`, Office, Azure CLI, Azure PowerShell, OneDrive
SyncEngine), además de exigir `MCP_USC_CORREO_CLIENT_ID`.

En Rust **eso no existe**: no hay `proveedor.rs` implementado, no hay validación de identificador, y
la prohibición solo está escrita en prosa (`crates/campus-transporte/src/lib.rs:14-17`) y en el JSON
de estado (`"cliente_reutilizado": "ninguno: …"`). Mientras no haya `proveedor.rs`, la prohibición es
una intención. Se audita como contrato en el apartado 3.

### 2.8. Inyección de órdenes IMAP por saltos de línea

`busqueda::comillas` (`busqueda.rs:474-477`) escapa `\` y `"`, y **no** rechaza `\r`, `\n` ni otros
controles. Se usa para `SELECT` (`imap.rs:134`) y para los criterios de búsqueda
(`busqueda.rs:215-224`).

El nombre de carpeta puede venir de un alias `r:<nombre>` del cliente (`contrato.rs` acepta cualquier
`r:` en una búsqueda) o de la carpeta que viaja en base64 dentro del `id` (`imap.rs:209-224`). Un
`\r\n` ahí dentro es una segunda orden IMAP. Nadie lo prueba: no hay ninguna prueba con CRLF en
carpeta ni en texto de búsqueda. Hoy lo contiene que **no hay canal**, no el código. Hallazgo F-4.

## 3. Bloqueos exactos

Cada bloqueo dice qué falta, qué lo desbloquearía y cómo se comprobaría que se desbloqueó. Ninguno
se puede resolver dentro de este crate, y ninguno se resuelve improvisando.

### B-1. Consentimiento del tenant no verificado — **bloqueante para todo**

- **Qué falta**: no se ha consultado la política de la USC sobre aplicaciones de alumno con permiso
  delegado, y no se ha hecho **ningún** acceso. Estado publicado: `"consentimiento":
  "no_verificado"`.
- **Qué lo desbloquearía**: una respuesta por escrito de quien administra el tenant (o la política
  publicada) diciendo si una aplicación registrada por un alumno puede recibir `Mail.Read` /
  `IMAP.AccessAsUser.All`, y si hace falta aprobación de administrador.
- **Cómo se comprobaría**: la respuesta archivada y fechada, y una prueba con un tenant autorizado
  que devuelva `AADSTS65001`/`AADSTS90094` o un token. El código que los traduce existe en el
  oráculo (`docs/CORREO-MODULO.md`); aquí no hay código que los reciba.

### B-2. Aplicación propia sin registrar — **bloqueante**

- **Qué falta**: no hay aplicación registrada en Entra, ni `client_id` propio. No se registra ni se
  prueba contra un tenant real en esta ronda, y no se reutiliza el cliente de Thunderbird ni el de
  ningún otro programa.
- **Qué lo desbloquearía**: que Pablo registre su aplicación y decida su identificador; después,
  `proveedor.rs` con la misma regla del oráculo (GUID y rechazo de los cinco clientes ajenos) y su
  prueba.
- **Cómo se comprobaría**: `proveedor.rs` con pruebas de GUID válido, cliente ajeno rechazado y sin
  secreto de cliente; y el barrido de la sección 6 sin un solo GUID en el árbol (hoy: cero GUID, S3).

### B-3. Canal TLS criptográfico no implementado — **bloqueante técnico**

- **Qué falta**: `crates/campus-transporte/src/tls.rs` está vacío. Hace falta la costura
  `SesionTls` (versión mínima, nombre del servidor, verificación de certificado obligatoria, sin
  `STARTTLS` y sin vuelta a claro) y una implementación con una biblioteca TLS **auditada**.
- **Qué lo desbloquearía**: una decisión de dependencias. Hoy el árbol la prohíbe: el workflow
  rechaza `rustls`, `native-tls`, `openssl`, `reqwest` y `hyper`
  (`.github/workflows/rust.yml:77-83`), y `docs/SECURITY.md` lo repite. Añadir TLS es una decisión
  de fase con revisión, no un `cargo add`.
- **Cómo se comprobaría**: `cargo tree` mostraría la biblioteca elegida; y una prueba de canal que
  falle si se acepta un certificado inválido, si se negocia por debajo de la versión mínima o si el
  nombre del servidor no coincide.

### B-4. Llavero fuera de este crate (#45) — **bloqueante**

- **Qué falta**: `crates/campus-transporte/src/token.rs` está vacío. El token entra por
  `TokenAcceso` (`http.rs:54`) y solo sale en la cabecera. Guardarlo, renovarlo y borrarlo es de
  `#45`.
- **Qué lo desbloquearía**: la costura de `#45` con el llavero del sistema en las tres plataformas,
  y la decisión de qué backend se acepta (el oráculo ya rechaza el backend sin protección y el de
  archivo; eso está en `docs/CORREO-MODULO.md`).
- **Cómo se comprobaría**: pruebas de «sin llavero, falla cerrado», «no se escribe ningún fichero» y
  «ninguna herramienta devuelve un token»; y el barrido S4 sin `eyJ` ni `refresh_token` en el árbol.

### B-5. Ningún transporte real — **bloqueante**

- **Qué falta**: `imap_tls.rs` y `graph_tls.rs` vacíos (una línea de «pendiente»), y ningún
  `EjecutorEnvio` real. En `campus-mail`, `ConexionHttp` y `CanalImap` no tienen implementación
  fuera de las pruebas.
- **Qué lo desbloquearía**: B-1, B-2 y B-3, y después los adaptadores sobre el canal.
- **Cómo se comprobaría**: una prueba que falle si en reposo se abre una conexión (la hay para
  Graph: `tests/graph_loopback.rs:291`), más una prueba contra el proveedor autorizado.

### B-6. Ninguna prueba sintética demuestra compatibilidad con un proveedor — **permanente**

- **Qué falta**: nada; es una propiedad del método. Un HTTP de bucle local obedece lo que le
  escribes. IMAP real lee literales a su manera, cierra sesiones, pagina distinto y devuelve MIME que
  nadie ha imaginado.
- **Qué lo desbloquearía**: una prueba de ida y vuelta contra el proveedor, con permiso, que es
  exactamente `docs/CORREO-PRUEBA-REAL.md`, y solo después de B-1..B-5.
- **Cómo se comprobaría**: que el estado del módulo siga diciendo `lectura_disponible: false` y
  `real: false` mientras no exista esa prueba. Si alguien pone `true` sin ella, es un fallo.

### B-7. Los destinatarios restringidos solo están en un crate sin versionar — **bloqueante para la prueba**

- **Qué falta**: `cc`/`cco` siguen en el contrato del motor (`contrato.rs:519-536`) y no hay ninguna
  comprobación de destinatario en `campus-mail`. La restricción vive en `envio.rs`, que no está en
  git.
- **Qué lo desbloquearía**: decidir si la restricción sube al contrato (y entonces el port del
  oráculo cambia y hay que regenerar el dorado) o se queda en la capa de transporte con una prueba
  que la ate. Versionar el crate, en cualquier caso.
- **Cómo se comprobaría**: `git status -s rust` sin `?? rust/crates/campus-transporte/`, y una
  prueba que falle si el JSON de estado promete una restricción que el contrato no tiene.

### B-8. Permiso de escritura del buzón — **por diseño, no es un olvido**

Ni `Mail.ReadWrite` ni `Mail.Modify`: no se piden, porque no hay motor que escriba en el buzón y
pedir un permiso que nadie usa es pedir de más (`ajustes.py:36-41`, `docs/CORREO-MODULO.md`).
Consecuencia que hay que decir en voz alta: **una prueba real no puede borrar el mensaje que envía**.
El residuo está en el plan (`CORREO-PRUEBA-REAL.md`, paso 9).

## 4. Hallazgos: afirmaciones que no se sostienen

Ordenados por gravedad. Todos son comprobables leyendo el fichero citado.

| # | Gravedad | Afirmación | Qué dice el código |
| --- | --- | --- | --- |
| F-1 | **alta** | «El transporte trae el contrato escrito entero, con implementaciones sintéticas que lo obedecen» (`crates/campus-transporte/src/lib.rs:4-7`) | De seis módulos, cinco están vacíos: `tls.rs`, `proveedor.rs`, `token.rs`, `imap_tls.rs`, `graph_tls.rs` contienen `//! Pendiente de implementación.` y 34 bytes cada uno. Solo `envio.rs` tiene contrato, y su ejecutor por defecto no envía |
| F-2 | **alta** | `crates/campus-transporte/src/lib.rs:29` remite a `docs/CORREO-TRANSPORTE.md` | Ese fichero no existe: `ls rust/docs` no lo lista |
| F-3 | **alta** | `@odata.nextLink` se sigue «tal cual» (`tests/graph_loopback.rs:9-11`) | `graph.rs:274` acepta cualquier URL absoluta y `graph.rs:71` le pone el `Authorization`. No hay lista de hosts permitidos |
| F-4 | **alta** | Leer no tiene efectos y las órdenes están bien compuestas (`imap.rs:1-20`) | `comillas` (`busqueda.rs:474`) no rechaza CR/LF: `SELECT` (`imap.rs:134`) y los criterios (`busqueda.rs:215-224`) admiten una segunda orden. No hay prueba que lo cubra |
| F-5 | **media-alta** | El estado publica «solo direcciones propias verificadas» y «aprobación obligatoria» (`capacidad.rs`, bloque `envio`) | El contrato del motor sigue admitiendo `cc`/`cco` (`contrato.rs:519-536`) y no comprueba destinatarios. La promesa es de otro crate, sin versionar |
| F-6 | **media** | «Un `429` se reintenta una sola vez» (`graph.rs:5-6`, `graph.rs:103`) | No se reintenta: `interpretar` devuelve `Throttled` y el pedido no se vuelve a mandar. La prueba `un_429_pide_esperar…` comprueba el error, no un reintento |
| F-7 | **media** | «No hay forma de recuperar el valor del token salvo para construir la cabecera del pedido» (`http.rs:51-54`) | `TokenAcceso::cabecera_autorizacion` es `pub` (`http.rs:71`) y devuelve un `String` con el token: cualquiera lo extrae |
| F-8 | **media** | «Con aprobación, el resultado se marca como **simulado**» (`motor.rs:14-16`) | El buzón sintético devuelve `{"mensaje": "sintetico.s.1", "enviado": true}` (`sintetico.rs:465-478`) sin campo `simulado`, mientras `escritura_disponible()` es `false` (`sintetico.rs:483`). El único indicio es el prefijo del `id` |
| F-9 | **media** | «Las escrituras solo con aprobación humana» (`motor.rs:14-16`) | `AprobacionHumana::emitir` es `pub` y toma cualquier `&'static str` (`motor.rs:104`): el permiso se fabrica en una línea. Prueba que alguien pasó un valor, no que alguien lo aprobó |
| F-10 | baja | «Los cinco crates llevan `#![forbid(unsafe_code)]`» (`docs/SECURITY.md:51`); «cinco crates» (`docs/PARITY-CONTRACT.md:12`, `docs/PILOT.md:76`); «seis crates» (`docs/CRATE-BOUNDARIES.md:41`, `rust/README.md:28`) | El workspace tiene **siete** miembros (`rust/Cargo.toml`) y los siete llevan `#![forbid(unsafe_code)]` |
| F-11 | baja | «6 diferenciales» (`docs/CORREO-INTEGRACION.md`, tabla de pruebas) | `tests/contrato_diferencial.rs` tiene 7 `#[test]`; el total de 103 del crate cuadra igualmente |
| F-12 | baja | «El HTML se reduce a una lista blanca de etiquetas» conservando `table` (`saneado.rs:24-43`) | La lista tiene `table`, `thead`, `tbody`, `tr` y **no** tiene `td` ni `th`: el texto de una tabla se pega sin separación de celdas |
| F-13 | baja | «SHA-1 no se usa para seguridad» (`huella.rs:8-11`) | `envio.rs` usa el mismo `sha1_hex` como huella de la aprobación. En la práctica importa la resistencia a preimagen (que SHA-1 conserva), pero el documento y el uso se contradicen |
| F-14 | informativa | `crates/campus-transporte/src/lib.rs:7-8` dice «Cinco piezas» | Lista seis módulos (`tls`, `proveedor`, `token`, `envio`, `imap_tls`, `graph_tls`) |
| F-15 | informativa | `crates/campus-transporte/src/lib.rs:14` contiene `[`tls::SesionTls`]` | Ese tipo no existe: el enlace intra-doc no resuelve y `cargo doc` lo dirá |

Nada de esto es un fallo de seguridad explotable hoy: sin canal no hay a dónde ir. Son fallos de
contrato, y se arreglan **antes** de que haya canal, no después.

## 5. Criterios de aceptación

Un revisor independiente acepta la rama si todo lo siguiente sale como se dice. Son los mismos cuatro
comandos que ya corre la CI (`.github/workflows/rust.yml:63-83`), más dos comprobaciones que la CI no
hace.

```bash
cd rust

# 1. Formato. Salida esperada: ninguna.
cargo fmt --all --check

# 2. Linter. Salida esperada: ninguna; el workspace niega los avisos de clippy.
cargo clippy --workspace --all-targets --locked -- -D warnings

# 3. Pruebas. Salida esperada: 0 fallos. El número exacto se lee en la última línea.
cargo test --workspace --locked

# 4. Sin clientes de red en el árbol de dependencias.
#    Salida esperada: «OK: sin clientes de red».
cargo tree --workspace -e normal --prefix none | sort -u \
  | grep -E '^(reqwest|hyper|openssl|native-tls|rustls) ' \
  && echo "FALLO: hay clientes de red" || echo "OK: sin clientes de red"

# 5. Los miembros del workspace, para que nadie diga un recuento que no es.
#    Salida esperada: campus-auth, campus-cli, campus-core, campus-mail,
#    campus-protocol, campus-transporte, campus-ui (siete).
cargo metadata --format-version 1 --locked --no-deps \
  | python3 -c 'import json,sys; print("\n".join(sorted(p["name"] for p in json.load(sys.stdin)["packages"])))'

# 6. Documentación: el enlace `tls::SesionTls` de campus-transporte no resuelve.
#    Salida esperada hoy: al menos un aviso en crates/campus-transporte/src/lib.rs.
#    Cuando tls.rs exista, esperado: ninguno.
cargo doc --workspace --no-deps 2>&1 | grep -i 'unresolved link' || echo "sin enlaces rotos"
```

Nota de estado: en esta ronda **no se han ejecutado** estos comandos. `docs/CORREO-INTEGRACION.md`
declara `fmt` limpio, `clippy` limpio y 124 pruebas sin fallos en su rama; eso es lo que dice ese
documento, no lo que se ha medido aquí.

## 6. Barrido de texto: ni direcciones reales, ni tokens, ni identificadores de cliente

Cuatro barridos, copiables, con la salida esperada al lado. Se ejecutan desde `rust/`.

**S1 — Dominios reales en el correo.** Solo pueden aparecer como *marcadores de lo prohibido*.

```bash
grep -RInE 'usc\.es|gmail\.com|outlook\.com|hotmail\.com|usal\.es|yahoo\.' \
  crates/campus-mail crates/campus-transporte fixtures/correo
```

Salida esperada, exactamente estas seis líneas y ninguna más:

```
crates/campus-mail/tests/contrato_diferencial.rs:331:        "@usc.es",
crates/campus-mail/tests/contrato_diferencial.rs:332:        "@gmail.com",
crates/campus-mail/tests/contrato_diferencial.rs:333:        "@outlook.com",
crates/campus-mail/tests/contrato_diferencial.rs:334:        "@hotmail.com",
crates/campus-mail/tests/contrato_diferencial.rs:335:        "usal.es",
crates/campus-mail/src/capacidad.rs:417:        for prohibido in ["access_token", "Bearer ", "refresh_token", "eyJ", "@usc.es"] {
```

Las cinco primeras son la lista de lo que la prueba prohíbe; la sexta es la lista de lo que el estado
no puede contener. Cualquier otra línea es un hallazgo.

**S2 — Cualquier dirección que no sea del dominio reservado.**

```bash
grep -RhoE '[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+' crates/campus-mail crates/campus-transporte fixtures/correo \
  | grep -viE '\.test$' | sort -u
```

Salida esperada, tres cadenas y son casos de rechazo declarados:

```
a@b
alumno@usc
otro@c
```

`a@b` y `otro@c` salen del comentario de `imap.rs:720` (cómo se parte una lista de direcciones);
`alumno@usc` de la lista de direcciones mal escritas de `crates/campus-transporte/tests/envio.rs`.
Cualquier otra es un hallazgo.

**S3 — Identificadores de cliente (GUID).**

```bash
grep -RInoE '[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}' \
  crates/campus-mail crates/campus-transporte fixtures/correo
```

Salida esperada: **ninguna**. Ni el cliente de Thunderbird, ni el de Office, ni el de la USC, ni
ninguno: si aparece un GUID, alguien ha pegado un identificador.

**S4 — Tokens y claves.**

```bash
grep -RInE 'eyJ[A-Za-z0-9_-]{10,}|BEGIN [A-Z ]*PRIVATE KEY|Bearer [A-Za-z0-9._-]{12,}|(client_secret|refresh_token|access_token)[[:space:]]*[:=][[:space:]]*[^[:space:]"]+' \
  crates/campus-mail crates/campus-transporte fixtures/correo
```

Salida esperada, dos líneas, y las dos son marcadores:

```
crates/campus-mail/tests/contrato_diferencial.rs:343:    for marca in ["eyJ", "BEGIN PRIVATE KEY", "client_secret", "refresh_token"] {
crates/campus-mail/src/http.rs:301:            Some("Bearer AAA-token-real")
```

La segunda es el valor ficticio de la prueba que comprueba que el `Debug` lo tapa. Un token de
verdad no se parece a `AAA-token-real`, y el barrido no pretende detectarlo: pretende que no haya
ninguno escrito.

**S5 — Cliente de otro programa en el código.** Ni una mención ejecutable: solo prosa en documentos.

```bash
grep -RIn 'Thunderbird' crates/campus-mail crates/campus-transporte | grep -v '^\S*:[0-9]*: *//' || echo "sin menciones"
```

## 7. Lo que esta auditoría no cubre

- **No hay ninguna prueba contra un proveedor**, y no la puede haber: B-1, B-2 y B-3 están abiertos.
- **No se ha ejecutado `cargo`**, así que los recuentos de pruebas y los resultados de `fmt`/`clippy`
  de este documento son citas de `docs/CORREO-INTEGRACION.md`, no medidas de esta sesión.
- **No se audita el módulo de `#39`** (`core/src/campus_usc_core/correo/*`): se lee como oráculo,
  para comparar el contrato y la regla de la aplicación propia.
- **No se audita la criptografía de nadie**: no hay criptografía. El único hash del árbol es SHA-1
  propio, para identificadores de hilo y para la huella de la aprobación.
- **No se cubre el empaquetado, el escritorio ni el resto de crates**, salvo en lo que toca al
  recuento y al árbol de dependencias.
- **`crates/campus-transporte` cambia mientras se escribe esto.** Los hallazgos F-1, F-2 y F-14 se
  refieren a la instantánea de la sección 0; si el crate se completa, hay que releer y volver a
  auditar esos tres.
