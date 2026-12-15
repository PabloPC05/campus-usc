# Auditoría del correo: qué es real, qué es sintético y qué está bloqueado

Revisión 2. La revisión 1 auditó `df5deb3`, cuando cinco de los seis módulos de `campus-transporte`
estaban vacíos. Desde entonces se han escrito, se han corregido cuatro de los quince hallazgos, y
este documento se ha vuelto a medir contra el árbol real. **Lo que se encontró no se borra**: la
sección 4 conserva los quince hallazgos con su estado, y añade los nuevos.

## 0. Sobre qué árbol se audita

| Dato | Valor |
| --- | --- |
| Repositorio | `campus-usc` |
| Rama | `rust/mail-completion` |
| Commit | `3e810aae7c405a8124bb09f2a23045c043951ce4` (`Documentación: el transporte, la auditoría y el plan de la prueba real`) |
| Árbol de trabajo | limpio (`git status -s rust` sin salida) |
| Miembros del workspace | 7 (`rust/Cargo.toml`) |
| Fecha de la pasada | 2026-12-15, hora UTC en la sección 8 |

Lo que cambió entre la revisión 1 y esta, medido con `git diff --stat df5deb3..HEAD`: **34 ficheros,
+8858 / −36**. Los cuatro commits de diferencia son `78f6275` (no escribir órdenes ni pedir el token a
otro host), `67eab14` (transporte), `1af53f9` (estado y capacidades) y `3e810aa` (documentación). El
workflow de CI **no ha cambiado**: `git diff df5deb3..HEAD -- .github` no imprime nada.

Hashes de la instantánea auditada (`shasum -a 256`, desde `rust/`):

| Fichero | líneas | sha256 |
| --- | --- | --- |
| `crates/campus-transporte/src/tls.rs` | 742 | `ea893b01fa4114ce3393cd220f47bb9d8eeb21152a6d26db5b92364f8b94a599` |
| `crates/campus-transporte/src/proveedor.rs` | 625 | `ce477b1a71393ad8aca9d0a36dd62cc9a0d515f49ca3e2456f6642e7902f5a61` |
| `crates/campus-transporte/src/token.rs` | 554 | `bf1ce88ba3340bfedf468a3a104418b99d96b9e65de906611d13be6d05a48130` |
| `crates/campus-transporte/src/envio.rs` | 744 | `93b22fd5da2a475625e98272adf35537a38c36f64ed97975f3aeef676b308387` |
| `crates/campus-transporte/src/imap_tls.rs` | 558 | `e3e76febc213245ec05a3d5098943e5cdf85e7d5589061575d54166777dd181a` |
| `crates/campus-transporte/src/graph_tls.rs` | 565 | `e16ae7be0298f6a4ad58078acebe40ca6119ec3f95abb58e2f31b4d5b77aeb2f` |
| `crates/campus-mail/src/graph.rs` | 775 | `42cc84e9e68efe1a4fdf384954926e58c337ff66672ad8d67d5d54311c799937` |
| `crates/campus-mail/src/busqueda.rs` | 632 | `8caf9fd7fa047084e87fde23f6c022946afcb7192ace94d7e5bd2c7f32b41c33` |
| `crates/campus-mail/src/http.rs` | 341 | `6fa37183bad6b1fbc098728c756e216cc66dae76d88a7b957c60ec3451250cea` |
| `crates/campus-mail/src/motor.rs` | 262 | `ec69b72fc6368ddf318d5ab7766550b8f034f8758dd45501bef0788e653b79ee` |
| `crates/campus-mail/src/capacidad.rs` | 584 | `5edadba25d6952198752d0893bc136e80ea0fa96a3a253d67a0f682a47f7267f` |
| `docs/CORREO-TRANSPORTE.md` | 160 | nuevo desde `df5deb3` |

## 1. Inventario: qué es sintético y qué es real

La regla no ha cambiado: **nada de este árbol ha hablado con un proveedor de correo**. Lo que ha
cambiado es que ahora existe el *contrato* del canal, con sus dobles, y sigue sin existir el canal.

### 1.1. Lo que se prueba contra un socket de verdad, en bucle local

| Qué | Dónde | Qué se prueba | Qué no |
| --- | --- | --- | --- |
| Graph contra un HTTP mínimo | `crates/campus-mail/tests/graph_loopback.rs` y `crates/campus-transporte/tests/adaptadores_tls.rs:1500` | bytes en el cable: URL pedida, `$select`/`$expand`/`$filter`, paginación por `@odata.nextLink`, `429`/`401`, saneado, adjunto a disco, cero conexiones en reposo | TLS, DNS, autenticación, tenant, ni una respuesta real de Microsoft |
| IMAP contra un socket | `tests/imap_loopback.rs` y `adaptadores_tls.rs:869` (`servidor_imap`) | órdenes, literales, paginación por `UID`, `BODY.PEEK`, hilo, y que escribir no está disponible | TLS real, XOAUTH2 real, IDLE |
| El canal TLS contra `127.0.0.1` | `tests/comun/mod.rs` | que el canal compone y lee lo que dice | criptografía: **no hay** |

El socket es de verdad; el servidor es un guion escrito a mano. Sirve para saber que el adaptador
compone y lee lo que dice componer y leer; no dice nada de un servidor de la universidad.

### 1.2. Lo que se prueba contra datos en memoria

| Qué | Dónde | Naturaleza |
| --- | --- | --- |
| El contrato (7 operaciones, alias, topes, códigos) | `crates/campus-mail/src/contrato.rs` | port del `contrato.py` de `#39`, comparado por texto exacto: 94 casos en `fixtures/correo/golden_contrato.json` |
| Fixtures de correo | `fixtures/correo/correo_sintetico.json` | copiadas de `#39`, procedencia en `PROCEDENCIA.json` (commit `2c1ca5a3…`, sha256 de origen) |
| Buzón sintético | `crates/campus-mail/src/sintetico.rs` | pagina, agrupa, sanea, reproduce las fixtures; no guarda nada |
| Canal TLS de guion | `crates/campus-transporte/src/tls.rs` (`TlsSintetico`) | obedece el contrato —nombre, versión, ALPN, topes— y **no cifra nada** |
| Canal TLS bloqueado | `tls.rs` (`TlsBloqueado`) | lo que hay hoy de verdad: `NoImplementado` con su motivo |
| Proveedor de token fijo/bloqueado | `token.rs` (`ProveedorFijo`, `ProveedorBloqueado`) | concede lo que le digan, o nada; no pide tokens |
| Plan y despacho de envío | `envio.rs` | validación, huella, agenda propia, aprobación de un solo uso, `EjecutorBloqueado` |
| Ejecutor de envío de Graph | `graph_tls.rs:533` (`EjecutorEnvioGraph`) | compone el `POST /v1.0/me/sendMail` y exige `202`. Sobre la fábrica bloqueada, no sale de casa |
| Estado del módulo | `capacidad.rs` (`estado()`) y `crates/campus-ui/src/correo.rs` | JSON y sus filas; ninguna cifra inventada |

