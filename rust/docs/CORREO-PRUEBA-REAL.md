# Plan de la prueba real mínima del correo: ida y vuelta

**Estado: no autorizada y no ejecutable con el árbol de hoy.** Este documento no ejecuta nada. Es lo
que Pablo aprueba o rechaza. Aprobar el plan no lo ejecuta: autoriza a pedir la autorización de cada
paso, uno a uno, y cada paso tiene su propia aprobación registrada (sección 3).

Contexto obligatorio: `docs/CORREO-AUDITORIA.md`. Los bloqueos B-1 a B-5 de ese documento tienen que
estar cerrados con evidencia fechada antes de que este plan tenga algo que ejecutar. Hoy no lo están,
así que lo que se aprueba hoy es el plan, no la prueba.

### Nota de la revisión 2 (HEAD `3e810aa`)

Desde que se escribió este plan, el transporte ha pasado de no existir a existir como contrato. Eso
cambia **qué falta**, no lo que se autoriza:

- **Ya está escrito y probado**: el canal TLS como contrato (`tls.rs`), la aplicación propia
  (`proveedor.rs`, con los cinco clientes ajenos rechazados), la costura del token (`token.rs`), el
  plan de envío con aprobación ligada al contenido (`envio.rs`), el canal de IMAP (`imap_tls.rs`), la
  conexión de Graph (`graph_tls.rs`) y el ejecutor `EjecutorEnvioGraph`.
- **Sigue sin existir**: la criptografía (`impl SesionTls` y su fábrica), el adaptador del token sobre
  el llavero de `#45`, el consentimiento del tenant y la aplicación registrada. Sin esas cuatro cosas
  el paso 5 no tiene con qué.
- **Corrección de alcance**: este árbol **no tiene SMTP**. El único camino de envío que sabe componer
  es `POST /v1.0/me/sendMail` de Microsoft Graph (`graph_tls.rs:49`, `:485`). Una prueba «por
  IMAP/SMTP» no tiene por dónde salir, así que la vía de esta prueba, si se ejecuta, es Graph.

## 1. Alcance exacto

Lo que se autoriza, y nada más:

| Dato | Valor |
| --- | --- |
| Mensajes enviados | **uno (1)**, de texto plano, sin adjuntos |
| Remitente | dirección propia A, confirmada por Pablo |
| Destinatario | dirección propia B, confirmada por Pablo |
| Copias | ninguna: ni CC, ni CCO, ni una segunda dirección de ningún tipo |
| Terceros | ninguno. Ni profesorado, ni compañeros, ni una lista, ni un alias |
| Intentos de envío | **uno (1)**. Un resultado ambiguo no se reintenta |
| Lecturas | solo la del mensaje de la prueba, y solo por una de las dos rutas del paso 6 |
| Asunto | `[TEST] ida y vuelta <nonce>`, con `<nonce>` de 16 hex decidido antes y escrito en el plan |
| Cuerpo | la plantilla del paso 3, sin datos personales, con la huella del plan dentro |
| Vía | **Graph**, `POST /v1.0/me/sendMail`. No hay SMTP en este árbol, así que no hay una segunda vía de envío |
| Alcance pedido | el mínimo: `Mail.Read` para la vuelta y `Mail.Send` para el envío. Nunca `Mail.ReadWrite` |
| Duración | una sesión; si se interrumpe, no se reanuda: se cierra y se informa |

Las dos direcciones se escriben siempre como marcadores —«dirección propia A, confirmada por Pablo»,
«dirección propia B, confirmada por Pablo»—. Los valores reales no entran en este repositorio, ni en
un commit, ni en este documento. Viven en el fichero de plan del paso 3, que está fuera del
repositorio y se borra al terminar.

Que las dos sean «propias» significa: las dos son del titular que aprueba, y ninguna es de un tercero.
Si alguna no lo es, la prueba no se hace: no se sustituye por otra cuenta.

## 2. Prohibiciones explícitas

Estas no son recomendaciones. Cada una es un criterio de aborto.

1. **No listar el buzón.** Nada de `LIST`, ni de enumerar carpetas, ni de contar mensajes.
2. **No volcar el buzón.** Nada de traer una página, ni «los últimos diez», ni «solo los asuntos».
3. **No buscar en el buzón** salvo el `SEARCH HEADER Message-ID` del paso 6 ruta R2, que devuelve
   identificadores y no contenido, y del que se usa **un** resultado.
