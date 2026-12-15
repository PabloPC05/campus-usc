# El motor de correo en Rust: qué hay, qué se prueba y qué está bloqueado

Este documento describe `crates/campus-mail`, la pieza de correo del piloto. No es el módulo de
autenticación de `#39` (`docs/CORREO-MODULO.md` en la rama `desktop/outlook-usc`): aquí no hay
OAuth, ni llavero, ni navegador, ni una sola conexión de red. Lo que hay es **el motor**: el
contrato de datos portado, dos adaptadores (IMAP y Graph) sobre costuras inyectables, el saneado del
contenido, las descargas a una ruta segura y un buzón sintético para probarlo todo.

## Lo que está implementado

| Módulo | Qué hace | Qué no hace |
| --- | --- | --- |
| `contrato` | Las siete operaciones, los alias de carpeta, las claves de raíz cerradas, los topes y los siete códigos de error, con los mensajes del original | No decide nada: acepta o rechaza un `Value` |
| `mensaje` | Tipos del contrato (mensaje, dirección, adjunto, carpeta) y traducción de uso especial a alias | No construye mensajes desde cero sin datos |
| `busqueda` | Sintaxis de consulta (con sus variantes en castellano) a criterios de IMAP y a `$filter`/`$search` de Graph | `has:attachment` no existe en IMAP: se filtra en local, y se dice |
| `hilo` | Raíz por el primer `References`, `id = cuenta:sha1(raíz)[:10]` | Sin `References` ni `Message-ID` no hay hilo: no se inventa uno |
| `mime` | Cabeceras desplegadas, `multipart` (3 niveles), base64/quoted-printable, charsets, adjunto frente a firma | No es un lector de correo completo: sin `message/rfc822` anidados |
| `codificacion` | base64, quoted-printable y palabras codificadas RFC 2047 | No hace criptografía |
| `saneado` | Texto preferente, HTML reducido a etiquetas inocuas sin atributos, redacción de secretos | No pinta HTML ni resuelve enlaces |
| `adjuntos` | Nombre saneado, destino comprobado, `create_new`, permisos de propietario, tope de 10 MB | No descarga nada que no se pida explícitamente |
| `imap` | Órdenes y literales, paginación por `UID`, `BODY.PEEK`, perfilado del hilo en local | Sin TLS, sin XOAUTH2, sin IDLE |
| `graph` | `$select`/`$expand`/`$filter`, `@odata.nextLink`, `Retry-After` | Sin token propio: lo recibe |
| `http` | Pedido y respuesta, `Debug` que tapa el token, `Retry-After` | **Nada de red**: solo el trait |
| `transporte` | La política de destinos y el cliente HTTPS con `rustls`, redirecciones sin seguir y el token atado a su dominio | No autentica ni guarda sesiones; sin consentimiento no hay buzón |
| `envio` | Borrador y envío con dos aprobaciones humanas, modo de prueba y registro de idempotencia | No tiene contactos ni lee la bandeja |
| `hilo`, `huella` | SHA-1 propio, con los vectores de la RFC 3174, para que los `id` no cambien entre motores | No se usa para seguridad |
| `sintetico` | Buzón en memoria, canal y conexión de guion, reproducción de las fixtures de `#39` | No es compatibilidad con un buzón real |
| `capacidad` | El registro opt-in y el estado honesto | No enciende nada solo |

### El contrato es el de `#39`, y se compara con él

`crates/campus-mail/src/contrato.rs` es un port de `campus_usc_core/correo/contrato.py` (rama
`desktop/outlook-usc`, commit `2c1ca5a`). No se reescribió «a ojo»: `rust/tools/correo-paridad/make_golden.py`
saca el `contrato.py` del oráculo con `git show`, ejecuta una matriz de 94 casos y guarda el
resultado en `rust/fixtures/correo/golden_contrato.json`. La prueba
`crates/campus-mail/tests/contrato_diferencial.rs` repite la matriz contra el port y compara **el
texto exacto de cada rechazo**, incluido el formato de lista de Python (`['alfa', 'zeta']`), el
`None` de un código nulo y el `True` de un booleano.