### 1.3. Lo que no existe

| No existe | Consecuencia | Dónde se declara |
| --- | --- | --- |
| **Criptografía / canal TLS real** | `impl SesionTls` no existe. `tls.rs` fija la política y ofrece guion y bloqueo | `tls.rs:7-30`, `docs/CORREO-TRANSPORTE.md` |
| **Fábrica de sesiones real** | `FabricaSesiones` es una costura; la implementación honesta es `FabricaBloqueada` | `graph_tls.rs` |
| **Adaptador del token de `#45`** | `ProveedorToken` está; quien lo implementa con el llavero, no | `token.rs:21-57` |
| **Consentimiento del tenant** | no se ha consultado la política de la USC ni se ha hecho ningún acceso; el estado lo dice: `"consentimiento": "no_verificado"` | bloqueo B-1 |
| **Aplicación registrada** | no hay `client_id` propio; `proveedor.rs` valida el que se le dé, no registra nada | bloqueo B-2 |
| **SMTP** | **no hay ningún módulo de SMTP**: el único envío que este árbol compone es `POST /me/sendMail` de Graph | `graph_tls.rs:49` (`RUTA_ENVIO`) |
| **Buzón** | ninguna cuenta conectada, ni de Pablo ni de prueba | `CORREO-MOTOR.md` |

## 2. Superficie de ataque y qué la contiene

Cada fila: el vector, qué lo contiene **hoy** y con qué se comprueba, y qué queda abierto. Tres de
estas filas están cerradas desde la revisión 1 y se marcan como tales.

### 2.1. Contenido de correo no confiable

| Vector | Qué lo contiene | Hueco |
| --- | --- | --- |
| HTML activo | `saneado.rs:117` `html_seguro`: 17 etiquetas permitidas (`saneado.rs:24-43`), cero atributos, contenido tirado para 9 peligrosas (`saneado.rs:45-48`) | `abrir_etiqueta` corta en el primer `>` (`saneado.rs:161-192`); un atributo con `>` deja texto inerte. Aceptable, pero conviene saberlo |
| Recursos remotos | `saneado.rs:50-52`: 9 etiquetas con recurso, descartadas enteras | si algún día se pintan imágenes, falta el filtro de rangos privados |
| Cabeceras plegadas, RFC 2047 | `mime.rs` despliega y decodifica | sin tope por cabecera: el tope de 4 MiB es del cuerpo |
| Literales IMAP | `imap.rs:571`, suma con `checked_add` (`imap.rs:598`); en el canal, `TOPE_LITERAL` 16 MiB e `imap_tls.rs:481-486` que rechaza el que se pasa **antes de leerlo** | un literal declarado mayor que lo recibido se recorta y no distingue respuesta truncada de completa: el canal nuevo lo convierte en error, el adaptador antiguo no |
| MIME anidado | `mime.rs:22` `MAX_PROFUNDIDAD = 3` | sin `message/rfc822` anidado |
| Cuerpo enorme | `saneado.rs:70-92`: recorta **antes** de sanear | ninguno |

### 2.2. Rutas de adjuntos

`adjuntos.rs:89` sanea el nombre al último componente, quita controles y 25 reservados de Windows
(`adjuntos.rs:36-40`), comprueba el padre (`:204-223`), escribe con `create_new` (`:237`) y `0600`
(`:241`). Sigue abierto lo mismo que en la revisión 1, y es poco: no hay `O_NOFOLLOW` explícito (lo
cubre `O_EXCL` de `create_new`) y hay un TOCTOU entre canonicalizar el directorio (`:176`) y usarlo.

### 2.3. Redirecciones HTTP y fuga de `Authorization` — **cerrado, en tres capas**

Era el hallazgo F-3 y está cerrado con tres defensas independientes, cada una con su prueba:

1. **El adaptador no sigue un enlace de otro origen.** `graph.rs:81` (`pagina_del_mismo_origen`) y
   `graph.rs:94` (`autoridad`) comparan la autoridad del `@odata.nextLink` con la de la base, y
   `graph.rs:305-315` devuelve `MotorError::Contrato` sin mandar nada. Prueba:
   `graph.rs` `un_enlace_a_otro_origen_no_se_sigue` (tres casos: otro host, `//otro.host`,
   `graph.test.evil`), que además comprueba que **no sale ninguna petición**.
2. **La conexión solo habla con `graph.microsoft.com:443`.** `graph_tls.rs:224` (`ruta_de`) exige
   `https://`, rechaza credenciales en la URL, y rechaza otro nombre o puerto (`:255`, `:260`).
   Prueba: `adaptadores_tls.rs:1308` y la lista de destinos inválidos.
3. **Un `3xx` es un error.** `graph_tls.rs:184` lo convierte en `HttpError::Transporte` en vez de
   seguirlo. Prueba: `una_redireccion_es_un_error_y_no_se_sigue`.

Lo que sigue siendo cierto: la costura `ConexionHttp` (`http.rs:265`) no obliga a nada de esto. Las
tres capas son de *esta* implementación; una implementación futura puede no tenerlas, y el contrato
no la obliga. Debe escribirse en el trait antes de que exista una segunda.

### 2.4. Inyección en la petición: identificador y órdenes — **cerrado**

- **Ruta de Graph**: el `id` se codifica (`graph.rs:352-356`, `:401-404`, `:444-447`) con `codificar`
  → `..%2F` ya no es una ruta. Prueba: `graph.rs` `un_identificador_no_puede_reescribir_la_ruta`.
  Queda un residuo: `codificar` deja el punto, así que el segmento sigue siendo `..` tras decodificar
  `%2F`; ver N-3.
