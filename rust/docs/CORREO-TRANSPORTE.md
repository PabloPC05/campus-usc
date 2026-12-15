# El transporte del correo: contrato, dobles y bloqueos

Este documento describe `crates/campus-transporte`, la capa que va encima del motor
([`CORREO-MOTOR.md`](CORREO-MOTOR.md)) y por debajo de la interfaz. El motor compone órdenes y valida
el contrato; este crate decide **por dónde** saldrían y **qué** se podría enviar. Ninguno de los dos
tiene red.

La frase que resume el estado, y de la que no se puede leer de más: **el contrato del transporte está
escrito y probado; el canal criptográfico no existe**. Todo lo que hay al otro lado de la costura son
dobles de prueba que no cifran, y por eso este crate no puede hablar con `outlook.office365.com` ni
con `graph.microsoft.com`. No es un olvido: el árbol de dependencias del piloto prohíbe clientes de
red y esa prohibición la comprueba la CI. Añadir una biblioteca TLS es una decisión de una fase con
permiso, no un cambio de este crate.

## Las seis piezas

| Módulo | Qué hace | Qué no hace |
| --- | --- | --- |
| `tls` | TLS implícito (993 IMAP, 443 Graph), versión mínima 1.2, SNI obligatorio, certificado verificado, tope de 16 KiB por trozo; la costura `SesionTls` | **No hace criptografía.** `TlsSintetico` es un guion; `TlsBloqueado` devuelve `NoImplementado` y es lo que hay hoy |
| `proveedor` | La aplicación propia: GUID, autoridad no genérica, sin secreto de cliente, vía `imap` o `graph`, alcance mínimo exacto | No registra nada, no abre nada, no guarda nada: sin `MCP_USC_CORREO_CLIENT_ID` no hay proveedor y lo dice |
| `token` | La costura de acceso delegado de `#45`: `ProveedorToken`, `Cuenta`, `TokenConcedido` con `Debug` redactado, caducidad y alcance | No pide tokens, no abre navegadores, no lee llaveros, no escribe disco |
| `envio` | Un mensaje de prueba a una dirección propia verificada, con `[TEST]`, tope de 64 KiB, huella del contenido y aprobación humana de un solo uso ligada a esa huella | No envía nada: el ejecutor de hoy es `EjecutorBloqueado`, y `ModoEnvio::Produccion` no se puede planificar |
| `imap_tls` | `CanalImap` sobre `SesionTls`: etiqueta, `AUTHENTICATE XOAUTH2` una sola vez, respuesta entera con literales por bytes, topes de 16 MiB por literal y 24 MiB por respuesta | No manda `CAPABILITY`, `SELECT` ni `IDLE`; no reintenta una autenticación fallida; asume SASL-IR y eso no está verificado contra un servidor |
| `graph_tls` | `ConexionHttp` sobre el mismo canal: destino fijo `graph.microsoft.com:443`, HTTP/1.1, `Content-Length` propio, sin `chunked`, sin seguir `3xx`, y el camino de envío `POST /me/sendMail` | No hay reintentos ni tiempos de espera propios; una respuesta `chunked` es un error, no una adivinación |

## El canal: qué exige y por qué no se implementa aquí

La política nace en TLS 1.2 y sin ALPN; `Destino` fija el puerto por la vía y rechaza lo que no es un
nombre de servidor (esquema, espacios, IP literal, longitud desmedida). Un `Negociacion` con
`certificado_verificado() == false` no se puede construir: un canal que no verifica no se abre.

Lo que falta es la `impl SesionTls` real, y con ella tres cosas que este crate **no** decide y que
tienen que estar escritas antes de la primera conexión de verdad:

1. **Qué biblioteca.** `rustls` con raíces del sistema o `native-tls`; la elección arrastra licencias,
   auditoría y una versión fijada. Hoy la CI exige que no esté.
2. **Tiempos de espera.** No están en el contrato: una conexión sin plazo es una conexión que puede
   colgar una herramienta para siempre.
3. **El cierre.** `CanalImap` no tiene operación de cierre, así que el `LOGOUT` tendrá que mandarlo la
   implementación de la sesión al soltarse.

## El proveedor: la aplicación es del alumno, no de otro programa