4. **No abrir ni leer correo ajeno.** Ni de la cuenta A, ni de la B, ni de nadie. El único mensaje
   que se lee es el de la prueba, y solo para comprobar que es el que se mandó.
5. **No consultar la papelera.** Tampoco el correo enviado, más allá del mensaje de la prueba.
6. **No CC, no CCO, no terceros.** Ni en copia oculta «para ver si llega».
7. **No enviar a profesorado ni a compañeros.** Ni con su permiso verbal.
8. **No reintentar un envío ambiguo.** Si no se sabe si salió, no se vuelve a mandar: se documenta y
   se para. Un `timeout` después de `DATA`, un `4xx`, un `5xx`, un socket que se cierra o una
   excepción son todos ambiguos.
9. **No usar el cliente de Thunderbird ni el de ningún otro programa**, ni su identificador, ni su
   consentimiento, ni su token. Si la única forma de llegar fuera reutilizar el cliente de otro
   programa, la prueba está bloqueada, no resuelta.
10. **No guardar tokens** en ficheros, ni en variables de entorno persistentes, ni en el historial del
    intérprete de órdenes.
11. **No tocar el buzón del Campus, ni la sesión del Campus, ni el llavero.** Esta prueba es de
    correo y de nada más.
12. **No improvisar un destinatario alternativo** si el paso 2 falla.

## 3. La aprobación

### 3.1. Qué se le enseña a Pablo, antes de cada efecto

Antes de ejecutar el envío —y antes de leer la vuelta— se le enseña, junto y sin prisa:

1. el **destinatario**, escrito entero;
2. el **asunto exacto**, con el nonce;
3. el **cuerpo exacto**, byte a byte, tal como va a viajar (no un resumen ni una descripción);
4. la **huella del plan**, 40 hexadecimales;
5. el **comando exacto** que se va a ejecutar y con qué ejecutor;
6. el **residuo** que va a quedar y que no se puede borrar (paso 8);
7. lo que **no** demuestra la prueba (sección 5).

Se enseña el fichero, no una paráfrasis: `cat` del plan, con la huella calculada delante.

### 3.2. Cómo se registra que aprobó esa operación concreta

Una línea por operación, en `$TMPDIR/prueba-correo/aprobacion.txt`, fuera del repositorio:

```
2026-12-16T10:04:00Z  ACCION=enviar  HUELLA=<40 hex>  APROBADO_POR=Pablo  VIA=<imap|graph>
  ENSENADO=destinatario,asunto,cuerpo,huella,comando,residuo
  TEXTO_APROBADO="adelante con este envío con esta huella"
```

- La huella de la línea tiene que ser **la misma** que la del plan que se enseñó.
- La aprobación vale **24 horas** desde que se emite la huella. Pasado ese plazo, se vuelve a enseñar
  y se vuelve a aprobar.
- El registro se copia al informe final (sección 7) antes de borrar el directorio temporal.

### 3.3. Un permiso general no es aprobación de una operación concreta

«Adelante con el correo», «haz la prueba», «tienes mi visto bueno» no autorizan nada. Lo que autoriza
es una línea como la de arriba, con la huella de **ese** plan. Si el plan cambia una letra, cambia la
huella, la línea anterior ya no sirve y hay que volver a enseñar y a aprobar. Y no hay excepción por
prisa: si no hay línea, no hay envío, aunque el plan esté aprobado en abstracto.

## 4. Pasos, con criterio de éxito y de aborto

### Paso 1 — Cerrar los bloqueos, sobre el papel

- **Qué se hace**: leer `docs/CORREO-AUDITORIA.md` y comprobar que están cerrados, con evidencia
  fechada: B-1 (consentimiento del tenant), B-2 (aplicación propia registrada), B-3 (canal TLS: falta
  una `impl SesionTls` real y su fábrica, con la biblioteca elegida por escrito) y B-4 (adaptador del
  token sobre el llavero de `#45`). B-5 —los dos adaptadores— se cierra solo cuando existan las dos
  piezas anteriores, así que no se comprueba aparte.
- **Éxito**: los cuatro cerrados y la evidencia archivada fuera del repositorio. La prueba
  `ninguno_de_los_dos_adaptadores_puede_hablar_con_un_servidor_de_verdad`
  (`crates/campus-transporte/tests/adaptadores_tls.rs:1665`) tiene que haber cambiado de sentido: ese
  cambio es la señal de que B-3 y B-5 se cerraron de verdad y no solo en el papel.
- **Aborto**: cualquiera abierto. No se sigue: se va a la sección 6 y se documenta el bloqueo.
  **Este paso es donde se para hoy.**