- **Cabeceras del pedido**: `graph_tls.rs:305-317` valida el nombre (testigo) y rechaza `\r`/`\n` en
  el valor; la ruta no admite espacios ni controles (`graph_tls.rs:266-276`).
- **Órdenes IMAP**: `busqueda.rs:481-496` descarta los caracteres de control antes de entrecomillar,
  y `imap_tls.rs:284-288` rechaza cualquier orden con `\r` o `\n` **antes de escribir**. Dos capas,
  dos pruebas: `busqueda.rs` `un_salto_de_linea_no_puede_cerrar_la_orden` y
  `adaptadores_tls.rs:564` `una_orden_con_salto_de_linea_no_se_manda`.

### 2.5. Throttling

`graph.rs:123-146`: `401`/`403` → `sin_permiso`, `404` → `no_existe`, `429`/`503` → `throttled` con
su `Retry-After` entero (`http.rs:206`), por encima de 120 s → `limite`. Un `429` sin `Retry-After`
devuelve 30 s y lo dice.

Sigue sin reintentarse nada, y ahora el texto lo dice sin adornos (`graph.rs:6-11`: «el texto
anterior decía que se reintentaba una sola vez, y no era verdad»). Tampoco hay límite de ritmo en el
cliente: un llamante puede pedir en bucle.

### 2.6. Aprobación humana de un solo uso

`AprobacionHumana` (`motor.rs:104`) compara por acción y se gasta con `AtomicBool::swap`
(`motor.rs:144`). `envio.rs` (`AprobacionDeEnvio`, `:445`) la ata a la huella del plan y `despachar`
(`envio.rs:643`) comprueba la huella y **gasta antes de llamar al ejecutor**, así que un fallo no
deja el permiso vivo. El permiso no es `Clone`; el plan no se construye fuera de `planificar`.

Lo que sigue abierto, y son dos cosas distintas:

- **No prueba que una persona viera nada.** `AprobacionHumana::emitir` es público y acepta cualquier
  `&'static str` (`motor.rs:117`). Acredita que alguien pasó por ese camino, no que alguien aprobara.
  Ahora está escrito en `motor.rs:16-23`.
- **La garantía vive en `despachar`, no en los tipos.** `EjecutorEnvio::enviar` es público y
  `EjecutorEnvioGraph::enviar` (`graph_tls.rs:533-556`) manda el pedido sin mirar la aprobación,
  porque se supone que ya se gastó. Quien llame al ejecutor directamente envía sin aprobación. Hoy lo
  contiene que no hay canal real ni token; ver N-2.

### 2.7. Destinatarios restringidos

El motor sigue admitiendo `cc` y `cco` en un borrador (`contrato.rs:519-536`) y `para` es una lista.
La restricción está en `envio.rs`: `MensajeDePrueba` sin campo de copia, `AgendaPropia` con
`verificada = true`, `validar_direccion` que rechaza comas, espacios, controles y `cc:`/`bcc:`, y
`pedido_de_envio` (`graph_tls.rs:484-521`) que compone `toRecipients` con **una** dirección y no tiene
de dónde sacar copias. Prueba: `adaptadores_tls.rs:1553` `el_pedido_de_envio_no_lleva_copias_ni_inventa_nada`.

Y el estado del módulo ya no lo atribuye al motor: dice, en `capacidad.rs:222-232`, que la restricción
es del transporte y que el contrato del motor no restringe destinatarios. Eso cierra F-5.

### 2.8. La prohibición de reutilizar el cliente de otro programa — **cerrado como código**

`proveedor.rs:68-79` (`CLIENTES_DE_OTROS`) contiene los cinco clientes públicos ajenos y
`validar_client_id` (`proveedor.rs:335`) rechaza el que no sea GUID y el que esté en la lista.
Prueba: `proveedor.rs` (`un_cliente_de_otro_programa_se_rechaza`). Sin `MCP_USC_CORREO_CLIENT_ID`, no
hay proveedor, y con `MCP_USC_CORREO_CLIENT_SECRET` tampoco (`proveedor.rs:199`).

Esto es lo que hace que la sección 6 ya no pueda exigir «ni un GUID en el árbol»: hay cinco, y son
una **lista de rechazo**, no una credencial. Ver allí el criterio nuevo.

### 2.9. Leer sin final: topes y plazos

- **Topes, y se cumplen.** 16 KiB por trozo (`tls.rs` `TROZO_MAXIMO`), 16 MiB por literal y 24 MiB por
  respuesta (`imap_tls.rs:67`, `:73`), 32 MiB por respuesta HTTP (`graph_tls.rs:56`), 64 KiB por
  mensaje de prueba (`envio.rs:45`). Los tres bucles de lectura comprueban la suma con `checked_add`
  antes de crecer (`imap_tls.rs:417-431`, `graph_tls.rs:455-470`) y devuelven error si no cabe.
- **El bucle de `recibir` termina.** `leer_mas` (`imap_tls.rs:417`) convierte un trozo vacío en
  `Fallo::Cerrado`, así que un canal que no dé nada no gira en vacío; cada vuelta añade bytes o
  termina.
- **El plazo, no.** `SesionTls::leer` no tiene tiempo de espera y el contrato no lo pide (`tls.rs`,
  `CORREO-TRANSPORTE.md`: «una conexión sin plazo es una conexión que puede colgar una herramienta
  para siempre»). Con `TlsBloqueado` no se bloquea nada porque no hay canal; con uno real, una lectura
  que no vuelve cuelga `mandar` con el `Mutex` tomado. Ver N-7.

### 2.10. El token: dónde puede acabar

Seis sitios, y ninguno es un registro:

| Dónde | Qué pasa |
| --- | --- |
| `graph.rs:103`, `imap_tls.rs:201`, `graph_tls.rs:507` | los **tres únicos** sitios donde el token se convierte en `String`, y los tres van a una cabecera `Authorization` o a la respuesta SASL |
| `TokenAcceso` (`http.rs:58`) | `Debug` = `[redactado]`, sin `Display`, sin `Serialize` |
| `TokenConcedido` (`token.rs:143`) | `Debug` a mano con `[redactado]` (`:196`) |
| `ProveedorFijo` (`token.rs:274`) | `Debug` a mano con `[redactado]` (`:300`) |
| `CanalImapTls` (`imap_tls.rs:141`) | no guarda el token: se usa en `abrir` y se suelta (`drop`), y su `Debug` (`:315`) no tiene campo donde ponerlo |
| `EjecutorEnvioGraph` (`graph_tls.rs:520`) | guarda `TokenAcceso`; su `Debug` lo tapa |