Reglas, heredadas de la especificación de `#39` (`core/src/campus_usc_core/correo/ajustes.py`) y
reescritas aquí sin copiar el código:

| Variable | Qué es | Si falta |
| --- | --- | --- |
| `MCP_USC_CORREO_CLIENT_ID` | el GUID de **tu** aplicación registrada | no hay proveedor y el error dice qué poner |
| `MCP_USC_CORREO_TENANT` | la autoridad del tenant | obligatoria; `common`, `organizations` y `consumers` se rechazan |
| `MCP_USC_CORREO_VIA` | `imap` o `graph` | obligatoria; cualquier otra cosa se rechaza con su valor |
| `MCP_USC_CORREO_CLIENT_SECRET` | **no debe existir** | si tiene valor, se rechaza: cliente público con PKCE, sin secreto |

Se rechazan los cinco identificadores públicos de otros programas que ya documenta la especificación
(Thunderbird, Office, Azure CLI, Azure PowerShell y OneDrive SyncEngine). Esa lista es dato, no
credencial, y está citada como venida de `#39`. El alcance mínimo se devuelve como cadenas exactas:
`IMAP.AccessAsUser.All` y `SMTP.Send` para la vía IMAP, `Mail.Read` y `Mail.Send` para Graph; pedir
`Mail.ReadWrite` no está en el vocabulario, y ese es justamente el punto.

## El token: la costura con `#45`

El crate no pide tokens. Recibe un `ProveedorToken` y le pide un `TokenConcedido` para una `Cuenta`.
Los errores son los que la interfaz ya conoce (`SinSesion`, `Caducado`, `SinConsentimiento`,
`SinAlcance`, `Llavero`, `Bloqueado`), y el `Debug` de lo concedido imprime `[redactado]`.

El adaptador que conectará esto con el módulo de sesión de `#45` (`rust/local-auth`, `Gestor` →
`SesionAutorizada` → `Secreto::exponer`) está **descrito en la doc del módulo y no implementado**:
esa rama no está en este árbol. Cuando entre, será su `Ambito` el que diga de qué sesión se trata —
el `Gestor` de `#45` guarda la sesión del **Campus**, y el correo es otra cosa.

## El envío: una dirección propia, una aprobación, un intento

`planificar` construye un `PlanEnvio` a partir de tres cosas que tienen que estar:

- una `AgendaPropia` con direcciones **verificadas**. El campo `verificada` es un booleano que pone
  quien construye la agenda: este crate no tiene forma de saber si esa confirmación ocurrió, igual
  que no puede saber quién emitió una aprobación. La agenda la llena la interfaz con las direcciones
  que Pablo confirme, y hoy el binario no tiene ninguna ni usa este crate;
- `ModoEnvio::Prueba` —`Produccion` no se puede planificar, y el motivo está escrito en el error—;
- un asunto que empiece por `[TEST]`, un cuerpo que no esté vacío y un total de 64 KiB como mucho.

La prohibición de copia es **estructural**: `MensajeDePrueba` tiene cuatro campos y no hay dónde
poner un CC o un BCC; lo único que queda es fabricar una cabecera dentro de una dirección, y eso se
rechaza con `CopiaProhibida`.

La aprobación es un `AprobacionDeEnvio`, que envuelve una `AprobacionHumana` ya emitida por la
interfaz y la liga a la huella SHA-1 del plan. Al despachar se comprueba la huella, se consume la
aprobación (que no se puede reutilizar) y se llama al ejecutor **una vez**. Un segundo despacho del
mismo plan no se puede escribir: la aprobación se mueve por valor y no es `Clone`.

Sobre la aprobación, sin adornos: no es una barrera criptográfica. `AprobacionHumana::emitir` es
público, así que acredita que alguien pasó por el camino de la interfaz, no que una persona distinta
del proceso aprobara. La barrera real, hoy, es que no hay transporte que envíe.

## Qué encontró la auditoría de esta fase, y qué se corrigió

Un auditor independiente leyó el árbol y encontró cosas reales. Las de código, corregidas con su
prueba:

| Defecto | Arreglo |
| --- | --- |
| **Inyección de órdenes IMAP**: `busqueda::comillas` no rechazaba CR/LF, así que un nombre de carpeta o un criterio con `\r\n` añadía una orden que el servidor ejecutaba | los caracteres de control se descartan antes de escapar; prueba con `SELECT` y con un criterio de asunto |
| **Salto de ruta en Graph**: el `id` de un mensaje se interpolaba crudo en la URL (`me/messages/{id}`), y el contrato solo exige que sea texto | el `id` se codifica con el mismo codificador que ya usaba el nombre de carpeta; prueba con `../../me/sendMail` |
| **El token viajaba a donde dijera el servidor**: un `@odata.nextLink` se pedía tal cual, con la cabecera `Authorization` puesta | solo se sigue un enlace del mismo origen (ruta relativa sí, otro host no); prueba con tres formas de otro origen y con una ruta y una URL propias |
| El doc de `graph` decía que un `429` «se reintenta una sola vez»; no se reintentaba nada | el doc dice lo que hace: devuelve `Throttled` con la espera y no reenvía |
| El doc de `TokenAcceso` decía que no había forma de recuperar el valor; `cabecera_autorizacion` lo devuelve | el doc dice que la frontera es el disco y el registro, no el proceso |
| El doc de `motor` prometía un campo «simulado» que el contrato no puede llevar (claves de raíz cerradas) | el doc explica qué motor atendió la escritura es lo que distingue una simulación, no un campo |
| El doc de `huella` decía que no se usaba «para seguridad» y el envío la usa para ligar la aprobación | el doc distingue coherencia de firma: quien cambie el plan puede recalcular la huella |

Y de documentación: el workspace tiene siete crates y tres documentos decían cinco o seis; el doc de
`CanalImap` decía que la etiqueta la pone el adaptador y la pone el canal; este documento no existía y
`lib.rs` lo enlazaba.

Una segunda revisión, esta vez del código ya escrito, encontró once cosas más. Todas cerradas, con la
prueba que falla sin el arreglo:

| Defecto | Arreglo |
| --- | --- |
| El mismo plan se despachaba dos veces: bastaba fabricar otra aprobación, porque `emitir` es público | un registro del proceso, acotado a 128 huellas, reserva el plan antes de cualquier efecto y contesta `Repetido`; otro ejecutor no devuelve la memoria, y está escrito que no sobrevive a un reinicio |
| El remitente aprobado no viajaba: `sendMail` sale del buzón del token | el JSON lleva `from` con la dirección del plan, y el ejecutor rechaza un plan cuyo remitente no sea el buzón del token |
| La aprobación se saltaba llamando al ejecutor directamente | `EjecutorEnvio::enviar` pide un testigo que solo puede construir `despachar`; sin pasar por él, el código no compila |
| El análisis del terminador era cuadrático en Graph y en IMAP: un servidor podía tener decenas de segundos de CPU | los dos rastreos recuerdan desde dónde buscaron; la prueba cuenta bytes explorados, no milisegundos |
| La puerta del canal IMAP miraba la vía equivocada: un token solo de Graph abría IMAP | se comprueban todas las cadenas de `alcances(Via::Imap, …)` |
| Un error de protocolo dejaba el canal desincronizado y la orden siguiente leía la respuesta anterior | el canal se marca roto, se cierra y toda orden posterior falla sin escribir |
| El `Debug` del canal sintético enseñaba la carga XOAUTH2 | `Debug` manual que resume por longitud |
| El control de «solo modo prueba» comparaba contra un JSON que el plan fabricaba: no podía fallar | el modo vive en el plan y se lee de ahí |
| La vía del proveedor era opcional y se asumía IMAP | es obligatoria; sin ella no hay proveedor y el error dice qué variable falta |
| La sesión quedaba abierta si fallaba la apertura | se cierra en las seis salidas: puerto, token, alcance, saludo, escritura/lectura y rechazo de autenticación |
| Un identificador con puntos sobrevivía en la ruta de Graph (`..%2F..`) | el punto se codifica siempre en un segmento (`%2E`), que el servidor decodifica al mismo valor |

Lo que quedó **sin corregir**, y por qué: el saneado conserva `table` pero no `td`/`th`, así que el
texto de una tabla sale pegado; es cosmético y su arreglo toca el saneado de `#39`, que no es de esta
fase.

## Pruebas: 109, y qué cubre cada grupo