Estado medido en esta rama: **93 de 94 casos coinciden al carácter** (41 aceptados, 53 rechazados) y
el que no, está declarado aquí abajo.

### Divergencias conocidas del port

**Una sola en la matriz de 94 casos**, y está declarada en la prueba (`DIVERGENCIAS`), que falla si
la lista crece, si el texto cambia o si la divergencia desaparece sin quitarla de la lista. La
garantía es tan fuerte como la matriz: un caso que no esté en ella no está comparado, y por eso
fuera de la matriz quedan dos clases de accidente de Python que no se reproducen a propósito
—enteros por encima de 2⁶⁴, que Python acepta como bignums, y un código de error que sea lista u
objeto, cuyo `repr` de Python no se copia—. Se dice para no vender más de lo que hay.

| Qué | Por qué | Qué hace Rust |
| --- | --- | --- |
| Un elemento de una lista que no es un objeto (`{"carpetas": ["…"]}`) | Python aplica `set(carga)` sobre la cadena y el mensaje acaba siendo la lista de sus caracteres; reproducir eso sería copiar un accidente, no un contrato | dice `una carpeta tiene que ser un objeto` |

Y tres cosas que costaron una revisión independiente y ahora **sí** coinciden con el original:

- **Espacios de Python**: `str.isspace()` incluye U+001C–U+001F, que no son `White_Space` en Unicode.
  Un `id` de un solo U+001F pasaba el port y el original lo rechazaba; ahora los dos lo rechazan.
- **Enteros sin techo**: Python no tiene `i64`. Un `bytes` de 2⁶⁴−1 tiene que fallar por pasar del
  tope, con su número exacto en el mensaje, no por no caber en un entero.
- **Códigos de error que no son texto**: `{"error": true}` se imprime `True` en los dos lados.

Las fixtures son las de `#39` (`docs/correo/fixtures/correo_sintetico.json`), copiadas a
`rust/fixtures/correo/correo_sintetico.json` con su procedencia en `PROCEDENCIA.json`. Una prueba
falla si la copia se separa del original cuando las dos ramas conviven en el árbol. El SHA-1 de
`PROCEDENCIA.json` se comprueba sobre el contenido con LF, porque git en Windows convierte los
finales de línea al sacar los ficheros y el hash de los mismos datos no debería depender de la
configuración del clon; la prueba pasa el mismo caso por las dos formas para que la de Windows no
quede sin cubrir en una máquina que no lo es.

```bash
python3 rust/tools/correo-paridad/make_golden.py   # regenera el dorado desde la rama de #39
cargo test -p campus-mail contrato_diferencial
```

### Los dos adaptadores, y qué se prueba de cada uno

**IMAP** (`imap.rs`). Compone órdenes y lee respuestas con literales `{n}`. Tres decisiones que se
prueban y no son de estilo:

1. **La paginación va por `UID`**, no por número de mensaje: un `UID` sobrevive a que alguien borre
   otro mensaje, y el número no. El cursor viaja en `siguiente_pagina` como `i:<uid>`.
2. **Se pide con `BODY.PEEK` y nunca con `BODY[]`**: `BODY[]` marca el mensaje como leído. Leer no
   puede tener efectos, y hay una prueba que falla si aparece una orden sin `PEEK`.
3. **`has:attachment` se resuelve en local** descargando cada candidato, porque IMAP no tiene ese
   criterio. Está dicho aquí y en el código: es más lento y es lo único honesto.

El `id` de un mensaje es `i:<uid>:<carpeta en base64 sin relleno>`. Lleva la carpeta dentro para
poder leer un mensaje sin haber buscado antes y sin guardar estado entre llamadas.