Además, el rechazo de autenticación **no copia el texto del servidor** (`imap_tls.rs:229-241`)
justamente porque el servidor puede devolver lo que recibió. Y la orden no puede llevar saltos de
línea (`imap_tls.rs:284`), así que el token no se puede convertir en una cabecera de más.

Lo que no está: borrado seguro del `String` del SASL. Está dicho en `imap_tls.rs:43-47` y no se
promete.

## 3. Bloqueos exactos

Cada uno: qué falta, qué lo desbloquearía, cómo se comprueba.

### B-1. Consentimiento del tenant no verificado — **bloqueante para todo**

- **Falta**: no se ha consultado la política de la USC y no se ha hecho ningún acceso. El estado
  publica `"consentimiento": "no_verificado"` (`capacidad.rs`).
- **Lo desbloquea**: una respuesta escrita de quien administra el tenant sobre si una aplicación de
  alumno puede recibir `Mail.Read` / `IMAP.AccessAsUser.All`, y si hace falta aprobación de
  administrador.
- **Cómo se comprueba**: la respuesta archivada y fechada, y un intento autorizado que devuelva
  `AADSTS65001`/`AADSTS90094` o un token.

### B-2. Aplicación propia sin registrar — **bloqueante**

- **Falta**: el registro y el `client_id`. `proveedor.rs` ya valida (GUID, cinco ajenos rechazados,
  sin secreto, autoridad no genérica) pero no registra nada.
- **Lo desbloquea**: que Pablo registre su aplicación; el código que la valida ya está y no cambia.
- **Cómo se comprueba**: `proveedor.rs` con sus pruebas (ya verdes), y el barrido S3 con los cinco
  GUID ajenos **solo** en la constante de rechazo.

### B-3. Canal TLS criptográfico no implementado — **bloqueante técnico, y ahora es una decisión**

Este bloqueo ha cambiado de forma. Antes era «no hay nada»; ahora es «está el contrato, falta quien lo
cumpla»:

- **Falta**: una `impl SesionTls` real y su fábrica. La costura está escrita y probada
  (`tls.rs:353-390` el trait; `tls.rs:600` sus pruebas; `docs/CORREO-TRANSPORTE.md` las tres
  decisiones pendientes: biblioteca, tiempos de espera y cierre).
- **Lo desbloquea**: elegir `rustls` o `native-tls` con una decisión de dependencias revisada —hoy el
  workflow rechaza las dos (`.github/workflows/rust.yml:77-83`, sin cambios)— y escribir la sesión.
  La política ya no se negocia: TLS implícito, mínimo 1.2, nombre validado, certificado verificado.
- **Cómo se comprueba**: `cargo tree` mostraría la biblioteca; y las pruebas de `tls_politica.rs` ya
  fijan el rechazo por versión, por ALPN y por nombre. Añadir: una prueba con un certificado inválido
  y otra con el nombre equivocado, contra un servidor de pruebas con TLS de verdad.

### B-4. Llavero fuera de este crate (#45) — **bloqueante**

- **Falta**: el adaptador de `ProveedorToken` sobre el `Gestor` de `#45`. La forma está escrita en
  `token.rs:21-57`, incluida la traducción de errores y la advertencia de que la sesión del Campus no
  es la del correo.
- **Lo desbloquea**: que `rust/local-auth` entre en el árbol.
- **Cómo se comprueba**: pruebas de «sin llavero, falla cerrado», «no se escribe ningún fichero» y el
  barrido S4.

### B-5. Transporte real: los adaptadores están, la sesión no — **bloqueante, reformulado**

- **Falta**: `CanalImapTls` (`imap_tls.rs`) y `ConexionGraph` (`graph_tls.rs`) existen y están
  probados contra guion y contra socket, pero ambos necesitan una `SesionTls` y una fábrica que no
  existen. `EjecutorEnvioGraph` también existe y también las necesita.
- **Lo desbloquea**: B-3 (la sesión) y B-2/B-4 (token).
- **Cómo se comprueba**: la prueba `ninguno_de_los_dos_adaptadores_puede_hablar_con_un_servidor_de_verdad`
  (`adaptadores_tls.rs:1665`) comprueba hoy el estado honesto; cuando haya sesión real, tiene que
  cambiar de sentido, y ese cambio es la señal de que el bloqueo se cerró.

### B-6. Ninguna prueba sintética demuestra compatibilidad con un proveedor — **permanente**

Un guion obedece lo que se le escribe. Lo desbloquea una prueba de ida y vuelta con permiso
(`docs/CORREO-PRUEBA-REAL.md`), y ni eso demuestra otros buzones ni otras políticas. Se comprueba
vigilando que el estado siga en `lectura_disponible: false` y `tls: false` mientras no exista.

### B-7. Los destinatarios restringidos siguen sin estar en el contrato del motor

Ya no depende de un crate sin versionar (está en git), pero la asimetría sigue: `contrato.rs` admite
`cc`/`cco` y `envio.rs` no. **Lo desbloquea**: decidir si la restricción sube al contrato —y entonces
cambia el port del oráculo y hay que regenerar el dorado— o se queda donde está, atada por la prueba
`adaptadores_tls.rs:1553`. El estado del módulo ya dice de quién es cada cosa (`capacidad.rs:222-232`),
así que la decisión puede esperar sin mentir.

### B-8. Permiso de escritura del buzón — **por diseño**

Ni `Mail.ReadWrite` ni `Mail.Modify`. Consecuencia que hay que decir: **la prueba real no puede borrar
los dos mensajes que deja**. Está aceptado por escrito en el plan (`CORREO-PRUEBA-REAL.md`, paso 8).

## 4. Hallazgos: los quince, con su estado, y los nuevos

### 4.1. Los quince de la revisión 1