### Paso 2 — Confirmar las dos direcciones

- **Qué se hace**: Pablo confirma por escrito que la dirección A y la dirección B son suyas, y que
  las dos están verificadas para esta prueba. Se dan de alta como `DireccionPropia` con
  `verificada = true` en la agenda del día.
- **Éxito**: dos direcciones en la agenda, las dos verificadas, y la confirmación escrita en
  `aprobacion.txt`.
- **Aborto**: una no está confirmada, o no está verificada, o alguien propone una tercera. No se
  sigue, y no se elige otra por cuenta propia.

### Paso 3 — Escribir el plan y calcular la huella

- **Qué se hace**: se escribe `$TMPDIR/prueba-correo/plan.json` (esquema en la sección 7) con el
  nonce, el `Message-ID` que se va a usar, las dos direcciones reales, el asunto, el cuerpo y el
  residuo aceptado. Se calcula la huella con `shasum -a 1 plan.json` y se apunta.
- **Éxito**: el fichero existe fuera del repositorio, la huella está calculada y el plan se ha
  enseñado entero (`cat`) a Pablo.
- **Aborto**: cualquier campo no coincide con lo enseñado, o el plan acaba dentro del repositorio
  (`git status` lo delata). Un plan versionado es un plan rechazado.

### Paso 4 — Registrar la aprobación

- **Qué se hace**: se escribe la línea de la sección 3.2 con la huella del paso 3.
- **Éxito**: la línea existe, la huella coincide al carácter y no han pasado 24 horas.
- **Aborto**: no hay línea, o la huella no coincide, o el plazo pasó. Sin línea no hay paso 5.

### Paso 5 — El envío, una vez

- **Qué se hace**: un único despacho del plan aprobado, con su aprobación ligada al contenido, contra
  un ejecutor real. Ni un intento más, en ninguna circunstancia.
- **Éxito**: el ejecutor devuelve un estado **definitivo** de aceptación (el servidor SMTP contesta `250`
  con su identificador; Graph contesta `202`, que no trae identificador, y entonces el criterio es el
  estado y el `Message-ID` del plan), y el `Message-ID` que se aceptó es el del plan.
- **Aborto**: cualquier ambigüedad. `timeout`, `4xx`, `5xx`, socket cerrado, excepción, o un estado
  que no se sabe leer. Se para, se escribe «efecto ambiguo» en el informe, el residuo se cuenta como
  desconocido y **no se reintenta**. Tampoco se emite una aprobación nueva para volver a intentarlo:
  eso sería el reintento con otro nombre.

### Paso 6 — La vuelta, sin leer el buzón de más

Dos rutas. Solo una se usa, y se elige antes de empezar.

**R1 — por fichero, sin canal de lectura (preferida).**

- Pablo guarda el mensaje recibido en `$TMPDIR/prueba-correo/recibido.eml`, fuera del repositorio, y
  lo entrega. No hay ninguna conexión de lectura: el mensaje se analiza en local con el lector de
  MIME de `campus-mail` y su saneado.
- **Éxito**: el fichero existe y es el mensaje de la prueba.
- **Aborto**: el fichero no llega, o llega otra cosa, o alguien propone «buscar en la bandeja» para
  resolverlo. Eso último está prohibido (sección 2, punto 3).

**R2 — por canal de lectura, solo si B-3 y B-5 están cerrados.**

- Un `SEARCH HEADER Message-ID <el del plan>` y, si devuelve exactamente un resultado, un único
  `FETCH` de ese `UID` con `BODY.PEEK[]`. Nada más. Ni `BODY[]` sin `PEEK` (marcaría el mensaje como
  leído), ni una segunda página, ni otra carpeta.
- **Éxito**: un `UID`, un mensaje, y su `Message-ID` es el del plan.
- **Aborto**: cero resultados, más de uno, o cualquier cosa que invite a mirar alrededor.

### Paso 7 — Comprobar que el que vuelve es el que se mandó

Todos los criterios son obligatorios. Si uno falla, la prueba **falla**; no se ajusta el criterio.

| Comprobación | Cómo |
| --- | --- |
| `Message-ID` | idéntico, byte a byte, al que se apuntó en el plan |
| `Subject` | idéntico byte a byte, con el mismo nonce |
| `From` | la dirección A, y solo una |
| `To` | la dirección B, y **una sola**; sin `Cc`, sin `Bcc`, sin lista |
| Cuerpo | `sha256` del texto normalizado (CRLF→LF, sin la firma que añade el proveedor) idéntico al del plan |
| Adjuntos | cero partes de adjunto; un solo `Content-Type: text/plain` |
| Contenido | pasa por el saneado del motor y no trae HTML activo ni recursos |
| Marca | la respuesta del motor lleva `content_is_untrusted: true` |