| Fichero | Cuántas | Qué cubre |
| --- | --- | --- |
| `src/**` (unitarias) | 35 | política TLS, destinos, proveedor (GUID, clientes ajenos, secreto, autoridad, alcances), token (caducidad, alcance, `Debug`), envío (forma canónica, direcciones) |
| `tests/tls_politica.rs` | 11 | nombre que no coincide, versión por debajo del mínimo, ALPN no acordado, leer sin saludar, tope por trozo, guion troceado, destino inválido, canal bloqueado |
| `tests/envio.rs` | 33 | agenda y verificación, copia estructural, `[TEST]`, tope exacto, producción rechazada, huella, aprobación de otra acción y de otro plan, un solo despacho, ejecutores |
| `tests/adaptadores_tls.rs` | 30 | XOAUTH2 con la carga SASL en base64 y sin el token en claro ni en ningún `Debug`, literales troceados y anidados, continuación, topes, auth fallida sin reintento; Graph con paginación, `$filter`, 401, 429, 3xx rechazado, `chunked`, URL de otro host, JSON de envío sin cc ni bcc; motor completo por socket de bucle local |

En el workspace son **251 pruebas, 0 fallos**, con el módulo apagado y con `CAMPUS_USC_RS_CORREO=1`.

## El interruptor y la interfaz

La variable `CAMPUS_USC_RS_CORREO` se lee **en cada llamada** que consulta el catálogo, no una vez por
proceso. Las dos vistas son coherentes dentro de cada respuesta, pero no hay una foto fija por sesión:
si el entorno cambia a mitad de sesión, una herramienta anunciada puede dejar de existir sin aviso y
el servidor anuncia `list_changed: false`. Desde dentro del proceso no puede cambiar (`forbid(unsafe_code)`
prohíbe `set_var`), así que hoy solo lo mueve quien arranca el binario; queda escrito porque es una
decisión, no un descuido.

La única interfaz de esta fase es la de acceso y configuración, y se puede pedir al binario:

```bash
CAMPUS_USC_RS_CORREO=1 ./target/debug/campus-mcp-rs call correo_motor_estado --humano --acceso
```

Pinta el estado y, debajo, la pantalla de acceso: vía, autoridad, aplicación propia, alcance mínimo,
consentimiento, llavero, modo de prueba y qué falta para conectarlo. Un dato que no está se pinta como
`no configurado`; no se inventa una vía ni una dirección.

## Lo que sigue bloqueado, con nombre y apellidos

| Bloqueo | Qué falta | Quién lo desbloquea |
| --- | --- | --- |
| **Consentimiento del tenant** | no se ha consultado la política de la USC y no se ha hecho ningún acceso | la universidad, no este repositorio |
| **Aplicación registrada** | `MCP_USC_CORREO_CLIENT_ID` de una aplicación que registre Pablo | Pablo, en su tenant |
| **Canal TLS criptográfico** | una `impl SesionTls` con una biblioteca auditada, fijada y con tiempos de espera | una fase con decisión de dependencias |
| **Llavero** | el módulo de sesión de `#45` | esa rama |
| **Buzón** | todo lo anterior, y el permiso que el tenant dé o niegue | nadie de este repositorio |
| **Prueba real de ida y vuelta** | la aprobación explícita de Pablo, operación por operación | ver `CORREO-PRUEBA-REAL.md` |

Ninguna prueba de este crate demuestra compatibilidad con un proveedor. Una prueba sintética prueba
el contrato, y eso es todo lo que prueba.

## Cómo se comprueba que esto sigue en pie

```bash
cd rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --locked   # con CAMPUS_USC_RS_CORREO=1 también
cargo tree --workspace -e normal | grep -E '^(reqwest|hyper|openssl|native-tls|rustls) '   # nada
```

Y el estado del módulo, que es lo que la interfaz enseña:

```bash
CAMPUS_USC_RS_CORREO=1 ./target/debug/campus-mcp-rs call correo_motor_estado --humano
```

Dice `lectura_disponible: false`, `transporte.tls: false`, `proveedor.conectado: false`,
`consentimiento: no_verificado` y una ficha por capacidad con su motivo. Si algún día dice otra cosa,
o hay una fase con permiso o hay un error.