| # | Gravedad | Qué era | Estado | Con qué |
| --- | --- | --- | --- | --- |
| F-1 | alta | `campus-transporte/src/lib.rs` decía «contrato escrito entero» con cinco módulos vacíos | **cerrado** | `tls.rs` 742, `proveedor.rs` 625, `token.rs` 554, `imap_tls.rs` 558, `graph_tls.rs` 565, `envio.rs` 744; `docs/CORREO-TRANSPORTE.md` describe las seis piezas. Commit `67eab14` |
| F-2 | alta | `lib.rs` remitía a `docs/CORREO-TRANSPORTE.md`, que no existía | **cerrado** | el documento existe: 160 líneas. Commit `3e810aa` |
| F-3 | alta | `@odata.nextLink` se seguía a cualquier host con el `Authorization` puesto | **cerrado** | `graph.rs:81`, `graph.rs:94`, `graph.rs:305-315`; pruebas `un_enlace_a_otro_origen_no_se_sigue`, `una_redireccion_es_un_error_y_no_se_sigue`, y `graph_tls.rs:224` con host fijo. Commit `78f6275` |
| F-4 | alta | `comillas` no rechazaba CR/LF: inyección de órdenes IMAP | **cerrado** | `busqueda.rs:481-496` filtra controles; prueba `un_salto_de_linea_no_puede_cerrar_la_orden`; segunda capa en `imap_tls.rs:284`. Commit `78f6275` |
| F-5 | media-alta | El estado prometía destinatarios restringidos y aprobación obligatoria que el contrato no tenía | **cerrado** | `capacidad.rs:222-232` atribuye la restricción al transporte y dice que el contrato del motor no restringe. Commit `1af53f9` |
| F-6 | media | `graph.rs` decía que un `429` «se reintenta una sola vez», y no se reintentaba | **cerrado** | `graph.rs:6-11` lo dice entero y explica por qué. Commit `78f6275` |
| F-7 | media | «No hay forma de recuperar el valor del token» era falso: `cabecera_autorizacion` es `pub` | **cerrado** | `http.rs:52-57`: «No es una caja fuerte… y eso hay que decirlo». Commit `78f6275` |
| F-8 | media | Se prometía un campo «simulado» que la respuesta no lleva; `enviado: true` con `escritura_disponible: false` | **cerrado como documentación** | `motor.rs:16-23` explica que lo distingue es qué motor atendió, no un campo, porque las claves del contrato están cerradas. El código (`sintetico.rs:465-478`) no ha cambiado: es deliberado |
| F-9 | media | La aprobación humana no acredita que un humano viera nada | **abierto, documentado** | `motor.rs:16-23` lo dice: `emitir` es público y «quien pueda ejecutar código en este proceso puede fabricarse una». Sigue siendo un hueco de diseño, no un fallo que se arregle con un comentario |
| F-10 | baja | Los documentos decían «cinco» o «seis» crates con siete en el árbol | **cerrado** | `SECURITY.md:51`, `CRATE-BOUNDARIES.md:47`, `PARITY-CONTRACT.md:12`, `PILOT.md:76` y `README.md:31` dicen «siete» |
| F-11 | baja | `CORREO-INTEGRACION.md` decía «6 diferenciales» y había 7 | **cerrado** | `CORREO-INTEGRACION.md:142` dice «7 diferenciales» y el reparto de 234 pruebas, que coincide con lo medido (sección 8) |
| F-12 | baja | La lista blanca conserva `table` pero no `td`/`th`: el texto de una tabla se pega | **abierto** | `saneado.rs:24-43` sigue igual. No he encontrado prueba que lo cubra |
| F-13 | baja | `huella.rs` decía «no se usa para seguridad» y `envio.rs` la usa como huella de aprobación | **cerrado** | `huella.rs:9-16`: dice que identifica el contenido y que **no es una firma**: quien pueda cambiar el plan recalcula la huella. Commit `78f6275` |
| F-14 | baja | `lib.rs` decía «Cinco piezas» y listaba seis módulos | **cerrado** | `lib.rs:9` dice ahora «Seis piezas» y lista cinco viñetas, la última con dos módulos: cuadra. |
| F-15 | información | `[tls::SesionTls]` no resolvía: el tipo no existía | **cerrado** | `SesionTls` está en `tls.rs:353`. `cargo doc` ya no debería avisar; es el criterio 7 de la sección 5 y no se ha ejecutado |

### 4.2. Hallazgos nuevos de esta pasada

Ordenados por gravedad. Todos con fichero y línea, y todos leídos, no supuestos.

**N-1 (media). El alcance del token se comprueba con la vía equivocada.**
`TokenConcedido::cubre` (`token.rs:187-193`) devuelve `true` si lo concedido cubre **cualquiera** de
las dos vías (`Via::TODAS.into_iter().any(...)`). `CanalImapTls::abrir` lo usa como puerta del canal
de IMAP (`imap_tls.rs:179`), así que un token concedido solo para Graph (`Mail.Read`) **pasa** la
puerta y se manda como XOAUTH2 al servidor de IMAP. La propia documentación dice lo contrario
(`token.rs:185`: «un token de una vía no puede pasar por el de la otra») y hay una prueba que afirma
las dos cosas a la vez: `token.rs:466` comenta «Un token de Graph no cubre lo que pide IMAP» y
`token.rs:468` comprueba `assert!(otro.cubre(Alcance::Lectura))` con solo `GRAPH_LECTURA`. Lo correcto
es `alcances(Via::Imap, Lectura)` en la puerta del canal de IMAP. No filtra nada —el token va al
servidor legítimo— pero convierte un rechazo previsto en un intento de autenticación fallido.

**N-2 (media). La aprobación se puede saltar llamando al ejecutor.**
`despachar` (`envio.rs:643`) es el único sitio que comprueba la huella y gasta la aprobación. Pero
`EjecutorEnvio::enviar` es un método público de un trait público, y `EjecutorEnvioGraph::enviar`
(`graph_tls.rs:533-556`) compone y manda el pedido sin mirar ninguna aprobación, porque «ya se gastó».
Cualquiera que tenga el ejecutor y un plan lo llama directamente y envía. Hoy lo contiene que no hay
canal real, ni token, y que `FabricaBloqueada` no abre nada; el día que haya sesión, la garantía
depende de que todo el mundo use `despachar`. Arreglo: que el ejecutor reciba algo que solo `despachar`
pueda producir (un `PlanAprobado`), o que `enviar` sea privado del crate.