**Graph** (`graph.rs`). Traduce JSON de Graph al contrato: `from` como objeto y `toRecipients` como
lista, adjuntos con `isInline`, `conversationId` para el hilo. Pagina con `@odata.nextLink` —el
contrato prohíbe calcular un `skip` a mano— y traduce los estados: `401`/`403` a `sin_permiso`,
`404` a `no_existe`, `429`/`503` a `throttled` con su `Retry-After`, y por encima de 120 s a
`limite` («se deja de reintentar»). Un `429` sin `Retry-After` se reintenta con 30 s, y está escrito
que es una suposición.

### El contenido no confiable

Un correo lo escribe cualquiera. Al leer:

- el texto prefiere `text/plain`; si no hay, se saca del HTML con el mismo conversor que el resto del
  servidor usa para el material del Campus;
- el HTML que se devuelve pasa por `html_seguro`: **sin atributos**, con una lista blanca de
  etiquetas, y con el contenido de `script`, `style`, `noscript`, `iframe`, `object`, `embed`, `svg`,
  `template` y `form` tirado entero;
- el HTML se acota al mismo tope que el texto (4 MB): el contrato solo mide `texto`, así que sin ese
  corte un mensaje con un HTML enorme se materializaría entero y viajaría en la respuesta;
- las etiquetas que traen un recurso (`img`, `picture`, `source`, `video`, `audio`, `track`, `link`,
  `base`, `meta`) se descartan: una imagen remota es un píxel de seguimiento, y aquí no se pide;
- las URL con parámetros sensibles (`token`, `sesskey`, `password`…) se redactan con la función del
  Campus;
- la respuesta lleva siempre `content_is_untrusted: true`, y sin esa marca el contrato rechaza la
  respuesta.

### Las descargas

Un adjunto **no se descarga solo**. `adjuntos::descargar` exige el `id` y el índice:

- el nombre que manda el remitente es dato no confiable: se queda en su último componente, se quitan
  los caracteres de control y los prohibidos por Windows, se recortan los puntos, se corrigen los
  nombres reservados (`CON`, `LPT1`…) y se recorta a 120 caracteres conservando la extensión;
- el destino se resuelve y se comprueba que cuelga del directorio permitido;
- se escribe con `create_new` (no se sobrescribe nada) y con permisos `0600` en Unix;
- el tamaño declarado y el contenido en base64 tienen que cuadrar antes de tocar el disco.

### Las escrituras: apagadas por defecto, simuladas con aprobación

El trait `MotorCorreo` tiene `borrador` y `enviar`, y los dos adaptadores reales devuelven
`SinPermiso`. El único motor que las implementa es el sintético, y solo con una `AprobacionHumana`
emitida para esa acción concreta que **se gasta al usarla**: una segunda llamada con la misma
aprobación falla, que es exactamente lo que impide duplicar un envío. Y el sintético no guarda nada:
devuelve un `id` simulado y lo dice.

## Cero red en reposo, y la red detrás de una política

- El transporte HTTPS vive en `transporte/`: `reqwest` con `rustls` y las raíces dentro del binario,
  las mismas que `campus-auth`. **Nunca** la pila TLS del sistema: la CI busca por nombre `openssl`,
  `native-tls`, `hyper-tls`, `schannel` y `security-framework` y falla si aparecen.
- `campus-mail` depende de `campus-core`, `campus-writes`, `serde_json`, `thiserror`, `reqwest` y
  `tokio`. El lock no gana ni un paquete: `reqwest` y `rustls` ya estaban por `campus-auth`.
- El cliente no se construye al arrancar ni en `estado()`: se construye cuando alguien pide un
  adaptador con transporte, y entonces nace **apagado** para cualquier destino que no esté en la
  política. En reposo no hay hilos de fondo, ni temporizadores, ni sockets.
- Las pruebas usan `std::net` contra `127.0.0.1` con un puerto efímero, y el transporte de verdad se
  prueba con TLS de laboratorio contra una CA sintética. Sigue siendo bucle local: ninguna prueba
  sale de la máquina.