La comprobación se hace con el mismo código que corre en las pruebas sintéticas (lector de MIME,
saneado, huella), y su resultado se escribe en el informe con los valores delante: nonce,
`Message-ID`, y los dos `sha256` del cuerpo. **Sin esos cuatro valores escritos, la prueba no está
hecha**, aunque «haya llegado el correo».

### Paso 8 — El estado que se restaura

- Se borra `$TMPDIR/prueba-correo/` excepto la copia del registro de aprobación, que va al informe.
- El token se descarta de la memoria del proceso; no se escribió en disco ni en una variable
  persistente, y se comprueba: `env | grep -i token` vacío, y el historial del intérprete de órdenes
  sin la línea del token.
- `CAMPUS_USC_RS_CORREO` sigue **sin definir** (o en el valor que tenía antes), y el servidor sigue
  publicando cuatro herramientas, no cinco.
- Ninguna configuración del sistema tocada: ni el llavero, ni el cliente de correo del sistema, ni el
  cortafuegos, ni la red.
- `git status -s rust` sin un solo fichero de la prueba.
- **Residuo que no se puede borrar**: dos mensajes, uno en Enviados de la cuenta A y uno en Entrada de
  la cuenta B. Borrarlos exigiría un permiso de escritura del buzón (`Mail.ReadWrite`) que este
  proyecto no pide a propósito (auditoría, B-8). Pablo lo acepta por escrito en la línea de
  aprobación antes de que se envíe nada, y el informe dice cuántos son y dónde están.

## 5. Qué NO demuestra esta prueba aunque salga bien

- **No demuestra que el tenant de la USC consienta** la aplicación para otros alumnos: demuestra que
  un tenant autorizado la aceptó una vez, para una cuenta, un día.
- **No demuestra la política de MFA** de la universidad, ni el comportamiento con un segundo factor
  distinto, ni la renovación del permiso a los 90 días.
- **No demuestra nada sobre otros buzones**: ni compartidos, ni de departamento, ni delegados.
- **No demuestra el resto del motor**: ni búsqueda compleja, ni hilos, ni adjuntos, ni carpetas
  distintas de Entrada. Un mensaje de una línea no ejercita el MIME anidado, ni el HTML, ni los
  literales grandes de IMAP.
- **No demuestra cifrado**: el TLS lo hace una biblioteca que se audita aparte. Aquí se comprueba que
  el mensaje llega, no que el canal sea seguro.
- **No demuestra nada de Windows ni de Linux**: si se ejecuta en un sistema, es ese sistema.
- **No demuestra velocidad, ni límites de ritmo, ni comportamiento bajo `429`** repetido.
- **No demuestra que no haya fugas de token** en niveles de registro que esta prueba no atraviesa.
- **No es una prueba de carga ni de robustez.** Es una prueba de que el camino mínimo existe.

## 6. Si falta acceso legítimo

Si en cualquier punto falta lo que hace legítima la operación —el consentimiento del tenant, la
aplicación registrada, el canal, el llavero, o la confirmación de las dos direcciones—:

1. **se documenta el bloqueo** en el informe, con qué falta, qué haría falta para desbloquearlo y la
   fecha;
2. **no se improvisa**: no se usa el buzón de otra persona, ni una cuenta de prueba no autorizada, ni
   el cliente de Thunderbird, ni el de otro programa, ni el consentimiento de un tercero, ni se pide
   a nadie que reenvíe el mensaje «para que llegue»;
3. **la prueba queda pendiente**, no «hecha con reservas». Un informe que diga «no se pudo» es un
   informe correcto; uno que diga «se hizo de otra manera» no lo es.

## 7. Plantilla del plan y de la huella

El plan vive en `$TMPDIR/prueba-correo/plan.json`, fuera del repositorio, y se borra al terminar. Los
campos son estos; los valores entre comillas angulares son marcadores, y en el fichero real van los
valores que Pablo confirme:

```json
{
  "prueba": "correo-ida-y-vuelta/1",
  "fecha": "<AAAA-MM-DDThh:mm:ssZ>",
  "nonce": "<16 hex>",
  "message_id": "<nonce@dominio de la dirección A>",
  "de": "<dirección propia A, confirmada por Pablo>",
  "para": "<dirección propia B, confirmada por Pablo>",
  "asunto": "[TEST] ida y vuelta <nonce>",
  "cuerpo": "Prueba de ida y vuelta del modulo de correo.\nNonce: <nonce>\nHuella del plan: <40 hex>\nSi lees esto y el asunto coincide, la prueba ha llegado.",
  "cuerpo_sha256": "<64 hex>",
  "via": "<imap|graph>",
  "alcance_pedido": "<lectura+envio>",
  "residuo_aceptado": "2 mensajes (1 en Enviados de A, 1 en Entrada de B); no se borran",
  "huella": "<40 hex>"
}
```

La **huella del plan** se calcula así, y es la que se enseña y se registra:

```bash
cd "$TMPDIR/prueba-correo"
shasum -a 1 plan.json | cut -d' ' -f1
```

Nota sobre dos huellas distintas, que no hay que confundir: la del comando de arriba es la del
**fichero de plan**, la que se enseña a Pablo y se escribe en la aprobación. El crate
(`crates/campus-transporte/src/envio.rs`) calcula además su propia huella interna sobre el mensaje
canónico (direcciones, asunto y cuerpo con su longitud delante) y la usa para atar la aprobación al
contenido. Si las dos existen, se apuntan las dos en el informe.

## 8. Qué falta para poder ejecutar esto

No es una lista de deseos: sin esto, el paso 5 no tiene con qué. Estado medido en `3e810aa`: las seis
piezas del transporte están escritas, pero **por dentro faltan dos cosas** —la criptografía y el
adaptador del token— y sin ellas nada sale de casa.

1. **La criptografía.** Una `impl SesionTls` real y su `FabricaSesiones`, con la biblioteca TLS elegida
   por escrito (`rustls` o `native-tls`: hoy la CI prohíbe las dos) y con plazo de lectura, que el
   contrato no tiene. Es B-3 y es la pieza que desbloquea todo lo demás. *No existe.*
2. **El token.** El adaptador de `ProveedorToken` sobre el gestor de `#45`; la forma está escrita en
   `crates/campus-transporte/src/token.rs:21-57` y no implementada. *No existe.*
3. **Levantar el rechazo de `ModoEnvio::Produccion`** en `planificar`
   (`crates/campus-transporte/src/envio.rs`), que hoy devuelve `ProduccionNoAutorizada`. Ese cambio es
   una decisión de Pablo, con su revisión y su prueba, y **no se hace para esta prueba sin aprobarlo
   aparte**: saltárselo por la puerta de atrás convertiría la garantía en un comentario.
4. **Un binario o ejemplo de prueba** que haga exactamente los pasos 2 a 7 y nada más, llamando a
   `despachar` y no al ejecutor por su cuenta (ver N-2 de la auditoría: llamar al ejecutor se salta la
   aprobación). Que no exista una herramienta MCP que envíe correo es deliberado: la prueba se ejecuta
   por un camino que se lee entero, no por una herramienta expuesta.

Lo que **ya no** falta, y conviene decirlo para no pedirlo dos veces: la validación de la aplicación
propia (`proveedor.rs`), el plan con aprobación ligada al contenido y sin copias (`envio.rs`), el
ejecutor de Graph (`EjecutorEnvioGraph`, `graph_tls.rs:520`), los dos adaptadores (`imap_tls.rs`,
`graph_tls.rs`) y la documentación del transporte (`docs/CORREO-TRANSPORTE.md`).

## 9. Informe final

Se escribe en `$TMPDIR/prueba-correo/informe.md`, fuera del repositorio, y se copia donde Pablo diga.
Contiene, como mínimo:

- la huella del plan y la línea de aprobación, con su fecha;
- el resultado del paso 5, con el estado que devolvió el ejecutor;
- los cuatro valores del paso 7: nonce, `Message-ID`, `sha256` del cuerpo mandado y `sha256` del
  cuerpo recibido;
- el residuo exacto (cuántos mensajes, en qué carpeta, con qué asunto);
- lo que se restauró y cómo se comprobó;
- lo que **no** demuestra, copiado de la sección 5;
- si quedó bloqueada: qué falta, y la fecha del bloqueo.

Nada de direcciones reales en el informe: se escriben como «A confirmada por Pablo» y «B confirmada
por Pablo». El nonce y los `sha256` sí van enteros: son lo que hace verificable el resultado sin
enseñar el buzón de nadie.