**N-3 (baja). El `id` codificado puede seguir siendo un `..` para un servidor que decodifique antes
de normalizar.** `codificar` (`graph.rs:534-550`) deja el punto sin codificar (es unreserved según
RFC 3986), así que un id `../../me/sendMail?` sale como `..%2F..%2Fme%2FsendMail%3F`, y la prueba
`un_identificador_no_puede_reescribir_la_ruta` **afirma esa forma** como correcta. En un servidor que
normalice segmentos después de decodificar `%2F` eso vuelve a ser un `..`. La defensa completa es
codificar el punto cuando el segmento entero sea `.` o `..`, o rechazar el id que los contenga.

**N-4 (baja). `CanalImapTls::abrir` deja la sesión abierta si falla al escribir o al leer.**
`imap_tls.rs:214` (`escribir(...)?`) y `:218` (`recibir(...)?`) propagan con `?` sin llamar a
`cerrar()`; los caminos de continuación (`:222`) y de rechazo (`:233`) sí cierran. Una sesión TLS que
queda abierta es un recurso y un rastro de conexión que nadie pidió.

**N-5 (baja). Dos frases del estado que el código desmiente.**
`capacidad.rs:226` dice que «el contrato del motor no la impone» refiriéndose a la aprobación; pero
`MotorCorreo::borrador` y `MotorCorreo::enviar` la exigen en la firma (`motor.rs:200`, `:212`) y el
motor sintético la consume (`sintetico.rs:457`, `:472`). Lo que el motor no hace es **ligarla al
contenido**, que es lo que hay que decir. Y `capacidad.rs:234` dice `"red": "ninguna: el árbol de
dependencias no tiene cliente HTTP"`: es cierto que no hay dependencia, pero desde esta ronda hay un
cliente HTTP/1.1 escrito a mano (`graph_tls.rs:287`). La frase honesta es «no hay biblioteca de red y
no hay canal criptográfico».

**N-6 (información). Un `{n}` numérico se reconoce como literal sin entender comillas.**
`literal_de` (`imap_tls.rs:453-484`) exige que la línea acabe en `}` y busca el último `{`: una cadena
entrecomillada que acabase en `}` sería un literal falso. No he construido un caso con IMAP bien
formado que lo consiga —una cadena termina en `"`— y la prueba
`dos_literales_en_una_linea_y_un_texto_que_parece_un_literal_dentro` cubre el caso anidado; queda como
residuo declarado, no como fallo demostrado.

**N-7 (información, ya declarado por el autor). Sin plazos.** `SesionTls::leer` no tiene tiempo de
espera, así que con un canal real una lectura colgada bloquea `mandar` con el `Mutex` tomado
(`imap_tls.rs:291`). `CORREO-TRANSPORTE.md` lo dice y lo pone como decisión pendiente de B-3. Lo
apunto aquí porque es la respuesta a «¿puede quedarse leyendo para siempre?»: los **topes** son de
24 MiB por respuesta y están probados; el **plazo** no existe.

**N-8 (información). `una_continuacion` mira el contenido de los literales.** `imap_tls.rs:489`
considera continuación cualquier línea que empiece por `+`, incluido el interior de un literal; solo se
usa en la apertura, antes de que haya literales, así que hoy no tiene consecuencia.

### 4.3. Lo que esta pasada encontró limpio, con la comprobación

No todo va a ser hallazgos:

- **Cero pánicos en el código que no es de prueba.** `panic!`, `unwrap()` y `expect(` no aparecen ni
  una vez por encima de la línea `#[cfg(test)]` en los siete ficheros de `campus-transporte`
  (`envio.rs` 1-710, `imap_tls.rs` 1-512, `proveedor.rs` 1-414, `tls.rs` 1-599, `token.rs` 1-366), y
  `graph_tls.rs` no tiene ninguno en todo el fichero.
- **Sin cortes de cadena por índice en `graph_tls.rs`**: todos los accesos son `.get(..)` con
  `unwrap_or_default`, y las posiciones de `buscar`/`ruta_de` se calculan sobre bytes ASCII.
- **Los tres bucles de lectura acotan antes de crecer**, con `checked_add` (`imap_tls.rs:417-431`,
  `graph_tls.rs:455-470`) y con el tope del literal comprobado **antes** de leerlo (`imap_tls.rs:481`).
- **El candado envenenado no es un pánico**: `imap_tls.rs:291` lo convierte en `ImapError::Canal`.

## 5. Criterios de aceptación

Lo que un revisor independiente puede ejecutar. Los resultados de esta pasada están al lado; la
medición completa, en la sección 8.

```bash
cd rust

# 1. Formato. Esperado: nada. Medido en esta pasada: nada (exit 0).
cargo fmt --all --check

# 2. Linter. Esperado: nada. Medido: nada (exit 0, `Finished dev profile`).
cargo clippy --workspace --all-targets --locked -- -D warnings

# 3. Pruebas. Esperado: 0 fallos. Medido: 234 pasadas, 0 fallos, 0 ignoradas.
cargo test --workspace --locked

# 4. Lo mismo con el módulo encendido. Medido: 234 pasadas, 0 fallos.
CAMPUS_USC_RS_CORREO=1 cargo test --workspace --locked

# 5. Sin clientes de red en el árbol. Esperado: nada.
#    Medido: nada (grep sale con 1, o sea, cero coincidencias).
cargo tree --workspace -e normal | grep -E '^(reqwest|hyper|openssl|native-tls|rustls) '

# 6. Siete miembros, para que nadie diga un recuento que no es.
cargo metadata --format-version 1 --locked --no-deps \
  | python3 -c 'import json,sys; print("\n".join(sorted(p["name"] for p in json.load(sys.stdin)["packages"])))'

# 7. Enlaces de documentación. Esperado hoy: ninguno roto.
cargo doc --workspace --no-deps 2>&1 | grep -i 'unresolved link' || echo "sin enlaces rotos"

# 8. El ledger sigue con 100 filas de herramienta.
python3 - <<'PY'
filas = []
for linea in open('docs/PARITY-LEDGER.md'):
    celdas = [c.strip() for c in linea.strip().strip('|').split('|')]
    if len(celdas) != 4 or not linea.startswith('|'): continue
    if set(celdas[0]) <= set('-: ') or celdas[0] in {'Herramienta', 'Prioridad'}: continue
    if celdas[1] in {'Tipo', 'Cuántas'}: continue
    filas.append(celdas[0])
print(len(filas), 'filas;', len(set(filas)), 'únicas')
PY
```