- El buzón real sigue cerrado, y ahora por una razón escrita: ver `docs/CORREO-TRANSPORTE.md` §7.

## Lo que está bloqueado, con el motivo exacto

**No hay ruta a un buzón real, y no es un olvido.** Lo que falta no es código de este crate:

1. **El permiso lo tiene que consentir el proveedor.** Un permiso delegado de `Mail.Read` exige
   consentimiento del tenant; si la universidad lo tiene restringido, un alumno no puede concederlo.
   La política de la USC **no se ha verificado aquí**: no se ha consultado su tenant ni se ha hecho
   ningún acceso.
2. **No hay aplicación registrada.** El módulo de `#39` exige `MCP_USC_CORREO_CLIENT_ID` con una
   aplicación propia del alumno. Este piloto no registra aplicaciones, no pide tokens y no abre
   navegadores.
3. **No hay llavero.** El token entra por el constructor (`TokenAcceso`) y solo sale en la cabecera
   `Authorization`. Guardarlo es de la interfaz, no del motor.
4. **TLS ya hay, y no es lo que falta.** El transporte HTTPS con `rustls` está escrito y probado
   contra una CA sintética: verificación de cadena, nombre y fecha, redirecciones sin seguir, el
   `Bearer` atado a su dominio y una lista cerrada de destinos. Lo que sigue faltando es el
   consentimiento, que no lo da un certificado. **IMAP con XOAUTH2 no está implementado**: Microsoft
   exige para eso un consentimiento de administrador del tenant y registrar el *service principal* en
   Exchange, y ninguna de las dos cosas está a nuestro alcance. Detalle y fuentes en
   `docs/CORREO-TRANSPORTE.md` §7.

Por eso el motor publica **una** herramienta (`correo_motor_estado`), opt-in, que dice
`lectura_disponible: false`. No se anuncia ninguna herramienta de lectura: anunciar lo que no hay
sería mentir sobre el alcance.

## Cómo se usa en un laboratorio

Sin permiso, sin cuenta y sin red, hay tres formas de ejercitar esto:

```rust
// 1. El buzón sintético, que se comporta como un motor (pagina, agrupa, sanea).
let mut buzon = campus_mail::sintetico::Buzon::nuevo("alumno@usc.test");
buzon.anadir(mensaje, "Adjunto el acta.", None);
let pagina = buzon.buscar(&serde_json::json!({"cuenta": "alumno@usc.test", "limite": 2}))?;

// 2. Las fixtures de #39, reproducidas por el trait del motor.
let juego: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
    "rust/fixtures/correo/correo_sintetico.json")?)?;
let guion = campus_mail::sintetico::Guion::desde_json(&juego)?;

// 3. Un adaptador contra un servidor de bucle local (mira tests/graph_loopback.rs).
```

## Límites conocidos, dichos

- **El hilo se reconstruye sin `THREAD`**: se miran las cabeceras de hasta 200 candidatos de la
  carpeta. Con un buzón grande eso es caro y lo será hasta que haya índice del servidor.
- **Sin compresión IMAP, sin `IDLE`, sin Gmail.** El motor de referencia tiene las tres cosas; este
  no, y no se echa de menos para leer bajo demanda.
- **MIME hasta tres niveles** y un juego de charsets corto (`utf-8`, `iso-8859-1`, `windows-1252`);
  un mensaje con algo exótico se lee con pérdida, no se rompe.
- **El nombre saneado de un adjunto se corta por caracteres y por bytes** (120 y 200): el sistema de
  ficheros cuenta bytes, y un nombre de 120 emojis no se puede escribir.
- **`$search` de Graph es aproximado**: la semántica exacta de KQL la pone el servicio, y aquí solo
  se compone la consulta.
- **La fecha se pierde si el huso viene con nombre** (`CET`): se devuelve vacía en vez de inventar el
  desfase.