El criterio 7 no lo he ejecutado en esta pasada (no estaba en el encargo y no cambia ninguna
conclusión): está aquí para que lo corra quien revise.

## 6. Barrido de texto

El criterio de la revisión 1 —«ni una dirección que no sea `.test`, ni un GUID»— **ya no es el
correcto**, y hay que decirlo antes de que alguien lo lea como un fallo: desde esta ronda el árbol
contiene a propósito (a) los cinco GUID públicos de otros programas, como **lista de rechazo**, y
(b) el nombre `graph.microsoft.com`, como **único host permitido**. Los barridos de abajo llevan su
lista blanca explícita y su salida esperada, medida.

**S1 — Dominios reales en el correo.** Solo valen como marcador de lo prohibido o como ejemplo de
dominio.

```bash
grep -RInE 'usc\.es|us\.es|gmail\.com|outlook\.com|hotmail\.com|usal\.es|yahoo\.' \
  crates/campus-mail crates/campus-transporte crates/campus-ui fixtures/correo
```

Salida medida: **9 líneas**, todas esperadas.

```
crates/campus-mail/tests/contrato_diferencial.rs:331:        "@usc.es",
crates/campus-mail/tests/contrato_diferencial.rs:332:        "@gmail.com",
crates/campus-mail/tests/contrato_diferencial.rs:333:        "@outlook.com",
crates/campus-mail/tests/contrato_diferencial.rs:334:        "@hotmail.com",
crates/campus-mail/tests/contrato_diferencial.rs:335:        "usal.es",
crates/campus-mail/src/capacidad.rs:498:        for prohibido in ["access_token", "Bearer ", "refresh_token", "eyJ", "@usc.es"] {
crates/campus-transporte/src/proveedor.rs:311:         dominio (por ejemplo, usc.es)"
crates/campus-transporte/src/proveedor.rs:558:            "https://login.microsoftonline.com/usc.es",
crates/campus-transporte/src/proveedor.rs:560:            "-usc.es",
```

Las cinco primeras son la lista de lo que la prueba prohíbe; `capacidad.rs:498` la de lo que el estado
no puede contener; `proveedor.rs:311` es un ejemplo de dominio en un mensaje de error, y `:558`/`:560`
son dos autoridades **inválidas** que la prueba exige rechazar. Cualquier otra línea es un hallazgo.

**S2 — Direcciones que no son del dominio reservado.**

```bash
grep -RhoE '[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+' crates/campus-mail crates/campus-transporte crates/campus-ui fixtures/correo \
  | grep -viE '\.test$' | sort -u
```

Salida medida: **4 cadenas**, todas casos de rechazo declarados.

```
a@b
alumno@usc
clave@graph.microsoft.com
otro@c
```

`a@b` y `otro@c` son del comentario de `imap.rs:721` (cómo se parte una lista de direcciones);
`alumno@usc` de la lista de direcciones mal escritas de `tests/envio.rs`; y
`clave@graph.microsoft.com` de `adaptadores_tls.rs:1391`, que comprueba que una URL **con credenciales**
se rechaza. Ninguna es una dirección personal. Cualquier otra es un hallazgo.

**S3 — Identificadores de cliente.** El criterio cambió: ahora se distingue lista de rechazo de
credencial.

```bash
# 3a. Todo GUID del árbol. Esperado: 8, y todos en proveedor.rs, entre la lista de rechazo
#     (5) y los dos identificadores sintéticos de sus pruebas (más una repetición).
grep -RInoE '[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}' crates fixtures
```

Salida medida: 8 líneas, las 8 en `crates/campus-transporte/src/proveedor.rs` (`:70`, `:72`, `:74`,
`:76`, `:78` la lista de rechazo; `:420`, `:572` el GUID sintético del tenant; `:477` la prueba del
cliente ajeno). **Lo que importa es la segunda mitad**: que no haya un GUID fuera de un valor
`&'static str` de esa constante.

```bash
# 3b. De dónde sale el identificador: solo del entorno, y solo una vez.
grep -RIn 'env::var' crates/campus-mail crates/campus-transporte

# 3c. Las variables que el correo nombra. Esperado: cuatro, y ninguna es un valor.
grep -Rhno 'MCP_USC_CORREO_[A-Z_]*' crates/campus-mail crates/campus-transporte \
  | sed 's/.*://' | sort -u
```

Salida medida para 3b: **2 líneas** — `campus-mail/src/capacidad.rs:122` (el interruptor del módulo) y
`campus-transporte/src/proveedor.rs:182` (el lector del entorno, que existe para que las pruebas no
toquen el entorno del proceso). No hay ningún otro sitio de donde pueda salir un identificador: ni un
fichero de configuración, ni un valor por defecto, ni una constante con un GUID propio.

Salida medida para 3c: `MCP_USC_CORREO_CLIENT_ID`, `MCP_USC_CORREO_CLIENT_SECRET`,
`MCP_USC_CORREO_TENANT`, `MCP_USC_CORREO_VIA`. Los cuatro son **nombres** de variable
(`proveedor.rs:38-56`); el secreto solo se nombra para rechazarlo (`proveedor.rs:199`).

**S4 — Tokens y claves.**

```bash
grep -RInE 'eyJ[A-Za-z0-9_-]{10,}|BEGIN [A-Z ]*PRIVATE KEY|Bearer [A-Za-z0-9._-]{20,}|(client_secret|refresh_token|access_token)[[:space:]]*[:=][[:space:]]*[^[:space:]"]+' \
  crates fixtures/correo
```

Salida medida: **2 líneas**, las dos marcadores.

```
crates/campus-mail/tests/contrato_diferencial.rs:343:    for marca in ["eyJ", "BEGIN PRIVATE KEY", "client_secret", "refresh_token"] {
crates/campus-mail/src/graph.rs:758:                Some("Bearer TOKEN-QUE-NO-DEBE-SALIR")
```

La segunda es el valor ficticio de la prueba que exige que el `Debug` lo tape (`graph.rs`
`un_enlace_a_otro_origen_no_se_sigue` lo usa para comprobar que la cabecera sí lo lleva y el registro
no).

**S5 — Dominios de fixtures y pruebas.** Ningún dominio fuera de la lista blanca.

```bash
grep -RhoE '[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+' crates/*/tests fixtures | sed 's/.*@//' | sort -u
```

Salida medida: `USC.TEST`, `example.test`, `graph.microsoft.com`, `usc`, `usc.test`. Lista blanca:
`.test`, `.example`, `.invalid`, más `graph.microsoft.com` (en `adaptadores_tls.rs:1391`, como host de
una URL con credenciales que se rechaza). `usc` sale de la dirección rota `alumno@usc`, que es un caso
de rechazo. Fuera de eso, un dominio nuevo es un hallazgo.

**S6 — Cliente de otro programa fuera de la lista de rechazo.**

```bash
grep -RIn 'Thunderbird' crates/campus-mail crates/campus-transporte crates/campus-ui
```

Salida medida: **4 líneas**, y las cuatro son prosa, no código: `capacidad.rs:53` y `:216` (el motivo
del estado), `proveedor.rs:285` (el mensaje de rechazo) y `proveedor.rs:478` (el nombre de una prueba).
Ninguna es un identificador ni una llamada: el rechazo real está en `CLIENTES_DE_OTROS`
(`proveedor.rs:68-79`) y en `validar_client_id` (`proveedor.rs:335`).

## 7. Lo que esta auditoría no cubre

- **No hay ninguna prueba contra un proveedor**, ni la puede haber: B-1, B-2 y B-3 abiertos.
- **No se audita criptografía**: no la hay. `TlsSintetico` no cifra, y lo dice.
- **No se audita el módulo de `#39`**: se lee como oráculo del contrato y de la regla del cliente.
- **No se audita el resto de crates** salvo en lo que toca al árbol de dependencias y al recuento.
- **No se ha ejecutado `cargo doc`** (criterio 7 de la sección 5).
- **Windows y Linux no se han probado aquí**: esta pasada es macOS arm64. Los cubre la matriz de CI,
  que no ha cambiado.

## 8. Verificación reproducible

Todo lo de esta sección se ejecutó desde `rust/` el 2026-12-15, entre las 18:11 y las 18:30 UTC,
sobre `3e810aa` con el árbol limpio. Quien lo repita en el mismo commit tiene que obtener lo mismo.

| Comprobación | Comando | Resultado medido |
| --- | --- | --- |
| Formato | `cargo fmt --all --check` | salida vacía, `exit 0` |
| Linter | `cargo clippy --workspace --all-targets --locked -- -D warnings` | `Finished dev profile`, `exit 0`, cero avisos |
| Linter, en frío | lo mismo tras `cargo clean -p` de los siete crates | `exit 0` en 9,02 s: compiló los siete (`Checking …`) y no emitió un solo aviso |
| Pruebas, módulo apagado | `cargo test --workspace --locked` | **234 pasadas, 0 fallos, 0 ignoradas**, 24 suites, `exit 0` |
| Pruebas, módulo encendido | `CAMPUS_USC_RS_CORREO=1 cargo test --workspace --locked` | **234 pasadas, 0 fallos**, `exit 0` |
| Árbol de dependencias | `cargo tree --workspace -e normal \| grep -E '^(reqwest\|hyper\|openssl\|native-tls\|rustls) '` | ninguna línea (`grep` sale con 1) |
| Paquetes en el árbol | `cargo tree --workspace -e normal --prefix none \| sort -u \| wc -l` | 93 líneas |
| Miembros | `cargo metadata --format-version 1 --locked --no-deps` | 7: `campus-auth`, `campus-cli`, `campus-core`, `campus-mail`, `campus-protocol`, `campus-transporte`, `campus-ui` |
| Ledger | el script de la sección 5 | `100 filas; 100 únicas` |
| CI sin tocar | `git diff df5deb3..HEAD -- .github` | sin salida |
| Cambio total | `git diff --stat df5deb3..HEAD` | 34 ficheros, +8858 / −36 |
| Direcciones reales | barrido S1 | 9 líneas, todas marcadores (sección 6) |
| Direcciones no `.test` | barrido S2 | 4 cadenas, todas casos de rechazo |
| Identificadores | barrido S3 | 8 GUID, los 8 en `proveedor.rs`, entre lista de rechazo y pruebas |
| Tokens | barrido S4 | 2 líneas, las dos marcadores |

Reparto de las 234 pruebas, medido suite a suite y coincidente con `docs/CORREO-INTEGRACION.md:142`:

| Suite | Pruebas |
| --- | --- |
| `campus-mail` unitarias (`src/**`) | 94 |
| `campus-mail` `contrato_diferencial` | 7 |
| `campus-mail` `graph_loopback` | 6 |
| `campus-mail` `imap_loopback` | 6 |
| `campus-mail` doc-test | 1 |
| `campus-transporte` unitarias | 32 |
| `campus-transporte` `adaptadores_tls` | 26 |
| `campus-transporte` `envio` | 25 |
| `campus-transporte` `tls_politica` | 10 |
| `campus-cli` `stdio` | 7 |
| `campus-core` `micro_paridad` | 6 |
| `campus-ui` `correo` | 6 |
| `campus-protocol` `correo_opt_in` | 3 |
| `campus-protocol` `paridad_piloto` | 5 |
| **Total** | **234** |

Dos cautelas para quien lo repita. La primera: `cargo clippy` sale de la caché de `target/` si nada
ha cambiado, así que un `Finished` de 0,08 s no es un linter recién pasado; para forzarlo, `cargo clean
-p` de los siete crates antes (es lo que se hizo aquí, y volvió a salir limpio). La segunda: las cifras
de pruebas de arriba se midieron dos veces, en caliente y en frío, y dieron lo mismo.

Una nota sobre lo que estos números **no** dicen: 234 pruebas verdes sobre guiones y sockets no son
234 pruebas contra un proveedor. Son la demostración de que el contrato, los topes, la redacción del
token y las prohibiciones se cumplen donde hay algo que cumplir. Lo demás es B-6.