- **Los topes de la interfaz no son del proveedor**: 50 mensajes por página, 40 carpetas, 10 MB por
  adjunto, `retry_after` ≤ 120 s.

## Revisión independiente: lo que encontró y cómo se corrigió

Un revisor separado, con el encargo de romperlo, encontró siete cosas reales. Todas están
corregidas, con su prueba:

| Defecto | Arreglo |
| --- | --- |
| **Pánico alcanzable desde la cabecera `Date`**: una zona de cinco *bytes* con un carácter multibyte (`+€a`) cortaba la cadena por índice y mataba el proceso (`panic = "abort"`), es decir, un DoS desde un correo | el desfase se lee byte a byte con comprobación ASCII; prueba con cuatro zonas imposibles |
| **Desbordamiento** al sumar el tamaño de un literal IMAP: `{18446744073709551615}` reventaba la suma | suma con `checked_add` y literales que no sean solo dígitos se descartan |
| El **HTML** de una lectura no tenía tope (solo el texto) | se acota a los mismos 4 MB —**antes** de sanear, para no dejar un pico de memoria de tres veces la entrada— con su prueba |
| El `Debug` de `RespuestaHttp` **no redactaba** `Set-Cookie` ni `WWW-Authenticate` | `Debug` manual con la misma lista de cabeceras secretas; prueba con una cookie falsa |
| Con `CAMPUS_USC_RS_CORREO=1` la batería de pruebas **se ponía en rojo** (el CLI y el protocolo afirmaban cuatro herramientas) | la biblioteca es pura (`herramientas()`, `herramientas_con(bool)`) y el entorno se lee en el binario (`herramientas_por_entorno()`); las pruebas del CLI fijan el entorno por defecto |
| La paridad **«palabra por palabra»** era falsa en tres bordes (espacios U+001C–U+001F, enteros de 64 bits, códigos de error booleanos) | corregidos y añadidos a la matriz: de 88 a 94 casos, y la única divergencia que queda está declarada y probada |
| Nombres reservados de Windows incompletos (`CONIN$`, `CONOUT$`, `CLOCK$`) | añadidos, con prueba |

Dos más, menores: el nombre de un adjunto ya se corta también por bytes, y la procedencia de las
fixtures se comprueba con el SHA-1 del propio crate (además del sha256 del script), así que no
depende de que la rama de `#39` esté en el árbol.

Y una segunda vuelta del mismo revisor encontró un pico de memoria que la primera no vio: se
saneaba el HTML entero y se recortaba después, así que la memoria del saneado era proporcional al
HTML de **entrada** (32 MB de entrada son 32 MB de `String` intermedio, más la salida). Ahora se
recorta la entrada antes de sanear, y no hace falta medir para saber el tope: ni el intermedio ni la
salida pasan de `LIMITES.cuerpo_bytes`, sea cual sea el tamaño del mensaje. La prueba comprueba el
tamaño de la salida; el tope de la entrada es una propiedad del código, no una aserción.

El revisor también confirmó lo que se pretendía: token sin ruta a un registro, `create_new` sin
sobrescritura ni enlaces, HTML sin atributos, cero `unwrap` en la biblioteca, cero conexiones en
reposo, `Cargo.lock` con una sola entrada nueva, y los dos sha256 de la procedencia cuadrando con el
commit del oráculo.

## Qué no se ha hecho

- No se ha accedido a ningún buzón, ni al de Pablo, ni al de una cuenta de prueba.
- No se ha pedido ningún token, ni se ha usado el cliente de Thunderbird ni el consentimiento de
  otro programa.
- No se ha leído ningún llavero, ni cookies, ni perfiles de navegador, ni `correo.json`.
- No se ha copiado código del motor privado de Pablo: ver `docs/CORREO-LICENCIA.md`.
- No se ha tocado la configuración del host ni de Lisa, y no se ha desplegado ni publicado nada.
- Las pruebas sintéticas **no** prueban compatibilidad con el tenant de ninguna universidad.
